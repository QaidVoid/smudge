//! The canvas listeners share the window state with the browser event loop.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use winit::event_loop::EventLoopProxy;
use winit::platform::web::WindowExtWebSys;

use super::{
    ActiveEventLoop, ApplicationHandler, DeviceEvent, DeviceId, InputEvent, IntoElement, Platform,
    UserEvent, WindowEvent, WindowId, WindowState,
};
use crate::web_clipboard::Listener;
use crate::web_drop::{FileDrag, listen_for_files};

/// Keeps the application reachable during synchronous DOM canvas events.
pub(super) struct WebPlatform<E: IntoElement, B: FnOnce() -> E> {
    platform: Rc<RefCell<Platform<E, B>>>,
    clipboard_listeners: Vec<Listener>,
    file_listeners: Vec<Listener>,
    /// Focus changes an app handler caused while a DOM listener dispatched to
    /// it. That listener delivers them before it returns.
    nested: Nested,
}

type Nested = Rc<RefCell<VecDeque<WindowEvent>>>;

/// Delivers the focus changes the dispatched input caused, in order, along
/// with any that delivering them causes, then schedules the resulting work.
/// The input method is updated when `update_ime` is set or the focus changed.
fn finish_dispatch(
    state: &mut WindowState,
    nested: &Nested,
    proxy: &EventLoopProxy<UserEvent>,
    mut update_ime: bool,
) {
    loop {
        let Some(event) = nested.borrow_mut().pop_front() else {
            break;
        };
        update_ime |= matches!(event, WindowEvent::Focused(_));
        for input in state.translator.window_event(&event, state.scale) {
            state.dispatch(input);
        }
    }
    if state.needs_frame() {
        state.window.request_redraw();
    }
    if update_ime {
        state.update_ime(false);
    }
    let _ = proxy.send_event(UserEvent::Wake);
}

impl<E: IntoElement, B: FnOnce() -> E> WebPlatform<E, B> {
    /// Shares ownership with the browser event loop.
    pub(super) fn new(platform: Platform<E, B>) -> Self {
        Self {
            platform: Rc::new(RefCell::new(platform)),
            clipboard_listeners: Vec::new(),
            file_listeners: Vec::new(),
            nested: Nested::default(),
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
        if !self.clipboard_listeners.is_empty() && !self.file_listeners.is_empty() {
            return;
        }
        let proxy = platform.proxy.clone();
        let Some(state) = platform.state.as_mut() else {
            return;
        };
        let Some(canvas) = state.window.canvas() else {
            return;
        };
        if self.clipboard_listeners.is_empty() {
            let weak = Rc::downgrade(&self.platform);
            let clipboard = state.browser_clipboard.clone();
            let proxy = proxy.clone();
            let nested = self.nested.clone();
            if let Ok(listeners) = clipboard.listen(&canvas, move |action| {
                let Some(platform) = weak.upgrade() else {
                    return;
                };
                let Ok(mut platform) = platform.try_borrow_mut() else {
                    return;
                };
                if let Some(state) = platform.state.as_mut() {
                    state.dispatch(InputEvent::Clipboard(action));
                    finish_dispatch(state, &nested, &proxy, true);
                }
            }) {
                #[cfg(feature = "_devtools")]
                state
                    .devtools
                    .app
                    .set_clipboard(Box::new(clipboard.clone()));
                self.clipboard_listeners = listeners;
            }
        }
        if self.file_listeners.is_empty() {
            let weak = Rc::downgrade(&self.platform);
            let nested = self.nested.clone();
            if let Ok(listeners) = listen_for_files(&canvas, move |drag| {
                let Some(platform) = weak.upgrade() else {
                    return;
                };
                let Ok(mut platform) = platform.try_borrow_mut() else {
                    return;
                };
                if let Some(state) = platform.state.as_mut() {
                    let input = match drag {
                        FileDrag::Hover { at } => InputEvent::FileHovered {
                            files: Vec::new(),
                            position: at,
                        },
                        FileDrag::Drop { at, files } => InputEvent::FileDropped {
                            files,
                            position: at,
                        },
                        FileDrag::Leave => InputEvent::FileHoverCancelled,
                    };
                    state.dispatch(input);
                    finish_dispatch(state, &nested, &proxy, false);
                }
            }) {
                self.file_listeners = listeners;
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.user_event(event_loop, event);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.window_event(event_loop, id, event);
        } else if matches!(
            event,
            WindowEvent::Focused(_) | WindowEvent::ModifiersChanged(_)
        ) {
            self.nested.borrow_mut().push_back(event);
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

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.nested.borrow_mut().clear();
    }
}
