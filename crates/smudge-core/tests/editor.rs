//! Behavior tests for the editor contract, on a widget of the test's own.
//!
//! Every test drives a real app through its public API, as a platform's
//! input method adapter does.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use smudge_core::app::App;
use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorKey, EditorLink, EditorOrigin, EditorPhase,
    EditorReplacement, EditorSpan, EditorState, RangeRect, TextUnit, editor_change,
};
use smudge_core::element::{Element, IntoElement};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Handled, InputEvent, Key};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{TextAffinity, TextOffset};
use smudge_core::style::{Overflow, WritingDirection, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_test::Harness;

#[derive(Default)]
struct Inner {
    text: RefCell<String>,
    selection: Cell<(usize, usize)>,
    composing: RefCell<Option<Range<usize>>>,
    link: EditorLink,
    sensitive: Cell<bool>,
    /// Bytes added to the length the editor claims, to make it lie.
    lie: Cell<isize>,
    /// Whether the editor turns every text it takes into upper case.
    shouts: Cell<bool>,
    /// Whether an edit also writes over the first byte.
    stains: Cell<bool>,
    multiline: Cell<bool>,
    /// How many bytes of text the editor has handed out.
    read: Cell<usize>,
}

/// A minimal editor whose handle any code can change it through.
#[derive(Clone, Default)]
struct Note(Rc<Inner>);

impl Note {
    fn with_text(text: &str) -> Note {
        let note = Note::default();
        note.0.text.replace(text.into());
        note.0.selection.set((text.len(), text.len()));
        note
    }

    fn text(&self) -> String {
        self.0.text.borrow().clone()
    }

    /// Makes `replacements` in one change, and says so.
    fn replace(&self, replacements: &[(Range<usize>, &str)]) {
        editor_change(&mut self.clone(), EditorChangeKind::Text, |note| {
            for (range, new) in replacements {
                note.0.text.borrow_mut().replace_range(range.clone(), new);
                note.0.link.replaced(range.clone(), new.len());
            }
            note.0.selection.set((0, 0));
        });
    }

    fn push(&self, text: &str) {
        editor_change(&mut self.clone(), EditorChangeKind::Text, |note| {
            note.0.text.borrow_mut().push_str(text);
            let end = note.0.text.borrow().len();
            note.0.selection.set((end, end));
        });
    }

    fn element(&self) -> Element<NoteWidget> {
        let typed = self.clone();
        Element::new(NoteWidget(self.clone()))
            .width(px(100.0))
            .height(px(20.0))
            .focusable()
            .on_key(move |event| match (&event.key, event.pressed) {
                (Key::Character(text), true) => {
                    typed.push(text);
                    Handled::Yes
                }
                _ => Handled::No,
            })
    }
}

impl EditorState for Note {
    fn editor_link(&self) -> &EditorLink {
        &self.0.link
    }

    fn editor_span(&self) -> EditorSpan {
        let len = self
            .0
            .text
            .borrow()
            .len()
            .saturating_add_signed(self.0.lie.get());
        EditorSpan::new(
            len,
            self.0.selection.get(),
            self.0.composing.borrow().clone(),
        )
        .unwrap_or_default()
    }

    fn editor_boundary(&self, byte: usize) -> bool {
        self.0.lie.get() != 0 || self.0.text.borrow().is_char_boundary(byte)
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        let text = self.0.text.borrow();
        let end = range.end.min(text.len());
        let text = text.get(range.start.min(end)..end).unwrap_or_default();
        self.0.read.set(self.0.read.get() + text.len());
        for char in text.chars() {
            visit(char.encode_utf8(&mut [0; 4]));
        }
    }

    fn editor_multiline(&self) -> bool {
        self.0.multiline.get()
    }

    fn editor_sensitive(&self) -> bool {
        self.0.sensitive.get()
    }

    fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
        let x = at.byte as f32 * 10.0;
        Some(Rect::new(x, 0.0, x + 1.0, 20.0))
    }

    fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
        let rect = Rect::new(
            range.start as f32 * 10.0,
            0.0,
            range.end as f32 * 10.0,
            20.0,
        );
        let mut piece = RangeRect::new(rect, WritingDirection::LeftToRight);
        piece.contains_start = true;
        piece.contains_end = true;
        out.push(piece);
    }

    fn offset_at(&self, point: Point) -> Option<TextOffset> {
        Some(place((point.x / 10.0) as usize))
    }
}

fn place(byte: usize) -> TextOffset {
    TextOffset {
        byte,
        affinity: TextAffinity::Downstream,
    }
}

struct NoteWidget(Note);

struct TextKey;

impl Widget for NoteWidget {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn text_editable(&self) -> bool {
        true
    }

    fn replace_selected_text(&mut self, text: &str) -> bool {
        self.0.push(text);
        true
    }

