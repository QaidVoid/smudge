//! What the phone's keyboard does to the focused editor, and what it is told
//! of it.
//!
//! The keyboard talks to a connection, which Java makes for the field that has
//! the focus. A connection holds no text. Its edits reach the app before the
//! call returns, and its questions are answered from the app itself, so what
//! the keyboard hears is never old.
//!
//! Android counts a text in UTF-16 units and the app in bytes. An offset
//! inside a character moves outwards, so no call leaves half of one behind.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::app::App;
use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorEvent, EditorKey, EditorOrigin, EditorPhase, EditorSpan,
    FocusGeneration, FocusedEditor, TextUnit,
};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{
    ClipboardAction, ImePurpose, InputEvent, Key, KeyEvent, Modifiers, TextTouch,
};
use smudge_core::style::WritingDirection;
use smudge_core::tree::WidgetId;
use smudge_platform::backend::{DriverHandle, ExternalEvent};

use crate::wire;

/// The most UTF-16 units before the selection in one answer, or behind it.
const AROUND: i32 = 1 << 15;

/// The most UTF-16 units of an answer that holds the selection and the text
/// around it.
const WINDOW: usize = 1 << 16;

/// The most bytes of text in one answer. Android moves it to the keyboard
/// through a buffer of a megabyte that all calls share.
const LONGEST: usize = 1 << 18;

/// The most characters of a mark whose places the keyboard is told.
const PLACES: usize = 1024;

/// How far a finger moves before it is no tap any more, in logical pixels.
const SLOP: f32 = 8.0;

/// How far beside its text a tap still goes to a field, in logical pixels,
/// because the space around the text belongs to it too.
const EDGE: f32 = 12.0;

/// One call that edits, as the [`wire`] module describes it. The constant in
/// `what` says what `a`, `b`, `caret` and `text` mean, and those it does not
/// name are zero or empty.
pub(crate) struct Call {
    pub(crate) connection: i32,
    pub(crate) what: i32,
    pub(crate) a: i32,
    pub(crate) b: i32,
    pub(crate) caret: i32,
    pub(crate) text: String,
}

/// Where an input comes from, which decides what it may do with the clipboard.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Source {
    /// The keys of a real keyboard.
    Keys,
    /// The menu over the field.
    Menu,
    /// The connection with this number, which the phone's keyboard uses.
    Connection(i32),
}

impl Source {
    /// Reads the number of a connection as the [`wire`] module describes it.
    pub(crate) fn read(connection: i32) -> Source {
        match connection {
            wire::FROM_KEYS => Source::Keys,
            wire::FROM_MENU => Source::Menu,
            number => Source::Connection(number),
        }
    }
}

/// One stay of the focus on an editor.
#[derive(Clone, Copy, PartialEq)]
struct Stay {
    node: WidgetId,
    focus: FocusGeneration,
}

impl Stay {
    fn of(key: EditorKey) -> Stay {
        Stay {
            node: key.node,
            focus: key.focus,
        }
    }
}

/// What Android has open for the keyboard. It counts until Android closes it,
/// because Android also asks for some that it never uses, and then goes on
/// with the one before.
struct Connection {
    number: i32,
    stay: Stay,
    /// How many batches are open, and whether one of them has edited yet.
    batches: u32,
    edited: bool,
    /// Whether the keyboard wants to hear of each new text and of each new
    /// place of the caret.
    texts: bool,
    places: bool,
}

/// A place in the text by both of its offsets, from which others are counted.
#[derive(Clone, Copy, Default)]
struct Place {
    stay: Option<Stay>,
    byte: usize,
    unit: usize,
}

/// What the changes of the focused editor leave for the next answer.
#[derive(Default)]
struct Watch {
    /// Whether something other than the person and the keyboard changed what
    /// the keyboard works on, so it has to begin again.
    begins: Cell<bool>,
    /// Whether the text changed.
    text: Cell<bool>,
    /// Whether text was marked before the change that runs.
    marked: Cell<bool>,
    place: Cell<Place>,
}

impl Watch {
    fn hear(&self, event: &EditorEvent<'_>) {
        let marked = event.editor.span().composing().is_some();
        if event.phase == EditorPhase::Will {
            self.marked.set(marked);
            return;
        }
        let mut changed = false;
        if event.kind == EditorChangeKind::Text {
            let from = event.replaced.as_ref().map_or(Some(0), |replaced| {
                (replaced.len > 0 || !replaced.range.is_empty()).then_some(replaced.range.start)
            });
            changed = from.is_some();
            let place = self.place.get();
            if from.is_some_and(|from| from < place.byte) {
                self.place.set(Place {
                    stay: place.stay,
                    ..Place::default()
                });
            }
        }
        self.text.set(self.text.get() || changed);
        let other = matches!(
            event.origin,
            EditorOrigin::App | EditorOrigin::Accessibility
        );
        if other && (changed || (self.marked.get() && !marked)) {
            self.begins.set(true);
        }
    }
}

