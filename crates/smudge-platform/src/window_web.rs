//! The canvas listeners share the window state with the browser event loop.

use std::cell::RefCell;
use std::rc::Rc;

use winit::platform::web::WindowExtWebSys;

use super::{
    ActiveEventLoop, ApplicationHandler, DeviceEvent, DeviceId, InputEvent, IntoElement, Platform,
    UserEvent, WindowEvent, WindowId,
};
use crate::web_clipboard::{BrowserClipboard, Listener};

/// Keeps the application reachable during synchronous DOM clipboard events.
pub(super) struct WebPlatform<E: IntoElement, B: FnOnce() -> E> {
    platform: Rc<RefCell<Platform<E, B>>>,
    listeners: Vec<Listener>,
}

impl<E: IntoElement, B: FnOnce() -> E> WebPlatform<E, B> {
    /// Shares ownership with the browser event loop.
    pub(super) fn new(platform: Platform<E, B>) -> Self {
        Self {
            platform: Rc::new(RefCell::new(platform)),
            listeners: Vec::new(),
        }
    }
}

impl<E, B> ApplicationHandler<UserEvent> for WebPlatform<E, B>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let mut platform = self.platform.borrow_mut();
        platform.resumed(event_loop);
        if !self.listeners.is_empty() {
            return;
        }
        let proxy = platform.proxy.clone();
        let Some(state) = platform.state.as_mut() else {
            return;
        };
        let Some(canvas) = state.window.canvas() else {
            return;
        };
        let weak = Rc::downgrade(&self.platform);
        let clipboard = BrowserClipboard::default();
        let Ok(listeners) = clipboard.listen(&canvas, move |action| {
            let Some(platform) = weak.upgrade() else {
                return;
            };
            let Ok(mut platform) = platform.try_borrow_mut() else {
                return;
            };
            if let Some(state) = platform.state.as_mut() {
                state.dispatch(InputEvent::Clipboard(action));
                if state.needs_frame() {
                    state.window.request_redraw();
                }
                state.update_ime(false);
                let _ = proxy.send_event(UserEvent::Wake);
            }
        }) else {
            return;
        };
        #[cfg(feature = "_devtools")]
        state
            .devtools
            .app
            .set_clipboard(Box::new(clipboard.clone()));
        state.app.set_clipboard(Box::new(clipboard));
        self.listeners = listeners;
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.user_event(event_loop, event);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        // A clipboard handler can dispatch another DOM event before it returns.
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.window_event(event_loop, id, event);
        }
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.device_event(event_loop, id, event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.about_to_wait(event_loop);
        }
    }
}
