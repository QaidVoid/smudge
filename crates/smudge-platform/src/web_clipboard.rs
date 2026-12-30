//! Clipboard access during browser clipboard events for the focused canvas,
//! and clipboard writes requested outside them.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
#[cfg(feature = "web-images")]
use smudge_core::clipboard::{CopiedImage, PastedImage, Reading};
use smudge_core::input::ClipboardAction;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{
    ClipboardEvent, DataTransfer, Document, Element, Event, EventTarget, HtmlCanvasElement,
    KeyboardEvent,
};

const TEXT: &str = "text/plain";

/// The clipboard view installed in the application and its tools.
#[derive(Clone)]
pub(crate) struct BrowserClipboard {
    current: Rc<RefCell<Option<Transfer>>>,
    fallback: Rc<RefCell<Option<MemoryClipboard>>>,
}

impl Default for BrowserClipboard {
    fn default() -> Self {
        Self {
            current: Rc::default(),
            fallback: Rc::new(RefCell::new(Some(MemoryClipboard::default()))),
        }
    }
}

struct Transfer {
    event: ClipboardEvent,
    data: DataTransfer,
    action: ClipboardAction,
}

impl Clipboard for BrowserClipboard {
    fn get(&mut self) -> Option<String> {
        let text = self.peek()?;
        if let Some(transfer) = self.current.try_borrow().ok()?.as_ref() {
            transfer.event.prevent_default();
        }
        Some(text)
    }

    fn set(&mut self, text: String) {
        self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        self.write(text, false)
    }

    fn try_set_for_cut(&mut self, text: String) -> bool {
        self.write(text, true)
    }

    #[cfg(feature = "web-images")]
    fn try_set_image(&mut self, copy: CopiedImage) -> bool {
        self.write_image(copy)
    }

    #[cfg(feature = "web-images")]
    fn read_image(&mut self, types: &'static [&'static str]) -> Reading<PastedImage> {
        self.image(types)
    }

    fn has_text(&mut self) -> bool {
        self.peek().is_some()
    }
}

impl BrowserClipboard {
    /// Returns the text to paste, and leaves the event to the browser.
    fn peek(&self) -> Option<String> {
        if let Some(memory) = self.fallback.try_borrow_mut().ok()?.as_mut() {
            return memory.get();
        }
        let current = self.current.try_borrow().ok()?;
        let transfer = current.as_ref()?;
        if transfer.action != ClipboardAction::Paste {
            return None;
        }
        let text = transfer.data.get_data(TEXT).ok()?;
        (!text.is_empty()).then_some(text)
    }

    fn write(&self, text: String, cut: bool) -> bool {
        match self.fallback.try_borrow_mut() {
            Ok(mut fallback) => {
                if let Some(memory) = fallback.as_mut() {
                    return memory.try_set(text);
                }
            }
            Err(_) => return false,
        }
        let Ok(current) = self.current.try_borrow() else {
            return false;
        };
        let Some(transfer) = current.as_ref() else {
            return !cut && write_text(&text);
        };
        if transfer.event.default_prevented()
            || transfer.action == ClipboardAction::Paste
            || (cut && transfer.action != ClipboardAction::Cut)
            || transfer.data.set_data(TEXT, &text).is_err()
        {
            return false;
        }
        if !matches!(transfer.data.get_data(TEXT), Ok(written) if written == text) {
            return false;
        }
        transfer.event.prevent_default();
        true
    }

