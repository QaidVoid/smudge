//! A model of a field that an input method edits, and a run that compares a
//! real field in a real app with it.
//!
//! The property test and the fuzz target share this file. A run decodes its
//! steps from bytes: edits a phone's keyboard makes, edits that do not fit,
//! old keys, preedits, commits, typed keys, writes from the app, undo and
//! changes of the focus. After each one the field has to hold what the model
//! holds.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorKey, EditorPhase, EditorReplacement, EditorSpan,
    FocusedEditor, TextUnit,
};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{TextAffinity, TextOffset};
use smudge_core::style::px;
use smudge_core::tree::WidgetId;
use smudge_core::widget::panel;
use smudge_text::{TextAreaExt, TextInputExt, text_area, text_input};

/// An edit an Android or iOS keyboard makes, built from what the focused
/// editor tells about itself without its text.
pub(crate) mod keyboard {
    use super::*;

    /// Replaces the composing text, or the selection, and marks the new text
    /// when `composing`. The caret goes after it.
    pub(crate) fn write(view: &FocusedEditor<'_>, text: &str, composing: bool) -> EditorEdit {
        let mut edit = view.span().edit();
        let (anchor, cursor) = edit.selection;
        let target = edit
            .composing
            .unwrap_or(anchor.min(cursor)..anchor.max(cursor));
        let end = target.start + text.len();
        edit.selection = (end, end);
        edit.composing = composing.then_some(target.start..end);
        edit.replace = vec![(target, text.into())];
        edit
    }

    /// Deletes `before` and `after` units around the selection and the
    /// composing text, and keeps both.
    pub(crate) fn delete(
        view: &FocusedEditor<'_>,
        before: usize,
        after: usize,
        unit: TextUnit,
    ) -> EditorEdit {
        let mut edit = view.span().edit();
        let (anchor, cursor) = edit.selection;
        let mark = edit.composing.clone().unwrap_or(anchor..anchor);
        let low = anchor.min(cursor).min(mark.start);
        let high = anchor.max(cursor).max(mark.end);
        let start = view.step(low, -(before as isize), unit);
        let end = view.step(high, after as isize, unit);
        let gone = low - start;
        edit.replace = vec![(start..low, String::new()), (high..end, String::new())];
        edit.selection = (anchor - gone, cursor - gone);
        edit.composing = edit
            .composing
            .map(|mark| mark.start - gone..mark.end - gone);
        edit
    }
}

/// The fields a run can drive.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Kind {
    Input,
    Password,
    Area,
    SensitiveArea,
}

/// A replacement: where it is, what goes and what comes.
type Change = (usize, String, String);

/// What the edits of an undo step do, which decides what can join it.
#[derive(Copy, Clone, PartialEq, Debug)]
enum Doing {
    Typing,
    Deleting,
    Composing,
}

/// One undo step: its replacements in the order they were made, and the
/// selection on each side of it.
struct Step {
    changes: Vec<Change>,
    before: (usize, usize),
    after: (usize, usize),
}

impl Step {
    /// Adds a replacement. One of just what the last one put in stands for
    /// both, and one that restores what was there is none.
    fn add(&mut self, (at, gone, new): Change) {
        let mut change = (at, gone, new);
        if let Some(last) = self.changes.last()
            && !change.1.is_empty()
            && (last.0, &last.2) == (change.0, &change.1)
        {
            change.1 = last.1.clone();
            self.changes.pop();
        }
        if change.1 != change.2 {
            self.changes.push(change);
        }
    }
}

struct Model {
    kind: Kind,
    text: String,
    selection: (usize, usize),
    mark: Option<Range<usize>>,
    preedit: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// What the last step does and what is selected after it, when an edit
    /// can still join it.
    open: Option<(Doing, Range<usize>)>,
    /// Whether an edit of the same batch can still join the last step.
    batch: bool,
    /// Whether the field shows bullets, one for each character a reader sees.
    masked: bool,
    /// How many characters a person can make the text long.
    limit: usize,
}

/// Returns whether the character at `at` belongs to what a reader sees as
/// one character with the text before it, for the characters a run writes.
fn joins(text: &str, at: usize) -> bool {
    let pictures = ['😀', '👩', '🚀'];
    let (before, rest) = text.split_at(at);
    match rest.chars().next() {
        Some('\u{301}' | '\u{200D}') => !before.is_empty(),
        Some(picture) if pictures.contains(&picture) => before
            .strip_suffix('\u{200D}')
            .is_some_and(|before| before.trim_end_matches('\u{301}').ends_with(pictures)),
        _ => false,
    }
}

