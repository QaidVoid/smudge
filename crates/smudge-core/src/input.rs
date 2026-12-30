//! The platform-independent input events an application receives.
//!
//! [`App::handle_event`](crate::app::App::handle_event) takes these events
//! between frames. The windowing layer translates the events of the operating
//! system into them, and tests inject them directly, so widget and application
//! code never sees a windowing library. Positions are logical pixels, with the
//! origin at the top left of the window.

use std::cell::Cell;

use web_time::Instant;

use crate::dropped_file::DroppedFile;
use crate::dropped_text::DroppedText;
use crate::editor::{EditorEdit, EditorKey};
use crate::geometry::{Point, Rect};
use crate::tree::WidgetId;

thread_local! {
    static FINGER_DRAG: Cell<Option<FingerDrag>> = const { Cell::new(None) };

    /// When the pointer event being handled happened, if it tells.
    static EVENT_TIME: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Returns when the pointer event that is being handled happened, which can be
/// well before its handler runs on a busy machine.
///
/// That is the [time of its pointer](Pointer::time). Without one, and when no
/// pointer event is being handled, such as when a finger has rested long enough
/// for a long press or a timer fires, this is the time of the app's clock, as
/// [`timer::now`](crate::timer::now) returns it.
///
/// Compare two of these times to tell how far two events lie apart, for example
/// whether two taps make a double tap. The time between two events stays the one
/// that the person took, however late the app hears of them. To measure from an
/// event to something that the app does itself, use the app's clock for both.
///
/// ```
/// use std::cell::Cell;
/// use std::time::Duration;
///
/// use smudge_core::input::event_time;
/// use smudge_core::widget::panel;
///
/// let last = Cell::new(None);
/// let area = panel().on_pointer_down(move |_| {
///     let now = event_time();
///     let before = last.replace(Some(now));
///     if before.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(300)) {
///         println!("twice");
///     }
/// });
/// ```
pub fn event_time() -> Instant {
    EVENT_TIME.get().unwrap_or_else(crate::timer::now)
}

/// Makes [`event_time`] return the time of one event while it lives, and gives
/// back the one before it when dropped.
pub(crate) struct EventTime(Option<Instant>);

impl EventTime {
    pub(crate) fn enter(event: &InputEvent) -> EventTime {
        EventTime(EVENT_TIME.replace(event.time()))
    }
}

impl Drop for EventTime {
    fn drop(&mut self) {
        EVENT_TIME.set(self.0);
    }
}

/// Where a finger that extends a selection drags, for the node that hears it.
///
/// Such a finger reaches no further than the screen, so a view scrolls for it
/// already near an edge.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct FingerDrag {
    /// The part of the node that shows, relative to the top left of its
    /// rectangle.
    pub shown: Rect,
    /// The window, relative to the same point.
    pub window: Rect,
    /// How far the finger is from where it went down.
    pub went: Point,
}

/// Returns the drag of a finger that extends a selection while an
/// [`Element::on_drag`](crate::element::Element::on_drag) handler runs for
/// it, and `None` for every other drag.
#[doc(hidden)]
pub fn finger_drag() -> Option<FingerDrag> {
    FINGER_DRAG.get()
}

/// Returns whether a finger was the last to press, move or scroll in the
/// running window, rather than a mouse, a touchpad or a pen. A binding that
/// reads it runs again when that changes.
#[doc(hidden)]
pub fn by_finger() -> bool {
    use crate::reactive::Get;
    crate::window::running_book().is_some_and(|book| {
        let by_finger = book.borrow().by_finger.clone();
        by_finger.get()
    })
}

pub(crate) fn set_finger_drag(drag: Option<FingerDrag>) {
    FINGER_DRAG.set(drag);
}