/// The focused editor with offsets that count as Android does.
struct Units<'a> {
    view: FocusedEditor<'a>,
    place: Place,
}

impl<'a> Units<'a> {
    fn new(view: FocusedEditor<'a>, watch: &Watch) -> Units<'a> {
        let place = watch.place.get();
        let place = if place.stay == Some(Stay::of(view.key())) {
            place
        } else {
            Place::default()
        };
        Units { view, place }
    }

    /// Returns how many units lie before `byte`.
    fn before(&self, byte: usize) -> usize {
        let place = self.place;
        let count = |range| self.view.count(range, TextUnit::Utf16);
        if byte >= place.byte {
            place.unit + count(place.byte..byte)
        } else if byte > place.byte / 2 {
            place.unit - count(byte..place.byte)
        } else {
            count(0..byte)
        }
    }

    /// Returns the byte offset of `unit`, which lies before the character it
    /// cuts, or after it when `up` is set. Past the end it is the end.
    fn byte(&self, unit: usize, up: bool) -> usize {
        let by = signed(unit) - signed(self.place.unit);
        let byte = self.view.step(self.place.byte, by, TextUnit::Utf16);
        let found = self.before(byte);
        if found > unit && !up {
            self.view.step(byte, -1, TextUnit::CodePoint)
        } else if found < unit && up {
            self.view.step(byte, 1, TextUnit::CodePoint)
        } else {
            byte
        }
    }

    /// Returns the byte offset before `unit`, unless that lies outside the
    /// text.
    fn within(&self, unit: i32) -> Option<usize> {
        let unit = usize::try_from(unit).ok()?;
        let byte = self.byte(unit, true);
        (self.before(byte) >= unit).then(|| self.byte(unit, false))
    }

    /// Returns the bytes from the unit `a` to the unit `b`, whichever comes
    /// first, widened to whole characters. An empty range stays empty.
    fn range(&self, a: i32, b: i32) -> (usize, usize) {
        let whole = |unit: i32| usize::try_from(unit).unwrap_or(0);
        let start = self.byte(whole(a.min(b)), false);
        if a == b {
            return (start, start);
        }
        (start, self.byte(whole(a.max(b)), true).max(start))
    }

    /// Returns the selection and the mark in units, or -1 twice without one.
    fn state(&self) -> [i32; 4] {
        let span = self.view.span();
        let (anchor, cursor) = span.selection();
        let whole = |byte| i32::try_from(self.before(byte)).unwrap_or(i32::MAX);
        let mark = span
            .composing()
            .map_or([-1; 2], |mark| [whole(mark.start), whole(mark.end)]);
        [whole(anchor), whole(cursor), mark[0], mark[1]]
    }

    /// Returns a place a little before everything the next edit can touch.
    fn next_place(&self) -> Place {
        let span = self.view.span();
        let (start, _) = low_high(&span);
        let start = span.composing().map_or(start, |mark| start.min(mark.start));
        let place = self.place;
        let near = start >= place.byte && start - place.byte < 1024;
        let byte = if near {
            place.byte
        } else {
            self.view.step(start, -32, TextUnit::CodePoint)
        };
        Place {
            stay: Some(Stay::of(self.view.key())),
            byte,
            unit: self.before(byte),
        }
    }

    /// Returns the edit that puts `text` in the place of the bytes from
    /// `start` to `end`. The caret goes `caret` units past the end of the
    /// text, where one is right behind it, or `-caret` units before its start.
    /// Where nothing is before the start, Android puts it behind a text that
    /// replaces nothing.
    fn put(&self, (start, end): (usize, usize), text: String, caret: i32) -> EditorEdit {
        let after = start + text.len();
        let caret = if caret < 0 && end == 0 { 1 } else { caret };
        let at = if caret > 0 {
            let old = self.view.step(end, caret as isize - 1, TextUnit::Utf16);
            old - end + after
        } else {
            self.view.step(start, caret as isize, TextUnit::Utf16)
        };
        let mut edit = self.view.span().edit();
        if start < end || !text.is_empty() {
            edit.replace = vec![(start..end, text)];
        }
        edit.selection = (at, at);
        edit.composing = None;
        edit
    }

    /// Returns the edit that deletes `before` units before the selection and
    /// the mark, and `after` units behind them.
    fn delete(&self, before: i32, after: i32, unit: TextUnit) -> EditorEdit {
        let span = self.view.span();
        let (mut start, mut end) = low_high(&span);
        if let Some(mark) = span.composing() {
            (start, end) = (start.min(mark.start), end.max(mark.end));
        }
        let from = self.view.step(start, -(before.max(0) as isize), unit);
        let to = self.view.step(end, after.max(0) as isize, unit);
        let gone = start - from;
        let mut edit = span.edit();
        edit.replace = [from..start, end..to]
            .into_iter()
            .filter(|range| !range.is_empty())
            .map(|range| (range, String::new()))
            .collect();
        edit.selection = (edit.selection.0 - gone, edit.selection.1 - gone);
        edit.composing = span
            .composing()
            .map(|mark| mark.start - gone..mark.end - gone);
        edit
    }
}

/// Returns what a keyboard typed, without the halves of characters in it.
pub(crate) fn characters(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .filter_map(Result::ok)
        .collect()
}

pub(super) fn low_high(span: &EditorSpan) -> (usize, usize) {
    let (anchor, cursor) = span.selection();
    (anchor.min(cursor), anchor.max(cursor))
}

fn signed(offset: usize) -> isize {
    isize::try_from(offset).unwrap_or(isize::MAX)
}

/// What the header says about the keyboard.
#[derive(Clone, Copy, Default)]
pub(crate) struct Report {
    /// The bits from [`wire::BEGIN`] on.
    pub(crate) requests: i32,
    /// The numbers from [`wire::ANSWER`] on.
    pub(crate) numbers: [i32; wire::MENU - wire::ANSWER],
}

/// What the app and Android's keyboard know of each other.
#[derive(Default)]
pub(crate) struct Keyboard {
    watch: Rc<Watch>,
    connections: Vec<Connection>,
    /// The number of the newest connection.
    last: i32,
    /// The field that Android was told of last, with its kind.
    field: Option<(Stay, i32)>,
    /// The state of it that Android was told of.
    key: Option<EditorKey>,
    state: [i32; 4],
    /// Whether the last call was carried out.
    answer: bool,
    /// What a call to connect answers with.
    made: Option<[i32; 2]>,
    show: bool,
    hide: bool,
    /// Whether the keyboard wants the place of the caret once.
    asked: bool,
    /// The state of the field in the last frame since the last answer.
    drawn: Option<EditorKey>,
    /// The places that the keyboard was told of last.
    places: Vec<u8>,
    /// The keys that the keyboard holds down like the ones of a real one.
    held: Modifiers,
    /// Where a finger or a mouse went down that may still tap.
    press: Option<Point>,
    /// The answer to the last question.
    memory: Vec<u8>,
    /// How many calls came for a field that had lost the focus.
    refused: u32,
}

impl Keyboard {
    /// Listens to the editors of a new app.
    pub(crate) fn watch(&mut self, app: &mut App) {
        *self = Keyboard {
            last: self.last,
            ..Keyboard::default()
        };
        let watch = Rc::clone(&self.watch);
        app.set_editor_observer(move |event| watch.hear(event));
    }