impl Model {
    /// Moves a caret inside a bullet to the bullet's end.
    fn settle(&mut self) {
        if !self.masked {
            return;
        }
        let text = &self.text;
        let settled = |mut at: usize| {
            while joins(text, at) {
                at += text[at..].chars().next().map_or(0, char::len_utf8);
            }
            at
        };
        self.selection = (settled(self.selection.0), settled(self.selection.1));
    }

    fn single_line(&self) -> bool {
        matches!(self.kind, Kind::Input | Kind::Password)
    }

    fn sensitive(&self) -> bool {
        matches!(self.kind, Kind::Password | Kind::SensitiveArea)
    }

    fn incoming(&self, text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        if self.single_line() {
            text.replace(['\n', '\r', '\u{2028}'], " ")
        } else {
            text.replace('\r', "\n")
        }
    }

    /// Returns how many characters fit once `gone` characters have left.
    fn room(&self, gone: usize) -> usize {
        self.limit.saturating_sub(self.text.chars().count() - gone)
    }

    /// Takes characters off the end of `text` until it has `room`, and then
    /// the rest of what a reader sees as one character.
    fn fitting(text: &str, room: usize) -> String {
        let mut end = text.len();
        while text[..end].chars().count() > room || (end < text.len() && joins(text, end)) {
            end -= text[..end].chars().next_back().map_or(0, char::len_utf8);
        }
        text[..end].to_owned()
    }

    fn selected(&self) -> Range<usize> {
        let (anchor, cursor) = self.selection;
        anchor.min(cursor)..anchor.max(cursor)
    }

    /// Replaces the selection, as typing does. One character joins the word
    /// before it, white space starts a word, and more is a step of its own.
    fn type_text(&mut self, text: &str) {
        let text = self.incoming(text);
        let range = self.selected();
        let before = self.selection;
        let (starts, single) = Model::word_part(&text);
        let fits = Model::fitting(&text, self.room(self.text[range.clone()].chars().count()));
        if fits.is_empty() && !text.is_empty() && range.is_empty() {
            self.preedit = false;
            return;
        }
        let text = fits;
        let caret = range.start + text.len();
        self.selection = (caret, caret);
        self.preedit = false;
        let gone = self.text[range.clone()].to_owned();
        if gone == text {
            self.settle();
            return;
        }
        self.move_mark(&range, text.len());
        self.text.replace_range(range.clone(), &text);
        self.settle();
        let joins = single && !starts && self.open == Some((Doing::Typing, range.clone()));
        self.record(vec![(range.start, gone, text)], before, joins);
        self.open = single.then(|| (Doing::Typing, self.selected()));
        self.batch = false;
    }

    /// Returns whether `text` starts a word and whether it is one character.
    fn word_part(text: &str) -> (bool, bool) {
        let mut chars = text.chars();
        let first = chars.next();
        let single = first.is_some() && chars.next().is_none();
        (first.is_some_and(char::is_whitespace), single)
    }

    /// Records the changes of one edit, in the last step when they `join` it,
    /// and returns whether that step still does something.
    fn record(&mut self, changes: Vec<Change>, before: (usize, usize), join: bool) -> bool {
        self.redo.clear();
        let after = self.selection;
        if join && let Some(step) = self.undo.last_mut() {
            changes.into_iter().for_each(|change| step.add(change));
            step.after = after;
            if step.changes.is_empty() {
                self.undo.pop();
                return false;
            }
        } else {
            self.undo.push(Step {
                changes,
                before,
                after,
            });
        }
        true
    }

