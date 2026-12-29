//! Finds the hosted views that the app draws something over, for the ones that
//! hide then.

use std::rc::Rc;

use smudge_core::app::FrameOutput;
use smudge_core::brush::Brush;
use smudge_core::geometry::{Corners, Point, Rect};
use smudge_core::paint::{DisplayItem, PaintOp, Shift};
use smudge_core::style::Edges;
use smudge_core::transform::Affine;

use crate::encode::{Place, Placed, Source};

/// How thick a line over a view may be, in logical pixels, without covering it.
/// The bar of a scroll area is that thick.
const LINE: f32 = 4.0;

/// What reading a picture needs, kept from one to the next for its memory.
#[derive(Default)]
pub(crate) struct Covers {
    shift: Shift,
    /// Leads from the innermost open transform to the window, or nowhere.
    turn: Option<Affine>,
    shifts: Vec<(Shift, Option<Affine>)>,
    /// The window and the open clips on it, each without what the ones around it
    /// cut off.
    clips: Vec<Rect>,
    /// How many groups are open since one that is fully transparent, with it.
    unseen: usize,
    views: Vec<View>,
}

/// A view that hides when something covers it.
struct View {
    source: Rc<Source>,
    /// What the clips leave of it, in the logical pixels of the window.
    area: Rect,
    covered: bool,
}

impl Covers {
    /// Takes the views of `frame` that hide when they are covered, and are, out
    /// of their elements and out of `places`.
    ///
    /// It reads the whole frame, also what Java keeps of the last one. `size` is
    /// that of the surface in physical pixels.
    pub(crate) fn hide(
        &mut self,
        frame: &FrameOutput<'_>,
        size: (u32, u32),
        places: &mut [Placed],
    ) {
        self.shift = Shift::default();
        self.turn = None;
        self.shifts.clear();
        self.clips.clear();
        let [width, height] = [size.0, size.1].map(|side| side as f32 / frame.scale);
        self.clips.push(Rect::new(0.0, 0.0, width, height));
        self.unseen = 0;
        let drawn = |place: &Place| {
            let number = place.source.number.get();
            place.source.shown.get() == place.slot
                && places
                    .iter()
                    .any(|place| place[0] == number && place[5] != 0)
        };
        let nearly = 0.5 / frame.scale;
        for item in frame.list.items() {
            match item {
                DisplayItem::PushClip(rect) | DisplayItem::PushRoundedClip { rect, .. } => {
                    let area = self.visible(*rect);
                    self.clips.push(area);
                }
                DisplayItem::PopClip => {
                    self.clips.pop();
                }
                DisplayItem::PushOffset(by) => {
                    self.shifts.push((self.shift, self.turn));
                    self.shift.push_offset(*by);
                }
                DisplayItem::PushPlace(by) => {
                    self.shifts.push((self.shift, self.turn));
                    self.shift.push_place(*by);
                }
                DisplayItem::PushTransform(map) => {
                    self.shifts.push((self.shift, self.turn));
                    let at = Affine::translation(self.shift.point(Point::default()));
                    let turn = map.then(at).then(self.turn.unwrap_or_default());
                    let flat = turn.inverse().is_none();
                    let clip = self.clips.last().copied().filter(|_| !flat);
                    self.clips.push(clip.unwrap_or_default());
                    (self.shift, self.turn) = (Shift::default(), Some(turn));
                }
                DisplayItem::PopOffset | DisplayItem::PopPlace | DisplayItem::PopTransform => {
                    if matches!(item, DisplayItem::PopTransform) {
                        self.clips.pop();
                    }
                    (self.shift, self.turn) = self.shifts.pop().unwrap_or_default();
                }
                DisplayItem::PushGroup(opacity) => {
                    self.unseen += usize::from(self.unseen > 0 || opacity * 255.0 < 0.5);
                }
                DisplayItem::PopGroup => self.unseen = self.unseen.saturating_sub(1),
                DisplayItem::Op(op) if self.unseen == 0 => {
                    let external = match op {
                        PaintOp::External { id, .. } => frame.externals.get(*id),
                        _ => None,
                    };
                    let place = external
                        .and_then(|external| external.source.as_ref())
                        .and_then(|source| source.downcast_ref::<Place>());
                    let shows = match place {
                        Some(place) => drawn(place),
                        None => external.is_some_and(|external| external.fallback.is_some()),
                    };
                    if !self.views.is_empty()
                        && let Some(cover) = painted(op, shows)
                    {
                        self.cover(cover, nearly);
                    }
                    if let Some(place) = place.filter(|place| shows && place.source.yields.get()) {
                        self.views.push(View {
                            source: Rc::clone(&place.source),
                            area: self.visible(op.bounds()),
                            covered: false,
                        });
                    }
                }
                _ => {}
            }
        }
        for view in self.views.drain(..).filter(|view| view.covered) {
            let number = view.source.number.get();
            view.source.shown.set(0);
            for place in places.iter_mut().filter(|place| place[0] == number) {
                place[5] = 0;
            }
        }
    }

