//! Overlays that show in a surface of their own, beside the window.
//!
//! Such an overlay stays a part of its tree, at its place in the coordinates of
//! the window, also where the window ends. So layout, hit tests, the focus and
//! the accessibility tree treat it like any other. Only its pixels go elsewhere:
//! it has a display list and a damage of its own.

use std::num::NonZeroU16;

use crate::damage::DamageAccumulator;
use crate::geometry::{Point, Rect, Size};
use crate::window::PopupPlace;

use super::turned::Planes;
use super::{PaintedBounds, WidgetId, WidgetTree};

/// Names what a node shows in: the window, or the picture of an overlay.
///
/// It is a small number and not the overlay, because each node has one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Canvas(pub(super) NonZeroU16);

impl Canvas {
    /// The window of the tree.
    pub(crate) const WINDOW: Canvas = Canvas(NonZeroU16::MIN);
}

/// An overlay that shows in a surface of its own.
#[cfg_attr(
    target_arch = "wasm32",
    expect(dead_code, reason = "a web build makes none, since it has one surface")
)]
pub(crate) struct Picture {
    pub(crate) canvas: Canvas,
    /// The top node of the overlay.
    pub(super) root: WidgetId,
    /// What the node that opened it shows in, beside which it goes.
    pub(crate) host: Canvas,
    /// What the surface covers, in window coordinates.
    pub(crate) area: Rect,
    /// Where it goes, in the coordinates of the surface it goes beside.
    pub(crate) place: PopupPlace,
    /// The size that it wants with its shadow, in whole logical pixels.
    pub(crate) wanted: Size,
    /// The room in which `wanted` was measured, until its content changes.
    pub(super) measured: Option<f32>,
    /// Where the window system put it on the surface it goes beside.
    pub(super) position: Option<Point>,
    /// The height without the shadow that the window system gave it, when that
    /// is less than it wants.
    pub(super) limit: Option<f32>,
    /// The size that the window system gave it, when that is less than it wants.
    /// The rest shows nowhere.
    pub(super) given: Option<Size>,
    /// Whether the node that opened it is hidden.
    pub(super) hidden: bool,
    /// Whether the window system closed it, so that it shows no more.
    pub(super) ended: bool,
    /// Whether its surface draws frames.
    pub(crate) draws: bool,
    /// Whether its place or its size is another one since somebody asked.
    pub(crate) moved: bool,
    /// What changed since the surface last drew, in its own coordinates.
    pub(crate) damage: DamageAccumulator,
    /// How many of its nodes painted since the surface last drew.
    pub(crate) painted: u32,
}

/// The overlays of a tree that show in surfaces of their own.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Pictures = Vec<Picture>;
/// The overlays of a tree that show in surfaces of their own, of which a web
/// build has none and carries no code for them.
#[cfg(target_arch = "wasm32")]
pub(crate) type Pictures = [Picture; 0];

/// Where the bounds of a paint pass go: the damage of the window or that of a
/// picture.
pub(super) struct Damages<'a> {
    pub(super) window: &'a mut DamageAccumulator,
    pub(super) pictures: &'a mut Pictures,
    pub(super) planes: Planes,
    /// The physical pixels of the window for each logical one.
    pub(super) scale: f32,
}

impl Damages<'_> {
    fn picture(&mut self, canvas: Canvas) -> Option<&mut Picture> {
        self.pictures.iter_mut().find(|one| one.canvas == canvas)
    }

    /// Adds what `bounds` drew to the damage of the surface it shows in. That of
    /// a picture that is gone goes with it.
    #[inline(never)]
    pub(super) fn add(&mut self, bounds: &PaintedBounds) {
        self.add_scrolled(bounds, 0);
    }

    /// Adds what `bounds` drew, which the scroll of this number moved, if any.
    pub(super) fn add_scrolled(&mut self, bounds: &PaintedBounds, scroll: u8) {
        let flat;
        let bounds = if bounds.plane == 0 {
            bounds
        } else {
            flat = self.planes.flatten(bounds, self.scale);
            &flat
        };
        if bounds.canvas == Canvas::WINDOW {
            self.window.scroll = scroll;
            bounds.damage(self.window, Point::default());
            self.window.scroll = 0;
        } else if let Some(picture) = self.picture(bounds.canvas) {
            let start = picture.area.origin();
            let back = Point {
                x: -start.x,
                y: -start.y,
            };
            bounds.damage(&mut picture.damage, back);
        }
    }

    /// Notes that a node on `canvas` painted, and returns how many that are for
    /// the window.
    pub(super) fn painted(&mut self, canvas: Canvas) -> u32 {
        if canvas == Canvas::WINDOW {
            return 1;
        }
        if let Some(picture) = self.picture(canvas) {
            picture.painted += 1;
        }
        0
    }
}

impl WidgetTree {
    /// Returns the picture that `canvas` names, while there is one.
    pub(crate) fn picture(&self, canvas: Canvas) -> Option<&Picture> {
        self.pictures.iter().find(|one| one.canvas == canvas)
    }

    /// Returns what the overlays on `canvas` are clipped to, in window
    /// coordinates.
    pub(super) fn canvas_area(&self, canvas: Canvas, window: Rect) -> Rect {
        self.picture(canvas).map_or(window, |picture| picture.area)
    }

    /// Returns whether a press or a move on the canvas under the pointer can
    /// reach something on `canvas`. A held press reaches everything.
    pub(super) fn pointer_reaches(&self, canvas: Canvas) -> bool {
        self.pointer_on.is_none_or(|on| on == canvas)
    }

    /// Returns the canvas that draws what `canvas` shows. The window does it for
    /// a picture whose surface draws nothing.
    fn drawn_by(&self, canvas: Canvas) -> Canvas {
        match self.picture(canvas) {
            Some(picture) if picture.draws => canvas,
            _ => Canvas::WINDOW,
        }
    }

    fn node_drawn_by(&self, id: WidgetId) -> Canvas {
        let canvas = self
            .nodes
            .get(id)
            .map_or(Canvas::WINDOW, |node| node.canvas);
        self.drawn_by(canvas)
    }

    /// Returns whether something waits for a frame of `canvas`. What concerns
    /// the whole tree, such as a layout, waits for any frame.
    pub(crate) fn waits_for(&self, canvas: Canvas) -> bool {
        if self.pictures.is_empty() {
            return self.has_pending_work();
        }
        self.has_shared_work() || self.repaints(canvas)
    }

    /// Returns whether a node waits to be painted or cleared on `canvas`.
    pub(crate) fn repaints(&self, canvas: Canvas) -> bool {
        let mut paints = self.paint_queue.iter();
        let mut left = self.pending_damage.iter();
        paints.any(|id| self.node_drawn_by(*id) == canvas)
            || left.any(|(bounds, _)| self.drawn_by(bounds.canvas) == canvas)
    }

    /// Returns whether something on `canvas` moves by itself.
    pub(crate) fn moves_on(&self, canvas: Canvas) -> bool {
        if self.pictures.is_empty() {
            return self.is_animating();
        }
        let mut moving = self.animating.iter().chain(&self.exited);
        moving.any(|id| self.node_drawn_by(*id) == canvas)
            || self.flinging().any(|id| self.node_drawn_by(id) == canvas)
    }
}