/// One input event, translated from the windowing system or injected by a
/// test.
///
/// More kinds of input may be added, so a match on it needs a wildcard arm.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum InputEvent {
    /// A pointer moved to a new position in logical pixels.
    PointerMoved {
        /// The position of the pointer in logical pixels.
        position: Point,
        /// The pointer that moved.
        pointer: Pointer,
    },
    /// A pointer left the window. A button it holds stays held, and a pen
    /// that leaves its range while its tip is down reports
    /// [`InputEvent::PointerCancelled`] first.
    PointerLeft {
        /// The pointer that left.
        pointer: Pointer,
    },
    /// A pointer button was pressed, or a finger or the tip of a pen came
    /// down, which reports [`PointerButton::Primary`].
    PointerDown {
        /// The position of the pointer in logical pixels.
        position: Point,
        /// The button that was pressed.
        button: PointerButton,
        /// The pointer that pressed it.
        pointer: Pointer,
    },
    /// A pointer button was released, or a finger or the tip of a pen was
    /// lifted.
    PointerUp {
        /// The position of the pointer in logical pixels.
        position: Point,
        /// The button that was released.
        button: PointerButton,
        /// The pointer that released it.
        pointer: Pointer,
    },
    /// The system took a pointer away, as when a system gesture starts under
    /// a finger. Everything the pointer holds ends without a release, so
    /// nothing is pressed.
    PointerCancelled {
        /// The pointer that was taken away.
        pointer: Pointer,
    },
    /// A finger that went down in another view was handed over to this one.
    ///
    /// It enters where and when it went down, and the moves it made before
    /// the handover follow as [`InputEvent::PointerMoved`] with their own
    /// times. The finger can scroll and take part in gestures, and it presses
    /// nothing.
    PointerHandedOver {
        /// Where the finger went down, in logical pixels.
        position: Point,
        /// The finger, with the time it went down.
        pointer: Pointer,
    },
    /// Two fingers on a touchpad pinched over the pointer's position.
    ///
    /// Two fingers on a touch screen need no such event, because the app
    /// recognizes them from their pointers.
    Pinch {
        /// Where the pinch is in its course.
        phase: GesturePhase,
        /// How much the distance between the fingers grew since the last
        /// event, as a factor.
        scale: f32,
    },
    /// Fingers on a touchpad moved together over the pointer's position, on
    /// a platform that reports them apart from [`InputEvent::Wheel`].
    Pan {
        /// Where the pan is in its course.
        phase: GesturePhase,
        /// How far the fingers moved since the last event, in logical
        /// pixels, positive to the right and down.
        delta: Point,
    },
    /// The pointer moved by this much while a node held the pointer lock, in
    /// the device's own units, which the platforms report unscaled and
    /// about a pixel each on most of them, not clamped to the window and
    /// not moving the pointer's position. Scale it to the sensitivity the
    /// view wants.
    PointerMotion {
        /// How far the pointer moved, positive to the right and down.
        delta: Point,
    },
    /// The mouse wheel or touchpad scrolled.
    ///
    /// The delta is in logical pixels, positive for scrolling right and down.
    /// While Shift is held, a delta with no horizontal part reaches the
    /// wheel handlers as a horizontal one, so a plain mouse wheel scrolls
    /// sideways.
    Wheel {
        /// How far the content scrolls, in logical pixels.
        delta: Point,
    },
    /// A keyboard key was pressed or released.
    Key(KeyEvent),
    /// A clipboard action requested without a key event.
    Clipboard(ClipboardAction),
    /// The input method changed its composing text.
    ///
    /// `cursor` is the byte range of the cursor or selection inside `text`,
    /// or `None` when no cursor is shown.
    ImePreedit {
        /// The composing text.
        text: String,
        /// The byte range of the cursor inside the composing text.
        cursor: Option<(usize, usize)>,
    },
    /// The input method committed text, which the editor inserts.
    ImeCommit {
        /// The committed text.
        text: String,
    },
    /// The input method edited the text of the focused editor by offset.
    ///
    /// The edit applies as one change, and one undo step, when `key` names
    /// the current state of the focused editor and the edit fits its text.
    /// Otherwise nothing changes and
    /// [`App::refused_editor_edits`](crate::app::App::refused_editor_edits)
    /// counts it. The composing text of an edit is part of the editor's text
    /// from the start, unlike that of [`InputEvent::ImePreedit`].
    ///
    /// What the app has written since the last frame applies before it, as
    /// with [`App::apply_updates`](crate::app::App::apply_updates), so a key
    /// from before such a write is an old one. The surface that gets the event
    /// is the one the key names, and while a modal dialog blocks that surface
    /// it refuses the edit.
    ImeEdit {
        /// The state the edit was made for, from
        /// [`App::editor_key`](crate::app::App::editor_key).
        key: EditorKey,
        /// The edit.
        edit: EditorEdit,
    },
    /// The window gained or lost the input focus of the operating system.
    ///
    /// The focused node keeps the keyboard focus and hears no `on_focus`.
    /// The state reaches the application through
    /// [`window::focused`](crate::window::focused).
    WindowFocus(
        /// Whether the window is focused.
        bool,
    ),
    /// The keyboard modifiers changed.
    ///
    /// Some platforms report a change only after the key event that caused
    /// it, so the modifiers a key event carries can lag behind. This event
    /// keeps the current state for whatever reads it next, such as a click.
    ModifiersChanged(
        /// The modifiers held now.
        Modifiers,
    ),
    /// Files hover over the window while a drag from outside holds them.
    ///
    /// The platform reports it while the files' ghost is over the window,
    /// with the files and the pointer's position in logical pixels. The
    /// hover ends with a drop, which carries
    /// [`InputEvent::FileDropped`], or with
    /// [`InputEvent::FileHoverCancelled`] when the drag
    /// leaves the window or the source cancels it.
    FileHovered {
        /// Files under the pointer; an unfinished hover may not know them yet.
        files: Vec<DroppedFile>,
        /// Where the pointer is, in logical pixels.
        position: Point,
    },
    /// Files were dropped onto the window, ending the drag that carried
    /// them.
    ///
    /// This ends any active file hover even if no enabled drop zone receives
    /// the files.
    FileDropped {
        /// The dropped files, with contents readable on desktop or web.
        files: Vec<DroppedFile>,
        /// Where the pointer was, in logical pixels.
        position: Point,
    },
    /// Text or links of another program hover over the window.
    ///
    /// The hover ends with [`InputEvent::TextDropped`] or
    /// [`InputEvent::FileHoverCancelled`]. A drag that carries files too reports
    /// [`InputEvent::FileHovered`] instead.
    TextHovered {
        /// Where the pointer is, in logical pixels.
        position: Point,
    },
    /// Another program dropped text or links onto the window. This ends the hover, even
    /// if nothing takes them.
    TextDropped {
        /// What was dropped.
        text: DroppedText,
        /// Where the pointer was, in logical pixels.
        position: Point,
    },
    /// What hovered over the window from outside, files or text, went without a
    /// drop, as when the drag left the window or the source cancelled it.
    FileHoverCancelled,
}

