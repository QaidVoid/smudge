//! What an application asks of the system beyond its window: to keep the
//! screen on and to open a link.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use super::WindowBook;
use crate::reactive::runtime::{self, ContextGuard, OwnerData};

/// The schemes [`open_url`] accepts, which lead to a browser or a mail app.
const SCHEMES: [&str; 3] = ["https", "http", "mailto"];

/// How often in a row the answers to refused links can open more links. What an
/// app opens beyond that waits for the next event.
const ROUNDS: usize = 16;

/// Asks to keep the screen on for as long as the returned value lives.
///
/// Every call is a request of its own. The screen stays on while at least one
/// of them lives, so the parts of an app that ask never end each other's
/// request. Keep the value where it goes away with what needs the screen, for
/// example in the closure of an effect.
///
/// A request belongs to the window that shows the calling scope, and holds
/// only while that window is open and in sight.
///
/// Only Android keeps the screen on so far, while the app is in sight. On
/// every other system the request changes nothing, and so it does with no
/// application above the running code.
///
/// An effect that follows a state keeps its request outside its body, because
/// what the body returns is dropped at once:
///
/// ```
/// use std::cell::Cell;
///
/// use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
/// use smudge_core::window;
///
/// let playing = RwSignal::new(true);
/// let awake = Cell::new(None);
/// let _screen = RenderEffect::new(move || {
///     awake.set(playing.get().then(window::inhibit_idle));
/// });
/// ```
#[must_use = "the screen can go off again as soon as the value is dropped"]
pub fn inhibit_idle() -> IdleInhibitor {
    let book = runtime::app_service(|root| &root.window_book);
    IdleInhibitor {
        _request: book.map(|(_, book)| Rc::clone(&book.borrow().inhibiting)),
    }
}

/// A request to keep the screen on, which [`inhibit_idle`] makes and which ends
/// when this is dropped.
#[derive(Debug)]
pub struct IdleInhibitor {
    _request: Option<Rc<()>>,
}

/// Returns whether a live request keeps the screen on.
pub(crate) fn idle_inhibited(book: &RefCell<WindowBook>) -> bool {
    Rc::strong_count(&book.borrow().inhibiting) > 1
}

/// Opens `url` in the app the person uses for it, and calls `done` once with
/// what became of it.
///
/// It takes `https`, `http` and `mailto` links, and refuses every other scheme
/// with [`OpenUrlError::Scheme`] on every system. A link often comes from
/// somewhere else, and another scheme could reach into another app or into the
/// files of the device. A link that holds white space or a control character is
/// refused in the same way, so escape them first.
///
/// `done` runs after this returned, in the scope that made the call, and never
/// once that scope is disposed. With no application above the running code the
/// call does nothing.
///
/// Only Android opens links so far. Every other system answers an allowed link
/// with [`OpenUrlError::Unavailable`], after which an app can start an opener of
/// its own.
///
/// ```
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// let link = panel().on_press(|| {
///     window::open_url("https://example.com", |opened| {
///         if let Err(error) = opened {
///             eprintln!("{error}");
///         }
///     });
/// });
/// ```
pub fn open_url(url: impl Into<String>, done: impl FnOnce(Result<(), OpenUrlError>) + 'static) {
    if let Some((owner, book)) = runtime::app_service(|root| &root.window_book) {
        book.borrow_mut().urls.push(UrlRequest {
            url: url.into(),
            owner: Rc::downgrade(&owner),
            done: Some(Box::new(done)),
        });
    }
}

/// Takes the links to open, and answers those that are not allowed. An answer
/// can open more links, which are taken as well.
pub(crate) fn take_urls(book: &RefCell<WindowBook>) -> Vec<UrlRequest> {
    let mut allowed = Vec::new();
    for _ in 0..ROUNDS {
        let urls = std::mem::take(&mut book.borrow_mut().urls);
        if urls.is_empty() {
            break;
        }
        for request in urls {
            if request.is_allowed() {
                allowed.push(request);
            } else {
                request.answer(Err(OpenUrlError::Scheme));
            }
        }
    }
    allowed
}

/// Why [`open_url`] opened nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenUrlError {
    /// The text is no link, or one with a scheme that is not allowed.
    Scheme,
    /// No app on the device took the link.
    NoApp,
    /// The system has no way to open the link, for example because it is too
    /// long, or the app is not in sight.
    Unavailable,
}

impl fmt::Display for OpenUrlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            OpenUrlError::Scheme => "only https, http and mailto links can be opened",
            OpenUrlError::NoApp => "no app on this device opens the link",
            OpenUrlError::Unavailable => "links cannot be opened here now",
        })
    }
}

impl std::error::Error for OpenUrlError {}

/// A link that [`open_url`] was asked to open, as
/// [`App::take_url_requests`](crate::App::take_url_requests) hands it to the
/// windowing layer.
///
/// One that is dropped without an answer counts as
/// [`OpenUrlError::Unavailable`], so the app always hears what became of it.
pub struct UrlRequest {
    url: String,
    owner: Weak<OwnerData>,
    done: Option<Done>,
}

/// What an app does once it is known what became of its link.
type Done = Box<dyn FnOnce(Result<(), OpenUrlError>)>;

impl UrlRequest {
    /// Returns the link, whose scheme is allowed.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Tells the app what became of the link, unless the scope that asked is
    /// gone.
    pub fn answer(mut self, result: Result<(), OpenUrlError>) {
        self.tell(result);
    }

    fn tell(&mut self, result: Result<(), OpenUrlError>) {
        if let Some(done) = self.done.take()
            && let Some(_scope) = ContextGuard::enter_live(&self.owner)
        {
            done(result);
        }
    }

    fn is_allowed(&self) -> bool {
        let odd = |letter: char| letter.is_whitespace() || letter.is_control();
        self.url.split_once(':').is_some_and(|(scheme, rest)| {
            !rest.is_empty()
                && !rest.contains(odd)
                && SCHEMES
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known))
        })
    }
}

impl Drop for UrlRequest {
    fn drop(&mut self) {
        self.tell(Err(OpenUrlError::Unavailable));
    }
}

impl fmt::Debug for UrlRequest {
    /// Leaves out the link, which can hold what belongs to the person.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("UrlRequest")
    }
}
