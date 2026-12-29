//! Finds which pixels of a frame are those of the frame before it, moved by a
//! scroll.
//!
//! The copy takes along whatever the old frame showed there. What does not
//! move with the content, and what changed, is therefore drawn again both where
//! it is now and where the copy left its old pixels. A frame in which something
//! is not certain has no moves, and a renderer then draws all of its damage.

use crate::damage::DamageAccumulator;
use crate::geometry::{Corners, PixelRect, Point, Rect};
use crate::paint::{DisplayItem, FrameMoves, PaintOp, PixelMove, Shift};
use crate::style::Edges;
use crate::tree::WidgetId;

/// Whether frames say what a scroll moved. A window on the web draws all of its
/// damage, and one on Android records what it draws and holds no pixels.
pub(crate) const FOUND: bool = cfg!(not(any(target_arch = "wasm32", target_os = "android")));

/// The most scroll containers whose content moves in one frame.
pub(crate) const MOST: usize = 4;

/// The most rectangles that are drawn again, before they are merged.
const MOST_AREAS: usize = 256;

/// How many times smaller than the largest area another one can be and still
/// move. Finding a move goes through the whole list, which the thumb of a
/// scroll bar is not worth.
const WORTH: u64 = 16;

/// A scroll container whose offset changed since the last frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scroll {
    pub(crate) id: WidgetId,
    /// The offset that the last frame showed.
    pub(crate) from: Point,
    /// Whether it changed more than once, so that a change between the two may
    /// lie where neither frame shows it.
    pub(crate) again: bool,
}

/// The size and the scale of what the frame is drawn on.
#[derive(Clone, Copy)]
pub(crate) struct Surface {
    pub(crate) scale: f32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// Where content lies now, and where it lay in the last frame.
#[derive(Clone, Copy, Default)]
struct Place {
    now: Shift,
    before: Shift,
}

#[derive(Clone, Copy)]
struct Clip {
    /// The pixels that it lets something through to.
    outer: PixelRect,
    /// The pixels that it lets everything through to.
    inner: PixelRect,
    /// Whether it leaves the area that moves as it is.
    clear: bool,
}

/// Finds the moves of frames, with buffers that it keeps between them.
#[derive(Default)]
pub(crate) struct Finder {
    scrolls: Vec<Scroll>,
    places: Vec<Place>,
    clips: Vec<Clip>,
    areas: Vec<PixelRect>,
    tiles: DamageAccumulator,
}

/// The area whose content one scroll moves.
#[derive(Clone, Copy)]
struct Moving {
    /// The pixels that only the scroll and what is reported as damage change.
    region: PixelRect,
    /// The part of the region that the copy fills.
    target: PixelRect,
    by: (i32, i32),
}

impl Finder {
    /// Takes the scrolls since the last frame, which leaves `scrolls` empty.
    pub(crate) fn take(&mut self, scrolls: &mut Vec<Scroll>) {
        std::mem::swap(&mut self.scrolls, scrolls);
        scrolls.clear();
    }

