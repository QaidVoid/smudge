//! The accessibility adapter of a window on macOS, which answers for the view of
//! the window.

use accesskit::TreeUpdate;
use accesskit_macos::SubclassingAdapter;
use objc2::MainThreadMarker;
use winit::event::WindowEvent;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::a11y_delivery::ReaderLink;

/// The connection of one window to the assistive technology of the system.
pub(crate) struct Adapter(SubclassingAdapter);

impl Adapter {
    /// Lets assistive technology read `window`, which must not have been shown yet.
    /// Returns `None` outside the main thread and for a window without a view.
    pub(super) fn new(window: &Window, link: ReaderLink) -> Option<Adapter> {
        let _on_main_thread = MainThreadMarker::new()?;
        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let view = handle.ns_view.as_ptr();
        // SAFETY: The handle that the window lends holds a valid `NSView`, the
        // window outlives this borrow, the adapter keeps a reference of its own to
        // the view, and the marker above proves that this is the main thread, the
        // only one that may use a view.
        let adapter = unsafe { SubclassingAdapter::new(view, link.clone(), link) };
        Some(Adapter(adapter))
    }

    /// Hands over `update` if somebody reads the window.
    pub(super) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.0.update_if_active(update) {
            events.raise();
        }
    }

    /// Tells whether the window has the focus when `event` changes that.
    pub(super) fn process_event(&mut self, _: &Window, event: &WindowEvent) {
        if let WindowEvent::Focused(focused) = *event
            && let Some(events) = self.0.update_view_focus_state(focused)
        {
            events.raise();
        }
    }
}