    /// Takes back the last step, or makes the last one taken back again.
    /// Returns whether there was one that leads to no text that is too long.
    fn unwind(&mut self, redo: bool) -> bool {
        let from = if redo { &mut self.redo } else { &mut self.undo };
        let Some(mut step) = from.pop() else {
            return false;
        };
        let changes: Vec<_> = if redo {
            step.changes.clone()
        } else {
            let back = step.changes.iter().rev();
            back.map(|(at, gone, new)| (*at, new.clone(), gone.clone()))
                .collect()
        };
        let mut result = self.text.clone();
        for (at, gone, new) in &changes {
            result.replace_range(*at..at + gone.len(), new);
        }
        let longer = result.chars().count();
        if longer > self.limit && longer > self.text.chars().count() {
            from.push(step);
            return false;
        }
        for (at, gone, new) in changes {
            let range = at..at + gone.len();
            self.move_mark(&range, new.len());
            assert_eq!(self.text[range.clone()], gone);
            self.text.replace_range(range, &new);
        }
        if redo {
            step.before = std::mem::replace(&mut self.selection, step.after);
            self.undo.push(step);
        } else {
            step.after = std::mem::replace(&mut self.selection, step.before);
            self.redo.push(step);
        }
        self.settle();
        self.close();
        true
    }

    /// Ends the step that edits could still join.
    fn close(&mut self) {
        self.open = None;
        self.batch = false;
    }

    fn move_mark(&mut self, range: &Range<usize>, len: usize) {
        if range.is_empty() && len == 0 {
            return;
        }
        let covered = |mark: &Range<usize>| {
            !range.is_empty() && mark.start >= range.start && mark.end <= range.end
        };
        self.mark = self
            .mark
            .take()
            .filter(|mark| !covered(mark))
            .map(|mark| {
                let start = match mark.start {
                    at if at < range.start => at,
                    at if at == range.start && !range.is_empty() => at,
                    at if at <= range.end => range.start + len,
                    at => at - range.len() + len,
                };
                let end = match mark.end {
                    at if at <= range.start => at,
                    at if at < range.end => range.start,
                    at => at - range.len() + len,
                };
                start..end
            })
            .filter(|mark| !mark.is_empty());
    }

    /// Returns the text `edit` asks for, or `None` when it must be refused.
    fn requested(&self, edit: &EditorEdit) -> Option<String> {
        let mut result = self.text.clone();
        let mut floor = 0;
        for (range, _) in &edit.replace {
            if range.start < floor
                || range.start > range.end
                || range.end > self.text.len()
                || !self.text.is_char_boundary(range.start)
                || !self.text.is_char_boundary(range.end)
            {
                return None;
            }
            floor = range.end;
        }
        for (range, new) in edit.replace.iter().rev() {
            result.replace_range(range.clone(), new);
        }
        let mark = edit.composing.clone().unwrap_or(0..0);
        let fits = |at: usize| at <= result.len() && result.is_char_boundary(at);
        (fits(edit.selection.0)
            && fits(edit.selection.1)
            && fits(mark.start)
            && fits(mark.end)
            && mark.start <= mark.end)
            .then_some(result)
    }

    /// Applies `edit` and returns whether the field had to adjust it, or
    /// `None` when it must be refused.
    fn apply(&mut self, edit: &EditorEdit) -> Option<bool> {
        let requested = self.requested(edit)?;
        let (before, starts, marked) = (self.selection, self.selected(), self.mark.take());
        let mut text = String::new();
        let mut kept = 0;
        let mut moves = Vec::new();
        let mut changes: Vec<Change> = Vec::new();
        let mut asked = 0;
        let mut cut = false;
        let gone = edit.replace.iter();
        let gone = gone.map(|(range, _)| self.text[range.clone()].chars().count());
        let mut room = self.room(gone.sum());
        for (range, new) in &edit.replace {
            text.push_str(&self.text[kept..range.start]);
            asked += range.start - kept;
            let incoming = self.incoming(new);
            let taken = Model::fitting(&incoming, room);
            cut |= taken != incoming;
            room -= taken.chars().count();
            if self.text[range.clone()] != taken {
                let gone = self.text[range.clone()].to_owned();
                changes.push((text.len(), gone, taken.clone()));
            }
            moves.push((asked, new.clone(), text.len(), taken.len()));
            text.push_str(&taken);
            asked += new.len();
            kept = range.end;
        }
        text.push_str(&self.text[kept..]);
        let place = |at: usize| match moves.iter().rev().find(|(start, ..)| *start <= at) {
            Some((start, new, landed, taken)) => {
                let inside = (at - start).min(new.len());
                let within = self.incoming(&new[..inside]).len().min(*taken);
                landed + within + (at - start - inside)
            }
            None => at,
        };
        let selection = (place(edit.selection.0), place(edit.selection.1));
        let mark = edit
            .composing
            .clone()
            .map(|mark| place(mark.start)..place(mark.end))
            .filter(|mark| !cut && !mark.is_empty());
        self.text = text;
        self.selection = selection;
        self.mark = mark;
        self.preedit = false;
        self.settle();
        self.group(edit, changes, before, starts, marked);
        Some(requested != self.text || selection != self.selection)
    }