    /// Finds what `items` show moved, and puts the copies and what to draw after
    /// them in `moves`. Returns whether there is something, and whether it is
    /// worth it.
    ///
    /// `scopes` are the places in the items where each container starts to
    /// offset its content. `hulls` surround what each scroll moved, before and
    /// after, and `others` are the rest of the damage. Where two of them overlap,
    /// such as rows under the thumb of their scroll bar, only the larger one
    /// moves, and the other counts as damage.
    pub(crate) fn find(
        &mut self,
        items: &[DisplayItem],
        scopes: &[(WidgetId, usize)],
        hulls: &[PixelRect; MOST],
        others: &[PixelRect],
        surface: Surface,
        moves: &mut FrameMoves,
    ) -> bool {
        let FrameMoves { copies, raster, .. } = moves;
        copies.clear();
        raster.clear();
        self.areas.clear();
        self.areas.extend_from_slice(others);
        let mut order: [usize; MOST] = std::array::from_fn(|at| at);
        order.sort_unstable_by_key(|at| std::cmp::Reverse(hulls[*at].area()));
        let least = hulls[order[0]].area() / WORTH;
        let mut moving = [None; MOST];
        let mut moved = 0;
        for (nth, &at) in order.iter().enumerate() {
            let hull = hulls[at];
            let Some(scroll) = self.scrolls.get(at).copied().filter(|_| hull.area() > 0) else {
                continue;
            };
            moved += hull.area();
            let apart =
                |other: &usize| moving[*other].is_none() || hull.intersect(hulls[*other]).is_none();
            if !scroll.again && hull.area() >= least && order[..nth].iter().all(apart) {
                moving[at] = self.start(items, scopes, &scroll, hull, surface);
            }
            if moving[at].is_none() {
                self.areas.push(hull);
            }
        }
        let area = |rects: &[PixelRect]| rects.iter().map(|rect| rect.area()).sum::<u64>();
        if area(&self.areas) * 2 > moved {
            return false;
        }
        let still = self.areas.len();
        for (at, moving) in moving.iter().enumerate() {
            let Some(moving) = moving else {
                continue;
            };
            let (target, (dx, dy)) = (moving.target, moving.by);
            around(hulls[at], target, &mut self.areas);
            for at in 0..still {
                let ghost = shifted(self.areas[at], moving.by, moving);
                self.areas.extend(ghost);
            }
            let scroll = self.scrolls[at];
            if !self.walk(items, scopes, &scroll, moving, surface) {
                return false;
            }
            copies.push(PixelMove {
                source: PixelRect {
                    x: target.x.wrapping_add_signed(-dx),
                    y: target.y.wrapping_add_signed(-dy),
                    ..target
                },
                dx,
                dy,
            });
        }
        if copies.is_empty() {
            return false;
        }
        raster.extend_from_slice(self.tiles.cover(&self.areas, surface.width, surface.height));
        area(raster) * 2 <= moved
    }

    /// Starts a walk through a list, outside of every scope of it.
    fn restart(&mut self, surface: Surface) {
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: surface.width,
            height: surface.height,
        };
        self.places.clear();
        self.places.push(Place::default());
        self.clips.clear();
        self.clips.push(Clip {
            outer: whole,
            inner: whole,
            clear: true,
        });
    }

    /// Follows the offsets of `item`, the one at `index`, as the last frame and
    /// this one have them.
    fn follow(
        &mut self,
        item: &DisplayItem,
        index: usize,
        scopes: &[(WidgetId, usize)],
        scroll: &Scroll,
    ) {
        let mut place = *self.places.last().expect("the outermost place stays");
        match item {
            DisplayItem::PushOffset(offset) => {
                place.now.push_offset(*offset);
                let before = if scopes.contains(&(scroll.id, index)) {
                    Point {
                        x: -scroll.from.x,
                        y: -scroll.from.y,
                    }
                } else {
                    *offset
                };
                place.before.push_offset(before);
                self.places.push(place);
            }
            DisplayItem::PushPlace(at) => {
                place.now.push_place(*at);
                place.before.push_place(*at);
                self.places.push(place);
            }
            DisplayItem::PopOffset | DisplayItem::PopPlace if self.places.len() > 1 => {
                self.places.pop();
            }
            _ => {}
        }
    }

    fn place(&self) -> Place {
        *self.places.last().expect("the outermost place stays")
    }

    fn clip(&self) -> Clip {
        *self.clips.last().expect("the outermost clip stays")
    }

    /// Returns what the scroll moves, or `None` when its content is in a group or a
    /// transform, or does not move by whole pixels. The rows with the corners of a
    /// rounded clip around it do not move.
    fn start(
        &mut self,
        items: &[DisplayItem],
        scopes: &[(WidgetId, usize)],
        scroll: &Scroll,
        hull: PixelRect,
        surface: Surface,
    ) -> Option<Moving> {
        self.restart(surface);
        let first = scopes.iter().find(|(id, _)| *id == scroll.id)?.1;
        let (mut groups, mut turns) = (0, 0);
        for (index, item) in items.iter().enumerate().take(first + 1) {
            match item {
                DisplayItem::PushGroup(_) => groups += 1,
                DisplayItem::PopGroup => groups -= 1,
                DisplayItem::PushTransform(_) => turns += 1,
                DisplayItem::PopTransform => turns -= 1,
                DisplayItem::PushClip(rect) => {
                    self.cut(*rect, 0.0, surface.scale);
                }
                DisplayItem::PushRoundedClip { rect, radii } => {
                    self.cut(*rect, largest(*radii), surface.scale);
                }
                DisplayItem::PopClip => {
                    self.clips.pop();
                }
                _ => self.follow(item, index, scopes, scroll),
            }
        }
        if groups != 0 || turns != 0 {
            return None;
        }
        let region = hull.intersect(self.clip().inner)?;
        let place = self.place();
        let by = place.whole_step(surface.scale)?;
        let whole = Moving {
            region,
            target: region,
            by,
        };
        let target = shifted(region, by, &whole)?;
        Some(Moving { target, ..whole })
    }

