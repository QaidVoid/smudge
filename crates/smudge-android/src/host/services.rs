//! What the app asks of Android besides its window: the clipboard, links, a
//! screen that stays on and effects that a finger feels.
//!
//! Rust never calls Java, so it has no way to ask for the clipboard in the
//! middle of a handler. An input that pastes waits here until Java has read
//! the clipboard for it, and the app can read the text while it handles that
//! input. What the app copies or opens waits until Java fetches it after the
//! call. A cut comes twice, because the app removes the text only when the
//! clipboard has it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use smudge_core::app::App;
use smudge_core::clipboard::Clipboard;
use smudge_core::editor::EditorKey;
use smudge_core::input::{ClipboardAction, InputEvent, TextTouch};
use smudge_core::window::{Cursor, Haptic, OpenUrlError, ResizeEdge, UrlRequest};
use smudge_platform::backend::{DriverHandle, ExternalEvent, SurfaceRequest};

use super::Host;
use super::keyboard::{Keyboard, Source};
use super::menu;

/// Put the text on the clipboard, and say [`HAS_COPY`] if that worked.
pub(super) const COPY: i32 = 1;
/// Do the same as for [`COPY`] with a text that is a secret.
pub(super) const COPY_SECRET: i32 = 2;
/// Do the same as for [`COPY`] with a text that is cut.
pub(super) const CUT: i32 = 3;
/// Do the same as for [`CUT`] with a text that is a secret.
pub(super) const CUT_SECRET: i32 = 4;
/// Open the text as a link, and call `opened`.
const OPEN: i32 = 5;
/// Let the finger feel one step of a value.
const TICK: i32 = 14;
/// Let the finger feel that it rested long enough.
pub(super) const LONG_PRESS: i32 = 15;
/// Let the finger feel that something succeeded.
const CONFIRM: i32 = 16;
/// Let the finger feel that something failed.
const REJECT: i32 = 17;

/// The person copies what is selected.
pub(super) const WANTS_COPY: i32 = 6;
/// The person cuts what is selected.
pub(super) const WANTS_CUT: i32 = 7;
/// The person pastes, which Java hears back as [`READ`].
pub(super) const WANTS_PASTE: i32 = 8;
/// The clipboard has the text that Java fetched last.
pub(super) const HAS_COPY: i32 = 9;
/// Read the clipboard, and say [`HAS_TEXT`] if it has text.
pub(super) const READ: i32 = 10;
/// This is the text for the [`READ`] that Java fetched last.
pub(super) const HAS_TEXT: i32 = 11;
/// The person selects everything from the menu.
pub(super) const WANTS_ALL: i32 = 12;
/// The person closed the menu.
pub(super) const CLOSED: i32 = 13;

/// The longest text the app can copy or open as a link, in bytes. Android moves
/// both between processes through a buffer of one megabyte that others use as
/// well, and some versions take two bytes for each of these.
const LONGEST: usize = 256 * 1024;

/// Something for Java to do.
enum Service {
    Copy {
        text: String,
        kind: i32,
        /// What the text was taken for and where, when the app goes on there
        /// once the clipboard has it.
        then: Option<(ClipboardAction, Place)>,
    },
    Open(UrlRequest),
    Read(Paste),
    /// Which effect to play.
    Haptic(i32),
}

/// An input that pastes, before the clipboard was read for it.
struct Paste {
    input: InputEvent,
    source: Source,
    place: Place,
}

/// What a person acts on: what has the focus, and the state of its text and
/// selection when it is an editor or selects outside of one. What they chose
/// for one place does nothing in another.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Place {
    focus: u64,
    editor: Option<EditorKey>,
    selection: Option<u64>,
}

impl Place {
    pub(super) fn of(app: &App) -> Place {
        Place {
            focus: app.focus_revision(),
            editor: app.editor_key(app.root_surface()),
            selection: app.touch_selection().map(|selection| selection.revision()),
        }
    }
}