impl InputEvent {
    /// Returns when the device took the sample of a pointer event, if it tells.
    fn time(&self) -> Option<Instant> {
        self.pointer()?.time
    }

    /// Returns the pointer this event tells about.
    pub(crate) fn pointer(&self) -> Option<Pointer> {
        match *self {
            InputEvent::PointerMoved { pointer, .. }
            | InputEvent::PointerDown { pointer, .. }
            | InputEvent::PointerUp { pointer, .. }
            | InputEvent::PointerCancelled { pointer }
            | InputEvent::PointerLeft { pointer }
            | InputEvent::PointerHandedOver { pointer, .. } => Some(pointer),
            _ => None,
        }
    }

    /// Returns whether a finger on a screen points with this event, or `None`
    /// when nothing does.
    pub(crate) fn by_finger(&self) -> Option<bool> {
        match self {
            InputEvent::PointerMoved { pointer, .. }
            | InputEvent::PointerDown { pointer, .. }
            | InputEvent::PointerHandedOver { pointer, .. } => {
                Some(pointer.kind == PointerKind::Touch && !pointer.on_touchpad)
            }
            InputEvent::PointerMotion { .. }
            | InputEvent::Wheel { .. }
            | InputEvent::Pinch { .. }
            | InputEvent::Pan { .. } => Some(false),
            _ => None,
        }
    }

    /// The mouse moved to `position`.
    pub fn pointer_moved(position: Point) -> InputEvent {
        InputEvent::PointerMoved {
            position,
            pointer: Pointer::MOUSE,
        }
    }

    /// The mouse pressed `button` at `position`.
    pub fn pointer_down(position: Point, button: PointerButton) -> InputEvent {
        InputEvent::PointerDown {
            position,
            button,
            pointer: Pointer::MOUSE,
        }
    }

    /// The mouse released `button` at `position`.
    pub fn pointer_up(position: Point, button: PointerButton) -> InputEvent {
        InputEvent::PointerUp {
            position,
            button,
            pointer: Pointer::MOUSE,
        }
    }

    /// The mouse left the window.
    pub fn pointer_left() -> InputEvent {
        InputEvent::PointerLeft {
            pointer: Pointer::MOUSE,
        }
    }

    /// Returns whether a surface that a modal dialog blocks hears the event,
    /// because it takes something away or tells about the window.
    pub(crate) fn reaches_inert(&self) -> bool {
        matches!(
            self,
            InputEvent::PointerLeft { .. }
                | InputEvent::PointerCancelled { .. }
                | InputEvent::FileHoverCancelled
                | InputEvent::WindowFocus(_)
                | InputEvent::ModifiersChanged(_)
        )
    }
}

