//! Nodes that are turned, scaled, skewed or moved, and what lies in them.
//!
//! The layout knows nothing of a transform. The rectangles, the clips and the
//! shifts of such a node and of everything in it are those that they would have
//! without it, and the node opens a plane of its own that the transform lays
//! onto the plane around it. What leaves the tree, such as damage, the bounds
//! for a screen reader and the anchor of a menu, goes through the planes to the
//! window, and what comes in, such as the pointer, goes the other way.
//!
//! A node remembers only the number of its plane, which is zero in the window
//! itself, so a node outside of every transform costs one comparison.

use crate::filter::{self, Filter};
use crate::geometry::{Point, Rect};
use crate::paint::Shift;
use crate::style::{Style, bounded_or};
use crate::transform::{Affine, Transform};

use super::{PaintedBounds, WidgetId, WidgetTree};

/// The clip of a plane, which holds everything and still has finite pixels. The
/// clip around the node that opened the plane cuts what is drawn.
const OPEN: Rect = Rect {
    x0: -1.0e9,
    y0: -1.0e9,
    x1: 1.0e9,
    y1: 1.0e9,
};

/// The point that a transform leaves in place, as shares of the box, when
/// nothing else names one.
pub(super) const CENTER: Point = Point { x: 0.5, y: 0.5 };

/// Returns the point of `rect` at these shares of its width and height.
pub(super) fn pivot(rect: Rect, share: Point) -> Point {
    Point {
        x: rect.x0 + rect.width() * bounded_or(share.x, CENTER.x),
        y: rect.y0 + rect.height() * bounded_or(share.y, CENTER.y),
    }
}

/// How a plane is laid onto the one around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Laid {
    /// The transform, in the paint coordinates of the owner of the plane.
    pub(super) by: Affine,
    /// How far what lies on it is blurred, in its own logical pixels.
    pub(super) blur: f32,
}

impl Laid {
    const FLAT: Laid = Laid {
        by: Affine::IDENTITY,
        blur: 0.0,
    };
}

/// Returns whether there is more than `room` between two rectangles, across or
/// down, and more than the rounding of far coordinates takes away.
fn are_apart(one: Rect, other: Rect, (across, down): (f32, f32)) -> bool {
    let apart = |from: f32, to: f32, room: f32| {
        let far = from.abs().max(to.abs()).min(1.0e6);
        from - to > room + far * 4.0e-6
    };
    apart(one.x0, other.x1, across)
        || apart(other.x0, one.x1, across)
        || apart(one.y0, other.y1, down)
        || apart(other.y0, one.y1, down)
}

/// Returns whether a node with `style` needs a plane of its own. One with a
/// blur does, because what lies outside of the clips around it shows inside
/// them.
pub(super) fn opens(style: &Style) -> bool {
    let blurs = |filter: Filter| filter.parts[0] > 0.0;
    style.paint.transform().is_some()
        || style.paint.fade_transform().is_some()
        || style.paint.filter().is_some_and(blurs)
}

/// A node that moves while it, or what it lies in, fades in or out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Arriving {
    pub(super) id: WidgetId,
    /// Where it comes from and goes to.
    pub(super) from: Transform,
    /// How it is drawn when nothing fades.
    pub(super) at_rest: Laid,
    /// Whether it is drawn anew even if it lies where it did.
    pub(super) is_changed: bool,
}

/// The plane that a node with a transform or a blur opens.
#[derive(Clone, Copy, Debug)]
struct Plane {
    owner: WidgetId,
    /// The plane that this one lies on.
    around: u16,
    /// What the owner is clipped to there.
    clip: Rect,
    /// The shift of the owner, which leads from its paint coordinates to those
    /// of the plane around it.
    shift: Shift,
    /// How it was last drawn.
    laid: Laid,
}

impl Plane {
    /// Returns the map to the plane around this one.
    #[inline(never)]
    fn out(&self) -> Affine {
        let at = self.shift.point(Point::default());
        let back = Point { x: -at.x, y: -at.y };
        Affine::translation(back)
            .then(self.laid.by)
            .then(Affine::translation(at))
    }
}

