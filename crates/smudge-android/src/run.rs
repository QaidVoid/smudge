//! The functions an app starts with, which hand it over to the activity.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::OnceLock;

use smudge_core::app::App;
use smudge_core::element::{AnyElement, IntoElement};
use smudge_platform::backend::Setup;
use smudge_platform::{PlatformError, WindowOptions};

thread_local! {
    /// The app that `main` handed over and no activity has taken yet.
    static HANDED: RefCell<Option<Setup>> = const { RefCell::new(None) };
}

/// The folder that [`files_dir`] returns, once Java has named it.
static FILES: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the folder that Java names before it starts the app. It stays the same
/// as long as the process lives.
pub(crate) fn keep_files_dir(folder: PathBuf) {
    let _ = FILES.set(folder);
}

/// Returns the folder for the app's own files, which Java calls `getFilesDir()`.
///
/// It exists, and no other app can read it. It is there from the first line of
/// the app's `main` on, on every thread, also when another app opened the
/// activity.
///
/// Android backs this folder up unless
/// [the rules of the app](https://github.com/QaidVoid/smudge/blob/main/docs/guide/android.md#set-up-an-app-you-have)
/// leave it out.
///
/// # Panics
///
/// Panics before Android has opened an activity of the app, and so in a test on
/// another system. An app never gets there, because its `main` starts later.
pub fn files_dir() -> PathBuf {
    FILES
        .get()
        .cloned()
        .expect("files_dir() ran before Android opened an activity of the app")
}

/// Takes the app that `main` handed over on this thread.
pub(crate) fn take() -> Option<Setup> {
    HANDED.take()
}

/// Hands an app to the activity, which shows the element that `build` returns.
///
/// This returns at once, and the app starts after the `main` function that
/// [`android_main`](crate::android_main) names has returned. The app lives
/// until its activity finishes, also while another app is in front or the
/// phone turns. An app that starts again in the same process gets a new
/// `main`. A second call in one `main` replaces the app of the first.
///
/// The view fills the whole screen, so the size, the position and the
/// decorations of the options have no effect, and neither has the renderer.
///
/// # Errors
///
/// Returns [`PlatformError::ClearColor`] when the clear color of the window
/// is a translucent literal.
pub fn run<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
) -> Result<(), PlatformError> {
    run_with(options, build, |_| {})
}

/// Hands an app to the activity like [`run`], and calls `configure` once
/// after `build` has mounted its element and before the first frame.
///
/// # Errors
///
/// Returns the same errors as [`run`].
pub fn run_with<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    let setup = Setup::new(options.into(), build, configure)?;
    HANDED.set(Some(setup));
    Ok(())
}

/// Hands an app to the activity like [`run`], whose root `view` builds from
/// `state`.
///
/// # Errors
///
/// Returns the same errors as [`run`].
pub fn run_view<S: 'static>(
    options: impl Into<WindowOptions>,
    state: S,
    view: fn(&S) -> AnyElement,
) -> Result<(), PlatformError> {
    run_view_with(options, state, view, |_| {})
}

/// Hands an app to the activity like [`run_view`], and calls `configure` once
/// after `view` has built the root and before the first frame.
///
/// # Errors
///
/// Returns the same errors as [`run`].
pub fn run_view_with<S: 'static>(
    options: impl Into<WindowOptions>,
    state: S,
    view: fn(&S) -> AnyElement,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    run_with(options, move || view(&state), configure)
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