/// Tells one pointer from the others the platform reports at the same time.
///
/// The mouse is 0. The platform numbers its other pointers, and it can reuse
/// a number once the finger was lifted or the pen left.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PointerId(
    /// The number the platform gave the pointer.
    pub u64,
);

/// The kind of device a pointer belongs to.
///
/// More kinds may be named, so a match on it needs a wildcard arm.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerKind {
    /// A mouse, or a touchpad that moves the mouse pointer.
    Mouse,
    /// A finger on a touch screen. It has no hover, and it scrolls by
    /// dragging.
    Touch,
    /// The tip of a pen.
    Pen,
    /// The eraser end of a pen.
    Eraser,
}

/// The pointer an event is about: a mouse, one finger, or one end of a pen.
///
/// ```
/// use smudge_core::input::{Pointer, PointerId, PointerKind};
///
/// let finger = Pointer::touch(PointerId(1)).with_pressure(0.4);
/// assert_eq!(finger.kind, PointerKind::Touch);
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Pointer {
    /// Which pointer it is.
    pub id: PointerId,
    /// The kind of device it belongs to.
    pub kind: PointerKind,
    /// How hard it presses, from 0 to 1, when the device tells.
    pub pressure: Option<f32>,
    /// How far a pen leans to the right and towards the user, in degrees
    /// from upright, when the device tells.
    pub tilt: Option<(f32, f32)>,
    /// When the device took this sample, or `None` when the platform does
    /// not tell. The app then uses its clock's time at the event. A scroll
    /// view's fling takes its speed from these times.
    pub time: Option<Instant>,
    /// Whether it is a finger on a touchpad that the platform reports as it
    /// does one on a screen. It scrolls like that one, and the app still
    /// counts it as the mouse it moves.
    #[doc(hidden)]
    pub on_touchpad: bool,
}

impl Pointer {
    /// The mouse.
    pub const MOUSE: Pointer = Pointer::new(PointerId(0), PointerKind::Mouse);

    const fn new(id: PointerId, kind: PointerKind) -> Pointer {
        Pointer {
            id,
            kind,
            pressure: None,
            tilt: None,
            time: None,
            on_touchpad: false,
        }
    }

    /// A finger on a touch screen.
    pub fn touch(id: PointerId) -> Pointer {
        Pointer::new(id, PointerKind::Touch)
    }

    /// The tip of a pen.
    pub fn pen(id: PointerId) -> Pointer {
        Pointer::new(id, PointerKind::Pen)
    }

    /// The eraser end of a pen.
    pub fn eraser(id: PointerId) -> Pointer {
        Pointer::new(id, PointerKind::Eraser)
    }

    /// Returns the pointer with its pressure, from 0 to 1.
    pub fn with_pressure(mut self, pressure: f32) -> Pointer {
        self.pressure = Some(pressure);
        self
    }

    /// Returns the pointer with its tilt, in degrees from upright.
    pub fn with_tilt(mut self, x: f32, y: f32) -> Pointer {
        self.tilt = Some((x, y));
        self
    }

    /// Returns the pointer with the time the device took the sample.
    pub fn with_time(mut self, time: Instant) -> Pointer {
        self.time = Some(time);
        self
    }
}

/// Where a gesture is in its course.
///
/// More phases may be named, so a match on it needs a wildcard arm.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GesturePhase {
    /// The gesture started.
    Started,
    /// The fingers moved.
    Changed,
    /// The gesture ended.
    Ended,
    /// The system took the gesture away.
    Cancelled,
}

/// One step of a pinch or a two-finger pan, as a node hears it through
/// [`Element::on_gesture`](crate::element::Element::on_gesture).
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GestureEvent {
    /// Where the gesture is in its course.
    pub phase: GesturePhase,
    /// The middle between the fingers, or the mouse pointer over a
    /// touchpad gesture, in logical pixels relative to the top left of the
    /// node's rectangle. A zoom keeps this point in place.
    pub position: Point,
    /// How much the distance between the fingers grew since the last step,
    /// as a factor.
    pub scale: f32,
    /// How far the middle between the fingers moved since the last step, in
    /// logical pixels.
    pub delta: Point,
}