    /// Records an input method's edit. A composition is one step from its
    /// first edit to its last, and so is a batch. Other edits group as typed
    /// ones do.
    fn group(
        &mut self,
        edit: &EditorEdit,
        changes: Vec<Change>,
        before: (usize, usize),
        starts: Range<usize>,
        marked: Option<Range<usize>>,
    ) {
        let batch = edit.continues && self.batch;
        let open = self.open.clone();
        let composing = matches!(open, Some((Doing::Composing, _)));
        if changes.is_empty() {
            self.batch = batch;
            let moved = self.selection != before || !edit.replace.is_empty();
            if (composing && self.mark != marked) || (!composing && moved) {
                self.open = None;
            }
            return;
        }
        let text: String = changes.iter().map(|(_, _, new)| new.as_str()).collect();
        let (starts_word, single) = Model::word_part(&text);
        let (doing, joins, stays) = if marked.is_some() || self.mark.is_some() {
            (
                Doing::Composing,
                composing && marked.is_some(),
                self.mark.is_some(),
            )
        } else if text.is_empty() {
            let joins = open == Some((Doing::Deleting, starts));
            (Doing::Deleting, joins, true)
        } else {
            let joins = single && !starts_word && open == Some((Doing::Typing, starts));
            (Doing::Typing, joins, single)
        };
        let kept = self.record(changes, before, batch || joins);
        self.open = (kept && stays).then(|| (doing, self.selected()));
        self.batch = kept;
    }
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn next(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn number(&mut self) -> usize {
        self.next().unwrap_or_default() as usize
    }

    fn flag(&mut self) -> bool {
        self.number() & 1 == 0
    }

    fn text(&mut self) -> String {
        const PIECES: [&str; 15] = [
            "a",
            "é",
            "日",
            "😀",
            " ",
            "word",
            "\n",
            "\r\n",
            "\r",
            "かな",
            "\u{2028}",
            "zz",
            "של",
            "e\u{301}",
            "👩\u{200D}🚀",
        ];
        let count = self.number() % 4;
        (0..count)
            .map(|_| PIECES[self.number() % PIECES.len()])
            .collect()
    }
}

#[derive(Clone, PartialEq, Debug)]
struct Seen {
    phase: EditorPhase,
    kind: EditorChangeKind,
    replaced: Option<EditorReplacement>,
    adjusted: bool,
    span: EditorSpan,
    text: Option<String>,
    key: EditorKey,
}

struct Run {
    owner: Owner,
    app: App,
    value: RwSignal<String>,
    shown: RwSignal<bool>,
    limit: RwSignal<usize>,
    field: WidgetId,
    seen: Rc<RefCell<Vec<Seen>>>,
    old: Vec<EditorKey>,
    model: Model,
    /// The text undo cannot go behind.
    base: String,
}

impl Run {
    fn new(kind: Kind, limit: usize) -> Run {
        let owner = Owner::new();
        let (value, shown) = owner.with(|| (RwSignal::new(String::new()), RwSignal::new(false)));
        let most = owner.with(|| RwSignal::new(limit));
        let (bound, toggle, limited) = (value.clone(), shown.clone(), most.clone());
        let config = AppConfig {
            viewport: Size {
                width: 120.0,
                height: 80.0,
            },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        };
        let mut app = App::new(config, move || {
            let most = move || limited.get();
            let field = match kind {
                Kind::Input => text_input(bound)
                    .max_length(most)
                    .height(px(20.0))
                    .into_any(),
                Kind::Password => text_input(bound)
                    .max_length(most)
                    .password(move || !toggle.get())
                    .height(px(20.0))
                    .into_any(),
                Kind::Area => text_area(bound)
                    .max_length(most)
                    .height(px(40.0))
                    .into_any(),
                Kind::SensitiveArea => text_area(bound)
                    .max_length(most)
                    .sensitive(true)
                    .height(px(40.0))
                    .into_any(),
            };
            panel().column().child(field)
        });
        app.frame();
        let position = Point { x: 4.0, y: 4.0 };
        let (button, pointer) = (PointerButton::Primary, Pointer::MOUSE);
        app.handle_event(InputEvent::PointerDown {
            position,
            button,
            pointer,
        });
        app.handle_event(InputEvent::PointerUp {
            position,
            button,
            pointer,
        });
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        app.set_editor_observer(move |event| {
            let editor = event.editor;
            let span = editor.span();
            log.borrow_mut().push(Seen {
                phase: event.phase,
                kind: event.kind,
                replaced: event.replaced.clone(),
                adjusted: event.adjusted,
                text: editor.text(0..span.len()),
                key: editor.key(),
                span,
            });
        });
        let field = app.focused().expect("a press focuses the field");
        Run {
            owner,
            app,
            value,
            shown,
            limit: most,
            field,
            seen,
            old: Vec::new(),
            model: Model {
                kind,
                text: String::new(),
                selection: (0, 0),
                mark: None,
                preedit: false,
                undo: Vec::new(),
                redo: Vec::new(),
                open: None,
                batch: false,
                masked: kind == Kind::Password,
                limit,
            },
            base: String::new(),
        }
    }