    /// Starts a clip to `rect` without the rows of its corners, which are `round`.
    fn cut(&mut self, rect: Rect, round: f32, scale: f32) {
        let edges = physical(self.place().now, rect, scale);
        let edges = Rect::new(
            edges.x0,
            edges.y0 + round * scale,
            edges.x1,
            edges.y1 - round * scale,
        );
        let mut clip = self.clip();
        clip.inner = inside(edges).intersect(clip.inner).unwrap_or_default();
        self.clips.push(clip);
    }

    /// Adds to the areas what the copy of `moving` gets wrong, or returns
    /// `false` when that is too much to follow.
    fn walk(
        &mut self,
        items: &[DisplayItem],
        scopes: &[(WidgetId, usize)],
        scroll: &Scroll,
        moving: &Moving,
        surface: Surface,
    ) -> bool {
        self.restart(surface);
        let start = self.areas.len();
        let mut groups = 0;
        let mut near = self.place().near(moving.region, surface.scale);
        let mut next = 0;
        while let Some(item) = items.get(next) {
            let index = next;
            next += 1;
            let place = self.place();
            match item {
                DisplayItem::Op(op) => {
                    let bounds = op.bounds();
                    if bounds.x1 < near.x0
                        || bounds.x0 > near.x1
                        || bounds.y1 < near.y0
                        || bounds.y0 > near.y1
                    {
                        continue;
                    }
                    let steps = place.now != place.before;
                    let shown = |shift: Shift| {
                        PixelRect::from_logical(
                            shift.rect(bounds),
                            surface.scale,
                            surface.width,
                            surface.height,
                        )
                        .unwrap_or_default()
                    };
                    let clip = self.clip();
                    if !steps {
                        let area = shown(place.now).intersect(clip.outer);
                        let Some(area) =
                            area.filter(|area| area.intersect(moving.region).is_some())
                        else {
                            continue;
                        };
                        if clip.clear && is_even(op, place.now, moving.region, surface.scale) {
                            if hides(op) && groups == 0 {
                                self.areas.truncate(start);
                            }
                            continue;
                        }
                        self.mark(area, area, moving);
                    } else {
                        let (now, before) = (shown(place.now), shown(place.before));
                        let near = |area: PixelRect| area.intersect(moving.region).is_some();
                        if (near(now) || near(before))
                            && !moves_whole(op, place, moving.by, surface.scale)
                            && ![place.now, place.before]
                                .iter()
                                .all(|shift| is_even(op, *shift, moving.region, surface.scale))
                        {
                            self.mark(now, before, moving);
                        }
                    }
                }
                DisplayItem::PushClip(rect) => {
                    self.push_clip(*rect, Corners::ZERO, moving, surface);
                }
                DisplayItem::PushRoundedClip { rect, radii } => {
                    self.push_clip(*rect, *radii, moving, surface);
                }
                DisplayItem::PopClip if self.clips.len() > 1 => {
                    self.clips.pop();
                }
                DisplayItem::PushGroup(_) => groups += 1,
                DisplayItem::PopGroup => groups -= 1,
                DisplayItem::PushTransform(map) => {
                    let (inside, end) = turned(&items[next..]);
                    next += end;
                    let bounds = map.rect(inside);
                    let shown = |shift: Shift| {
                        PixelRect::from_logical(
                            shift.rect(bounds),
                            surface.scale,
                            surface.width,
                            surface.height,
                        )
                        .and_then(|area| area.intersect(self.clip().outer))
                        .unwrap_or_default()
                    };
                    self.mark(shown(place.now), shown(place.before), moving);
                }
                _ => {
                    self.follow(item, index, scopes, scroll);
                    near = self.place().near(moving.region, surface.scale);
                }
            }
            if self.areas.len() > MOST_AREAS {
                return false;
            }
        }
        true
    }