/// One of the pointer buttons an event can refer to.
///
/// More buttons may be named, so a match on it needs a wildcard arm.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// The main button, the left button on a right-handed mouse.
    Primary,
    /// The context menu button, the right button on a right-handed mouse.
    Secondary,
    /// The middle button.
    Middle,
    /// The back button, which goes back in a history.
    Back,
    /// The forward button, which goes forward in a history.
    Forward,
    /// Another button, by the number the platform gives it.
    Other(
        /// The platform's number for the button.
        u16,
    ),
}

/// A pointer button pressed, moved while held or released, as a node hears
/// it through [`Element::on_button_down`](crate::element::Element::on_button_down)
/// and the handlers beside it.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ButtonEvent {
    /// The button.
    pub button: PointerButton,
    /// Where the pointer is, in logical pixels relative to the top left of
    /// the node's rectangle. It can lie outside the node while the button is
    /// held.
    pub position: Point,
    /// The keyboard modifiers held at the time.
    pub modifiers: Modifiers,
    /// The pointer that holds the button, with its kind and, for a pen, its
    /// pressure and tilt.
    pub pointer: Pointer,
}

/// An editing action requested by a clipboard shortcut or platform menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipboardAction {
    /// Copy the current selection.
    Copy,
    /// Copy the current selection and remove it only when the clipboard
    /// [accepts the cut transfer](crate::clipboard::Clipboard::try_set_for_cut).
    Cut,
    /// Insert the text read from the clipboard.
    Paste,
}

impl ClipboardAction {
    /// Returns the action that a press of this key asks for, or `None` for
    /// any other key.
    ///
    /// [`App::handle_event`](crate::app::App::handle_event) goes by this for
    /// every key, so a backend that has to prepare the clipboard, or to keep
    /// it away from a field, asks here before it hands the key over.
    pub fn from_key(event: &KeyEvent) -> Option<Self> {
        if !event.pressed
            || !event.modifiers.command()
            || (!cfg!(target_os = "macos") && event.modifiers.alt && !event.modifiers.meta)
        {
            return None;
        }
        let Key::Character(text) = &event.key else {
            return None;
        };
        if text.eq_ignore_ascii_case("c") {
            Some(Self::Copy)
        } else if text.eq_ignore_ascii_case("x") {
            Some(Self::Cut)
        } else if text.eq_ignore_ascii_case("v") {
            Some(Self::Paste)
        } else {
            None
        }
    }
}

/// A keyboard key that was pressed or released.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// Which key the event refers to.
    pub key: Key,
    /// Whether the key is being pressed, as opposed to released.
    pub pressed: bool,
    /// Whether this event repeats a key the user holds down.
    pub repeat: bool,
    /// The keyboard modifiers held when the event happened.
    pub modifiers: Modifiers,
    /// The text the keypress produces, when it produces any.
    pub text: Option<String>,
}

/// What the text the focused widget takes is for, which the window passes
/// on to the input method, so a password field gets no suggestions and no
/// learning, and a field for a number gets digits on an on-screen keyboard.
///
/// It only helps the input method. A keyboard can send any text for every
/// purpose, so a field that takes only some text checks it itself.
///
/// Android learns every purpose, and so does the input method on Wayland.
///
/// Windows and X11 learn nothing, so there a password field turns the input
/// method off and takes plain keys, as native password fields do. macOS learns
/// nothing either, but combines accents only through the input method, so it
/// keeps it on. The web learns nothing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImePurpose {
    /// Ordinary text.
    #[default]
    Normal,
    /// A password, which the input method should neither suggest nor
    /// learn.
    Password,
    /// A number, with or without a sign and a decimal point.
    Number,
    /// An email address.
    Email,
    /// A phone number.
    Phone,
    /// The address of a page on the web, or any other URL.
    Url,
}

/// What a finger does to the text of the focused field, for a platform that
/// has a menu for selected text and answers a dragged handle with a tick.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextTouch {
    /// Nothing that the platform has to follow.
    #[default]
    Idle,
    /// A finger drags the caret or an end of the selection.
    Drags,
    /// The person asked for the menu that cuts, copies, pastes and selects
    /// everything. It stays open until this changes.
    Menu,
}

/// One selection over many texts, which a finger makes and changes. The node
/// around the texts has it through
/// [`Element::touch_selection`](crate::element::Element::touch_selection).
#[doc(hidden)]
pub trait TouchSelection {
    /// Returns what a platform follows.
    fn touch(&self) -> TextTouch;

    /// Selects the word under a finger that rests or taps for the second time,
    /// in the text whose [`on_drag_over`](crate::element::Element::on_drag_over)
    /// ran right before, and returns whether there is one.
    fn long_press(&self) -> bool;