/// The planes of a tree by their numbers, from 1 on.
#[derive(Default)]
pub(super) struct Planes {
    all: Vec<Plane>,
    /// The numbers whose owners are gone, which a new plane can take.
    free: Vec<u16>,
}

impl Planes {
    fn get(&self, plane: u16) -> Option<&Plane> {
        self.all.get(usize::from(plane).checked_sub(1)?)
    }

    fn get_mut(&mut self, plane: u16) -> Option<&mut Plane> {
        self.all.get_mut(usize::from(plane).checked_sub(1)?)
    }

    fn open(&mut self, plane: Plane) -> Option<u16> {
        if let Some(number) = self.free.pop() {
            *self.get_mut(number)? = plane;
            return Some(number);
        }
        let number = u16::try_from(self.all.len() + 1).ok()?;
        self.all.push(plane);
        Some(number)
    }

    /// Returns how `id`, which lies on `plane`, was last drawn when it opened
    /// that plane.
    pub(super) fn turned(&self, plane: u16, id: WidgetId) -> Option<Laid> {
        let plane = self.get(plane)?;
        (plane.owner == id).then_some(plane.laid)
    }

    /// Takes how the owner of `plane` is drawn from now on.
    pub(super) fn turn(&mut self, plane: u16, laid: Laid) {
        if let Some(plane) = self.get_mut(plane) {
            plane.laid = laid;
        }
    }

    /// Returns where `point` of the window lies on `plane`, or `None` when the
    /// plane is drawn without area.
    pub(super) fn back(&self, plane: u16, point: Point) -> Option<Point> {
        match plane {
            0 => Some(point),
            plane => self.far_back(plane, point),
        }
    }

    #[inline(never)]
    fn far_back(&self, plane: u16, point: Point) -> Option<Point> {
        Some(self.to_window(plane).inverse()?.point(point))
    }

    /// Returns whether `clip` on `plane` and every clip around the plane let
    /// `point` of the window through.
    pub(super) fn hold(&self, mut plane: u16, mut clip: Rect, point: Point) -> bool {
        while self
            .back(plane, point)
            .is_some_and(|point| clip.contains(point))
        {
            let Some(at) = self.get(plane) else {
                return true;
            };
            (plane, clip) = (at.around, at.clip);
        }
        false
    }

    /// Returns the map from `plane` to the window.
    #[inline(never)]
    fn to_window(&self, mut plane: u16) -> Affine {
        let mut map = Affine::IDENTITY;
        while let Some(at) = self.get(plane) {
            map = map.then(at.out());
            plane = at.around;
        }
        map
    }

    /// Returns how far the blurs of `plane` and of those around it carry what
    /// lies on it, in logical pixels of the window. `scale` is that of the
    /// window.
    fn spread(&self, mut plane: u16, scale: f32) -> f32 {
        let mut pixels = 0.0;
        while let Some(at) = self.get(plane) {
            if at.laid.blur > 0.0 {
                let stretch = self.to_window(plane).stretch() * f64::from(scale);
                pixels += filter::reach(at.laid.blur, stretch);
            }
            plane = at.around;
        }
        pixels / scale
    }

