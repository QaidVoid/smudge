//! Opens a window that belongs to another one, which the windowing library takes as
//! a raw handle.

use winit::error::CreateWindowError;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::HasWindowHandle;
use winit::window::WindowAttributes;

use super::Window;

/// Opens the popup with `attributes` beside `parent`. Fails when the parent lends no
/// handle, as outside of the main thread.
pub(super) fn open(
    event_loop: &dyn ActiveEventLoop,
    attributes: WindowAttributes,
    parent: &Window,
) -> Result<Window, CreateWindowError> {
    let handle = parent.window_handle().ok().map(|handle| handle.as_raw());
    // SAFETY: The handle is that of `parent`, which stays open for the whole of this
    // function, and the library reads it only while it creates the window. From then on
    // the window system keeps the tie and ends it when either window closes.
    let attributes = unsafe { attributes.with_parent_window(handle) };
    event_loop.create_window(attributes).map(Window::new)
}
