//! The accessibility adapter of a window on Windows.
//!
//! The adapter hears the messages of the window itself, so it learns from the
//! system where the window is and whether it has the focus.

use accesskit::TreeUpdate;
use accesskit_windows::{HWND, SubclassingAdapter};
use winit::event::WindowEvent;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::a11y_delivery::ReaderLink;

/// The connection of one window to the assistive technology of the system.
pub(crate) struct Adapter(SubclassingAdapter);

impl Adapter {
    /// Lets assistive technology read `window`, which must not have been shown yet.
    /// Returns `None` for a window without a native handle.
    pub(super) fn new(window: &Window, link: ReaderLink) -> Option<Adapter> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let window = HWND(handle.hwnd.get() as *mut _);
        Some(Adapter(SubclassingAdapter::new(window, link.clone(), link)))
    }

    /// Hands over `update` if somebody reads the window.
    pub(super) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.0.update_if_active(update) {
            events.raise();
        }
    }

    /// Does nothing, because the adapter hears the messages of the window.
    pub(super) fn process_event(&mut self, _: &Window, _: &WindowEvent) {}
}