    fn key(&self) -> EditorKey {
        self.app
            .editor_key(self.app.root_surface())
            .expect("the field keeps the focus between steps")
    }

    fn view(&self) -> FocusedEditor<'_> {
        self.app
            .focused_editor(self.key())
            .expect("the current key names the field")
    }

    fn send(&mut self, key: EditorKey, mut edit: EditorEdit, bytes: &mut Bytes<'_>) {
        edit.continues = bytes.flag();
        let current = key == self.key();
        let refused = self.app.refused_editor_edits();
        self.app.handle_event(InputEvent::ImeEdit {
            key,
            edit: edit.clone(),
        });
        let seen = self.seen.borrow();
        match current.then(|| self.model.apply(&edit)).flatten() {
            Some(adjusted) => {
                assert_eq!(seen.len(), 2, "one edit is one change");
                assert_eq!(seen[1].adjusted, adjusted, "{edit:?}");
                assert_eq!(self.app.refused_editor_edits(), refused);
            }
            None => {
                assert!(seen.is_empty(), "a refused edit is not reported");
                assert_eq!(self.app.refused_editor_edits(), refused + 1);
                assert_eq!(self.key() == key, current);
            }
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.app.handle_event(InputEvent::Key(KeyEvent {
                key: key.clone(),
                pressed,
                repeat: false,
                modifiers,
                text: None,
            }));
        }
    }