    /// Forgets what the view before knew, and keeps the word that its keyboard
    /// still worked on as it is.
    pub(crate) fn leave_view(&mut self, mut app: Option<&mut DriverHandle>) {
        if let Some(app) = &mut app {
            app.app().close_text_menu();
        }
        if let Some(app) = app
            && let Some(view) = focused(app.app())
            && view.span().composing().is_some()
        {
            let (key, mut edit) = (view.key(), view.span().edit());
            edit.composing = None;
            app.event(ExternalEvent::Input(vec![InputEvent::ImeEdit {
                key,
                edit,
            }]));
        }
        self.connections.clear();
        self.field = None;
        self.key = None;
        self.held = Modifiers::default();
        self.press = None;
    }

    /// Makes a connection for the focused field, which changes nothing.
    pub(crate) fn connect(&mut self, app: &mut App) {
        app.apply_updates();
        self.made = Some([0; 2]);
        let Some(key) = app.editor_key(app.root_surface()) else {
            return;
        };
        let stay = Stay::of(key);
        self.last += 1;
        self.connections.retain(|open| open.stay == stay);
        self.connections.push(Connection {
            number: self.last,
            stay,
            batches: 0,
            edited: false,
            texts: false,
            places: false,
        });
        let action = match app.next_editor() {
            Some(_) => wire::NEXT,
            None => wire::DONE,
        };
        self.made = Some([self.last, action]);
    }