    /// Returns `bounds` as they lie in the window, a little larger than they
    /// are drawn there. `scale` is that of the window.
    #[inline(never)]
    pub(super) fn flatten(&self, bounds: &PaintedBounds, scale: f32) -> PaintedBounds {
        let map = self.to_window(bounds.plane);
        let spread = self.spread(bounds.plane, scale);
        let grown = |rect: Rect, room: f32| {
            Rect::new(
                rect.x0 - room,
                rect.y0 - room,
                rect.x1 + room,
                rect.y1 + room,
            )
        };
        let shown = |rect: Rect, map: Affine, room: f32| {
            let rect = map.rect(rect);
            let far = rect
                .x0
                .abs()
                .max(rect.y0.abs())
                .max(rect.x1.abs())
                .max(rect.y1.abs());
            grown(rect, room + spread + far.min(1.0e6) * 1.0e-6)
        };
        let edge = 1.0 / scale;
        let mut clip = OPEN;
        let mut cut = |rect: Rect, map: Affine| {
            if rect != OPEN {
                clip = clip.intersect(shown(rect, map, edge));
            }
        };
        cut(bounds.clip, map);
        let mut outer = bounds.clip;
        let mut plane = bounds.plane;
        while let Some(at) = self.get(plane) {
            (plane, outer) = (at.around, at.clip);
            if plane != 0 {
                cut(outer, self.to_window(plane));
            }
        }
        let drawn = |rect: Rect| {
            if rect.is_empty() {
                return Rect::default();
            }
            shown(bounds.shift.rect(rect), map, edge * 0.01).intersect(clip)
        };
        PaintedBounds {
            bounds: drawn(bounds.bounds),
            inner: drawn(bounds.inner),
            inside: shown(bounds.shift.rect(bounds.inside), map, edge),
            clip: outer,
            shift: Shift::default(),
            plane: 0,
            canvas: bounds.canvas,
        }
    }
}

impl WidgetTree {
    fn plane(&self, id: WidgetId) -> u16 {
        self.nodes.get(id).map_or(0, |node| node.plane)
    }

    /// Returns the plane that `id` opens, if it does.
    fn opened(&self, id: WidgetId) -> Option<&Plane> {
        match self.plane(id) {
            0 => None,
            plane => self.planes.get(plane).filter(|plane| plane.owner == id),
        }
    }

    /// Returns the number of the plane that the parent of `id` lies on.
    pub(super) fn plane_around(&self, id: WidgetId) -> u16 {
        self.opened(id)
            .map_or_else(|| self.plane(id), |plane| plane.around)
    }

    /// Returns the transform that `id` was last drawn with, in its paint
    /// coordinates, or `None` when it never had one.
    pub(super) fn turned(&self, id: WidgetId) -> Option<Affine> {
        (self.planes.turned(self.plane(id), id)).map(|laid| laid.by)
    }

    /// Returns `extent` of what `id` holds as it is drawn, in the same
    /// coordinates.
    pub(super) fn laid_extent(&self, id: WidgetId, extent: Rect) -> Rect {
        let Some(plane) = self.opened(id) else {
            return extent;
        };
        let rect = plane.laid.by.rect(extent);
        if plane.laid.blur <= 0.0 {
            return rect;
        }
        let around = self.planes.to_window(plane.around);
        let stretch = plane.laid.by.stretch() * around.stretch() * f64::from(self.scale);
        let reach = filter::reach(plane.laid.blur, stretch) / self.scale;
        // The blur reaches as far on both axes of the window, which can be a
        // different length on each axis of the plane.
        let Some(back) = around.inverse() else {
            return rect;
        };
        let across = reach * (back.xx.abs() + back.yx.abs());
        let down = reach * (back.xy.abs() + back.yy.abs());
        Rect::new(
            rect.x0 - across,
            rect.y0 - down,
            rect.x1 + across,
            rect.y1 + down,
        )
    }

    /// Returns whether no pixel shows both something of `child` or its subtree
    /// and something of `clip`. Both lie on the plane of `id`, the parent.
    ///
    /// The edges are soft over a pixel of the window, which can be any length on
    /// the plane, so what lies apart there can still share a pixel.
    #[inline(never)]
    pub(super) fn misses_turned(&self, id: WidgetId, child: WidgetId, clip: Rect) -> bool {
        let map = self.window_map(id);
        let shift = self.nodes[child].paint_shift;
        let extent = shift.rect(self.shown_extent(child));
        let room = 2.0 / self.scale;
        if are_apart(map.rect(extent), map.rect(clip), (room, room)) {
            return true;
        }
        // Along the axes of the plane, a pixel is as long as the way back makes
        // it. That says nothing of what lies on a further plane, whose corners
        // can reach out much farther.
        map.inverse().is_some_and(|back| {
            let across = room * (back.xx.abs() + back.yx.abs());
            let down = room * (back.xy.abs() + back.yy.abs());
            are_apart(extent, clip, (across, down)) && self.is_flat(child, self.plane(id))
        })
    }

