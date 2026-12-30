//! Notifications through the notification server of a Linux or BSD desktop.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use smudge_core::channel::{Closed, UiSender, channel};
use smudge_core::reactive::Owner;
use smudge_core::timer;

use super::{Capabilities, Click, Notification, NotifyError};
use crate::bus::notices;

/// How long the server may take to answer.
const PATIENCE: Duration = Duration::from_secs(25);

/// How many clicks wait for a listener.
const MAX_WAITING: usize = 64;

pub(crate) type Answer<T> = Box<dyn FnOnce(Result<T, NotifyError>) + Send>;

/// The clicks of the app, and what hears them.
#[derive(Default)]
pub(crate) struct Clicks(Mutex<Ears>);

#[derive(Default)]
struct Ears {
    listener: Option<UiSender<Click>>,
    waiting: VecDeque<Click>,
}

impl Clicks {
    /// Hands `click` to the listener, or keeps it until there is one.
    pub(crate) fn come(&self, click: Click) {
        let mut ears = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        ears.waiting.push_back(click);
        ears.deliver();
        ears.waiting.truncate(MAX_WAITING);
    }

    pub(crate) fn listen(&self, listener: UiSender<Click>) {
        let mut ears = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        ears.listener = Some(listener);
        ears.deliver();
    }
}

impl Ears {
    fn deliver(&mut self) {
        while let Some(listener) = &self.listener
            && let Some(click) = self.waiting.pop_front()
        {
            if let Err(Closed { value }) = listener.send(click) {
                self.waiting.push_front(value);
                self.listener = None;
            }
        }
    }
}

static CLICKS: LazyLock<Arc<Clicks>> = LazyLock::new(Arc::default);

pub(super) const SUPPORTED: bool = true;

pub(super) fn send(
    notification: Notification,
    on_result: impl FnOnce(Result<(), NotifyError>) + 'static,
) {
    if let Some(answer) = answer(on_result) {
        let clicks = Arc::clone(&CLICKS);
        notices::Wish::Send(notification, clicks, answer).post();
    }
}

pub(super) fn cancel(id: &str) {
    notices::Wish::Cancel(id.into()).post();
}

pub(super) fn capabilities(on_result: impl FnOnce(Result<Capabilities, NotifyError>) + 'static) {
    if let Some(answer) = answer(on_result) {
        notices::Wish::Capabilities(answer).post();
    }
}

pub(super) fn on_click(on_click: impl Fn(Click) + 'static) {
    if Owner::app_scope().is_some() {
        CLICKS.listen(channel(on_click));
    }
}

/// Returns the way from the thread of the bus to `on_result`, which runs once in the
/// scope that asks. Without an app it runs here, and there is no way.
fn answer<T: Send + 'static>(
    on_result: impl FnOnce(Result<T, NotifyError>) + 'static,
) -> Option<Answer<T>> {
    if Owner::app_scope().is_none() {
        on_result(Err(NotifyError::Unavailable));
        return None;
    }
    let waiting = Rc::new(RefCell::new(Some(on_result)));
    let late = Rc::clone(&waiting);
    let timer = timer::after_cancellable(PATIENCE, move || {
        let on_result = late.borrow_mut().take();
        if let Some(on_result) = on_result {
            on_result(Err(NotifyError::Unavailable));
        }
    });
    let mut timer = Some(timer);
    let sender = channel(move |result| {
        drop(timer.take());
        let on_result = waiting.borrow_mut().take();
        if let Some(on_result) = on_result {
            on_result(result);
        }
    });
    Some(Box::new(move |result| drop(sender.send(result))))
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
