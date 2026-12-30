//! A system without a way to post notifications.

use super::{Capabilities, Click, Notification, NotifyError, unsupported};

pub(super) const SUPPORTED: bool = false;

pub(super) fn send(_: Notification, on_result: impl FnOnce(Result<(), NotifyError>) + 'static) {
    unsupported(on_result);
}

pub(super) fn cancel(_: &str) {}

pub(super) fn capabilities(on_result: impl FnOnce(Result<Capabilities, NotifyError>) + 'static) {
    unsupported(on_result);
}

pub(super) fn on_click(_: impl Fn(Click) + 'static) {}