/// The cut that the app handles.
///
/// It takes two rounds, because Java writes to the clipboard only after the
/// app has handled an event. The first one fetches the text and leaves it in
/// place, and the second one comes when the clipboard has it. The second one
/// needs the place of the first one unchanged, because another field can hold
/// the same text.
enum Cut {
    Wanted(Place),
    Written(String),
}

/// What Java carries out after a call, and what it told about the clipboard.
#[derive(Default)]
pub(super) struct Services {
    waiting: RefCell<VecDeque<Service>>,
    /// The text of the service that Java fetched last.
    pub(super) text: RefCell<String>,
    /// The link that Java tries to open.
    opening: RefCell<Option<UrlRequest>>,
    /// The paste that Java reads the clipboard for.
    reading: RefCell<Option<Paste>>,
    /// The text of the paste that the app handles.
    pasted: RefCell<Option<String>>,
    cut: RefCell<Option<Cut>>,
    /// Where the copy that the app handles ends the selection and the menu.
    copied: Cell<Option<Place>>,
    /// What goes on once the clipboard has the text that Java writes to it.
    writing: Cell<Option<(ClipboardAction, Place)>>,
    /// Whether the clipboard has text.
    pub(super) has_text: Cell<bool>,
    /// What the menu is for that Java was told of last.
    pub(super) menu: Cell<Option<Place>>,
    /// Whether the menu was closed and the focused field still asks for it, as
    /// a widget does that does not hear of the end.
    pub(super) closed: Cell<bool>,
    /// Whether the app wants the screen to stay on.
    pub(super) awake: Cell<bool>,
    /// The shape of the mouse pointer, and whether it shows.
    pub(super) cursor: Cell<(Cursor, bool)>,
}

impl Services {
    /// Returns whether Java has something to fetch.
    pub(super) fn wait(&self) -> bool {
        !self.waiting.borrow().is_empty()
    }

    /// Takes a request of the driver that concerns no window.
    pub(super) fn request(&self, request: SurfaceRequest<'_>) -> bool {
        match request {
            SurfaceRequest::InhibitIdle(on) => self.awake.set(on),
            SurfaceRequest::Cursor(shape) => self.cursor.set((shape, self.cursor.get().1)),
            SurfaceRequest::CursorVisible(on) => self.cursor.set((self.cursor.get().0, on)),
            SurfaceRequest::OpenUrl(request) if request.url().len() <= LONGEST => {
                self.waiting.borrow_mut().push_back(Service::Open(request));
            }
            SurfaceRequest::Haptic(haptic) => {
                let kind = match haptic {
                    Haptic::Tick => TICK,
                    Haptic::LongPress => LONG_PRESS,
                    Haptic::Confirm => CONFIRM,
                    Haptic::Reject => REJECT,
                    _ => return false,
                };
                self.waiting.borrow_mut().push_back(Service::Haptic(kind));
            }
            _ => return false,
        }
        true
    }

    /// Returns the type of Android's `PointerIcon` for the mouse pointer, or -1
    /// where the system chooses.
    pub(super) fn icon(&self) -> i32 {
        match self.cursor.get() {
            (_, false) => 0,
            (Cursor::Pointer, _) => 1002,
            (Cursor::Text, _) => 1008,
            (Cursor::ColumnResize | Cursor::Resize(ResizeEdge::East | ResizeEdge::West), _) => 1014,
            (Cursor::RowResize | Cursor::Resize(ResizeEdge::North | ResizeEdge::South), _) => 1015,
            (Cursor::Resize(ResizeEdge::NorthEast | ResizeEdge::SouthWest), _) => 1016,
            (Cursor::Resize(ResizeEdge::NorthWest | ResizeEdge::SouthEast), _) => 1017,
            _ => -1,
        }
    }

    /// Takes back what the app may use only while it handles an event.
    pub(super) fn input_done(&self) {
        self.pasted.take();
        self.cut.take();
        self.copied.take();
    }

    /// Returns whether the menu that Java shows is still for what the focused
    /// field holds.
    fn menu_counts(&self, app: &App) -> bool {
        app.text_touch() == TextTouch::Menu && self.menu.get() == Some(Place::of(app))
    }