    /// Carries out one call of a connection.
    pub(crate) fn edit(&mut self, app: &mut DriverHandle, call: Call) {
        self.answer = self.carry_out(app, call);
        app.app().apply_updates();
    }

    fn carry_out(&mut self, app: &mut DriverHandle, call: Call) -> bool {
        let closes = call.what == wire::CLOSE_CONNECTION;
        let Some(at) = self.find(call.connection) else {
            self.refused += u32::from(!closes);
            return false;
        };
        app.app().apply_updates();
        let Some(units) = self.units(app.app(), at) else {
            if closes {
                self.connections.remove(at);
            } else {
                self.refused += 1;
            }
            return closes;
        };
        let span = units.view.span();
        let edit = match call.what {
            wire::COMMIT | wire::COMPOSE => {
                let range = span
                    .composing()
                    .map_or_else(|| low_high(&span), |mark| (mark.start, mark.end));
                let mark = range.0..range.0 + call.text.len();
                let mut caret = call.caret;
                if caret == 0 && range.0 == range.1 && call.a != 0 {
                    caret = 1;
                }
                let mut edit = units.put(range, call.text, caret);
                edit.composing = (call.what == wire::COMPOSE && !mark.is_empty()).then_some(mark);
                edit
            }
            wire::REPLACE => units.put(units.range(call.a, call.b), call.text, call.caret),
            wire::REGION => {
                let (start, end) = units.range(call.a, call.b);
                let mut edit = span.edit();
                edit.composing = (start < end).then_some(start..end);
                edit
            }
            wire::FINISH_MARK | wire::CLOSE_CONNECTION => {
                let mut edit = span.edit();
                edit.composing = None;
                edit
            }
            wire::DELETE => units.delete(call.a, call.b, TextUnit::Utf16),
            wire::DELETE_POINTS => units.delete(call.a, call.b, TextUnit::CodePoint),
            wire::SELECT => {
                let Some(selection) = units.within(call.a).zip(units.within(call.b)) else {
                    return true;
                };
                let mut edit = span.edit();
                edit.selection = selection;
                edit
            }
            wire::SELECT_ALL => {
                let mut edit = span.edit();
                edit.selection = (0, span.len());
                edit
            }
            wire::BATCH => {
                let connection = &mut self.connections[at];
                connection.edited &= connection.batches > 0;
                connection.batches += 1;
                return true;
            }
            wire::BATCH_END => {
                let connection = &mut self.connections[at];
                connection.batches = connection.batches.saturating_sub(1);
                return connection.batches > 0;
            }
            wire::ACTION => {
                self.act(app, call.a);
                return true;
            }
            wire::WATCH_TEXT => {
                self.connections[at].texts = call.a != 0;
                return true;
            }
            wire::WATCH_PLACES => {
                self.asked |= call.a & 1 != 0;
                self.connections[at].places = call.a & 2 != 0;
                self.places.clear();
                return true;
            }
            _ => return false,
        };
        let key = units.view.key();
        if edit == span.edit() {
            if closes {
                self.connections.remove(at);
            }
            return true;
        }
        self.send(app, at, key, edit);
        if closes {
            self.connections.remove(at);
        }
        true
    }

    /// Sends one edit, which belongs to the undo step of the one before it in
    /// the same batch.
    fn send(&mut self, app: &mut DriverHandle, at: usize, key: EditorKey, mut edit: EditorEdit) {
        let connection = &mut self.connections[at];
        edit.continues = connection.batches > 0 && connection.edited;
        connection.edited = connection.batches > 0;
        app.event(ExternalEvent::Input(vec![InputEvent::ImeEdit {
            key,
            edit,
        }]));
    }

    /// Does what the action key of the keyboard asks for. Next goes to the
    /// next editor. Every other action presses Enter, and hides the keyboard
    /// unless the app has moved the focus on.
    fn act(&mut self, app: &mut DriverHandle, action: i32) {
        if action == wire::NEXT
            && let Some(next) = app.app().next_editor()
        {
            app.app().request_focus(next);
            return;
        }
        let stay = |app: &mut App| app.editor_key(app.root_surface()).map(Stay::of);
        let before = stay(app.app());
        app.event(ExternalEvent::Input(
            [true, false]
                .map(|pressed| {
                    InputEvent::Key(KeyEvent {
                        key: Key::Enter,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::default(),
                        text: None,
                    })
                })
                .into(),
        ));
        app.app().apply_updates();
        self.hide = stay(app.app()) == before;
    }