    /// Notes that what covers `now` in this frame covered `before` in the last
    /// one, and that the copy does not show it as it is.
    fn mark(&mut self, now: PixelRect, before: PixelRect, moving: &Moving) {
        self.areas.extend(now.intersect(moving.target));
        self.areas.extend(shifted(before, moving.by, moving));
    }

    fn push_clip(&mut self, rect: Rect, radii: Corners, moving: &Moving, surface: Surface) {
        let place = self.place();
        let mut clip = self.clip();
        let area = |shift: Shift| {
            PixelRect::from_logical(
                shift.rect(rect),
                surface.scale,
                surface.width,
                surface.height,
            )
            .unwrap_or_default()
        };
        let scale = surface.scale;
        let now = area(place.now);
        if place.now != place.before {
            let moves = edges_move(rect, radii, Edges::all(0.0), place, moving.by, scale);
            let even = [place.now, place.before].iter().all(|shift| {
                let edges = physical(*shift, rect, scale);
                is_inside(edges, radii, moving.region, scale)
            });
            if !moves && !even {
                self.mark(now, area(place.before), moving);
            }
        }
        let edges = physical(place.now, rect, scale);
        clip.outer = clip.outer.intersect(now).unwrap_or_default();
        clip.clear &= is_inside(edges, radii, moving.region, scale);
        self.clips.push(clip);
    }
}

impl Place {
    /// Returns where something has to be, in the coordinates of its content, to
    /// reach `region`. It is a little larger than that, by more than what the
    /// old pixels of something can stick out once they moved along.
    fn near(&self, region: PixelRect, scale: f32) -> Rect {
        let at = self.now.point(Point::default());
        let room = |at: f32| 2.0 / scale + at.abs() * 1e-6;
        Rect::new(
            region.x as f32 / scale - at.x - room(at.x),
            region.y as f32 / scale - at.y - room(at.y),
            (region.x + region.width) as f32 / scale - at.x + room(at.x),
            (region.y + region.height) as f32 / scale - at.y + room(at.y),
        )
    }

    /// Returns by how many whole pixels the place moved, or `None` when it did
    /// not move, or not by a whole number of them.
    fn whole_step(&self, scale: f32) -> Option<(i32, i32)> {
        let now = self.now.pixels(Point::default(), scale);
        let before = self.before.pixels(Point::default(), scale);
        let [x, y] = [now[0] - before[0], now[1] - before[1]];
        let whole = |step: f64| step.fract() == 0.0 && step.abs() < f64::from(1 << 20);
        (whole(x) && whole(y) && (x, y) != (0.0, 0.0)).then_some((x as i32, y as i32))
    }
}

/// Returns a rectangle around what `items` draw up to the end of the transform
/// they are in, in the coordinates inside of it, and how many items that is. It
/// takes clips for as large as what they hold.
fn turned(items: &[DisplayItem]) -> (Rect, usize) {
    let mut shift = Shift::default();
    let mut shifts = Vec::new();
    let mut bounds = Rect::default();
    let mut next = 0;
    while let Some(item) = items.get(next) {
        next += 1;
        match item {
            DisplayItem::Op(op) => bounds = bounds.union(shift.rect(op.bounds())),
            DisplayItem::PushOffset(by) => {
                shifts.push(shift);
                shift.push_offset(*by);
            }
            DisplayItem::PushPlace(by) => {
                shifts.push(shift);
                shift.push_place(*by);
            }
            DisplayItem::PopOffset | DisplayItem::PopPlace => {
                shift = shifts.pop().unwrap_or(shift);
            }
            DisplayItem::PushTransform(map) => {
                let (inside, end) = turned(&items[next..]);
                next += end;
                bounds = bounds.union(shift.rect(map.rect(inside)));
            }
            DisplayItem::PopTransform => break,
            _ => {}
        }
    }
    (bounds, next)
}

