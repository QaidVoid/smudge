//! The accessibility adapter of a window on Linux and the BSDs.
//!
//! The bus of the assistive technology takes the tree itself, so the adapter needs
//! nothing of the window but its place and its focus.

use accesskit::{Rect, TreeUpdate};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::a11y_delivery::ReaderLink;

/// The connection of one window to the assistive technology of the system.
pub(crate) struct Adapter(accesskit_unix::Adapter);

impl Adapter {
    /// Lets assistive technology read a window. The arguments are those of the
    /// adapter on the other systems.
    pub(super) fn with_direct_handlers(
        _: &ActiveEventLoop,
        _: &Window,
        activation: ReaderLink,
        action: ReaderLink,
        deactivation: ReaderLink,
    ) -> Adapter {
        Adapter(accesskit_unix::Adapter::new(
            activation,
            action,
            deactivation,
        ))
    }

    /// Hands over `update` if somebody reads the window.
    pub(super) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        self.0.update_if_active(update);
    }

    /// Tells where `window` is and whether it has the focus when `event` changes
    /// that.
    pub(super) fn process_event(&mut self, window: &Window, event: &WindowEvent) {
        let (outer, inner) = match *event {
            WindowEvent::Moved(outer) => (outer, window.inner_size()),
            WindowEvent::Resized(inner) => (window.outer_position().unwrap_or_default(), inner),
            WindowEvent::Focused(focused) => return self.0.update_window_focus_state(focused),
            _ => return,
        };
        self.0.set_root_window_bounds(
            bounds(outer, window.outer_size()),
            bounds(window.inner_position().unwrap_or_default(), inner),
        );
    }
}

fn bounds(origin: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Rect {
    let origin: (f64, f64) = origin.cast::<f64>().into();
    let size: (f64, f64) = size.cast::<f64>().into();
    Rect::from_origin_size(origin, size)
}