    fn editor_state(&self) -> Option<&dyn EditorState> {
        Some(&self.0)
    }

    fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
        let shouts = self.0.0.shouts.get();
        editor_change(&mut self.0, EditorChangeKind::Text, |note| {
            let mut text = note.0.text.borrow_mut();
            for (range, new) in edit.replace.iter().rev() {
                let new = if shouts {
                    new.to_uppercase()
                } else {
                    new.clone()
                };
                text.replace_range(range.clone(), &new);
                note.0.link.replaced(range.clone(), new.len());
            }
            if note.0.stains.get() {
                text.replace_range(0..1, "#");
                note.0.link.replaced(0..1, 1);
            }
            note.0.selection.set(edit.selection);
            note.0.composing.replace(edit.composing.clone());
        });
        Some(Dirty::Paint)
    }
}

/// A widget that takes the focus and edits nothing an input method can see.
struct Plain;

impl Widget for Plain {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// What a test keeps of one event.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    phase: EditorPhase,
    kind: EditorChangeKind,
    origin: EditorOrigin,
    adjusted: bool,
    replaced: Option<EditorReplacement>,
    text: Option<String>,
    key: EditorKey,
}

type Log = Rc<RefCell<Vec<Seen>>>;

fn observe(app: &mut App) -> Log {
    let log = Log::default();
    let seen = Rc::clone(&log);
    app.set_editor_observer(move |event| {
        let editor = event.editor;
        seen.borrow_mut().push(Seen {
            phase: event.phase,
            kind: event.kind,
            origin: event.origin,
            adjusted: event.adjusted,
            replaced: event.replaced.clone(),
            text: editor.text(0..editor.span().len()),
            key: editor.key(),
        });
    });
    log
}

fn harness<E: IntoElement>(child: impl FnOnce() -> E) -> Harness {
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || panel().child(child()));
    harness.frame();
    harness
}

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn key_of(app: &App) -> Option<EditorKey> {
    app.editor_key(app.root_surface())
}

/// Focuses the note under the top left corner and returns its key.
fn focus(harness: &mut Harness) -> EditorKey {
    harness.click(at(2.0, 2.0));
    key_of(harness.app()).expect("the note takes the focus")
}

fn edit(harness: &mut Harness, change: impl FnOnce(&mut EditorEdit)) {
    let app = harness.app();
    let key = key_of(app).expect("an editor has the focus");
    let mut edit = app
        .focused_editor(key)
        .expect("the key is current")
        .span()
        .edit();
    change(&mut edit);
    harness.event(InputEvent::ImeEdit { key, edit });
}

#[test]
fn another_widgets_handler_reports_each_of_its_changes_before_and_after() {
    let note = Note::with_text("é");
    let (field, pushed) = (note.clone(), note.clone());
    let mut harness = harness(move || {
        panel()
            .column()
            .child(field.element())
            .on_key(move |event| {
                if event.pressed && event.key == Key::Enter {
                    pushed.push("日");
                    pushed.push("😀");
                }
                Handled::Yes
            })
    });
    focus(&mut harness);
    let log = observe(harness.app());

    harness.press_key(Key::Enter);

    let log = log.borrow();
    let texts: Vec<_> = log
        .iter()
        .map(|seen| (seen.phase, seen.text.as_deref().unwrap()))
        .collect();
    assert_eq!(
        texts,
        [
            (EditorPhase::Will, "é"),
            (EditorPhase::Did, "é日"),
            (EditorPhase::Will, "é日"),
            (EditorPhase::Did, "é日😀"),
        ]
    );
    assert!(log.iter().all(|seen| seen.origin == EditorOrigin::App));
    assert!(log[0].key.revision < log[1].key.revision);
    assert_eq!(log[1].key, log[2].key);
    assert!(log[2].key.revision < log[3].key.revision);
}

#[test]
fn an_event_names_who_made_the_change() {
    let note = Note::default();
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let id = focus(&mut harness).node;
    let log = observe(harness.app());

    harness.press_key(Key::Character("a".into()));
    edit(&mut harness, |edit| {
        edit.replace = vec![(1..1, "b".into())];
        edit.selection = (2, 2);
    });
    assert!(harness.app().replace_selected_text(id, "c"));
    note.push("d");

    let origins: Vec<_> = log.borrow().iter().map(|seen| seen.origin).collect();
    use EditorOrigin::*;
    assert_eq!(
        origins,
        [
            User,
            User,
            InputMethod,
            InputMethod,
            Accessibility,
            Accessibility,
            App,
            App
        ]
    );
    assert_eq!(note.text(), "abcd");
}