    /// Ends the drag of a finger, which the person `lifted` or something else
    /// took away.
    fn let_go(&self, lifted: bool);

    /// Returns the text with the end that a finger drags and the line of that
    /// end, relative to the content box of the text.
    fn held(&self) -> Option<(WidgetId, Rect)>;

    /// Returns where that end goes for a `finger` that moved by `went` since
    /// it came down, and whether it stays on its line. The end lies in `line`
    /// now, unless its text is gone. All of them are in the coordinates of the
    /// window.
    fn aim(&self, finger: Point, went: Point, line: Option<Rect>) -> (Point, bool);

    /// Ends what a finger selected, or every selection when `all` is set.
    fn end(&self, all: bool);

    /// Selects everything.
    fn select_all(&self);

    /// Returns whether everything is selected.
    fn is_whole(&self) -> bool;

    /// Hears that the platform closed the menu.
    fn close_menu(&self);

    /// Returns a number that changes with the selection.
    fn revision(&self) -> u64;

    /// Returns the texts that show a part of the selection, each with the
    /// rectangle of that part. `rows` gives the top and the bottom of what
    /// shows of a text, or `None` when nothing does. Everything is relative to
    /// the content box of the text.
    fn selected(&self, rows: &dyn Fn(WidgetId) -> Option<(f32, f32)>) -> Vec<(WidgetId, Rect)>;
}

/// A key on the keyboard, by meaning rather than by position.
///
/// A printable key arrives as [`Key::Character`]. Everything the platform
/// reports that has no variant here arrives as [`Key::Other`]. More keys may
/// be named, so a match on it needs a wildcard arm.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Key {
    /// A character key, already affected by the keyboard layout, such as `a`
    /// or `?`.
    Character(String),
    /// The Enter or Return key.
    Enter,
    /// The Tab key.
    Tab,
    /// The Escape key.
    Escape,
    /// The Backspace key.
    Backspace,
    /// The Delete key.
    Delete,
    /// The left arrow key.
    ArrowLeft,
    /// The right arrow key.
    ArrowRight,
    /// The up arrow key.
    ArrowUp,
    /// The down arrow key.
    ArrowDown,
    /// The Home key.
    Home,
    /// The End key.
    End,
    /// The Page Up key.
    PageUp,
    /// The Page Down key.
    PageDown,
    /// The space bar.
    Space,
    /// The context menu key, which opens the focused node's context menu.
    ContextMenu,
    /// A function key, F1 and up, by its number.
    Function(
        /// The key's number, 1 for F1.
        u8,
    ),
    /// A key with no variant of its own.
    Other,
}

/// One step of a drag that a node hears through
/// [`Element::on_drag`](crate::element::Element::on_drag).
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Drag {
    /// The pointer moved while the press is held, to this position relative
    /// to the top left of the node's rectangle. It can lie outside the node.
    /// With [`Element::on_drag_delta`](crate::element::Element::on_drag_delta),
    /// the point is instead a displacement from the original press.
    Moved(Point),
    /// The press ended, released or taken away, so the drag is over.
    Ended,
    /// The pointer moved, and an observer inside this node took the move, so
    /// this one should stop whatever the drag had it doing. This applies to
    /// one move and does not cancel a captured click. For that, use
    /// [`Element::on_drag_claim`](crate::element::Element::on_drag_claim).
    Taken,
}

/// Whether a key event was taken by a handler.
///
/// A key handler returns this to decide whether the event keeps bubbling to
/// the ancestors of the node it reached.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Handled {
    /// A handler acted on the event, so it stops bubbling.
    Yes,
    /// The handler ignored the event, so it bubbles to the parent.
    No,
}

/// The keyboard modifiers held during an input event.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Whether Shift is held.
    pub shift: bool,
    /// Whether Control is held.
    pub control: bool,
    /// Whether Alt is held.
    pub alt: bool,
    /// Whether the Meta key is held, the Command key on macOS and the Super
    /// key elsewhere.
    pub meta: bool,
}

impl Modifiers {
    /// Returns whether the platform's command modifier is held.
    ///
    /// This is `meta` on macOS and `control` everywhere else, so a shortcut
    /// reads the same on every platform.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::input::Modifiers;
    ///
    /// let modifiers = Modifiers {
    ///     control: true,
    ///     ..Modifiers::default()
    /// };
    /// #[cfg(not(target_os = "macos"))]
    /// assert!(modifiers.command());
    /// ```
    pub fn command(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.meta
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.control
        }
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