    fn undo(&mut self, redo: bool) {
        let modifiers = Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            shift: redo,
            ..Modifiers::default()
        };
        self.press(Key::Character("z".into()), modifiers);
    }

    /// Undoes everything and does it again.
    fn unwind(&mut self) {
        self.app.handle_event(InputEvent::ImePreedit {
            text: String::new(),
            cursor: None,
        });
        self.model.preedit = false;
        for redo in [true, false, true] {
            loop {
                let steps = if redo {
                    &self.model.redo
                } else {
                    &self.model.undo
                };
                let last = steps.is_empty();
                let before = (self.key(), self.view().span(), self.model.text.clone());
                let done = self.model.unwind(redo);
                self.undo(redo);
                self.check(before, false);
                if last || !done {
                    break;
                }
            }
            if !redo && self.model.undo.is_empty() {
                assert_eq!(self.model.text, self.base);
            }
        }
    }

    fn step(&mut self, op: u8, bytes: &mut Bytes<'_>) {
        let key = self.key();
        match op % 16 {
            0 | 1 => {
                let edit = keyboard::write(&self.view(), &bytes.text(), true);
                self.send(key, edit, bytes);
            }
            2 => {
                let edit = keyboard::write(&self.view(), &bytes.text(), false);
                self.send(key, edit, bytes);
            }
            3 => {
                let mut edit = self.view().span().edit();
                edit.composing = None;
                self.send(key, edit, bytes);
            }
            4 => {
                let (at, by) = (bytes.number(), bytes.number());
                let view = self.view();
                let start = view.step(0, at as isize, TextUnit::Utf16);
                let end = view.step(start, by as isize, TextUnit::CodePoint);
                let mut edit = view.span().edit();
                edit.composing = Some(start..end);
                self.send(key, edit, bytes);
            }
            5 => {
                let (anchor, cursor) = (bytes.number(), bytes.number());
                let view = self.view();
                let mut edit = view.span().edit();
                edit.selection = (
                    view.step(0, anchor as isize, TextUnit::Utf16),
                    view.step(0, cursor as isize, TextUnit::Utf16),
                );
                self.send(key, edit, bytes);
            }
            6 => {
                let (before, after) = (bytes.number() % 5, bytes.number() % 5);
                let unit = match bytes.number() % 2 {
                    0 => TextUnit::Utf16,
                    _ => TextUnit::CodePoint,
                };
                let edit = keyboard::delete(&self.view(), before, after, unit);
                self.send(key, edit, bytes);
            }
            7 | 8 => {
                let mut edit = EditorEdit::default();
                for _ in 0..bytes.number() % 4 {
                    let range = bytes.number() % 24..bytes.number() % 24;
                    edit.replace.push((range, bytes.text()));
                }
                edit.selection = (bytes.number() % 24, bytes.number() % 24);
                edit.composing = bytes
                    .flag()
                    .then(|| bytes.number() % 24..bytes.number() % 24);
                self.send(key, edit, bytes);
            }
            9 => {
                if !self.old.is_empty() {
                    let key = self.old[bytes.number() % self.old.len()];
                    let edit = keyboard::write(&self.view(), "stale", false);
                    self.send(key, edit, bytes);
                }
            }
            10 => {
                let text = bytes.text();
                if self.model.text != text {
                    self.model.text = self.model.incoming(&text);
                    self.base = self.model.text.clone();
                    let end = self.model.text.len();
                    self.model.selection = (end, end);
                    self.model.mark = None;
                    self.model.preedit = false;
                    self.model.undo.clear();
                    self.model.redo.clear();
                    self.model.close();
                }
                self.value.set(text);
            }
            11 => {
                self.app.clear_focus();
                self.app.request_focus(self.field);
                self.model.mark = None;
                self.model.preedit = false;
            }
            12 => {
                let text = bytes.text();
                if !text.is_empty() {
                    if !self.model.preedit {
                        self.model.batch = false;
                        self.model.type_text("");
                    }
                    self.model.mark = None;
                    self.model.preedit = true;
                } else {
                    self.model.preedit = false;
                }
                let cursor = bytes.flag().then(|| (bytes.number(), bytes.number()));
                self.app
                    .handle_event(InputEvent::ImePreedit { text, cursor });
            }
            13 => {
                let text = bytes.text();
                if text.is_empty() {
                    self.model.preedit = false;
                } else {
                    self.model.type_text(&text);
                }
                self.app.handle_event(InputEvent::ImeCommit { text });
            }
            14 => {
                self.model.type_text("k");
                self.press(Key::Character("k".into()), Modifiers::default());
            }
            _ => match bytes.number() % 4 {
                0 => {
                    if self.model.kind == Kind::Password {
                        self.model.preedit = false;
                        self.model.close();
                        self.model.masked = !self.model.masked;
                        self.model.settle();
                    }
                    self.shown.update(|shown| *shown = !*shown);
                }
                3 => {
                    self.model.limit = bytes.number() % 16;
                    self.limit.set(self.model.limit);
                }
                _ if self.model.preedit => {}
                redo => {
                    self.model.unwind(redo == 2);
                    self.undo(redo == 2);
                }
            },
        }
    }

    /// Compares the field with the model, and what was reported with both.
    fn check(&mut self, before: (EditorKey, EditorSpan, String), frame: bool) {
        if frame {
            self.app.frame();
        } else {
            self.app.apply_updates();
        }
        let model = &self.model;
        assert_eq!(self.value.get(), model.text);
        let expected = EditorSpan::new(model.text.len(), model.selection, model.mark.clone())
            .expect("the model stays in its text");
        let view = self.view();
        assert_eq!(view.span(), expected);
        assert_eq!(view.is_sensitive(), model.sensitive());
        let limit = Some(model.limit).filter(|limit| *limit < usize::MAX);
        assert_eq!(view.max_length(), limit);
        let whole = view.text(0..model.text.len());
        assert_eq!(whole, (!model.sensitive()).then(|| model.text.clone()));
        assert_eq!(
            view.count(0..usize::MAX, TextUnit::Utf16),
            model.text.encode_utf16().count()
        );
        if let Some(text) = view.text_around(9) {
            let (low, high) = (text.start(), text.start() + text.text().len());
            assert!(text.text().len() <= 9);
            assert_eq!(text.text(), &model.text[low..high]);
        }
        check_geometry(&view, &expected);

        let seen = self.seen.take();
        for pair in seen.chunks(2) {
            assert_eq!(
                (pair[0].phase, pair[1].phase),
                (EditorPhase::Will, EditorPhase::Did)
            );
            assert_ne!(pair[0].key, pair[1].key);
            assert!(!pair[0].adjusted);
            assert_eq!(pair[0].replaced, None);
            if pair[1].kind == EditorChangeKind::Text {
                let replaced = pair[1].replaced.as_ref().expect("a field always knows");
                let range = replaced.range.clone();
                let (old, new) = (pair[0].span.len(), pair[1].span.len());
                assert_eq!(old - range.len() + replaced.len, new);
                if let (Some(old), Some(new)) = (&pair[0].text, &pair[1].text) {
                    let end = range.start + replaced.len;
                    assert_eq!(old[..range.start], new[..range.start]);
                    assert_eq!(old[range.end..], new[end..]);
                }
            } else {
                assert_eq!(pair[1].replaced, None);
                assert_eq!(pair[0].text, pair[1].text);
            }
        }
        let (key, span, text) = before;
        if (&span, &text) != (&expected, &model.text) {
            assert_ne!(self.key(), key, "a change ends the key");
            if key.focus == self.key().focus {
                assert_eq!(seen.last().map(|seen| &seen.span), Some(&expected));
                assert_eq!(seen.last().map(|seen| &seen.text), Some(&whole));
            }
        }
        self.old.push(key);
        if self.old.last() == Some(&self.key()) {
            self.old.pop();
        }
    }
}