#[test]
fn a_change_made_by_the_observer_is_applied_and_not_reported() {
    let note = Note::with_text("a");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let events = Rc::new(Cell::new(0));
    let (count, inner) = (Rc::clone(&events), note.clone());
    let keys = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&keys);
    harness.app().set_editor_observer(move |event| {
        count.set(count.get() + 1);
        seen.borrow_mut().push(event.editor.key());
        if event.phase == EditorPhase::Did {
            inner.push("!");
        }
    });

    note.push("b");

    assert_eq!(note.text(), "ab!");
    assert_eq!(events.get(), 2);
    let app = harness.app();
    let key = key_of(app).unwrap();
    assert!(!keys.borrow().contains(&key));
    let text = app.focused_editor(key).unwrap().text(0..3);
    assert_eq!(text.as_deref(), Some("ab!"));
}

#[test]
fn an_edit_stops_when_the_observer_changes_the_editor_before_it() {
    let note = Note::with_text("ab");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let inner = note.clone();
    let phases = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&phases);
    harness.app().set_editor_observer(move |event| {
        seen.borrow_mut().push((event.phase, event.adjusted));
        if event.phase == EditorPhase::Will {
            inner.replace(&[(0..inner.text().len(), "")]);
        }
    });

    edit(&mut harness, |edit| {
        edit.replace = vec![(1..2, "c".into())];
        edit.selection = (2, 2);
    });

    assert_eq!(note.text(), "");
    assert_eq!(
        *phases.borrow(),
        [(EditorPhase::Will, false), (EditorPhase::Did, true)]
    );

    note.push("e");
    assert_eq!(note.text(), "e", "a change of the note's own still runs");
}

#[test]
fn a_change_inside_another_is_reported_once() {
    let note = Note::with_text("a");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let log = observe(harness.app());

    editor_change(&mut note.clone(), EditorChangeKind::Text, |note| {
        note.push("b");
        note.push("c");
    });

    let texts: Vec<_> = log
        .borrow()
        .iter()
        .map(|seen| seen.text.clone().unwrap())
        .collect();
    assert_eq!(texts, ["a", "abc"]);
}

#[test]
fn a_change_that_panics_leaves_the_editor_readable_under_a_new_key() {
    let note = Note::with_text("a");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let before = focus(&mut harness);
    let log = observe(harness.app());

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        editor_change(&mut note.clone(), EditorChangeKind::Text, |note| {
            note.0.text.borrow_mut().push('b');
            panic!("the editor broke");
        })
    }));
    assert!(result.is_err());
    assert_ne!(key_of(harness.app()), Some(before));

    note.push("c");
    let last = log.borrow().last().cloned().unwrap();
    assert_eq!(last.phase, EditorPhase::Did);
    assert_eq!(last.text.as_deref(), Some("abc"));
}

#[test]
fn an_editor_without_the_focus_reports_nothing() {
    let (one, two) = (Note::with_text("one"), Note::with_text("two"));
    let fields = (one.clone(), two.clone());
    let mut harness = harness(move || {
        panel()
            .column()
            .child(fields.0.element())
            .child(fields.1.element())
    });
    let log = observe(harness.app());
    two.push("!");
    let key = focus(&mut harness);
    two.push("!");
    assert!(log.borrow().is_empty());

    harness.click(at(2.0, 22.0));
    one.push("!");
    assert!(log.borrow().is_empty());
    assert!(harness.app().focused_editor(key).is_none());
    two.push("!");
    assert_eq!(log.borrow().len(), 2);
}

#[test]
fn a_key_ends_with_a_change_a_focus_move_and_a_rebuild() {
    let (one, two) = (Note::with_text("one"), Note::with_text("two"));
    let fields = (one.clone(), two);
    let mut harness = harness(move || {
        panel()
            .column()
            .child(fields.0.element())
            .child(fields.1.element())
    });
    let first = focus(&mut harness);
    assert!(harness.app().focused_editor(first).is_some());

    one.push("!");
    assert!(harness.app().focused_editor(first).is_none());
    let changed = key_of(harness.app()).unwrap();
    assert_eq!(
        (first.node, first.focus, first.surface),
        (changed.node, changed.focus, changed.surface)
    );

    harness.click(at(2.0, 22.0));
    let back = focus(&mut harness);
    assert_eq!(back.node, changed.node);
    assert_ne!(back.focus, changed.focus);
    assert!(harness.app().focused_editor(changed).is_none());

    let rebuilt = one.clone();
    harness
        .app()
        .remount(move || panel().child(rebuilt.element()));
    harness.frame();
    assert!(harness.app().focused_editor(back).is_none());
    let after = focus(&mut harness);
    assert_ne!(after.focus, back.focus);
}