    /// Observes bubbling clipboard events on the canvas's document.
    ///
    /// Accepts events from the canvas or the document body only while the
    /// canvas has focus. The keydown listener stays on the canvas. If any
    /// registration fails, the listeners already installed are removed. The
    /// clipboard uses its in-memory fallback until registration succeeds.
    pub(crate) fn listen(
        &self,
        canvas: &HtmlCanvasElement,
        dispatch: impl Fn(ClipboardAction) + 'static,
    ) -> Result<Vec<Listener>, JsValue> {
        let Some(document) = canvas.owner_document() else {
            return Err(JsValue::from_str("the canvas has no document"));
        };
        let target: &EventTarget = canvas.as_ref();
        // Capture runs before the window backend's listeners cancel the keydown.
        // Stopping propagation leaves the browser's clipboard default intact.
        let mut listeners = vec![Listener::new(target, "keydown", true, |event| {
            if event.target() == event.current_target()
                && !event.default_prevented()
                && let Some(key) = event.dyn_ref::<KeyboardEvent>()
                && clipboard_shortcut(key)
            {
                event.stop_immediate_propagation();
            }
        })?];
        let dispatch = Rc::new(dispatch);
        for (name, action) in [
            ("copy", ClipboardAction::Copy),
            ("cut", ClipboardAction::Cut),
            ("paste", ClipboardAction::Paste),
        ] {
            let clipboard = self.clone();
            let dispatch = Rc::clone(&dispatch);
            let canvas = canvas.clone();
            let owner = document.clone();
            listeners.push(Listener::new(
                document.as_ref(),
                name,
                false,
                move |event| {
                    if let Ok(event) = event.dyn_into::<ClipboardEvent>()
                        && targets_canvas(&owner, &canvas, &event)
                    {
                        clipboard.handle_event(event, action, &*dispatch);
                    }
                },
            )?);
        }
        self.fallback.borrow_mut().take();
        Ok(listeners)
    }

    fn handle_event(
        &self,
        event: ClipboardEvent,
        action: ClipboardAction,
        dispatch: &impl Fn(ClipboardAction),
    ) {
        if !event.cancelable() || event.default_prevented() {
            return;
        }
        let Some(data) = event.clipboard_data() else {
            return;
        };
        {
            let Ok(mut current) = self.current.try_borrow_mut() else {
                return;
            };
            if current.is_some() {
                return;
            }
            *current = Some(Transfer {
                event,
                data,
                action,
            });
        }
        // Clipboard data is usable only within the browser's dispatch.
        let _guard = ClearTransfer(&self.current);
        dispatch(action);
    }
}

#[cfg(feature = "web-images")]
#[path = "web_clipboard/images.rs"]
mod images;

/// Requests an asynchronous write of `text` through the browser's
/// clipboard API, for a copy that runs outside a clipboard event.
///
/// The browser allows the write during a user gesture, such as a press, and
/// rejects it otherwise. The request returns before the browser answers, so
/// this reports `true` once the write is requested, and a later rejection
/// goes unreported. Returns `false` when the page has no clipboard API, as
/// on a page that is not a secure context.
fn write_text(text: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let clipboard = window.navigator().clipboard();
    if clipboard.is_undefined() {
        return false;
    }
    let _request = clipboard.write_text(text);
    true
}

struct ClearTransfer<'a>(&'a RefCell<Option<Transfer>>);

impl Drop for ClearTransfer<'_> {
    fn drop(&mut self) {
        self.0.replace(None);
    }
}

fn targets_canvas(document: &Document, canvas: &HtmlCanvasElement, event: &Event) -> bool {
    let canvas_element: &Element = canvas.as_ref();
    if document.active_element().as_ref() != Some(canvas_element) {
        return false;
    }
    let canvas_target: &EventTarget = canvas.as_ref();
    // Some browsers target the body when there is no DOM text selection.
    event.target().as_ref().is_some_and(|target| {
        target == canvas_target
            || document.body().is_some_and(|body| {
                let body_target: &EventTarget = body.as_ref();
                target == body_target
            })
    })
}

fn clipboard_shortcut(key: &KeyboardEvent) -> bool {
    !key.is_composing()
        && !key.alt_key()
        && !key.shift_key()
        && key.ctrl_key() != key.meta_key()
        && matches!(key.key().as_str(), "c" | "C" | "x" | "X" | "v" | "V")
}

/// A callback removed before its Rust closure is dropped.
pub(crate) struct Listener {
    target: EventTarget,
    name: &'static str,
    capture: bool,
    callback: Closure<dyn Fn(Event)>,
}

impl Listener {
    /// Registers a canvas or document callback until this guard is dropped.
    pub(crate) fn new(
        target: &EventTarget,
        name: &'static str,
        capture: bool,
        handler: impl Fn(Event) + 'static,
    ) -> Result<Self, JsValue> {
        let callback = Closure::new(handler);
        target.add_event_listener_with_callback_and_bool(
            name,
            callback.as_ref().unchecked_ref(),
            capture,
        )?;
        Ok(Self {
            target: target.clone(),
            name,
            capture,
            callback,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.name,
            self.callback.as_ref().unchecked_ref(),
            self.capture,
        );
    }
}
