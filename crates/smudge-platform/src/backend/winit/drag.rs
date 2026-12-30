//! Drags that leave a window of the windowing library.
//!
//! The library wants the preview when the drag starts, and the app draws it only in the
//! frame after the drag began. Until then the pointer still belongs to the window, and
//! the drag goes on inside of the app.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::app::DragOut;
use smudge_core::drag::{DragAction, DragPayload};
use smudge_core::geometry::Point;
use smudge_core::window::SurfaceId;
use web_time::Instant;
use winit::data_transfer::{DataTransferId, DataTransferSend, DataTransferSendBuilder};
use winit::data_transfer::{SendData, TypeHint};
use winit::event::{ButtonSource, ElementState, MouseButton, PointerSource, WindowEvent};
use winit::event_loop::{ActiveEventLoop, DndAction, DragIcon as Picture};
use winit::icon::RgbaIcon;
use winit::window::WindowId;

use super::WinitWindow;
use crate::drag_out::{DragIcon, DragNews};
use crate::events::logical_point;
use crate::exchange::{Sent, sent};

/// How long a drag waits for its preview before it leaves without one.
const PREVIEW_PATIENCE: Duration = Duration::from_millis(250);

/// The drag that left a window, which the windows of a run share.
pub(super) type SharedDrag = Rc<RefCell<Option<Outgoing>>>;

/// A drag that other apps may have.
pub(super) struct Outgoing {
    source: WindowId,
    payload: DragPayload,
    actions: Vec<DndAction>,
    began: Instant,
    picture: Option<Picture>,
    /// The number of the drag, once the window system runs it.
    runs: Option<DataTransferId>,
    /// Where it is on a window of the app.
    over: Option<(SurfaceId, Point)>,
}

/// What an event means for a drag.
#[derive(Default)]
pub(super) struct Heard {
    pub(super) news: Option<DragNews>,
    /// Whether nobody else hears of the event.
    pub(super) taken: bool,
}

impl WinitWindow {
    /// Lets `out` leave this window, and returns whether it can. Only the mouse moves a
    /// drag of the system.
    pub(crate) fn start_drag(&self, out: &DragOut) -> bool {
        let Some(window) = self.window.as_ref().filter(|_| self.mouse_is_down) else {
            return false;
        };
        let known = [
            (DragAction::Copy, DndAction::Copy),
            (DragAction::Move, DndAction::Move),
        ];
        let allowed = known.into_iter();
        let actions: Vec<_> = allowed
            .filter_map(|(action, same)| out.actions.contains(action).then_some(same))
            .collect();
        if actions.is_empty() || data_of(&out.payload, self.opens.is_some()).is_none() {
            return false;
        }
        self.drag.replace(Some(Outgoing {
            source: window.id(),
            payload: out.payload.clone(),
            actions,
            began: Instant::now(),
            picture: None,
            runs: None,
            over: None,
        }));
        true
    }

    /// Takes the preview of the drag, which leaves with the next motion.
    pub(crate) fn show_drag(&self, icon: &DragIcon) {
        let (Some(window), Some(drag)) = (&self.window, &mut *self.drag.borrow_mut()) else {
            return;
        };
        drag.picture = picture(icon, window.scale_factor() as f32);
    }

    /// Keeps the drag in the app if it has not left yet. The window system ends one
    /// that did.
    pub(crate) fn end_drag(&self) {
        self.drag.borrow_mut().take_if(|drag| drag.runs.is_none());
    }
}

