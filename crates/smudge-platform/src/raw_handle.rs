//! The windows of Linux, lent as native handles.

#[cfg(feature = "wayland")]
use std::ops::Deref;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
#[cfg(all(feature = "x11", not(feature = "gpu")))]
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, XcbDisplayHandle, XcbWindowHandle};
#[cfg(all(feature = "wayland", feature = "gpu"))]
use raw_window_handle::{RawWindowHandle, WaylandWindowHandle};
#[cfg(all(feature = "wayland", feature = "gpu"))]
use wayland_client::Proxy;
#[cfg(all(feature = "wayland", feature = "gpu"))]
use wayland_client::backend::Backend;
#[cfg(feature = "wayland")]
use wayland_client::protocol::wl_surface::WlSurface;

/// A surface that goes when its owner does, and not before.
///
/// Whoever uses its handle for longer than a call holds the owner in an
/// [`Arc`](std::sync::Arc). The object that says what the window is may go
/// earlier, since the protocol lets a surface outlive its role.
#[cfg(feature = "wayland")]
pub(crate) struct OwnedSurface {
    surface: WlSurface,
    /// Keeps the connection open. It frees each surface that is left when it
    /// closes. Missing where it had closed before the surface came here.
    #[cfg(feature = "gpu")]
    connection: Option<Backend>,
}

#[cfg(feature = "wayland")]
impl OwnedSurface {
    /// Takes over `surface`, which nothing else may destroy from now on.
    pub(crate) fn new(surface: WlSurface) -> OwnedSurface {
        OwnedSurface {
            #[cfg(feature = "gpu")]
            connection: surface.backend().upgrade(),
            surface,
        }
    }
}

#[cfg(feature = "wayland")]
impl Drop for OwnedSurface {
    #[allow(
        clippy::disallowed_methods,
        reason = "the owner is the one place that destroys a surface"
    )]
    fn drop(&mut self) {
        self.surface.destroy();
    }
}

#[cfg(feature = "wayland")]
impl Deref for OwnedSurface {
    type Target = WlSurface;

    fn deref(&self) -> &WlSurface {
        &self.surface
    }
}

#[cfg(all(feature = "wayland", feature = "gpu"))]
impl HasWindowHandle for OwnedSurface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        if self.connection.is_none() {
            return Err(HandleError::Unavailable);
        }
        let surface = self.surface.id().as_ptr();
        let surface = std::ptr::NonNull::new(surface).ok_or(HandleError::Unavailable)?;
        let handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(surface.cast()));
        // SAFETY: the pointer names a live `wl_surface` for as long as `self` is
        // borrowed. A proxy is freed by its destructor request or with its
        // connection. `as_ptr` answers null after the former, only `Drop` sends it,
        // and `connection` is a handle on the connection of this very surface.
        Ok(unsafe { WindowHandle::borrow_raw(handle) })
    }
}

#[cfg(all(feature = "wayland", feature = "gpu"))]
impl HasDisplayHandle for OwnedSurface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let connection = self.connection.as_ref();
        connection.ok_or(HandleError::Unavailable)?.display_handle()
    }
}

/// Has no pointer to lend, because this build talks to the compositor without the C
/// library that the pointers belong to.
#[cfg(all(feature = "wayland", not(feature = "gpu")))]
impl HasWindowHandle for OwnedSurface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        smudge_core::diagnostics::warn(
            "a Wayland window lends its handle only in a build with the feature `gpu`, \
             and `portal_parent` names it for the desktop portal in every build",
        );
        Err(HandleError::NotSupported)
    }
}

#[cfg(all(feature = "wayland", not(feature = "gpu")))]
impl HasDisplayHandle for OwnedSurface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

/// An X11 window that dialog libraries know by its number.
///
/// The window drops it when it goes, so nothing can be lent from then on. The connection of this build is none that another library can use,
/// so the handle names none.
#[cfg(all(feature = "x11", not(feature = "gpu")))]
pub(crate) struct NumberedWindow {
    window: std::num::NonZeroU32,
    screen: i32,
}

#[cfg(all(feature = "x11", not(feature = "gpu")))]
impl NumberedWindow {
    /// Names `window` on the `screen` of its server. No window has the number zero.
    pub(crate) fn new(window: u32, screen: usize) -> Option<NumberedWindow> {
        Some(NumberedWindow {
            window: std::num::NonZeroU32::new(window)?,
            screen: i32::try_from(screen).ok()?,
        })
    }
}

#[cfg(all(feature = "x11", not(feature = "gpu")))]
impl HasWindowHandle for NumberedWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = RawWindowHandle::Xcb(XcbWindowHandle::new(self.window));
        // SAFETY: the handle has a number and no pointer, so nothing in it can dangle.
        // The window is there for as long as `self` is borrowed: the thread that lends
        // `self`, for the length of one call, is the one that takes the window away.
        Ok(unsafe { WindowHandle::borrow_raw(handle) })
    }
}

#[cfg(all(feature = "x11", not(feature = "gpu")))]
impl HasDisplayHandle for NumberedWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let handle = RawDisplayHandle::Xcb(XcbDisplayHandle::new(None, self.screen));
        // SAFETY: the handle says that it has no connection, so it has no pointer that
        // could dangle, and the number of a screen stays the same.
        Ok(unsafe { DisplayHandle::borrow_raw(handle) })
    }
}

#[cfg(all(test, feature = "wayland", feature = "gpu"))]
#[path = "raw_handle_tests.rs"]
pub(crate) mod tests;