/// Returns the pixels of the target that a copy by `by` fills from `rect`.
fn shifted(rect: PixelRect, by: (i32, i32), moving: &Moving) -> Option<PixelRect> {
    let along = |start: u32, length: u32, by: i32| {
        let start = i64::from(start) + i64::from(by);
        let end = (start + i64::from(length)).max(0);
        let start = start.max(0);
        (start as u32, (end - start) as u32)
    };
    let rect = rect.intersect(moving.region)?;
    let (x, width) = along(rect.x, rect.width, by.0);
    let (y, height) = along(rect.y, rect.height, by.1);
    let moved = PixelRect {
        x,
        y,
        width,
        height,
    };
    moved.intersect(moving.target)
}

/// Adds the parts of `rect` around `hole`, which lies in it.
fn around(rect: PixelRect, hole: PixelRect, parts: &mut Vec<PixelRect>) {
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    let (hole_right, hole_bottom) = (hole.x + hole.width, hole.y + hole.height);
    let part = |x0: u32, y0: u32, x1: u32, y1: u32| PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    };
    let all = [
        part(rect.x, rect.y, right, hole.y),
        part(rect.x, hole_bottom, right, bottom),
        part(rect.x, hole.y, hole.x, hole_bottom),
        part(hole_right, hole.y, right, hole_bottom),
    ];
    parts.extend(all.into_iter().filter(|part| part.area() > 0));
}

/// Returns the edges of `rect` in physical pixels, as a renderer finds them.
fn physical(shift: Shift, rect: Rect, scale: f32) -> Rect {
    let rect = shift.rect(rect);
    Rect::new(
        rect.x0 * scale,
        rect.y0 * scale,
        rect.x1 * scale,
        rect.y1 * scale,
    )
}

/// Returns the pixels that lie whole inside of `edges`.
fn inside(edges: Rect) -> PixelRect {
    let (x0, y0) = (edges.x0.ceil().max(0.0), edges.y0.ceil().max(0.0));
    let (x1, y1) = (edges.x1.floor(), edges.y1.floor());
    PixelRect {
        x: x0 as u32,
        y: y0 as u32,
        width: (x1 - x0).max(0.0) as u32,
        height: (y1 - y0).max(0.0) as u32,
    }
}

/// Returns the largest radius of a corner.
fn largest(radii: Corners) -> f32 {
    let Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    } = radii;
    top_left
        .max(top_right)
        .max(bottom_right)
        .max(bottom_left)
        .max(0.0)
}

/// Returns whether `region` lies inside the shape with these edges, away from
/// its corners.
fn is_inside(edges: Rect, radii: Corners, region: PixelRect, scale: f32) -> bool {
    let radius = largest(radii) * scale;
    let holds = |across: f32, down: f32| {
        let edges = Rect::new(
            edges.x0 + across,
            edges.y0 + down,
            edges.x1 - across,
            edges.y1 - down,
        );
        inside(edges).contains_rect(region)
    };
    holds(radius, 0.0) || holds(0.0, radius)
}

/// Returns whether `op` gives every pixel of `region` the same change.
fn is_even(op: &PaintOp, shift: Shift, region: PixelRect, scale: f32) -> bool {
    let within = |rect: &Rect, radius: Corners, widths: Edges<f32>| {
        let edges = physical(shift, *rect, scale);
        let wide = |width: f32| if width > 0.0 { width * scale } else { 0.0 };
        let edges = Rect::new(
            edges.x0 + wide(widths.left),
            edges.y0 + wide(widths.top),
            edges.x1 - wide(widths.right),
            edges.y1 - wide(widths.bottom),
        );
        let least = widths
            .left
            .min(widths.right)
            .min(widths.top)
            .min(widths.bottom);
        let round = Corners::all((largest(radius) - least.max(0.0)).max(0.0));
        is_inside(edges, round, region, scale)
    };
    match op {
        PaintOp::FillRect { brush, .. }
        | PaintOp::StrokeRect { brush, .. }
        | PaintOp::StrokeSides { brush, .. }
            if brush.color().is_none() =>
        {
            false
        }
        PaintOp::FillRect { rect, radius, .. } => within(rect, *radius, Edges::all(0.0)),
        PaintOp::StrokeRect {
            rect,
            radius,
            width,
            ..
        } => within(rect, *radius, Edges::all(*width)),
        PaintOp::StrokeSides {
            rect,
            radius,
            widths,
            ..
        } => within(rect, *radius, *widths),
        _ => false,
    }
}