    /// Notes what `cover` covers. The layout rounds, so what only touches a view
    /// can reach a part of a pixel, `nearly`, into it.
    fn cover(&mut self, cover: Cover, nearly: f32) {
        let area = self.visible(cover.rect);
        let hole = cover
            .hole
            .filter(|_| self.turn.is_none())
            .map(|(hole, radii)| (self.shift.rect(hole), radii));
        for view in &mut self.views {
            let shared = area.intersect(view.area);
            view.covered |= shared.width() > nearly
                && shared.height() > nearly
                && !hole.is_some_and(|hole| is_in(shared, hole, nearly));
        }
    }

    /// Returns what the open clips leave of `rect`, in the logical pixels of the
    /// window.
    fn visible(&self, rect: Rect) -> Rect {
        let clip = self.clips.last().copied().unwrap_or_default();
        let rect = self.shift.rect(rect);
        let rect = self.turn.map_or(rect, |turn| turn.rect(rect));
        rect.intersect(clip)
    }
}

/// Where an operation covers what is below it.
struct Cover {
    rect: Rect,
    /// The rounded rectangle inside a border, where that covers nothing.
    hole: Option<(Rect, Corners)>,
}

/// Returns where an operation covers what is below it. A shadow and a line cover
/// nothing, and a border is a line on each of its sides. `shows` says whether the
/// content of the app's own shows, if it is one.
fn painted(op: &PaintOp, shows: bool) -> Option<Cover> {
    let one = |rect: Rect, paints: bool| paints.then_some(Cover { rect, hole: None });
    match op {
        PaintOp::FillRect { rect, brush, .. } => one(*rect, brush.draws() && is_wide(*rect)),
        PaintOp::StrokeRect {
            rect,
            radius,
            width,
            brush,
        } => border(*rect, *radius, Edges::all(*width), brush),
        PaintOp::StrokeSides {
            rect,
            radius,
            widths,
            brush,
        } => border(*rect, *radius, *widths, brush),
        PaintOp::Glyphs { brush, run, .. } => {
            let ink = op.bounds();
            let ink = Rect::new(ink.x0 + 1.0, ink.y0 + 1.0, ink.x1 - 1.0, ink.y1 - 1.0);
            one(ink, !run.glyphs.is_empty() && brush.draws())
        }
        PaintOp::Image { rect, tint, .. } => one(*rect, tint.is_none_or(|tint| tint.a > 0)),
        PaintOp::Path(paint) => {
            let stroke = paint.stroke.as_ref().map(|stroke| &stroke.brush);
            let mut brushes = paint.fill.iter().chain(stroke);
            one(paint.bounds(), brushes.any(Brush::draws))
        }
        PaintOp::External { rect, .. } => one(*rect, shows),
        _ => None,
    }
}

/// Returns where a border covers something: between its outline and the hole that
/// the sides which are more than a line leave.
fn border(rect: Rect, radius: Corners, widths: Edges<f32>, brush: &Brush) -> Option<Cover> {
    let wide = |width: f32| if width > LINE { width } else { 0.0 };
    let [left, top, right, bottom] =
        [widths.left, widths.top, widths.right, widths.bottom].map(wide);
    if !brush.draws() || [left, top, right, bottom] == [0.0; 4] {
        return None;
    }
    let most = rect.width().min(rect.height()) / 2.0;
    let inner = |radius: f32, side: f32, other: f32| (radius.min(most) - side.min(other)).max(0.0);
    let hole = Rect::new(
        rect.x0 + left,
        rect.y0 + top,
        rect.x1 - right,
        rect.y1 - bottom,
    );
    let corners = Corners {
        top_left: inner(radius.top_left, left, top),
        top_right: inner(radius.top_right, right, top),
        bottom_right: inner(radius.bottom_right, right, bottom),
        bottom_left: inner(radius.bottom_left, left, bottom),
    };
    Some(Cover {
        rect,
        hole: Some((hole, corners)),
    })
}

/// Returns whether `rect` lies in the rounded rectangle `hole`, or reaches less
/// than `nearly` out of it.
fn is_in(rect: Rect, (hole, radii): (Rect, Corners), nearly: f32) -> bool {
    let corners = [
        (hole.x0 - rect.x0, hole.y0 - rect.y0, radii.top_left),
        (rect.x1 - hole.x1, hole.y0 - rect.y0, radii.top_right),
        (rect.x1 - hole.x1, rect.y1 - hole.y1, radii.bottom_right),
        (hole.x0 - rect.x0, rect.y1 - hole.y1, radii.bottom_left),
    ];
    corners.into_iter().all(|(x, y, radius)| {
        let [x, y] = [x, y].map(|past| (past + radius).max(0.0));
        x.max(y) <= radius + nearly && x.hypot(y) <= radius + nearly
    })
}

/// Returns whether a filled shape is more than a line.
fn is_wide(rect: Rect) -> bool {
    rect.width().min(rect.height()) > LINE
}

#[cfg(test)]
#[path = "covers_tests.rs"]
mod tests;