    /// Closes the menu, and ends the selection if that is still what the menu
    /// was for.
    fn close_menu(&self, app: &mut DriverHandle, counts: bool) {
        self.closed.set(true);
        app.app().close_text_menu();
        if counts {
            menu::end_selection(app);
        }
    }

    /// Drops what waits for Java.
    pub(super) fn forget(&self) {
        self.waiting.take();
    }

    /// Takes the next service, whose text stays until the next call.
    fn next(&self) -> i32 {
        let (kind, text) = match self.waiting.borrow_mut().pop_front() {
            None => (0, String::new()),
            Some(Service::Copy { text, kind, then }) => {
                self.writing.set(then);
                (kind, text)
            }
            Some(Service::Open(request)) => {
                let url = String::from(request.url());
                self.opening.replace(Some(request));
                (OPEN, url)
            }
            Some(Service::Read(paste)) => {
                self.reading.replace(Some(paste));
                (READ, String::new())
            }
            Some(Service::Haptic(kind)) => (kind, String::new()),
        };
        self.text.replace(text);
        kind
    }
}

/// The clipboard of the app.
pub(super) struct SystemClipboard(pub(super) Rc<Services>);

impl SystemClipboard {
    fn copy(&self, text: String, kind: i32) -> bool {
        let copied = self.0.copied.take();
        self.write(text, kind, copied.map(|at| (ClipboardAction::Copy, at)))
    }

    fn write(&self, text: String, kind: i32, then: Option<(ClipboardAction, Place)>) -> bool {
        let fits = text.len() <= LONGEST;
        if fits {
            let mut waiting = self.0.waiting.borrow_mut();
            waiting.push_back(Service::Copy { text, kind, then });
        }
        fits
    }

    /// Returns whether the clipboard has `text`, and asks Java to put it there
    /// when the person has just cut it.
    fn cut(&self, text: String, kind: i32) -> bool {
        match self.0.cut.take() {
            Some(Cut::Written(written)) => written == text,
            Some(Cut::Wanted(place)) => {
                self.write(text, kind, Some((ClipboardAction::Cut, place)));
                false
            }
            None => false,
        }
    }
}

impl Clipboard for SystemClipboard {
    /// Returns the text of the paste that the app handles now, and `None` at
    /// any other time.
    fn get(&mut self) -> Option<String> {
        self.0.pasted.borrow().clone()
    }

    fn set(&mut self, text: String) {
        self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        self.copy(text, COPY)
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        self.copy(text, COPY_SECRET)
    }

    fn try_set_for_cut(&mut self, text: String) -> bool {
        self.cut(text, CUT)
    }

    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.cut(text, CUT_SECRET)
    }

    fn has_text(&mut self) -> bool {
        self.0.has_text.get()
    }
}

/// Hands an input over that can copy, cut or paste, as every key can.
///
/// Only a real keyboard copies and cuts in a field that keeps its text to
/// itself. A connection and the menu do not, whichever key or call asks for it.
/// Both reach the clipboard only while the app is on the screen, as `shown`
/// tells. A paste goes on in [`paste`] once Java has read the clipboard. A cut,
/// and a copy while the menu is open, go on in [`written`] once it has the text.
pub(super) fn hand_over(
    services: &Services,
    keyboard: &mut Keyboard,
    app: &mut DriverHandle,
    source: Source,
    shown: bool,
    input: InputEvent,
) {
    let action = match &input {
        InputEvent::Clipboard(action) => Some(*action),
        InputEvent::Key(key) => ClipboardAction::from_key(key),
        _ => None,
    };
    if let Some(action) = action
        && !may(services, keyboard, app.app(), source, shown, action)
    {
        return;
    }
    let place = Place::of(app.app());
    match action {
        Some(ClipboardAction::Paste) => {
            let paste = Paste {
                input,
                source,
                place,
            };
            services
                .waiting
                .borrow_mut()
                .push_back(Service::Read(paste));
            return;
        }
        Some(ClipboardAction::Cut) => {
            services.cut.replace(Some(Cut::Wanted(place)));
        }
        Some(ClipboardAction::Copy) if services.menu_counts(app.app()) => {
            services.copied.set(Some(place));
        }
        _ => {}
    }
    app.event(ExternalEvent::Input(vec![input]));
    app.app().apply_updates();
}

