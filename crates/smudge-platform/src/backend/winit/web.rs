//! The canvas listeners share the window state with the browser event loop.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use winit::platform::web::WindowExtWeb;

use super::{
    ActiveEventLoop, ApplicationHandler, DeviceEvent, DeviceId, Driver, InputEvent, Platform,
    Waker, WindowEvent, WindowId,
};
use crate::web_clipboard::Listener;
use crate::web_drop::{FileDrag, listen_for_files};

/// Keeps the application reachable during synchronous DOM canvas events.
pub(super) struct WebPlatform {
    platform: Rc<RefCell<Platform>>,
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
fn finish_dispatch(driver: &mut Driver, nested: &Nested, waker: &Waker, mut update_ime: bool) {
    loop {
        let Some(event) = nested.borrow_mut().pop_front() else {
            break;
        };
        update_ime |= matches!(event, WindowEvent::Focused(_));
        driver.on(driver.root(), |pane, app| {
            let translator = &mut pane.backend.winit().translator;
            for input in translator.window_event(&event, pane.scale) {
                pane.dispatch(app, input);
            }
        });
    }
    driver.on(driver.root(), |pane, app| {
        pane.redraw_if_needed(app);
        if update_ime {
            pane.update_ime(app, false);
        }
    });
    waker.wake();
}

impl WebPlatform {
    /// Shares ownership with the browser event loop.
    pub(super) fn new(platform: Platform) -> Self {
        Self {
            platform: Rc::new(RefCell::new(platform)),
            clipboard_listeners: Vec::new(),
            file_listeners: Vec::new(),
            nested: Nested::default(),
        }
    }
}

impl ApplicationHandler for WebPlatform {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        let mut platform = self.platform.borrow_mut();
        platform.can_create_surfaces(event_loop);
        if !self.clipboard_listeners.is_empty() && !self.file_listeners.is_empty() {
            return;
        }
        let waker = platform.waker.clone();
        let Some(driver) = platform.driver.as_mut() else {
            return;
        };
        let Some(pane) = driver.pane(driver.root()) else {
            return;
        };
        let backend = pane.backend.winit();
        let Some(canvas) = backend.shown().canvas() else {
            return;
        };
        if self.clipboard_listeners.is_empty() {
            let weak = Rc::downgrade(&self.platform);
            let clipboard = backend.browser_clipboard.clone();
            let waker = waker.clone();
            let nested = self.nested.clone();
            if let Ok(listeners) = clipboard.listen(&canvas, move |action| {
                let Some(platform) = weak.upgrade() else {
                    return;
                };
                let Ok(mut platform) = platform.try_borrow_mut() else {
                    return;
                };
                if let Some(driver) = platform.driver.as_mut() {
                    driver.on(driver.root(), |pane, app| {
                        pane.dispatch(app, InputEvent::Clipboard(action));
                    });
                    finish_dispatch(driver, &nested, &waker, true);
                }
            }) {
                #[cfg(feature = "_devtools")]
                pane.devtools.app.set_clipboard(Box::new(clipboard.clone()));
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
                if let Some(driver) = platform.driver.as_mut() {
                    let input = match drag {
                        FileDrag::Hover { at } => InputEvent::FileHovered {
                            files: Vec::new(),
                            position: at,
                        },
                        FileDrag::Drop { at, files } => InputEvent::FileDropped {
                            files,
                            position: at,
                        },
                        FileDrag::HoverText { at } => InputEvent::TextHovered { position: at },
                        FileDrag::DropText { at, text } => {
                            InputEvent::TextDropped { text, position: at }
                        }
                        FileDrag::Leave => InputEvent::FileHoverCancelled,
                    };
                    driver.on(driver.root(), |pane, app| pane.dispatch(app, input));
                    finish_dispatch(driver, &nested, &waker, false);
                }
            }) {
                self.file_listeners = listeners;
            }
        }
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.proxy_wake_up(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.window_event(event_loop, id, event);
        } else if matches!(
            event,
            WindowEvent::Focused(_) | WindowEvent::ModifiersChanged(_)
        ) {
            self.nested.borrow_mut().push_back(event);
        }
    }

    fn device_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        id: Option<DeviceId>,
        event: DeviceEvent,
    ) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.device_event(event_loop, id, event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Ok(mut platform) = self.platform.try_borrow_mut() {
            platform.about_to_wait(event_loop);
        }
    }
}

/// The end of the loop drops the app, maybe in the middle of a DOM listener, which must
/// then find no focus change left to deliver.
impl Drop for WebPlatform {
    fn drop(&mut self) {
        self.nested.borrow_mut().clear();
    }
}