    /// Reads a key. One of a connection needs the field of that connection to
    /// have the focus, like any other call. Returns the input for every
    /// key that the app has a name for, and the others stay with Android.
    pub(crate) fn key(
        &mut self,
        app: &mut App,
        source: Source,
        action: i32,
        code: i32,
        state: i32,
        character: i32,
    ) -> Option<InputEvent> {
        app.apply_updates();
        if source != Source::Keys && self.field(app, source).is_none() {
            self.refused += 1;
            return None;
        }
        let pressed = action != wire::KEY_UP;
        let held = match code {
            57 | 58 => Some(&mut self.held.alt),
            59 | 60 => Some(&mut self.held.shift),
            113 | 114 => Some(&mut self.held.control),
            117 | 118 => Some(&mut self.held.meta),
            _ => None,
        };
        let modifier = held.map(|held| *held = pressed).is_some();
        let named_in = held_in(state);
        let modifiers = Modifiers {
            shift: self.held.shift || named_in.shift,
            alt: (self.held.alt || named_in.alt) && state & wire::ALT_TYPED == 0,
            control: self.held.control || named_in.control,
            meta: self.held.meta || named_in.meta,
        };
        let character = u32::try_from(character)
            .ok()
            .and_then(char::from_u32)
            .filter(|character| !character.is_control());
        if modifier {
            self.answer = true;
            return Some(InputEvent::ModifiersChanged(modifiers));
        }
        if let Some(action) = clipboard_key(code) {
            self.answer = true;
            return pressed.then_some(InputEvent::Clipboard(action));
        }
        let shortcut = letter(code)
            .filter(|_| modifiers.command() && character.is_none_or(|typed| !typed.is_ascii()));
        let key = named(code).or_else(|| shortcut.or(character).map(typed))?;
        self.answer = true;
        Some(InputEvent::Key(KeyEvent {
            key,
            pressed,
            repeat: action == wire::KEY_REPEAT,
            modifiers,
            text: character.filter(|_| pressed).map(String::from),
        }))
    }

    /// Returns whether an input from `source` may copy, cut or paste now.
    pub(crate) fn lets(&mut self, app: &App, source: Source, action: ClipboardAction) -> bool {
        let field = self.field(app, source);
        self.refused += u32::from(field.is_none());
        self.answer = field.is_some_and(|view| gives(&view, action));
        self.answer
    }

    /// Notes that the last call did nothing.
    pub(crate) fn refuse(&mut self) {
        self.answer = false;
    }

    /// Notes whether the last call did what a screen reader asked for.
    #[cfg(all(target_os = "android", feature = "a11y"))]
    pub(crate) fn did(&mut self, done: bool) {
        self.answer = done;
    }

    /// Shows the keyboard for `field` as a tap on it does, and returns whether
    /// it is the field that has the focus.
    #[cfg(feature = "a11y")]
    pub(crate) fn call_up(&mut self, app: &mut App, field: WidgetId) -> bool {
        app.apply_updates();
        let key = app.editor_key(app.root_surface());
        let focused = key.is_some_and(|key| key.node == field);
        self.show |= focused;
        focused
    }

