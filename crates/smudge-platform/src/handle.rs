//! The open window's native handles, for a library that parents a native
//! dialog, such as a file picker, to the window.
//!
//! An app needs none of it for its file dialogs, which
//! [`files::FileDialog`](crate::files::FileDialog) opens over the window.
//!
//! [`with_window_handles`] lends the handles of the window the calling code
//! runs in to a closure. The configure step of [`run_with`](crate::run_with)
//! and [`run_view_with`](crate::run_view_with), event handlers and timers all
//! run on the window's thread after the window opened, so each can borrow
//! them. In an app with several windows each gets the window it belongs to.
//! The closure that builds a window runs before the window opens, so it can
//! borrow nothing yet. On Wayland a window that hides has no handles either, and
//! comes back with others. The handles implement the [`raw_window_handle`] traits
//! in the version this module re-exports, so a dialog library can be matched
//! to it.
//!
//! The handles are lent, never kept, so they cannot hold the window open
//! past the run. A dialog that took them as its parent may live only as long as
//! the closure, because a dialog library copies the raw pointers and would use
//! freed memory once the window is gone. So open the dialog and wait for its
//! answer inside of the closure, and return the answer, never the dialog or a
//! future of it.
//!
//! The windows of the app stand still while the closure waits. A dialog beside
//! which the app goes on, on another thread or as a future, opens without a
//! parent.
//!
//! On the web there is no native window to parent a dialog to, so
//! [`with_window_handles`] answers [`HandleError::NotSupported`] there.
//!
//! On Wayland a build without the feature `gpu` has no pointer that another library
//! could use. The closure runs there all the same, but each of the handles answers
//! [`HandleError::NotSupported`], so a dialog library that goes on without a parent
//! still shows its dialog. The desktop portal needs no pointer: it knows the parent of
//! its dialogs by the text that [`portal_parent`] returns.
//!
//! # Examples
//!
//! ```no_run
//! use smudge_platform::handle::raw_window_handle::HasWindowHandle;
//! use smudge_platform::handle::with_window_handles;
//!
//! fn pick_file() {
//!     // A dialog library takes `handles` as the dialog's parent.
//!     let _ = with_window_handles(|handles| handles.window_handle().is_ok());
//! }
//! ```

use std::cell::RefCell;
use std::sync::{Arc, Weak};

/// Raw native handle types and traits, in the version the handles implement.
pub use raw_window_handle;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use smudge_core::window::{self, SurfaceId};

/// A window that has native handles, which other threads may hold too.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) trait NativeWindow: HasWindowHandle + HasDisplayHandle + Send + Sync {}
/// A window that has native handles.
#[cfg(target_arch = "wasm32")]
pub(crate) trait NativeWindow: HasWindowHandle + HasDisplayHandle {}

#[cfg(not(target_arch = "wasm32"))]
impl<W: HasWindowHandle + HasDisplayHandle + Send + Sync> NativeWindow for W {}
#[cfg(target_arch = "wasm32")]
impl<W: HasWindowHandle + HasDisplayHandle> NativeWindow for W {}

thread_local! {
    /// The windows open on this thread, held weakly so that each closes when
    /// the run loop drops it.
    static OPEN: RefCell<Vec<(SurfaceId, Weak<dyn NativeWindow>)>> =
        const { RefCell::new(Vec::new()) };
}

/// A window that the desktop portal can know.
#[cfg(all(target_os = "linux", any(feature = "wayland", feature = "x11")))]
pub(crate) trait PortalWindow {
    /// Returns the text by which the portal knows it, if it does.
    fn portal_name(&self) -> Option<String>;
}

#[cfg(all(target_os = "linux", any(feature = "wayland", feature = "x11")))]
type Named = (SurfaceId, std::rc::Weak<dyn PortalWindow>);

#[cfg(all(target_os = "linux", any(feature = "wayland", feature = "x11")))]
thread_local! {
    /// The windows of this thread that the portal may know.
    static NAMED: RefCell<Vec<Named>> = const { RefCell::new(Vec::new()) };
}

