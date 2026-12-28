//! Drags that leave the app, which the window system runs.

use std::any::Any;
use std::rc::Rc;

use super::{App, FrameOutput};
use crate::drag::{DragAction, DragActions, DragPayload};
use crate::geometry::{Color, PixelRect, Point, Rect};
use crate::paint::DisplayList;
use crate::tree::WidgetId;
use crate::window::{Capability, SurfaceId};

/// The longest side of a preview in logical pixels. More of it is cut off.
const LONGEST: f32 = 1024.0;

/// The drag that the window system runs, of which an app has one across its surfaces.
pub(super) struct Carried {
    /// The surface with the source, and the source.
    window: SurfaceId,
    source: WidgetId,
    /// What the targets of the app get.
    payload: Rc<dyn Any>,
    /// The surface that the drag is over, with the node there that takes it.
    over: Option<(SurfaceId, Option<WidgetId>)>,
    /// The drawing of the preview, its pixels, and whether somebody took it.
    preview: DisplayList,
    pixels: [PixelRect; 1],
    is_shown: bool,
}

/// A drag that an app asks the window system to run.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DragOut {
    /// The surface on which it began.
    pub surface: SurfaceId,
    /// What other apps get.
    pub payload: DragPayload,
    /// What they may do with it.
    pub actions: DragActions,
}

/// The preview of a drag that the window system runs.
pub struct DragPreview<'a> {
    /// The drawing, which begins at the corner of `area`. Its damage is all of it.
    pub frame: FrameOutput<'a>,
    /// What it covers, in logical pixels from the pointer. A preview with a side longer
    /// than 1024 is cut off there.
    pub area: Rect,
}

impl App {
    /// Notes a drag that began with the event that was handled just now, if other apps
    /// may have it.
    pub(super) fn note_drag(&mut self) {
        if !self.surface.tree.drag_began() || !self.shared.borrow().has(Capability::DragOut) {
            return;
        }
        if let Some((payload, actions)) = self.surface.tree.leaving_payload() {
            self.leaving = Some(DragOut {
                surface: self.surface.id,
                payload,
                actions,
            });
        }
    }

    /// Takes the drag that began and that other apps may have. The windowing layer asks
    /// after each event, and calls [`App::drag_out_started`] when the window system
    /// runs the drag. When it cannot, the drag stays inside of the app.
    ///
    /// There is none without [`Capability::DragOut`].
    pub fn take_drag_out(&mut self) -> Option<DragOut> {
        self.leaving.take()
    }

    /// Hands the drag on `surface` over to the window system. From then on the pointer
    /// is not in any window of the app, and the drag goes on with [`App::drag_over`],
    /// [`App::drop_carried`] and [`App::end_drag_out`]. An earlier one ends.
    pub fn drag_out_started(&mut self, surface: SurfaceId) {
        self.end_drag_out(None);
        let Some(mut window) = self.surface_mut(surface) else {
            return;
        };
        if let Some((source, payload)) = window.surface.tree.hand_over_drag() {
            window.carried = Some(Carried {
                window: surface,
                source,
                payload,
                over: None,
                preview: DisplayList::default(),
                pixels: [PixelRect::default()],
                is_shown: false,
            });
        }
    }

    /// Returns whether the window system runs a drag of the app. The app can end it,
    /// as with Escape, and then the windowing layer takes it back.
    pub fn is_dragging_out(&self) -> bool {
        self.carried.is_some()
    }

    /// Returns the surface with the source of the drag that the window system runs, as
    /// long as its preview was not asked for.
    pub fn previews_drag(&self) -> Option<SurfaceId> {
        let carried = self.carried.as_ref()?;
        (!carried.is_shown).then_some(carried.window)
    }