/// Goes on with a cut or a copy whose text the clipboard has. The cut removes
/// the text, and the copy ends the selection and closes the menu.
fn written(services: &Services, app: &mut DriverHandle) {
    match services.writing.take() {
        Some((action, place)) if place == Place::of(app.app()) => {
            if action == ClipboardAction::Copy {
                return services.close_menu(app, true);
            }
            let text = services.text.borrow().clone();
            services.cut.replace(Some(Cut::Written(text)));
            app.event(ExternalEvent::Input(vec![InputEvent::Clipboard(action)]));
            app.app().apply_updates();
        }
        _ => {}
    }
}

/// Hands the input over that waited for `text`, unless the focus has moved. One
/// from the menu also needs the text and the selection it was chosen for.
fn paste(
    services: &Services,
    keyboard: &mut Keyboard,
    app: &mut DriverHandle,
    shown: bool,
    text: Option<String>,
) {
    let Some(paste) = services.reading.take() else {
        return;
    };
    let place = Place::of(app.app());
    if place.focus == paste.place.focus
        && (paste.source != Source::Menu || place == paste.place)
        && may(
            services,
            keyboard,
            app.app(),
            paste.source,
            shown,
            ClipboardAction::Paste,
        )
    {
        services.pasted.replace(text);
        app.event(ExternalEvent::Input(vec![paste.input]));
        app.app().apply_updates();
    }
}

fn may(
    services: &Services,
    keyboard: &mut Keyboard,
    app: &App,
    source: Source,
    shown: bool,
    action: ClipboardAction,
) -> bool {
    if source == Source::Keys {
        return true;
    }
    if !shown || (source == Source::Menu && !services.menu_counts(app)) {
        keyboard.refuse();
        return false;
    }
    if source == Source::Menu && app.touch_selection().is_some() {
        return action == ClipboardAction::Copy;
    }
    keyboard.lets(app, source, action)
}

impl Host {
    pub(crate) fn clipboard(
        &mut self,
        view: i32,
        connection: i32,
        action: i32,
        text: Option<String>,
    ) -> i32 {
        let services = Rc::clone(&self.canvas.services);
        let shown = self.surface.is_some();
        self.with_keyboard(view, |keyboard, app| {
            app.app().apply_updates();
            let action = match action {
                WANTS_COPY => ClipboardAction::Copy,
                WANTS_CUT => ClipboardAction::Cut,
                WANTS_PASTE => ClipboardAction::Paste,
                HAS_COPY => return written(&services, app),
                HAS_TEXT => return paste(&services, keyboard, app, shown, text),
                WANTS_ALL if services.menu_counts(app.app()) => return menu::select_all(app),
                CLOSED => {
                    let counts = services.menu_counts(app.app());
                    return services.close_menu(app, counts);
                }
                _ => return,
            };
            let input = InputEvent::Clipboard(action);
            hand_over(
                &services,
                keyboard,
                app,
                Source::read(connection),
                shown,
                input,
            );
        })
    }

    pub(crate) fn clip(&self, has_text: bool) {
        self.canvas.services.has_text.set(has_text);
    }

    pub(crate) fn service(&self) -> i32 {
        self.canvas.services.next()
    }

    /// Returns the memory of the text that belongs to the last service.
    pub(crate) fn service_text(&self) -> (*const u8, usize) {
        let text = self.canvas.services.text.borrow();
        (text.as_ptr(), text.len())
    }

    pub(crate) fn opened(&mut self, opened: bool) -> i32 {
        self.call(|host| {
            if let Some(request) = host.canvas.services.opening.take() {
                request.answer(opened.then_some(()).ok_or(OpenUrlError::NoApp));
            }
            host.turn();
        })
    }
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod tests;