/// Follows the drag with an `event` of the window `id`, which shows `surface` at `scale`.
pub(super) fn follow(
    shared: &SharedDrag,
    event_loop: &dyn ActiveEventLoop,
    (id, surface): (WindowId, SurfaceId),
    scale: f32,
    event: &WindowEvent,
) -> Heard {
    let mut shared = shared.borrow_mut();
    let Some(drag) = shared.as_mut() else {
        return Heard::default();
    };
    let on = |position| Some((surface, logical_point(position, scale)));
    if drag.runs.is_none() {
        if id != drag.source {
            return Heard::default();
        }
        let news = match event {
            WindowEvent::PointerMoved {
                position,
                source: PointerSource::Mouse,
                ..
            } => {
                if drag.leave(event_loop) {
                    Some(DragNews::Over(on(*position)))
                } else {
                    *shared = None;
                    Some(DragNews::Ended(None))
                }
            }
            WindowEvent::PointerButton {
                state: ElementState::Released,
                position,
                button: ButtonSource::Mouse(MouseButton::Left),
                ..
            } => {
                *shared = None;
                Some(DragNews::Dropped(surface, logical_point(*position, scale)))
            }
            WindowEvent::PointerEntered { .. } | WindowEvent::PointerLeft { .. } => None,
            _ => return Heard::default(),
        };
        return Heard { news, taken: true };
    }
    let news = match event {
        WindowEvent::DragEntered { id, position } => {
            let _ = event_loop.set_valid_dnd_actions(*id, &drag.actions);
            drag.over = position.and_then(on);
            Some(DragNews::Over(drag.over))
        }
        WindowEvent::DragPosition { position, .. } => {
            drag.over = on(*position);
            Some(DragNews::Over(drag.over))
        }
        WindowEvent::DragLeft { .. } => {
            drag.over = None;
            Some(DragNews::Over(None))
        }
        WindowEvent::DragDropped { .. } => drag.dropped(),
        WindowEvent::OutgoingDragDropped { action, .. } => {
            let news = drag.dropped().unwrap_or(DragNews::Ended(match action {
                Some(DndAction::Copy) => Some(DragAction::Copy),
                Some(DndAction::Move) => Some(DragAction::Move),
                _ => None,
            }));
            *shared = None;
            Some(news)
        }
        WindowEvent::OutgoingDragCanceled { .. } => {
            *shared = None;
            Some(DragNews::Ended(None))
        }
        WindowEvent::DataTransferReceived { .. } => None,
        // Windows reports no end of a drag that it could not run.
        WindowEvent::PointerButton {
            state: ElementState::Pressed,
            ..
        } => {
            *shared = None;
            return Heard {
                news: Some(DragNews::Ended(None)),
                taken: false,
            };
        }
        _ => return Heard::default(),
    };
    Heard { news, taken: true }
}

impl Outgoing {
    /// Lets the window system run the drag once its preview is there, and returns
    /// whether the drag goes on.
    fn leave(&mut self, event_loop: &dyn ActiveEventLoop) -> bool {
        if self.picture.is_none() && self.began.elapsed() < PREVIEW_PATIENCE {
            return true;
        }
        let Some(data) = data_of(&self.payload, on_wayland(event_loop)) else {
            return false;
        };
        let picture = self.picture.take();
        let started = event_loop.start_drag(self.source, data, &self.actions, picture);
        self.runs = started.ok();
        self.runs.is_some()
    }

    /// Returns the news of a drop on a window of the app. The systems do not agree on
    /// whether the window or the source hears of it first.
    fn dropped(&mut self) -> Option<DragNews> {
        let (surface, position) = self.over.take()?;
        Some(DragNews::Dropped(surface, position))
    }
}

fn on_wayland(event_loop: &dyn ActiveEventLoop) -> bool {
    use winit::raw_window_handle::{HasDisplayHandle as _, RawDisplayHandle};
    let display = event_loop.display_handle().map(|handle| handle.as_raw());
    matches!(display, Ok(RawDisplayHandle::Wayland(_)))
}

/// Returns what other apps get of `payload`, if the library carries it. A list has only
/// files in it, except on Wayland, where it can name links as well.
fn data_of(payload: &DragPayload, wayland: bool) -> Option<Box<dyn DataTransferSend>> {
    let Sent { mut uris, text } = sent(payload)?;
    if !wayland && uris.iter().any(|uri| !uri.starts_with("file:")) {
        uris.clear();
    }
    let mut data = DataTransferSendBuilder::new(());
    if !uris.is_empty() {
        data.add_type(TypeHint::UriList, move |(), _| {
            Some(SendData::Uris(uris.clone()))
        });
    }
    if let Some(text) = text {
        data.add_type(TypeHint::Plaintext, move |(), _| Some(text.clone()));
    }
    Some(data.build())
}

fn picture(icon: &DragIcon, scale: f32) -> Option<Picture> {
    // Only Windows measures the picture in pixels of the screen.
    let scale = if cfg!(target_os = "windows") {
        scale
    } else {
        1.0
    };
    let (premultiplied, (width, height)) = icon.at_scale(scale);
    // The library hands the pixels of a picture to macOS as they are, which takes them
    // as multiplied.
    let rgba = if cfg!(target_os = "macos") {
        premultiplied
    } else {
        super::straight_rgba(&premultiplied)
    };
    let icon_of = RgbaIcon::new(rgba, width, height).ok()?;
    let offset = |at: i32| (at as f32 * scale).round() as i32;
    Some(Picture {
        icon: icon_of.into(),
        offset_x: offset(icon.at.0),
        offset_y: offset(icon.at.1),
    })
}