#[test]
fn a_removed_editor_ends_its_key() {
    let note = Note::with_text("a");
    let field = note.clone();
    let there = RwSignal::new(true);
    let shown = there.clone();
    let mut harness =
        harness(move || smudge_core::element::show(move || shown.get(), move || field.element()));
    let key = focus(&mut harness);
    let log = observe(harness.app());

    there.set(false);
    harness.frame();

    assert_eq!(key_of(harness.app()), None);
    assert!(harness.app().focused_editor(key).is_none());
    note.push("b");
    assert!(log.borrow().is_empty());
}

#[test]
fn a_key_belongs_to_one_app() {
    let build = || {
        let note = Note::with_text("same");
        let field = note.clone();
        let mut harness = harness(move || field.element());
        let key = focus(&mut harness);
        (note, harness, key)
    };
    let (_, mut first, first_key) = build();
    let (note, mut second, second_key) = build();
    assert_eq!(first_key.node, second_key.node);
    assert_eq!(first_key.revision, second_key.revision);
    assert_ne!(first_key, second_key);
    assert!(second.app().focused_editor(first_key).is_none());
    let surface = first.app().root_surface();
    assert_eq!(second.app().editor_key(surface), None);

    let mut edit = first.app().focused_editor(first_key).unwrap().span().edit();
    edit.replace = vec![(0..4, String::new())];
    edit.selection = (0, 0);
    second.event(InputEvent::ImeEdit {
        key: first_key,
        edit,
    });
    assert_eq!(note.text(), "same");
    assert_eq!(second.app().refused_editor_edits(), 1);
}

#[test]
fn the_transform_follows_the_layout_and_every_scroll() {
    let note = Note::default();
    let field = note.clone();
    let outer = RwSignal::new(Point::default());
    let inner = RwSignal::new(Point::default());
    let offsets = (outer.clone(), inner.clone());
    let mut harness = harness(move || {
        let (outer, inner) = offsets;
        panel()
            .height(px(100.0))
            .scroll_offset(move || outer.get())
            .child(
                panel()
                    .padding(px(7.0))
                    .height(px(400.0))
                    .scroll_offset(move || inner.get())
                    .child(field.element().padding(px(3.0))),
            )
    });
    harness.click(at(20.0, 20.0));
    let corners = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&corners);
    harness.app().set_editor_observer(move |event| {
        seen.borrow_mut()
            .push(event.editor.to_surface().map_point(Point::default()));
    });

    note.push("a");
    assert_eq!(*corners.borrow(), [at(10.0, 10.0); 2]);
    let app = harness.app();
    let view = app.focused_editor(key_of(app).unwrap()).unwrap();
    let rect = Rect::new(5.0, 0.0, 7.0, 10.0);
    assert_eq!(
        view.to_surface().map_rect(rect),
        Rect::new(15.0, 10.0, 17.0, 20.0)
    );

    outer.set(at(0.0, 4.0));
    inner.set(at(2.0, 40.0));
    harness.frame();
    corners.borrow_mut().clear();
    note.push("b");
    assert_eq!(*corners.borrow(), [at(8.0, -34.0); 2]);
    let app = harness.app();
    let transform = app
        .focused_editor(key_of(app).unwrap())
        .unwrap()
        .to_surface();
    assert_eq!(
        transform.inverse_point(at(8.0, -34.0)),
        Some(Point::default())
    );
}

#[test]
fn the_visible_part_is_what_the_containers_and_the_surface_leave() {
    let note = Note::default();
    let field = note.clone();
    let scrolled = RwSignal::new(Point::default());
    let offset = scrolled.clone();
    let mut harness = harness(move || {
        panel()
            .column()
            .width(px(60.0))
            .height(px(30.0))
            .overflow(Overflow::Clip)
            .scroll_offset(move || offset.get())
            .child(field.element().padding(px(2.0)))
    });
    focus(&mut harness);
    let visible = |harness: &mut Harness| {
        harness.frame();
        let app = harness.app();
        let view = app.focused_editor(key_of(app).unwrap()).unwrap();
        view.visible()
    };
    assert_eq!(visible(&mut harness), Rect::new(0.0, 0.0, 58.0, 16.0));
    scrolled.set(at(0.0, 10.0));
    assert_eq!(visible(&mut harness), Rect::new(0.0, 8.0, 58.0, 16.0));
    scrolled.set(at(0.0, 50.0));
    assert!(visible(&mut harness).is_empty());
}

#[test]
fn an_edit_applies_as_one_change_and_advances_the_key_once() {
    let note = Note::with_text("aé日😀");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let log = observe(harness.app());

    edit(&mut harness, |edit| {
        edit.replace = vec![(1..6, "x".into())];
        edit.selection = (2, 2);
        edit.composing = Some(1..2);
    });

    assert_eq!(note.text(), "ax😀");
    let log = log.borrow();
    assert_eq!(log.len(), 2);
    assert!(
        log.iter()
            .all(|seen| seen.origin == EditorOrigin::InputMethod && !seen.adjusted)
    );
    assert_eq!(log[1].text.as_deref(), Some("ax😀"));
    assert_eq!(key_of(harness.app()), Some(log[1].key));
    let app = harness.app();
    let span = app.focused_editor(log[1].key).unwrap().span();
    assert_eq!(span, EditorSpan::new(6, (2, 2), Some(1..2)).unwrap());
    assert_eq!(app.refused_editor_edits(), 0);
}

