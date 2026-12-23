//! What the app asks of Android besides its window: the clipboard, links and a
//! screen that stays on.
//!
//! Rust never calls Java, so it has no way to ask for the clipboard in the
//! middle of a handler. Java hands the text over with the paste instead, and
//! the app can read it while it handles that. What the app copies or opens
//! waits here until Java fetches it after the call. A cut comes twice, because
//! the app removes the text only when the clipboard has it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use smudge_core::clipboard::Clipboard;
use smudge_core::input::{ClipboardAction, InputEvent};
use smudge_core::window::{OpenUrlError, UrlRequest};
use smudge_platform::backend::{ExternalEvent, SurfaceRequest};

use super::Host;

/// Put the text on the clipboard.
const COPY: i32 = 1;
/// Put the text on the clipboard and mark it as a secret.
const COPY_SECRET: i32 = 2;
/// Put the text on the clipboard, and say [`HAS_CUT`] if that worked.
const CUT: i32 = 3;
/// Do the same as for [`CUT`] with a text that is a secret.
const CUT_SECRET: i32 = 4;
/// Open the text as a link, and call `opened`.
const OPEN: i32 = 5;

/// The person copies what is selected.
const WANTS_COPY: i32 = 6;
/// The person cuts what is selected.
const WANTS_CUT: i32 = 7;
/// The person pastes this text.
const WANTS_PASTE: i32 = 8;
/// The clipboard has the text of the cut that Java fetched last.
const HAS_CUT: i32 = 9;

/// The longest text the app can copy or open as a link, in bytes. Android moves
/// both between processes through a buffer of one megabyte that others use as
/// well, and some versions take two bytes for each of these.
const LONGEST: usize = 256 * 1024;

/// Something for Java to do.
enum Service {
    Copy { text: String, kind: i32 },
    Open(UrlRequest),
}

/// The cut that the app handles.
///
/// It takes two rounds, because Java writes to the clipboard only after the
/// app has handled an event. The first one fetches the text and leaves it in
/// place, and the second one comes when the clipboard has it.
enum Cut {
    Wanted,
    Written(String),
}

/// What Java carries out after a call, and what it told about the clipboard.
#[derive(Default)]
pub(super) struct Services {
    waiting: RefCell<VecDeque<Service>>,
    /// The text of the service that Java fetched last.
    text: RefCell<String>,
    /// The link that Java tries to open.
    opening: RefCell<Option<UrlRequest>>,
    /// The text of the paste that the app handles.
    pasted: RefCell<Option<String>>,
    cut: RefCell<Option<Cut>>,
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
            Some(Service::Copy { text, kind }) => (kind, text),
            Some(Service::Open(request)) => {
                let url = String::from(request.url());
                self.opening.replace(Some(request));
                (OPEN, url)
            }
        };
        self.text.replace(text);
        kind
    }
}

/// The clipboard of the app.
pub(super) struct SystemClipboard(pub(super) Rc<Services>);

impl SystemClipboard {
    fn copy(&self, text: String, kind: i32) -> bool {
        let fits = text.len() <= LONGEST;
        if fits {
            let mut waiting = self.0.waiting.borrow_mut();
            waiting.push_back(Service::Copy { text, kind });
        }
        fits
    }

    /// Returns whether the clipboard has `text`, and asks Java to put it there
    /// when the person has just cut it.
    fn cut(&self, text: String, kind: i32) -> bool {
        match self.0.cut.take() {
            Some(Cut::Written(written)) => written == text,
            Some(Cut::Wanted) => {
                self.copy(text, kind);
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

impl Host {
    pub(crate) fn clipboard(&mut self, view: i32, action: i32, text: Option<String>) -> i32 {
        self.call(|host| {
            let services = &host.canvas.services;
            let written = || Cut::Written(services.text.borrow().clone());
            let (action, cut) = match action {
                WANTS_COPY => (ClipboardAction::Copy, None),
                WANTS_CUT => (ClipboardAction::Cut, Some(Cut::Wanted)),
                WANTS_PASTE => (ClipboardAction::Paste, None),
                HAS_CUT => (ClipboardAction::Cut, Some(written())),
                _ => return,
            };
            if host.shows(view)
                && let Some(app) = &mut host.app
            {
                services.pasted.replace(text);
                services.cut.replace(cut);
                app.event(ExternalEvent::Input(vec![InputEvent::Clipboard(action)]));
            }
            host.turn();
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
