//! What the clients use of the Wayland module, for a build without it. The checks
//! whose clients need it are left out there.

use std::process::Command;

pub(crate) use wayland_client::{self, Connection};

pub(crate) fn connection() -> Option<Connection> {
    None
}

pub(crate) fn on_events(_: impl FnMut() + 'static) {}

pub(crate) fn request_token(_: Option<&str>, done: impl FnOnce(Result<String, ()>) + 'static) {
    done(Err(()));
}

pub(crate) fn pass_token(_: &mut Command, _: Option<&str>) {}

pub(crate) mod lock {
    use smudge_core::element::IntoElement;
    use smudge_core::window::Output;

    #[derive(Debug, PartialEq)]
    pub(crate) enum LockState {
        Unlocked,
        Ended,
    }

    pub(crate) fn lock<V: IntoElement>(_: impl Fn(Output) -> V + 'static) -> Result<(), LockState> {
        Err(LockState::Ended)
    }

    pub(crate) fn unlock() -> Result<(), LockState> {
        Err(LockState::Unlocked)
    }

    pub(crate) fn state() -> LockState {
        LockState::Unlocked
    }
}

/// Brings nothing to the front.
pub(crate) fn focus_with(_: &smudge_core::window::WindowHandle, _: &str) {}