#[test]
fn an_edit_that_does_not_fit_changes_nothing_and_is_counted() {
    let note = Note::with_text("aé日😀");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let stale = focus(&mut harness);
    note.push("!");
    let log = observe(harness.app());
    let key = key_of(harness.app()).unwrap();
    let span = harness.app().focused_editor(key).unwrap().span();

    let mut refused = 0;
    let mut refuse = |sent: EditorKey, change: &dyn Fn(&mut EditorEdit)| {
        let mut edit = span.edit();
        change(&mut edit);
        harness.event(InputEvent::ImeEdit { key: sent, edit });
        refused += 1;
        assert_eq!(harness.app().refused_editor_edits(), refused);
        assert_eq!(key_of(harness.app()), Some(key));
    };
    refuse(stale, &|edit| edit.selection = (0, 0));
    refuse(key, &|edit| edit.replace = vec![(4..6, String::new())]);
    refuse(key, &|edit| edit.replace = vec![(6..99, String::new())]);
    refuse(key, &|edit| {
        edit.replace = vec![(1..3, "x".into()), (1..6, String::new())]
    });
    refuse(key, &|edit| {
        edit.replace = vec![(3..6, "x".into()), (0..1, String::new())];
        edit.selection = (0, 0);
    });
    refuse(key, &|edit| edit.selection = (0, 12));
    refuse(key, &|edit| edit.selection = (4, 6));
    refuse(key, &|edit| edit.composing = Some(1..5));
    refuse(key, &|edit| edit.composing = Some(3..99));
    refuse(key, &|edit| edit.composing = Some(4..4));
    refuse(key, &|edit| {
        edit.replace = vec![(0..1, "日".into())];
        edit.selection = (1, 3);
    });
    refuse(key, &|edit| {
        edit.replace = vec![(1..11, String::new())];
        edit.selection = (3, 3);
    });

    assert_eq!(note.text(), "aé日😀!");
    assert!(log.borrow().is_empty());
}

#[test]
fn an_editor_that_adjusts_an_edit_says_so() {
    let note = Note::with_text("a");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let log = observe(harness.app());
    note.0.shouts.set(true);

    edit(&mut harness, |edit| {
        edit.replace = vec![(1..1, "b".into())];
        edit.selection = (2, 2);
    });
    edit(&mut harness, |edit| {
        edit.replace = vec![(2..2, "C".into())];
        edit.selection = (3, 3);
    });

    assert_eq!(note.text(), "aBC");
    let adjusted: Vec<_> = log.borrow().iter().map(|seen| seen.adjusted).collect();
    assert_eq!(adjusted, [false, true, false, false]);
}

#[test]
fn a_change_says_which_part_of_the_text_it_replaced() {
    let note = Note::with_text("0123456789");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    note.replace(&[(0..1, "0")]);
    assert!(!note.0.link.is_read());
    focus(&mut harness);
    let log = observe(harness.app());
    assert!(note.0.link.is_read());
    note.0.link.replaced(0..9, 9);

    let cases: [&[(Range<usize>, &str)]; 8] = [
        &[(2..4, "abc")],
        &[(1..1, "x"), (6..8, "")],
        &[(6..8, ""), (1..1, "x")],
        &[(2..5, "ab"), (3..4, "")],
        &[(2..3, ""), (0..6, "abc")],
        &[(4..4, ""), (7..8, "é")],
        &[(7..8, "é"), (4..4, "")],
        &[(0..0, "")],
    ];
    for replacements in cases {
        note.0.text.replace("0123456789".into());
        let before = note.text();
        log.borrow_mut().clear();
        note.replace(replacements);
        let after = note.text();
        let log = log.borrow();
        assert_eq!(log[0].replaced, None);
        let replaced = log[1].replaced.clone().expect("the change said so");
        let end = replaced.range.start + replaced.len;
        assert_eq!(
            after[..replaced.range.start],
            before[..replaced.range.start]
        );
        assert_eq!(
            after[end..],
            before[replaced.range.end..],
            "{replacements:?}"
        );
        let low = replacements
            .iter()
            .filter(|(range, new)| !range.is_empty() || !new.is_empty());
        let low = low.map(|(range, _)| range.start).min().unwrap_or(0);
        assert_eq!(replaced.range.start, low);
    }

    log.borrow_mut().clear();
    note.push("!");
    assert_eq!(log.borrow()[1].replaced, None);
}