/// Records `window` as the one that [`portal_parent`] names for `surface`.
#[cfg(all(target_os = "linux", any(feature = "wayland", feature = "x11")))]
pub(crate) fn names(surface: SurfaceId, window: std::rc::Weak<dyn PortalWindow>) {
    NAMED.with_borrow_mut(|named| {
        named.retain(|(other, window)| *other != surface && window.strong_count() > 0);
        named.push((surface, window));
    });
}

/// Records `window` as the one that shows `surface`.
pub(crate) fn opened(surface: SurfaceId, window: Weak<dyn NativeWindow>) {
    OPEN.with_borrow_mut(|open| {
        open.retain(|(other, window)| *other != surface && window.strong_count() > 0);
        open.push((surface, window));
    });
}

/// The native window and display handles of an open window, lent by
/// [`with_window_handles`].
///
/// Pass a reference to it wherever a library takes a parent window through
/// [`HasWindowHandle`] and [`HasDisplayHandle`].
pub struct WindowHandles {
    /// The window, held only while the handles are lent.
    pub(crate) window: Arc<dyn NativeWindow>,
}

impl HasWindowHandle for WindowHandles {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.window.window_handle()
    }
}

impl HasDisplayHandle for WindowHandles {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.window.display_handle()
    }
}

/// Runs `lend` with the handles of the window the calling code runs in, and
/// returns what it returns.
///
/// Nothing that remembers the window may leave `lend`, such as a dialog that
/// took the handles as its parent. The [module documentation](self) says why.
///
/// # Errors
///
/// Returns [`HandleError::Unavailable`] when the calling code belongs to no
/// open window, as before the window opens, while it hides on Wayland, after it
/// closed or the run ended, on another thread, in a headless test, or in a
/// callback that runs outside the app. Returns [`HandleError::NotSupported`] on
/// the web, which has no native window.
pub fn with_window_handles<R>(lend: impl FnOnce(&WindowHandles) -> R) -> Result<R, HandleError> {
    if cfg!(target_arch = "wasm32") {
        return Err(HandleError::NotSupported);
    }
    let surface = window::current().ok_or(HandleError::Unavailable)?;
    let handles = handles_of(surface).ok_or(HandleError::Unavailable)?;
    Ok(lend(&handles))
}

/// Returns the handles of the window that shows `surface`, while it is open.
pub(crate) fn handles_of(surface: SurfaceId) -> Option<WindowHandles> {
    let window = OPEN.with_borrow(|open| {
        let (_, window) = open.iter().find(|(other, _)| *other == surface)?;
        window.upgrade()
    })?;
    Some(WindowHandles { window })
}

/// Returns what the desktop portal of Linux calls the window the calling code runs
/// in, for the `parent_window` of its requests.
///
/// The portal shows file dialogs, among others, for programs that ask it over the
/// session bus. With this text it puts the dialog over the window. The text is of the
/// form `wayland:<name>` or `x11:<number>`, and code in a popup gets that of the window
/// below. It holds until the window hides or closes, so ask for it anew before each
/// dialog. An empty string tells the portal that there is no parent, so
/// `portal_parent().unwrap_or_default()` serves in every case.
///
/// Returns `None` where the calling code belongs to no open window, in a hidden window
/// and in a layer or lock surface. On Wayland it also does so until the compositor
/// answered, shortly after the window opens, and where the compositor lacks the
/// protocol `xdg-foreign`. Other systems have no such portal and always return `None`.
///
/// # Examples
///
/// ```no_run
/// use smudge_platform::handle::portal_parent;
///
/// fn parent_window() -> String {
///     portal_parent().unwrap_or_default()
/// }
/// ```
pub fn portal_parent() -> Option<String> {
    portal_name(window::current()?)
}

/// Returns what the desktop portal calls the window that shows `surface`, as
/// [`portal_parent`] describes.
pub(crate) fn portal_name(surface: SurfaceId) -> Option<String> {
    #[cfg(all(target_os = "linux", any(feature = "wayland", feature = "x11")))]
    {
        let window = NAMED.with_borrow(|named| {
            let (_, window) = named.iter().find(|(other, _)| *other == surface)?;
            window.upgrade()
        });
        window?.portal_name()
    }
    #[cfg(not(all(target_os = "linux", any(feature = "wayland", feature = "x11"))))]
    {
        let _ = surface;
        None
    }
}

#[cfg(test)]
#[path = "handle_tests.rs"]
mod tests;