/// Returns whether nothing before `op` shows through it.
fn hides(op: &PaintOp) -> bool {
    matches!(op, PaintOp::FillRect { brush, .. } if brush.is_opaque())
}

/// Returns whether a renderer gives `op` the same pixels at both ends of a step
/// `by` whole pixels.
fn moves_whole(op: &PaintOp, place: Place, by: (i32, i32), scale: f32) -> bool {
    let shape = |rect: &Rect, radii: Corners, widths: Edges<f32>| {
        edges_move(*rect, radii, widths, place, by, scale)
    };
    match op {
        PaintOp::FillRect { brush, .. }
        | PaintOp::StrokeRect { brush, .. }
        | PaintOp::StrokeSides { brush, .. }
        | PaintOp::Glyphs { brush, .. }
            if brush.color().is_none() && !shades_move(place, scale) =>
        {
            false
        }
        PaintOp::FillRect { rect, radius, .. } | PaintOp::Image { rect, radius, .. } => {
            shape(rect, *radius, Edges::all(0.0))
        }
        PaintOp::StrokeRect {
            rect,
            radius,
            width,
            ..
        } => shape(rect, *radius, Edges::all(*width)),
        PaintOp::StrokeSides {
            rect,
            radius,
            widths,
            ..
        } => shape(rect, *radius, *widths),
        PaintOp::Glyphs { .. } => {
            let now = physical(place.now, op.bounds(), scale);
            let before = physical(place.before, op.bounds(), scale);
            let same = |now: f32, before: f32, by: i32| {
                f64::from(now) == f64::from(before) + f64::from(by)
            };
            place.whole_step(scale) == Some(by)
                && same(now.x0.floor(), before.x0.floor(), by.0)
                && same(now.y0.floor(), before.y0.floor(), by.1)
                && same(now.x1.ceil(), before.x1.ceil(), by.0)
                && same(now.y1.ceil(), before.y1.ceil(), by.1)
        }
        _ => false,
    }
}

/// Returns whether a gradient gives a pixel the same color at both ends of a
/// step.
///
/// A renderer takes the place of the pixel in the coordinates of the operation.
/// With a scale that is a power of two and places in steps of 1/256 of a pixel,
/// that is exact, so it is the same at both ends.
fn shades_move(place: Place, scale: f32) -> bool {
    let exact = |shift: Shift| {
        let at = shift.point(Point::default());
        let [x, y] = [at.x * scale, at.y * scale];
        [x, y]
            .iter()
            .all(|at| (at * 256.0).fract() == 0.0 && at.abs() < 65_536.0)
    };
    scale.log2().fract() == 0.0 && exact(place.now) && exact(place.before)
}

/// Returns whether a shape keeps its coverage over a step `by` whole pixels.
///
/// All its lengths have to be steps of 1/256 of a pixel and not too far away.
/// Then every sum and difference that a renderer takes of them is exact, so it
/// comes out the same at both ends.
fn edges_move(
    rect: Rect,
    radii: Corners,
    widths: Edges<f32>,
    place: Place,
    by: (i32, i32),
    scale: f32,
) -> bool {
    let (now, before) = (
        physical(place.now, rect, scale),
        physical(place.before, rect, scale),
    );
    let exact = |length: f32| (length * 256.0).fract() == 0.0 && length.abs() < 65_536.0;
    let same = |now: f32, before: f32, by: i32| {
        exact(now) && exact(before) && f64::from(now) == f64::from(before) + f64::from(by)
    };
    let lengths = [
        radii.top_left,
        radii.top_right,
        radii.bottom_right,
        radii.bottom_left,
        widths.top,
        widths.right,
        widths.bottom,
        widths.left,
    ];
    same(now.x0, before.x0, by.0)
        && same(now.y0, before.y0, by.1)
        && same(now.x1, before.x1, by.0)
        && same(now.y1, before.y1, by.1)
        && lengths.into_iter().all(|length| exact(length * scale))
}