#[test]
fn an_edit_that_changes_the_text_elsewhere_is_adjusted() {
    let note = Note::with_text("0123456789");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let log = observe(harness.app());
    note.0.stains.set(true);
    edit(&mut harness, |edit| {
        edit.replace = vec![(8..8, "x".into())];
        edit.selection = (9, 9);
    });
    assert_eq!(note.text(), "#1234567x89");
    assert!(log.borrow()[1].adjusted);
}

#[test]
fn a_caret_move_that_changes_the_text_is_adjusted() {
    let note = Note::with_text("0123");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let log = observe(harness.app());
    edit(&mut harness, |edit| edit.selection = (1, 1));
    note.0.stains.set(true);
    edit(&mut harness, |edit| edit.selection = (2, 2));
    assert_eq!(note.text(), "#123");
    let adjusted: Vec<_> = log.borrow().iter().map(|seen| seen.adjusted).collect();
    assert_eq!(adjusted, [false, false, false, true]);
}

#[test]
fn an_edit_nobody_observes_reads_no_text() {
    let note = Note::with_text(&"é".repeat(1000));
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    note.0.read.set(0);
    edit(&mut harness, |edit| {
        edit.replace = vec![(2000..2000, "x".into())];
        edit.selection = (2001, 2001);
    });
    assert_eq!(note.0.read.get(), 0);
    assert_eq!(note.text().len(), 2001);
}

#[test]
fn an_observed_edit_reads_only_what_it_touches() {
    let note = Note::with_text(&"é".repeat(1000));
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    let adjusted = Rc::new(Cell::new(false));
    let seen = Rc::clone(&adjusted);
    harness
        .app()
        .set_editor_observer(move |event| seen.set(seen.get() || event.adjusted));
    note.0.read.set(0);
    edit(&mut harness, |edit| {
        edit.replace = vec![(1000..1002, "x".into()), (1004..1004, "y".into())];
        edit.selection = (1004, 1004);
    });
    assert!(note.0.read.get() < 20, "{} bytes", note.0.read.get());
    assert!(!adjusted.get());
}

#[test]
fn an_editor_says_whether_it_takes_several_lines() {
    let note = Note::with_text("a");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    assert!(!harness.app().focused_editor(key).unwrap().is_multiline());
    note.0.multiline.set(true);
    assert!(harness.app().focused_editor(key).unwrap().is_multiline());
}

#[test]
fn updates_apply_without_a_frame() {
    let note = Note::with_text("a");
    let field = note.clone();
    let text = RwSignal::new(String::from("a"));
    let bound = text.clone();
    let mut harness = harness(move || {
        field.element().bind(
            TextKey,
            move || bound.get(),
            |widget, text| {
                if widget.0.text() != text {
                    let end = widget.0.text().len();
                    widget.0.replace(&[(0..end, &text)]);
                }
                Dirty::Paint
            },
        )
    });
    let old = focus(&mut harness);
    harness.frame();
    text.set("bc".into());
    let app = harness.app();
    assert_eq!(key_of(app), Some(old));

    app.apply_updates();

    assert!(app.focused_editor(old).is_none());
    let view = app.focused_editor(key_of(app).unwrap()).unwrap();
    assert_eq!(view.text(0..2).as_deref(), Some("bc"));
    assert!(app.needs_frame());
    app.frame();
    assert!(!app.needs_frame());
}

#[test]
fn a_late_binding_runs_in_the_frame_alone_and_once() {
    let note = Note::with_text("a");
    let field = note.clone();
    let count = RwSignal::new(0);
    let bound = count.clone();
    let mut harness = harness(move || {
        field.element().bind_late(
            TextKey,
            move || bound.get(),
            |widget, count| {
                widget.0.push(&count.to_string());
                Dirty::Paint
            },
        )
    });
    harness.frame();
    assert_eq!(note.text(), "a0");
    let app = harness.app();
    for value in 1..4 {
        count.set(value);
        app.apply_updates();
        assert!(app.needs_frame());
    }
    assert_eq!(note.text(), "a0");
    app.frame();
    assert_eq!(note.text(), "a03");
    assert!(!app.needs_frame());
}

#[test]
fn a_late_binding_runs_after_the_others_whichever_changed_first() {
    struct FirstKey;
    let note = Note::with_text("");
    let field = note.clone();
    let count = RwSignal::new(0);
    let (late, bound) = (count.clone(), count.clone());
    let mut harness = harness(move || {
        field
            .element()
            .bind_late(
                TextKey,
                move || late.get(),
                |widget, count| {
                    widget.0.push(&format!("late {count}, "));
                    Dirty::Paint
                },
            )
            .bind(
                FirstKey,
                move || bound.get(),
                |widget, count| {
                    widget.0.push(&format!("first {count}, "));
                    Dirty::Paint
                },
            )
    });
    harness.frame();
    count.set(1);
    harness.frame();
    assert_eq!(note.text(), "first 0, late 0, first 1, late 1, ");
}