/// Checks that every end of the text and the selection has a place, that the
/// rectangles of the text hold each of its ends once, and that every place
/// leads back into the text.
fn check_geometry(view: &FocusedEditor<'_>, span: &EditorSpan) {
    let (anchor, cursor) = span.selection();
    for byte in [0, anchor, cursor, span.len()] {
        for affinity in [TextAffinity::Upstream, TextAffinity::Downstream] {
            let caret = view.caret_rect(TextOffset { byte, affinity });
            let caret = caret.expect("a place in the text has a caret");
            assert!(caret.width() > 0.0 && caret.height() > 0.0);
            let corner = Point {
                x: caret.x0,
                y: caret.y0,
            };
            assert!(view.offset_at(corner).is_some());
        }
    }
    assert_eq!(view.caret().byte, cursor);
    assert!(view.caret_rect(view.caret()).is_some());
    let mut rects = Vec::new();
    for range in [
        0..span.len(),
        anchor.min(cursor)..anchor.max(cursor),
        span.composing().unwrap_or_default(),
    ] {
        let ends = usize::from(!range.is_empty());
        view.range_rects(range, &mut rects);
        assert_eq!(
            rects.iter().filter(|rect| rect.contains_start).count(),
            ends
        );
        assert_eq!(rects.iter().filter(|rect| rect.contains_end).count(), ends);
        assert!(rects.iter().all(|piece| piece.rect.x0 <= piece.rect.x1));
    }
}

/// Runs the steps `data` decodes to, on a thread that has its fonts.
pub(crate) fn run(data: &[u8]) {
    let mut bytes = Bytes(data);
    let setup = bytes.number();
    let limit = [usize::MAX, 0, 4, 9][setup / 4 % 4];
    let kind = match setup % 4 {
        0 => Kind::Input,
        1 => Kind::Password,
        2 => Kind::Area,
        _ => Kind::SensitiveArea,
    };
    let mut run = Run::new(kind, limit);
    for _ in 0..64 {
        let Some(op) = bytes.next() else {
            break;
        };
        let before = (run.key(), run.view().span(), run.model.text.clone());
        let most = run.model.limit.max(before.2.chars().count());
        run.step(op, &mut bytes);
        let own = op % 16 == 10;
        assert!(own || run.model.text.chars().count() <= most);
        let frame = bytes.flag();
        run.check(before, frame);
    }
    run.unwind();
    let Run { app, owner, .. } = run;
    drop(app);
    owner.cleanup();
}
