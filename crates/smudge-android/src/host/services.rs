//! What the app asks of Android besides its window: the clipboard, links and a
//! screen that stays on.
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
use smudge_core::input::{ClipboardAction, InputEvent};
use smudge_core::window::{OpenUrlError, UrlRequest};
use smudge_platform::backend::{DriverHandle, ExternalEvent, SurfaceRequest};

use super::Host;
use super::keyboard::Keyboard;

/// Put the text on the clipboard.
pub(super) const COPY: i32 = 1;
/// Put the text on the clipboard and mark it as a secret.
pub(super) const COPY_SECRET: i32 = 2;
/// Put the text on the clipboard, and say [`HAS_CUT`] if that worked.
pub(super) const CUT: i32 = 3;
/// Do the same as for [`CUT`] with a text that is a secret.
pub(super) const CUT_SECRET: i32 = 4;
/// Open the text as a link, and call `opened`.
const OPEN: i32 = 5;

/// The person copies what is selected.
pub(super) const WANTS_COPY: i32 = 6;
/// The person cuts what is selected.
pub(super) const WANTS_CUT: i32 = 7;
/// The person pastes, which Java hears back as [`READ`].
pub(super) const WANTS_PASTE: i32 = 8;
/// The clipboard has the text of the cut that Java fetched last.
pub(super) const HAS_CUT: i32 = 9;
/// Read the clipboard, and say [`HAS_TEXT`] if it has text.
pub(super) const READ: i32 = 10;
/// This is the text for the [`READ`] that Java fetched last.
pub(super) const HAS_TEXT: i32 = 11;

/// The longest text the app can copy or open as a link, in bytes. Android moves
/// both between processes through a buffer of one megabyte that others use as
/// well, and some versions take two bytes for each of these.
const LONGEST: usize = 256 * 1024;

/// Something for Java to do.
enum Service {
    Copy {
        text: String,
        kind: i32,
        /// Where the text of a cut goes away.
        cut: Option<Place>,
    },
    Open(UrlRequest),
    Read(Paste),
}

/// An input that pastes, before the clipboard was read for it.
struct Paste {
    input: InputEvent,
    /// The connection that it came through, or zero.
    connection: i32,
    /// Where the focus was, as [`App::focus_revision`] counts it.
    focus: u64,
}

/// Where a cut takes its text: what has the focus, and the state of its text
/// and selection when it is an editor.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    focus: u64,
    editor: Option<EditorKey>,
}

impl Place {
    fn of(app: &App) -> Place {
        Place {
            focus: app.focus_revision(),
            editor: app.editor_key(app.root_surface()),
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
    /// The place of the cut that Java writes to the clipboard.
    cutting: Cell<Option<Place>>,
    /// Whether the clipboard has text.
    has_text: Cell<bool>,
    /// Whether the app wants the screen to stay on.
    pub(super) awake: Cell<bool>,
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
            SurfaceRequest::OpenUrl(request) if request.url().len() <= LONGEST => {
                self.waiting.borrow_mut().push_back(Service::Open(request));
            }
            _ => return false,
        }
        true
    }

    /// Takes back what the app may use only while it handles an event.
    pub(super) fn input_done(&self) {
        self.pasted.take();
        self.cut.take();
    }

    /// Drops what waits for Java.
    pub(super) fn forget(&self) {
        self.waiting.take();
    }

    /// Takes the next service, whose text stays until the next call.
    fn next(&self) -> i32 {
        let (kind, text) = match self.waiting.borrow_mut().pop_front() {
            None => (0, String::new()),
            Some(Service::Copy { text, kind, cut }) => {
                self.cutting.set(cut);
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
        };
        self.text.replace(text);
        kind
    }
}

/// The clipboard of the app.
pub(super) struct SystemClipboard(pub(super) Rc<Services>);

impl SystemClipboard {
    fn copy(&self, text: String, kind: i32, cut: Option<Place>) -> bool {
        let fits = text.len() <= LONGEST;
        if fits {
            let mut waiting = self.0.waiting.borrow_mut();
            waiting.push_back(Service::Copy { text, kind, cut });
        }
        fits
    }

    /// Returns whether the clipboard has `text`, and asks Java to put it there
    /// when the person has just cut it.
    fn cut(&self, text: String, kind: i32) -> bool {
        match self.0.cut.take() {
            Some(Cut::Written(written)) => written == text,
            Some(Cut::Wanted(place)) => {
                self.copy(text, kind, Some(place));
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
        self.copy(text, COPY, None)
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        self.copy(text, COPY_SECRET, None)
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
/// What comes through a connection copies and cuts nothing in a field that
/// keeps its text to itself, whichever key or call asks for it. It reaches the
/// clipboard only while the app is on the screen, as `shown` tells. A paste
/// goes on in [`paste`] once Java has read the clipboard.
pub(super) fn hand_over(
    services: &Services,
    keyboard: &mut Keyboard,
    app: &mut DriverHandle,
    connection: i32,
    shown: bool,
    input: InputEvent,
) {
    let action = match &input {
        InputEvent::Clipboard(action) => Some(*action),
        InputEvent::Key(key) => ClipboardAction::from_key(key),
        _ => None,
    };
    if let Some(action) = action
        && !may(keyboard, app.app(), connection, shown, action)
    {
        return;
    }
    match action {
        Some(ClipboardAction::Paste) => {
            let paste = Paste {
                input,
                connection,
                focus: app.app().focus_revision(),
            };
            services
                .waiting
                .borrow_mut()
                .push_back(Service::Read(paste));
            return;
        }
        Some(ClipboardAction::Cut) => {
            let place = Place::of(app.app());
            services.cut.replace(Some(Cut::Wanted(place)));
        }
        _ => {}
    }
    app.event(ExternalEvent::Input(vec![input]));
    app.app().apply_updates();
}

/// Hands the input over that waited for `text`, unless the focus has moved.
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
    if app.app().focus_revision() == paste.focus
        && may(
            keyboard,
            app.app(),
            paste.connection,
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
    keyboard: &mut Keyboard,
    app: &App,
    connection: i32,
    shown: bool,
    action: ClipboardAction,
) -> bool {
    if connection == 0 {
        return true;
    }
    if !shown {
        keyboard.refuse();
        return false;
    }
    keyboard.lets(app, connection, action)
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
                HAS_CUT => {
                    if services.cutting.take() != Some(Place::of(app.app())) {
                        return;
                    }
                    let written = Cut::Written(services.text.borrow().clone());
                    services.cut.replace(Some(written));
                    let cut = InputEvent::Clipboard(ClipboardAction::Cut);
                    app.event(ExternalEvent::Input(vec![cut]));
                    app.app().apply_updates();
                    return;
                }
                HAS_TEXT => return paste(&services, keyboard, app, shown, text),
                _ => return,
            };
            let input = InputEvent::Clipboard(action);
            hand_over(&services, keyboard, app, connection, shown, input);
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