    /// Returns the preview of the drag that the window system runs, for a surface beside
    /// the pointer. It is there once, after the next frame of the surface that
    /// [`App::previews_drag`] names, and has the next whole scale to the scale there.
    pub fn drag_preview(&mut self) -> Option<DragPreview<'_>> {
        let window = self.previews_drag()?;
        let surface = if self.surface.id == window {
            &self.surface
        } else {
            &self.others[self.place(window)?].surface
        };
        let tree = &surface.tree;
        let carried = self.carried.as_mut()?;
        let mut area = tree.build_lifted_list(&mut carried.preview)?;
        let (width, height) = (area.width().ceil(), area.height().ceil());
        area.x1 = area.x0 + width.min(LONGEST);
        area.y1 = area.y0 + height.min(LONGEST);
        let scale = surface.config.scale.ceil();
        carried.pixels = [PixelRect {
            x: 0,
            y: 0,
            width: (area.width() * scale).round() as u32,
            height: (area.height() * scale).round() as u32,
        }];
        carried.is_shown = true;
        Some(DragPreview {
            frame: FrameOutput {
                list: &carried.preview,
                externals: tree.externals(),
                damage: &carried.pixels,
                full: true,
                clear_color: Color::TRANSPARENT,
                scale,
            },
            area,
        })
    }

    /// Moves the drag that the window system runs over `position` of `surface`, in
    /// logical pixels, or over no surface of the app.
    pub fn drag_over(&mut self, at: Option<(SurfaceId, Point)>) {
        let Some(mut carried) = self.carried.take() else {
            return;
        };
        let at = at.and_then(|(surface, position)| self.window_at(surface, position));
        let before = carried.over.take();
        if let Some((surface, old)) = before
            && at.is_none_or(|(next, _)| next != surface)
            && let Some(mut left) = self.surface_mut(surface)
        {
            left.surface.tree.carry_over(old, None);
        }
        if let Some((surface, position)) = at
            && let Some(mut over) = self.surface_mut(surface)
        {
            let old = before.filter(|(before, _)| *before == surface);
            let tree = &mut over.surface.tree;
            let new = tree.carry_target(position, &carried.payload);
            tree.carry_over(old.and_then(|(_, old)| old), new);
            carried.over = Some((surface, new));
        }
        self.carried = Some(carried);
        self.note_handled();
    }

    /// Drops the drag that the window system runs at `position` of `surface`, which
    /// ends it for the app.
    pub fn drop_carried(&mut self, surface: SurfaceId, position: Point) {
        self.drag_over(None);
        let Some(carried) = self.carried.take() else {
            return;
        };
        let mut took = false;
        let mut missed = None;
        if let Some((surface, position)) = self.window_at(surface, position)
            && let Some(mut over) = self.surface_mut(surface)
        {
            took = over.surface.tree.drop_carried(position, carried.payload);
            missed = (!took && surface == carried.window).then_some(position);
        }
        if let Some(mut window) = self.surface_mut(carried.window) {
            let tree = &mut window.surface.tree;
            tree.end_carried(carried.source, took, missed, None);
        }
        self.note_handled();
    }

    /// Ends the drag that the window system runs, with what another app did with it, or
    /// with `None` when nobody took it.
    pub fn end_drag_out(&mut self, action: Option<DragAction>) {
        self.drag_over(None);
        if let Some(carried) = self.carried.take()
            && let Some(mut window) = self.surface_mut(carried.window)
        {
            let tree = &mut window.surface.tree;
            tree.end_carried(carried.source, action.is_some(), None, action);
        }
        self.note_handled();
    }

    /// Returns the window at `position` of `surface`, which is another one for a surface
    /// that shows an overlay, and the place there.
    fn window_at(&mut self, surface: SurfaceId, position: Point) -> Option<(SurfaceId, Point)> {
        let lent = self.surface_mut(surface)?;
        let Some(shown) = lent.surface.picture else {
            return Some((surface, position));
        };
        let origin = lent.picture_origin();
        let position = Point {
            x: position.x + origin.x,
            y: position.y + origin.y,
        };
        Some((shown.window, position))
    }
}