    /// Lends the focused field, unless `source` is a connection to another.
    fn field<'a>(&self, app: &'a App, source: Source) -> Option<FocusedEditor<'a>> {
        match source {
            Source::Connection(number) => {
                let at = self.find(number)?;
                self.units(app, at).map(|units| units.view)
            }
            _ => focused(app),
        }
    }

    /// Tells the app whether the window has the focus. The field keeps its
    /// text, its mark and its connections without it.
    pub(crate) fn focus(&mut self, app: &mut DriverHandle, focused: bool) {
        self.held = Modifiers::default();
        app.event(ExternalEvent::Input(vec![
            InputEvent::WindowFocus(focused),
            InputEvent::ModifiersChanged(self.held),
        ]));
        app.app().apply_updates();
    }

    /// Hands a turn of the wheel to the app with the keys that `state` says
    /// are held. They count for this turn alone, because the window can be
    /// without the focus and then never hears that one is let go.
    pub(crate) fn wheel(
        &mut self,
        app: &mut DriverHandle,
        mut inputs: Vec<InputEvent>,
        state: i32,
    ) {
        let held = held_in(state);
        if !inputs.is_empty() && held != self.held {
            inputs.insert(0, InputEvent::ModifiersChanged(held));
            inputs.push(InputEvent::ModifiersChanged(self.held));
        }
        self.touch(app, inputs);
    }

    /// Hands `inputs` to the app, and shows the keyboard after a tap that
    /// focused a field or that went to the focused one.
    pub(crate) fn touch(&mut self, app: &mut DriverHandle, inputs: Vec<InputEvent>) {
        let mut tapped = None;
        for input in &inputs {
            match input {
                InputEvent::PointerDown { position, .. } => {
                    self.press = self.press.is_none().then_some(*position);
                }
                InputEvent::PointerMoved { position, .. } => {
                    self.press = self
                        .press
                        .filter(|press| (press.x - position.x).hypot(press.y - position.y) <= SLOP);
                }
                InputEvent::PointerUp { .. } => tapped = self.press.take(),
                InputEvent::PointerCancelled { .. } => self.press = None,
                _ => {}
            }
        }
        let stay = |app: &App| app.editor_key(app.root_surface()).map(Stay::of);
        let before = stay(app.app());
        app.event(ExternalEvent::Input(inputs));
        let app = app.app();
        let Some(key) = app.editor_key(app.root_surface()) else {
            return;
        };
        let onto = tapped.is_some_and(|tap| {
            app.focused_editor(key).is_some_and(|view| {
                let place = view.to_surface().inverse_point(tap);
                let shown = view.visible();
                place.is_some_and(|place| !shown.is_empty() && around(shown).contains(place))
            })
        });
        self.show |= onto || before != Some(Stay::of(key));
    }

    /// Notes that the app drew, after which the caret can lie elsewhere.
    pub(crate) fn drawn(&mut self, app: &App) {
        self.drawn = app.editor_key(app.root_surface());
    }

    /// Answers a question of a connection in [`Keyboard::memory`], or refuses
    /// it. The connection zero stands for the focused field.
    pub(crate) fn read(
        &mut self,
        app: &mut App,
        connection: i32,
        what: i32,
        a: i32,
        b: i32,
        scale: f32,
    ) -> bool {
        app.apply_updates();
        let units = if connection == 0 {
            focused(app).map(|view| Units::new(view, &self.watch))
        } else {
            let at = self.find(connection);
            at.and_then(|at| self.units(app, at))
        };
        self.refused += u32::from(units.is_none() && connection != 0);
        let answer = units.and_then(|units| match what {
            wire::PLACES => Some(places(&units, scale)),
            _ => text(&units, what, a, b),
        });
        let answered = answer.is_some();
        self.memory = answer.unwrap_or_default();
        answered
    }

    /// Lends the answer to the last question.
    pub(crate) fn memory(&self) -> &[u8] {
        &self.memory
    }

    /// Returns what to tell Android after a call. News of the text waits while
    /// a batch is open, and nothing is said twice. A keyboard can forget to end
    /// its batch, so beginning again waits for the next frame at most.
    pub(crate) fn report(&mut self, app: &mut App, scale: f32) -> Report {
        let mut report = Report::default();
        let key = app.editor_key(app.root_surface());
        let field = key.zip(key.and_then(|key| app.focused_editor(key)));
        let field = field.map(|(key, view)| (Stay::of(key), kind(app.ime_purpose(), &view)));
        let Some((key, (stay, kind))) = key.zip(field) else {
            if self.made.take().is_none() && self.field.take().is_some() {
                report.requests = wire::BEGIN | wire::HIDE;
                self.key = None;
                self.connections.clear();
            }
            self.show = false;
            self.hide = false;
            report.numbers[0] = i32::from(std::mem::take(&mut self.answer));
            return report;
        };
        let units = app
            .focused_editor(key)
            .map(|view| Units::new(view, &self.watch));
        let state = match &units {
            Some(units) if self.key != Some(key) || self.made.is_some() => {
                self.watch.place.set(units.next_place());
                units.state()
            }
            _ => self.state,
        };
        let [number, action] = self.made.unwrap_or_default();
        let answer = i32::from(std::mem::take(&mut self.answer));
        for (place, number) in [
            (wire::ANSWER, answer),
            (wire::KIND, kind),
            (wire::CONNECTION, number),
            (wire::ACTION_KEY, action),
            (wire::SELECTION_START, state[0]),
            (wire::SELECTION_END, state[1]),
            (wire::MARK_START, state[2]),
            (wire::MARK_END, state[3]),
        ] {
            report.numbers[place - wire::ANSWER] = number;
        }
        if self.made.take().is_some() {
            return report;
        }
        let mut requests = 0;
        if std::mem::take(&mut self.show) {
            requests |= wire::SHOW;
        }
        if std::mem::take(&mut self.hide) {
            requests |= wire::HIDE;
        }
        report.requests = requests;
        let mut open = self.connections.iter().filter(|open| open.stay == stay);
        let batch = open.any(|open| open.batches > 0);
        let begins = self.watch.begins.get() && (!batch || self.drawn.is_some());
        if self.field == Some((stay, kind)) && batch && !begins {
            return report;
        }
        if self.field != Some((stay, kind)) || begins {
            if self.field.is_none_or(|(field, _)| field != stay) {
                self.held = Modifiers::default();
            }
            self.field = Some((stay, kind));
            self.watch.begins.set(false);
            self.connections.retain(|open| open.stay == stay);
            requests |= wire::BEGIN;
        } else if self.state != state {
            requests |= wire::SELECTION;
            if app.text_touch() == TextTouch::Drags {
                requests |= wire::TICK;
            }
        }
        self.key = Some(key);
        self.state = state;
        let wants = |wants: fn(&Connection) -> bool| self.connections.iter().any(wants);
        if self.watch.text.take() && wants(|open| open.texts) {
            requests |= wire::TEXT;
        }
        if self.drawn == Some(key) || (self.asked && !app.needs_frame()) {
            let watched = wants(|open| open.places);
            if let Some(units) = units.filter(|_| self.asked || watched) {
                let places = places(&units, scale);
                if self.asked || self.places != places {
                    requests |= wire::CARET;
                }
                self.places = places;
            }
            self.asked = false;
        }
        self.drawn = None;
        report.requests = requests;
        report
    }

    /// Returns how many calls were refused since this was asked last, because
    /// the field they were for had lost the focus.
    pub(crate) fn refused(&mut self) -> u32 {
        std::mem::take(&mut self.refused)
    }

    fn find(&self, connection: i32) -> Option<usize> {
        self.connections
            .iter()
            .position(|open| open.number == connection)
    }

    /// Lends the field of the connection `at`, unless it has lost the focus.
    fn units<'a>(&self, app: &'a App, at: usize) -> Option<Units<'a>> {
        let key = app.editor_key(app.root_surface());
        let key = key.filter(|key| Stay::of(*key) == self.connections[at].stay);
        let view = key.and_then(|key| app.focused_editor(key));
        view.map(|view| Units::new(view, &self.watch))
    }
}

