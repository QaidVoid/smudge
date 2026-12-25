//! The surface of a Wayland window, lent as a native handle.

use std::ops::Deref;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    WaylandWindowHandle, WindowHandle,
};
use wayland_client::Proxy;
use wayland_client::backend::Backend;
use wayland_client::protocol::wl_surface::WlSurface;

/// A surface that goes when its owner does, and not before.
///
/// Whoever uses its handle for longer than a call holds the owner in an
/// [`Arc`](std::sync::Arc). The object that says what the window is may go
/// earlier, since the protocol lets a surface outlive its role.
pub(crate) struct OwnedSurface {
    surface: WlSurface,
    /// Keeps the connection open. It frees each surface that is left when it
    /// closes. Missing where it had closed before the surface came here.
    connection: Option<Backend>,
}

impl OwnedSurface {
    /// Takes over `surface`, which nothing else may destroy from now on.
    pub(crate) fn new(surface: WlSurface) -> OwnedSurface {
        OwnedSurface {
            connection: surface.backend().upgrade(),
            surface,
        }
    }
}

impl Drop for OwnedSurface {
    #[allow(
        clippy::disallowed_methods,
        reason = "the owner is the one place that destroys a surface"
    )]
    fn drop(&mut self) {
        self.surface.destroy();
    }
}

impl Deref for OwnedSurface {
    type Target = WlSurface;

    fn deref(&self) -> &WlSurface {
        &self.surface
    }
}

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

impl HasDisplayHandle for OwnedSurface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let connection = self.connection.as_ref();
        connection.ok_or(HandleError::Unavailable)?.display_handle()
    }
}

#[cfg(test)]
#[path = "raw_handle_tests.rs"]
pub(crate) mod tests;