#[test]
fn a_caret_move_reads_no_text() {
    let note = Note::with_text(&"é".repeat(1000));
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    let mut edit = harness.app().focused_editor(key).unwrap().span().edit();
    edit.selection = (4, 8);
    edit.composing = Some(2..10);
    note.0.read.set(0);
    harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(note.0.selection.get(), (4, 8));
    assert_eq!(note.0.read.get(), 0);
}

#[test]
fn a_widget_without_the_contract_is_no_editor() {
    let plain = || {
        Element::new(Plain)
            .width(px(100.0))
            .height(px(20.0))
            .focusable()
    };
    let note = Note::with_text("a");
    let field = note.clone();
    let mut harness = harness(move || panel().column().child(field.element()).child(plain()));
    let key = focus(&mut harness);
    let edit = harness.app().focused_editor(key).unwrap().span().edit();

    harness.click(at(2.0, 22.0));
    assert!(harness.app().focused().is_some());
    assert_eq!(key_of(harness.app()), None);
    assert!(harness.app().focused_editor(key).is_none());
    harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(harness.app().refused_editor_edits(), 1);
}

#[test]
fn a_sensitive_editor_gives_positions_and_no_text() {
    let note = Note::with_text("a😀b");
    note.0.sensitive.set(true);
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    let log = observe(harness.app());
    note.push("c");
    assert!(log.borrow().iter().all(|seen| seen.text.is_none()));

    let app = harness.app();
    assert!(app.focused_editor(key).is_none());
    let view = app.focused_editor(key_of(app).unwrap()).unwrap();
    assert!(view.is_sensitive());
    assert_eq!(view.text(0..1), None);
    assert_eq!(view.text_around(100), None);
    assert_eq!(view.span().selection(), (7, 7));
    assert_eq!(view.count(0..7, TextUnit::Utf16), 5);
    assert_eq!(view.step(5, -2, TextUnit::Utf16), 1);
}

#[test]
fn an_editor_that_becomes_a_secret_gives_no_more_text() {
    let note = Note::with_text("open");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    let log = observe(harness.app());
    assert!(
        harness
            .app()
            .focused_editor(key)
            .unwrap()
            .text(0..4)
            .is_some()
    );

    note.0.sensitive.set(true);
    let view = harness.app().focused_editor(key).unwrap();
    assert!(view.is_sensitive());
    assert_eq!(view.text(0..4), None);
    note.push("!");
    assert!(log.borrow().iter().all(|seen| seen.text.is_none()));

    note.0.sensitive.set(false);
    note.push("?");
    let key = key_of(harness.app()).unwrap();
    let view = harness.app().focused_editor(key).unwrap();
    assert_eq!(view.text(0..6).as_deref(), Some("open!?"));
}

#[test]
fn an_editor_is_asked_and_believed_only_about_places_in_its_text() {
    let note = Note::with_text("aé");
    note.0.sensitive.set(true);
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    let view = harness.app().focused_editor(key).unwrap();

    assert_eq!(
        view.caret_rect(place(3)),
        Some(Rect::new(30.0, 0.0, 31.0, 20.0))
    );
    assert_eq!(view.caret_rect(place(2)), None);
    assert_eq!(view.caret_rect(place(4)), None);

    let mut rects = Vec::new();
    view.range_rects(1..3, &mut rects);
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].rect, Rect::new(10.0, 0.0, 30.0, 20.0));
    for range in [1..2, 1..4, 1..1, Range { start: 3, end: 1 }] {
        view.range_rects(range, &mut rects);
        assert_eq!(rects, []);
    }

    assert_eq!(view.offset_at(at(12.0, 0.0)), Some(place(1)));
    assert_eq!(view.offset_at(at(25.0, 0.0)), None);
    assert_eq!(view.offset_at(at(90.0, 0.0)), None);
    assert_eq!(view.offset_at(at(f32::INFINITY, 0.0)), None);
}

#[test]
fn an_editor_has_no_geometry_before_its_first_layout() {
    let field = Note::with_text("ab");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || field.element());
    harness.press_key(Key::Tab);
    let app = harness.app();
    let read = |app: &App| {
        let view = app.focused_editor(key_of(app).unwrap()).unwrap();
        let mut rects = Vec::new();
        view.range_rects(0..2, &mut rects);
        (
            view.caret_rect(place(1)).is_some(),
            rects.len(),
            view.offset_at(at(1.0, 0.0)).is_some(),
        )
    };
    assert_eq!(read(app), (false, 0, false));
    app.frame();
    assert_eq!(read(app), (true, 1, true));
}