    /// Returns whether `id` and everything in it lie on `plane`.
    fn is_flat(&self, id: WidgetId, plane: u16) -> bool {
        let node = &self.nodes[id];
        let mut children = node.children.iter();
        node.plane == plane && children.all(|&child| self.is_flat(child, plane))
    }

    /// Returns what the parent of `id` clips it to, on the plane of the parent.
    pub(super) fn clip_around(&self, id: WidgetId) -> Rect {
        self.opened(id)
            .map_or_else(|| self.nodes[id].clip, |plane| plane.clip)
    }

    /// Moves `point` from the plane around `id` to the one that it opens.
    /// Returns `None` when it was drawn without area, so that nothing in it lies
    /// anywhere.
    pub(super) fn step_in(&self, id: WidgetId, point: Point) -> Option<Point> {
        match self.opened(id) {
            None => Some(point),
            Some(plane) => Some(plane.out().inverse()?.point(point)),
        }
    }

    /// Returns where `point` of the window lies in the coordinates that the
    /// rectangle of `id` has, or `None` when `id` is drawn without area.
    pub(super) fn point_in(&self, id: WidgetId, point: Point) -> Option<Point> {
        self.planes.back(self.plane(id), point)
    }

    /// Returns `point` as [`WidgetTree::point_in`] does, and as it is for a node
    /// without area, so a handler that already follows the pointer hears of a
    /// place that exists.
    pub(super) fn heard_in(&self, id: WidgetId, point: Point) -> Point {
        self.point_in(id, point).unwrap_or(point)
    }

    /// Returns the step from `from` to `to` in the window as `id` sees it.
    #[inline(never)]
    pub(super) fn step_between(&self, id: WidgetId, from: Point, to: Point) -> Point {
        let (from, to) = match (self.point_in(id, from), self.point_in(id, to)) {
            (Some(from), Some(to)) => (from, to),
            _ => (from, to),
        };
        Point {
            x: to.x - from.x,
            y: to.y - from.y,
        }
    }

    /// Returns whether `id` lies on another plane than the window.
    pub(super) fn is_turned(&self, id: WidgetId) -> bool {
        self.plane(id) != 0
    }

    /// Returns `rect`, in the coordinates that the rectangle of `id` has, in
    /// those of its parent.
    pub(super) fn stepped_out(&self, id: WidgetId, rect: Rect) -> Rect {
        self.opened(id).map_or(rect, |plane| plane.out().rect(rect))
    }

    /// Returns whether the rectangle of `id` holds `point` of the window.
    pub(super) fn rect_holds(&self, id: WidgetId, point: Point) -> bool {
        self.nodes.get(id).is_some_and(|node| {
            self.planes
                .back(node.plane, point)
                .is_some_and(|point| node.rect.contains(point))
        })
    }

    /// Returns an upright rectangle around `rect` of the window in the
    /// coordinates that the rectangle of `id` has.
    pub(super) fn rect_in(&self, id: WidgetId, rect: Rect) -> Rect {
        match self.plane(id) {
            0 => rect,
            plane => (self.planes.to_window(plane).inverse()).map_or(rect, |back| back.rect(rect)),
        }
    }

    /// Returns what `id` is clipped to in the window.
    pub(super) fn window_clip(&self, id: WidgetId) -> Option<Rect> {
        let node = self.nodes.get(id)?;
        Some(match node.plane {
            0 => node.clip,
            _ => self.shown_rect(id, node.clip),
        })
    }

    /// Returns where `point`, in the coordinates of the rectangle of `id`, lies
    /// in the window.
    pub(super) fn window_point(&self, id: WidgetId, point: Point) -> Point {
        match self.plane(id) {
            0 => point,
            plane => self.planes.to_window(plane).point(point),
        }
    }

