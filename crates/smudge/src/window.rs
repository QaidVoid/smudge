use std::ops::ControlFlow;
use std::rc::Rc;

use smudge_core::app::{App, FrameStats};
use smudge_core::element::{AnyElement, IntoElement};
pub use smudge_platform::*;
use smudge_widgets::window_frame;

/// Opens a window and runs frames until it closes, as [`smudge_platform::run`]
/// does.
///
/// # Errors
///
/// Returns the errors of [`smudge_platform::run`].
pub fn run<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
) -> Result<(), PlatformError> {
    smudge_platform::run(framed(options), build)
}

/// Opens a window, hands the app to `configure`, and runs frames until the window
/// closes, as [`smudge_platform::run_with`] does.
///
/// # Errors
///
/// Returns the errors of [`smudge_platform::run_with`].
pub fn run_with<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    smudge_platform::run_with(framed(options), build, configure)
}

/// Opens a window whose root `view` builds from `state`, and runs frames until the
/// window closes, as [`smudge_platform::run_view`] does.
///
/// # Errors
///
/// Returns the errors of [`smudge_platform::run_view`].
pub fn run_view<S: 'static>(
    options: impl Into<WindowOptions>,
    state: S,
    view: fn(&S) -> AnyElement,
) -> Result<(), PlatformError> {
    smudge_platform::run_view(framed(options), state, view)
}

/// Does what [`run_view`] does and hands the app to `configure` before the first
/// frame, as [`smudge_platform::run_view_with`] does.
///
/// # Errors
///
/// Returns the errors of [`smudge_platform::run_view_with`].
pub fn run_view_with<S: 'static>(
    options: impl Into<WindowOptions>,
    state: S,
    view: fn(&S) -> AnyElement,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    smudge_platform::run_view_with(framed(options), state, view, configure)
}

/// Opens a window that drives a script once per frame, as
/// [`smudge_platform::run_with_frame_script`] does.
///
/// # Errors
///
/// Returns the errors of [`smudge_platform::run_with_frame_script`].
pub fn run_with_frame_script<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
    before: impl FnMut(u64, &mut App) + 'static,
    after: impl FnMut(u64, &FrameStats, Option<PresentStats>) -> ControlFlow<()> + 'static,
) -> Result<(), PlatformError> {
    smudge_platform::run_with_frame_script(framed(options), build, configure, before, after)
}

/// Returns the options with a frame for the windows that nobody else frames.
fn framed(options: impl Into<WindowOptions>) -> WindowOptions {
    let mut options = options.into();
    if !smudge_platform::draws_frames() {
        return options;
    }
    options
        .client_frame
        .get_or_insert_with(|| Rc::new(|content| window_frame(content).floating().into_any()));
    options
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