/// Lends the field that has the focus.
pub(super) fn focused(app: &App) -> Option<FocusedEditor<'_>> {
    app.focused_editor(app.editor_key(app.root_surface())?)
}

/// Returns whether a field lets the phone's keyboard and the menu do `action`.
/// One that keeps its text to itself only takes text, because other apps can
/// read the clipboard.
pub(super) fn gives(view: &FocusedEditor<'_>, action: ClipboardAction) -> bool {
    action == ClipboardAction::Paste || !view.is_sensitive()
}

/// Returns where a tap goes to a field that shows its text in `shown`.
fn around(shown: Rect) -> Rect {
    Rect::new(
        shown.x0 - EDGE,
        shown.y0 - EDGE,
        shown.x1 + EDGE,
        shown.y1 + EDGE,
    )
}

/// Returns the keys that Android's bits of an event say are held.
fn held_in(state: i32) -> Modifiers {
    Modifiers {
        shift: state & 1 != 0,
        alt: state & 2 != 0,
        control: state & 0x1000 != 0,
        meta: state & 0x1_0000 != 0,
    }
}

/// Returns which keyboard suits an editor.
fn kind(purpose: ImePurpose, view: &FocusedEditor<'_>) -> i32 {
    let mut kind = match purpose {
        ImePurpose::Password => wire::PASSWORD,
        ImePurpose::Number => wire::NUMBER,
        ImePurpose::Email => wire::EMAIL,
        ImePurpose::Phone => wire::PHONE,
        ImePurpose::Url => wire::URL,
        _ => wire::PLAIN,
    };
    if view.is_sensitive() && kind != wire::PASSWORD {
        kind |= wire::SECRET;
    }
    if view.is_multiline() {
        kind |= wire::LINES;
    }
    kind
}

/// Returns the key that an Android key code names, except for the keys that
/// type a character.
fn named(code: i32) -> Option<Key> {
    Some(match code {
        19 => Key::ArrowUp,
        20 => Key::ArrowDown,
        21 => Key::ArrowLeft,
        22 => Key::ArrowRight,
        61 => Key::Tab,
        62 => Key::Space,
        66 | 160 => Key::Enter,
        67 => Key::Backspace,
        82 => Key::ContextMenu,
        92 => Key::PageUp,
        93 => Key::PageDown,
        111 => Key::Escape,
        112 => Key::Delete,
        122 => Key::Home,
        123 => Key::End,
        131..=142 => Key::Function((code - 130) as u8),
        _ => return None,
    })
}