    /// Returns the smallest upright rectangle in the window around `rect`, in
    /// the coordinates of the rectangle of `id`.
    pub(super) fn window_rect(&self, id: WidgetId, rect: Rect) -> Rect {
        match self.plane(id) {
            0 => rect,
            plane => self.planes.to_window(plane).rect(rect),
        }
    }

    /// Returns the map from the coordinates of the rectangle of `id` to the
    /// window.
    pub(super) fn window_map(&self, id: WidgetId) -> Affine {
        self.planes.to_window(self.plane(id))
    }

    /// Returns what `id` is clipped to in its own coordinates. For a node that
    /// is turned against a clip around it, that is a rectangle around it.
    pub(super) fn clip_in(&self, id: WidgetId) -> Rect {
        let mut clip = self.nodes[id].clip;
        let (mut plane, mut back) = (self.plane(id), Affine::IDENTITY);
        while let Some(at) = self.planes.get(plane) {
            let Some(step) = at.out().inverse() else {
                return Rect::default();
            };
            back = step.then(back);
            clip = clip.intersect(back.rect(at.clip));
            plane = at.around;
        }
        clip
    }

    /// Returns `rect` of `id` in the window with what every clip around it
    /// leaves of it.
    pub(super) fn shown_rect(&self, id: WidgetId, rect: Rect) -> Rect {
        let mut shown = rect.intersect(self.nodes[id].clip);
        let mut plane = self.plane(id);
        while let Some(at) = self.planes.get(plane) {
            if shown.is_empty() {
                return shown;
            }
            shown = at.out().rect(shown).intersect(at.clip);
            plane = at.around;
        }
        shown
    }

    /// Returns whether every clip around `id` lets `point` of the window
    /// through.
    pub(super) fn clip_holds(&self, id: WidgetId, point: Point) -> bool {
        (self.nodes.get(id)).is_some_and(|node| self.planes.hold(node.plane, node.clip, point))
    }

    /// Opens a plane for each node that waits to be painted and has a transform
    /// or a blur for the first time.
    pub(super) fn open_planes(&mut self) {
        if !self.transforms_mounted {
            return;
        }
        let mut at = 0;
        while let Some(&id) = self.paint_queue.get(at) {
            at += 1;
            let turns = (self.nodes.get(id)).is_some_and(|node| opens(&node.resolved));
            if turns && self.opened(id).is_none() {
                self.open_plane(id);
            }
        }
    }

    fn open_plane(&mut self, id: WidgetId) {
        let node = &self.nodes[id];
        let plane = Plane {
            owner: id,
            around: node.plane,
            clip: node.clip,
            shift: node.paint_shift,
            laid: Laid::FLAT,
        };
        let Some(number) = self.planes.open(plane) else {
            return;
        };
        self.nodes[id].plane = number;
        self.walk_again(id, 0);
    }

    /// Enters `id` in the walk that writes the rectangles, on whose way the
    /// plane that it lies on differs from the one of its parent. Returns the
    /// clip of the node.
    #[inline(never)]
    pub(super) fn enter_plane(&mut self, id: WidgetId, clip: Rect, shift: Shift) -> Rect {
        let around = self.walked_plane;
        let Some(&plane) = self.opened(id) else {
            return clip;
        };
        if (plane.around, plane.clip, plane.shift) != (around, clip, shift) {
            self.queue_subtree_damage(id);
            self.subtree_changed.push(id);
        }
        let number = self.nodes[id].plane;
        if let Some(plane) = self.planes.get_mut(number) {
            (plane.around, plane.clip, plane.shift) = (around, clip, shift);
        }
        self.walked_plane = number;
        if clip.is_empty() { clip } else { OPEN }
    }

    /// Lets the plane of `id` go, which leaves the tree.
    pub(super) fn leave_plane(&mut self, id: WidgetId) {
        if self.opened(id).is_some() {
            let number = self.nodes[id].plane;
            self.planes.free.push(number);
            self.arriving.retain(|one| one.id != id);
        }
    }