#[test]
fn units_are_counted_and_stepped_over_whole_characters() {
    let note = Note::with_text("aé日😀z");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    let view = harness.app().focused_editor(key).unwrap();

    assert_eq!(view.count(0..11, TextUnit::Utf16), 6);
    assert_eq!(view.count(0..11, TextUnit::CodePoint), 5);
    assert_eq!(view.count(7..99, TextUnit::Utf16), 3);
    assert_eq!(view.count(8..8, TextUnit::Utf16), 0);
    let reversed = Range { start: 9, end: 7 };
    assert_eq!(view.count(reversed, TextUnit::Utf16), 0);
    for (from, by, unit, to) in [
        (10, -2, TextUnit::Utf16, 6),
        (10, -1, TextUnit::Utf16, 6),
        (10, -2, TextUnit::CodePoint, 3),
        (6, 1, TextUnit::Utf16, 10),
        (6, 2, TextUnit::Utf16, 10),
        (6, 3, TextUnit::Utf16, 11),
        (0, 0, TextUnit::Utf16, 0),
        (4, 0, TextUnit::Utf16, 3),
        (99, -1, TextUnit::Utf16, 10),
        (3, isize::MAX, TextUnit::Utf16, 11),
        (3, isize::MIN, TextUnit::Utf16, 0),
    ] {
        assert_eq!(view.step(from, by, unit), to, "{from} by {by} {unit:?}");
    }
}

#[test]
fn a_snapshot_holds_the_selection_and_is_cut_between_characters() {
    let note = Note::with_text("aé日😀z");
    note.0.selection.set((6, 3));
    let field = note.clone();
    let mut harness = harness(move || field.element());
    let key = focus(&mut harness);
    let view = harness.app().focused_editor(key).unwrap();

    assert_eq!(view.text_around(2), None);
    let mut last = 0;
    for max in 3..20 {
        let text = view.text_around(max).unwrap();
        assert!(text.text().len() <= max && text.text().len() >= last);
        last = text.text().len();
        let (low, high) = (text.cursor(), text.anchor());
        assert_eq!(&text.text()[low..high], "日");
        assert_eq!(text.start() + low, 3);
        assert!("aé日😀z".contains(text.text()));
    }
    assert_eq!(view.text_around(usize::MAX).unwrap().text(), "aé日😀z");
    note.0.selection.set((10, 10));
    let around = |max| view.text_around(max).unwrap().text().to_owned();
    assert_eq!(around(2), "z", "a character that does not fit");
    note.0.selection.set((3, 3));
    assert_eq!((around(2), around(3)), ("é".into(), "日".into()));
}

#[test]
fn an_editor_that_misstates_its_text_is_not_read() {
    let note = Note::with_text("aé日😀");
    let field = note.clone();
    let mut harness = harness(move || field.element());
    focus(&mut harness);
    for lie in [5, -3, isize::MAX - 20] {
        note.0.lie.set(lie);
        note.0.selection.set((1, 1));
        let app = harness.app();
        let view = app.focused_editor(key_of(app).unwrap()).unwrap();
        let len = view.span().len();
        assert_eq!(view.text(0..len), None, "{lie}");
        assert_eq!(view.text_around(usize::MAX), None, "{lie}");
        view.count(0..len, TextUnit::Utf16);
        view.step(1, 100, TextUnit::Utf16);
    }
}

#[test]
fn the_next_editor_follows_tab_past_everything_that_is_none() {
    let mut harness = harness(|| {
        panel()
            .child(Note::with_text("a").element())
            .child(panel().width(px(100.0)).height(px(20.0)).focusable())
            .child(Note::with_text("b").element().disabled(true))
            .child(Note::with_text("c").element())
    });
    assert!(harness.app().next_editor().is_none(), "nothing has focus");
    focus(&mut harness);
    let next = harness.app().next_editor().expect("a third note");
    harness.app().request_focus(next);
    harness.frame();
    let app = harness.app();
    let key = key_of(app).expect("the note takes the focus");
    let view = app.focused_editor(key).expect("the key is current");
    assert_eq!(view.text(0..1).as_deref(), Some("c"));
    assert!(harness.app().next_editor().is_none(), "it is the last one");
}

#[test]
fn the_next_editor_stays_where_tab_stays() {
    let mut harness = harness(|| {
        let trap = panel()
            .trap_focus()
            .child(Note::with_text("a").element())
            .child(Note::with_text("b").element());
        panel().child(trap).child(Note::with_text("c").element())
    });
    focus(&mut harness);
    let next = harness.app().next_editor().expect("the second note");
    harness.app().request_focus(next);
    harness.frame();
    assert!(key_of(harness.app()).is_some());
    assert!(harness.app().next_editor().is_none());
}