/// Returns what a key that is only for the clipboard asks for.
fn clipboard_key(code: i32) -> Option<ClipboardAction> {
    Some(match code {
        277 => ClipboardAction::Cut,
        278 => ClipboardAction::Copy,
        279 => ClipboardAction::Paste,
        _ => return None,
    })
}

/// Returns the Latin letter of a key, which names a shortcut on a keyboard
/// that types other letters.
fn letter(code: i32) -> Option<char> {
    let place = u8::try_from(code).ok()?.checked_sub(29)?;
    (place < 26).then(|| char::from(b'a' + place))
}

fn typed(character: char) -> Key {
    Key::Character(String::from(character))
}

/// Returns the answer to a question about the text, unless the field keeps it
/// to itself or it is too long.
fn text(units: &Units<'_>, what: i32, a: i32, b: i32) -> Option<Vec<u8>> {
    let span = units.view.span();
    let (low, high) = low_high(&span);
    let step = |from: usize, by: i32| {
        let by = by.clamp(-AROUND, AROUND) as isize;
        units.view.step(from, by, TextUnit::Utf16)
    };
    let range = match what {
        wire::BEFORE => step(low, -a.max(0))..low,
        wire::AFTER => high..step(high, a.max(0)),
        wire::SELECTED => low..high,
        wire::AROUND => {
            let selected = units.view.count(low..high, TextUnit::Utf16);
            let (before, after) = (a.clamp(0, AROUND), b.clamp(0, AROUND));
            if selected > WINDOW {
                let (_, caret) = span.selection();
                step(caret, 1 - AROUND)..step(caret, AROUND - 1)
            } else {
                let left = (WINDOW - selected) as i32 - 2;
                let before = before.min(left / 2).max(before.min(left - after));
                step(low, -before.max(0))..step(high, after.min(left - before).max(0))
            }
        }
        _ => return None,
    };
    if range.len() > LONGEST {
        return None;
    }
    let text = units.view.text(range.clone())?;
    let start = i32::try_from(units.before(range.start)).unwrap_or(i32::MAX);
    let mut answer = Vec::with_capacity(2 * text.len() + 20);
    for number in [start].into_iter().chain(units.state()) {
        answer.extend(number.to_ne_bytes());
    }
    for unit in text.encode_utf16() {
        answer.extend(unit.to_ne_bytes());
    }
    Some(answer)
}

/// Returns where the caret and the marked characters are, as the [`wire`]
/// module describes it. A caret can be a little higher than its line, so less
/// than a logical pixel beyond the edge still counts as shown.
fn places(units: &Units<'_>, scale: f32) -> Vec<u8> {
    let view = &units.view;
    let (surface, visible) = (view.to_surface(), view.visible());
    let flags = |rect: Rect| {
        let seen = rect.intersect(visible);
        let shows = seen.x1 >= seen.x0 && seen.y1 > seen.y0;
        let cut = [
            seen.x0 - rect.x0,
            seen.y0 - rect.y0,
            rect.x1 - seen.x1,
            rect.y1 - seen.y1,
        ];
        let cut = cut.into_iter().any(|cut| cut >= 1.0);
        i32::from(shows) + 2 * i32::from(!shows || cut)
    };
    let edges = |rect: Rect| {
        let rect = surface.map_rect(rect);
        [rect.x0, rect.y0, rect.x1, rect.y1].map(|edge| (edge * scale).to_bits() as i32)
    };
    let state = units.state();
    let caret = view.caret_rect(view.caret());
    let mut numbers = vec![state[0], state[1], state[2]];
    numbers.push(caret.map_or(0, flags));
    numbers.extend(caret.map_or([0; 4], edges));
    let mark = view.span().composing().unwrap_or_default();
    let text = view.text(mark.clone()).unwrap_or_default();
    let mut rects = Vec::new();
    let mut at = mark.start;
    for character in text.chars().take(PLACES) {
        view.range_rects(at..at + character.len_utf8(), &mut rects);
        at += character.len_utf8();
        let (rect, rtl) = rects.first().map_or((None, false), |place| {
            let rtl = place.direction == WritingDirection::RightToLeft;
            (Some(place.rect), rtl)
        });
        numbers.push(character as i32);
        numbers.push(rect.map_or(0, |rect| flags(rect) + 4 * i32::from(rtl)));
        numbers.extend(rect.map_or([0; 4], edges));
    }
    numbers
        .iter()
        .flat_map(|number| number.to_ne_bytes())
        .collect()
}

#[cfg(test)]
#[path = "keyboard_tests.rs"]
mod tests;