    /// Notes where each node that moves with a fade is drawn now.
    #[inline(never)]
    pub(super) fn move_arriving(&mut self, planes: &Planes) {
        for at in 0..self.arriving.len() {
            let one = self.arriving[at];
            self.arriving[at].is_changed = false;
            let way = self.way_in(one.id);
            let mut laid = one.at_rest;
            if way != 1.0 {
                laid.by = laid.by.then(self.step_of_arrival(planes, &one, way));
            }
            let before = planes.turned(self.plane(one.id), one.id);
            if one.is_changed || before != Some(laid) {
                self.turning.push((one.id, laid));
            }
        }
    }

    /// Returns how much of the way in `id` is: that of the nearest node that
    /// fades out with it, or of the nearest one that faded in.
    fn way_in(&self, id: WidgetId) -> f32 {
        let mut nearest = None;
        let mut at = Some(id);
        while let Some(node) = at.and_then(|id| self.nodes.get(id)) {
            if let Some(presence) = node.presence.as_deref() {
                if presence.exiting() {
                    return presence.way();
                }
                nearest = nearest.or(Some(presence.way()));
            }
            at = node.parent;
        }
        nearest.unwrap_or(1.0)
    }

    /// Returns the map of what is left of the way in for `one`, in its paint
    /// coordinates.
    fn step_of_arrival(&self, planes: &Planes, one: &Arriving, way: f32) -> Affine {
        let node = &self.nodes[one.id];
        let hung = self.hung_from(planes, one.id);
        let own = node.resolved.paint.transform_origin();
        let (share, goes_back) = hung.unwrap_or((CENTER, [false; 2]));
        let share = own.unwrap_or(share);
        let mut parts = one.from.parts;
        for (part, rest) in parts.iter_mut().zip(Transform::new().parts) {
            *part = rest + (bounded_or(*part, rest) - rest) * (1.0 - way);
        }
        for (distance, goes_back) in parts.iter_mut().zip(goes_back) {
            if goes_back {
                *distance = -*distance;
            }
        }
        Transform { parts }.around(pivot(node.paint_rect, share))
    }

    /// Returns the point of the popup `id`, as shares of its box, that lies
    /// nearest to what it hangs on, and whether it opened to the left and
    /// upwards. Returns `None` for a node that hangs on nothing.
    fn hung_from(&self, planes: &Planes, id: WidgetId) -> Option<(Point, [bool; 2])> {
        let overlay = self.overlays.iter().find(|overlay| overlay.root == id)?;
        let (node, host) = (&self.nodes[id], self.nodes.get(self.nodes[id].parent?)?);
        let around = match host.plane {
            0 => host.rect,
            plane => planes.to_window(plane).rect(host.rect),
        };
        let (anchor, turns) = overlay.placement.anchor(around)?;
        let middle = |from: f32, to: f32| (from + to) * 0.5;
        let share = |at: f32, from: f32, length: f32| ((at - from) / length).clamp(0.0, 1.0);
        let (rect, x, y) = (
            node.rect,
            middle(anchor.x0, anchor.x1),
            middle(anchor.y0, anchor.y1),
        );
        let at = Point {
            x: share(x, rect.x0, rect.width()),
            y: share(y, rect.y0, rect.height()),
        };
        let goes_back = [
            turns[0] && middle(rect.x0, rect.x1) < x,
            turns[1] && middle(rect.y0, rect.y1) < y,
        ];
        Some((at, goes_back))
    }

    /// Tells what depends on where `id` is drawn that its transform is another
    /// one.
    pub(super) fn has_turned(&mut self, id: WidgetId) {
        self.forget_extent(id);
        self.redrawn(id);
        let mut walk = vec![id];
        while let Some(id) = walk.pop() {
            self.mark_a11y(id, false);
            // A blur in it reaches another length on the planes around it.
            self.forget_extent(id);
            walk.extend_from_slice(&self.nodes[id].children);
        }
        if let Some(focus) = self.focused.filter(|focus| self.is_within(focus.id, id)) {
            self.editor_moved(focus.id);
        }
    }
}

#[cfg(test)]
#[path = "turned_tests.rs"]
mod tests;
