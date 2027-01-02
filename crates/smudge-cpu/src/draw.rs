//! Drawing display items into the surface.
//!
//! Every pixel's coverage is computed from its own absolute position and the
//! shape that covers it, never from the area being drawn. Drawing any part of
//! the surface on its own therefore produces exactly the bytes a full repaint
//! would, however the damage is split. Glyphs meet the same rule through their
//! masks, which are rasterized whole and depend on nothing but the glyph, its
//! size and its subpixel phase.

use std::ops::Range;
use std::sync::Arc;

use smudge_core::brush::Brush;
use smudge_core::filter::{Part, Scope};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayItem, ExternalTable, GlyphRun, PaintOp, Shift};
use smudge_core::path::{FillRule, LineCap, LineJoin, Path, PathPaint, Segment, Stroke};
use smudge_core::style::Edges;
use smudge_core::transform::Affine;

use crate::glyph_cache::{GlyphCache, MAX_GLYPH_SIZE, MaskKey, Pixels};
use crate::gradients::{PlacedShade, Shade};
use crate::inset::InsetShape;
use crate::paths::{PathKey, PathScratch, Source};
use crate::renderer::ShownGlow;
use crate::turned::{Turn, TurnedShape};

#[path = "coverage.rs"]
pub(crate) mod coverage;

use coverage::Curves;

/// The largest glyph position, in physical pixels from the surface origin,
/// that is placed at all.
///
/// It only keeps the integer placement of a glyph from overflowing. Ordinary
/// fonts keep their bearings within a few tens of thousands of pixels, so no
/// glyph they shape onto a surface comes near it. Culling by distance is left
/// to the clip, because a crafted font's bearing has no useful bound.
const PLACEMENT_LIMIT: f32 = 1.0e9;

/// The surface a display list walk converts logical coordinates against.
#[derive(Copy, Clone)]
pub(crate) struct Surface {
    /// Physical pixels per logical pixel.
    pub(crate) scale: f32,
    /// The surface width in physical pixels.
    pub(crate) width: u32,
    /// The surface height in physical pixels.
    pub(crate) height: u32,
}

/// What a walk of a display list hands its caller, in paint order.
pub(crate) enum Walked<'a> {
    /// A drawable operation.
    Op {
        /// The index of the operation's item in the display list.
        index: usize,
        /// The operation.
        op: &'a PaintOp,
        /// The physical pixels the operation can change.
        area: PixelRect,
        /// The logical offset the operation is drawn at.
        offset: Shift,
    },
    /// The transform that the operations from here on are drawn under, or `None`
    /// when they are upright.
    Turn(Option<Turn>),
    /// A picture that was filtered before, and the pixels of it that show.
    Picture {
        /// Its scope in the display list.
        scope: usize,
        area: PixelRect,
    },
    /// The start of a clip under a transform, whose every pixel needs coverage,
    /// until the matching [`Walked::Close`].
    Cut(TurnedShape),
    /// The start of a group drawn at this opacity.
    Open(f32),
    /// The start of a clip whose partly covered pixels need coverage, whose
    /// rectangle already clips every area handed over until the matching
    /// [`Walked::Close`].
    Coverage(CoverageClip),
    /// The end of the group the last unclosed [`Walked::Open`] started, or
    /// of the coverage clip the last unclosed [`Walked::Coverage`] started.
    Close,
}

/// Walks `items` in paint order under `root`, calling `on_item` for every
/// drawable operation with the physical pixels it can change and the logical
/// offset the operation is drawn at, and for the start and the end of every
/// group.
///
/// `root` is the rectangle the walk repaints, usually a damage rectangle or
/// the whole surface: every area handed over lies inside it. Each operation's
/// area is its [`PaintOp::bounds`] in physical pixels, intersected with every
/// clip around it and clamped to the surface, so an operation outside `root`,
/// outside the surface, or under an empty clip draws nothing and is never
/// handed over. A clip whose logical rectangle has no area is empty, even
/// where rounding its edges outward would cover pixels. An offset scope moves
/// the operations and the clips it wraps, and the offsets it sits inside
/// stack up. The walk visits clips, offsets and operations once, in list
/// order, so a caller pays one bounds conversion per operation however many
/// rectangles it repaints.
///
/// A clip whose pixels need coverage, a rounded one or one whose edge falls
/// inside a pixel, clips areas to its rectangle like any clip, and its start
/// and its end are handed over too, so the caller can apply the coverage.
pub(crate) fn walk<'a>(
    mut on_item: impl FnMut(Walked<'a>),
    clips: &mut Vec<(Option<PixelRect>, bool)>,
    offsets: &mut Vec<Shift>,
    items: &'a [DisplayItem],
    surface: Surface,
    root: PixelRect,
    from: From<'_>,
) {
    clips.clear();
    clips.push((Some(root), false));
    offsets.clear();
    // The clip that operations see, always the top of `clips`, and the offset
    // operations and clips are translated by, the sum of the open scopes.
    let mut current = Some(root);
    let mut offset = from.offset;
    let mut turns = Turns {
        now: from.turn,
        around: Vec::new(),
    };
    let mut near = match &turns.now {
        None => reach(current, offset, surface.scale),
        Some(turn) => turn.near(current, offset),
    };
    let mut cut;
    if turns.now.is_some() {
        on_item(Walked::Turn(turns.now));
    }
    let mut rest = items.iter().enumerate();
    while let Some((index, item)) = rest.next() {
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
                let area = match &turns.now {
                    None => PixelRect::from_logical(
                        offset.rect(bounds),
                        surface.scale,
                        surface.width,
                        surface.height,
                    ),
                    Some(turn) => turn.area(offset.rect(bounds), surface.width, surface.height),
                };
                if let Some(clip) = current
                    && let Some(area) = area.and_then(|area| area.intersect(clip))
                {
                    on_item(Walked::Op {
                        index,
                        op,
                        area,
                        offset,
                    });
                }
            }
            DisplayItem::PushClip(_) | DisplayItem::PushRoundedClip { .. }
                if turns.now.is_some() =>
            {
                (current, cut) = turns.push_clip(item, offset, surface, clips);
                if let Some(cut) = cut {
                    on_item(Walked::Cut(cut));
                }
            }
            DisplayItem::PushClip(rect) => {
                current = push_clip(
                    &mut on_item,
                    current,
                    *rect,
                    Corners::ZERO,
                    offset,
                    surface,
                    clips,
                );
            }
            DisplayItem::PushRoundedClip { rect, radii } => {
                current = push_clip(&mut on_item, current, *rect, *radii, offset, surface, clips);
            }
            DisplayItem::PopClip => {
                // The root clip stays, so a list with more pops than pushes
                // keeps `root` as the clip.
                if clips.len() > 1 {
                    if clips.pop().is_some_and(|(_, covered)| covered) {
                        on_item(Walked::Close);
                    }
                    current = clips.last().and_then(|(clip, _)| *clip);
                }
            }
            DisplayItem::PushOffset(delta) => {
                offsets.push(offset);
                offset.push_offset(*delta);
            }
            DisplayItem::PushPlace(place) => {
                offsets.push(offset);
                offset.push_place(*place);
            }
            DisplayItem::PopOffset | DisplayItem::PopPlace => {
                // An unbalanced list keeps the offset it has, as with clips.
                offset = offsets.pop().unwrap_or(offset);
            }
            DisplayItem::PushGroup(opacity) => on_item(Walked::Open(*opacity)),
            DisplayItem::PopGroup => on_item(Walked::Close),
            DisplayItem::PushTransform(map) => {
                if turns.push(*map, &mut offset, surface, clips) {
                    on_item(Walked::Turn(turns.now));
                }
                current = clips.last().and_then(|(clip, _)| *clip);
            }
            DisplayItem::PopTransform => {
                if turns.pop(&mut offset, clips) {
                    on_item(Walked::Turn(turns.now));
                }
                current = clips.last().and_then(|(clip, _)| *clip);
            }
            DisplayItem::PushFilter(_) | DisplayItem::Backdrop(_) => {
                if let Some((scope, area, count)) = from.picture(index) {
                    if let Some(area) = area.zip(current).and_then(|(area, by)| area.intersect(by))
                    {
                        on_item(Walked::Picture { scope, area });
                    }
                    if count > 0 {
                        rest.nth(count - 1);
                    }
                }
            }
            // An item added after this renderer draws nothing here.
            _ => {}
        }
        if !matches!(item, DisplayItem::Op(_)) {
            near = match &turns.now {
                None => reach(current, offset, surface.scale),
                Some(turn) => turn.near(current, offset),
            };
        }
    }
}

/// Where the walk through a list or a part of it starts, and what was made
/// before for it.
#[derive(Copy, Clone, Default)]
pub(crate) struct From<'a> {
    /// The place of the first item in the whole list.
    pub(crate) first: usize,
    /// The offset that the items start at.
    pub(crate) offset: Shift,
    /// The transform that they start under.
    pub(crate) turn: Option<Turn>,
    /// The parts of the list that are filtered, and what is known of each.
    pub(crate) scopes: &'a [Scope],
    pub(crate) parts: &'a [Part],
    /// How many pixels lie between the corner of the surface and that of the
    /// rectangles of the parts, on both axes.
    pub(crate) margin: u32,
}

impl From<'_> {
    /// Returns the scope that the item at `index` of the walk opens, the pixels of
    /// its picture that are there, and how many items belong to it.
    #[cold]
    #[inline(never)]
    fn picture(&self, index: usize) -> Option<(usize, Option<PixelRect>, usize)> {
        let start = self.first + index;
        let at = self.scopes.iter().position(|scope| scope.start == start)?;
        let output = self.parts[at].output;
        let area = (output.width > 0).then(|| PixelRect {
            x: output.x.saturating_sub(self.margin),
            y: output.y.saturating_sub(self.margin),
            ..output
        });
        Some((at, area, self.scopes[at].items.end - start))
    }
}

/// Returns where an operation has to be, before `offset`, to reach the pixels of
/// `clip`. It is a little larger than that.
fn reach(clip: Option<PixelRect>, offset: Shift, scale: f32) -> Rect {
    let clip = clip.unwrap_or_default();
    let at = offset.point(Point::default());
    let room = |at: f32| 2.0 / scale + at.abs() * 1e-6;
    Rect::new(
        clip.x as f32 / scale - at.x - room(at.x),
        clip.y as f32 / scale - at.y - room(at.y),
        (clip.x + clip.width) as f32 / scale - at.x + room(at.x),
        (clip.y + clip.height) as f32 / scale - at.y + room(at.y),
    )
}

/// Returns the pixels a clip to the logical `rect`, moved by `offset`, lets
/// through inside the `outer` clip, together with the pixels of the whole
/// rectangle on the surface, or `None` when it lets nothing through.
///
/// A clip without area lets nothing through, even where its edges would
/// round outward to a column or row of pixels.
fn clip_area(
    outer: Option<PixelRect>,
    rect: Rect,
    offset: Shift,
    surface: Surface,
) -> Option<(PixelRect, PixelRect)> {
    let outer = outer.filter(|_| !rect.is_empty())?;
    let whole = PixelRect::from_logical(
        offset.rect(rect),
        surface.scale,
        surface.width,
        surface.height,
    )?;
    Some((whole.intersect(outer)?, whole))
}

/// Pushes a clip of `rect` onto `clips`, handing over the coverage clip it
/// becomes when any pixel it reaches is partly covered, and returns the
/// pixels operations inside it can change.
fn push_clip<'a>(
    mut on_item: impl FnMut(Walked<'a>),
    outer: Option<PixelRect>,
    rect: Rect,
    radii: Corners,
    offset: Shift,
    surface: Surface,
    clips: &mut Vec<(Option<PixelRect>, bool)>,
) -> Option<PixelRect> {
    let mut covered = false;
    let inner = clip_area(outer, rect, offset, surface).map(|(inner, whole)| {
        if let Some(clip) = CoverageClip::new(offset.rect(rect), radii, surface, whole, inner) {
            covered = true;
            on_item(Walked::Coverage(clip));
        }
        inner
    });
    clips.push((inner, covered));
    inner
}

/// The transforms that are open while a list is walked.
#[derive(Default)]
struct Turns {
    /// The transform that operations are drawn under, or `None` when they are
    /// upright.
    now: Option<Turn>,
    /// What was open around each transform.
    around: Vec<(Option<Turn>, Shift)>,
}

impl Turns {
    /// Opens a transform and the clip that goes with it, and returns whether
    /// operations are drawn under another one from here on. One that only moves
    /// goes into `offset`, and one that flattens what it holds closes the clip.
    #[cold]
    #[inline(never)]
    fn push(
        &mut self,
        map: Affine,
        offset: &mut Shift,
        surface: Surface,
        clips: &mut Vec<(Option<PixelRect>, bool)>,
    ) -> bool {
        self.around.push((self.now, *offset));
        let mut clip = clips.last().and_then(|(clip, _)| *clip);
        let moved = map.moved();
        if let Some(by) = moved {
            offset.push_place(by);
        } else {
            let to_surface = (self.now).map_or(Affine::scaling(surface.scale), |turn| turn.map);
            let at = Affine::translation(offset.point(Point::default()));
            self.now = Turn::new(map.then(at).then(to_surface));
            clip = clip.filter(|_| self.now.is_some());
            *offset = Shift::default();
        }
        clips.push((clip, false));
        moved.is_none()
    }

    /// Closes a transform and its clip, and returns whether one was open.
    #[cold]
    #[inline(never)]
    fn pop(&mut self, offset: &mut Shift, clips: &mut Vec<(Option<PixelRect>, bool)>) -> bool {
        let Some(around) = self.around.pop() else {
            return false;
        };
        (self.now, *offset) = around;
        if clips.len() > 1 {
            clips.pop();
        }
        true
    }

    /// Pushes the clip of `item` onto `clips`, and returns the pixels operations
    /// inside it can change and its shape when there are any.
    #[cold]
    #[inline(never)]
    fn push_clip(
        &self,
        item: &DisplayItem,
        offset: Shift,
        surface: Surface,
        clips: &mut Vec<(Option<PixelRect>, bool)>,
    ) -> (Option<PixelRect>, Option<TurnedShape>) {
        let (rect, radii) = match item {
            DisplayItem::PushRoundedClip { rect, radii } => (*rect, *radii),
            DisplayItem::PushClip(rect) => (*rect, Corners::ZERO),
            _ => (Rect::default(), Corners::ZERO),
        };
        let outer = clips.last().and_then(|(clip, _)| *clip);
        let cut = self.now.as_ref().and_then(|turn| {
            let rect = offset.rect(rect);
            let area = turn.area(rect, surface.width, surface.height)?;
            Some((
                area.intersect(outer?)?,
                TurnedShape::new(rect, radii, turn)?,
            ))
        });
        let (inner, cut) = cut.unzip();
        clips.push((inner, cut.is_some()));
        (inner, cut)
    }
}

/// The most bands a coverage clip has: the boundaries of its four corner
/// boxes and of its first and last partly covered rows split its rows into
/// at most seven.
const MAX_BANDS: usize = 7;

/// Rows of a coverage clip that share the columns covered at their sides.
#[derive(Copy, Clone, Default)]
struct Band {
    /// The first row.
    top: u32,
    /// The row after the last.
    bottom: u32,
    /// The column after the last one a left corner box covers, which is the
    /// clip's left column when no left corner reaches these rows.
    left: u32,
    /// The first column a right corner box covers, which is the column after
    /// the clip when no right corner reaches these rows.
    right: u32,
}

impl Band {
    /// Returns the pixels of the band between its corner boxes, or `None`
    /// when the corners cover it.
    fn middle(&self) -> Option<PixelRect> {
        (self.left < self.right).then(|| PixelRect {
            x: self.left,
            y: self.top,
            width: self.right - self.left,
            height: self.bottom - self.top,
        })
    }
}

/// A clip as the raster walk cuts it.
///
/// The clip's rectangle clips like any other clip, with whole-pixel edges
/// and the damage that follows from them. The pixels a corner's curve passes
/// through, and the pixels a straight edge passes only partly through, need
/// the clip shape's coverage, so the clip keeps its rows as bands, each with
/// the columns needing coverage at its sides, and a row that the clip's top
/// or bottom edge passes through keeps no interior columns at all.
#[derive(Copy, Clone)]
pub(crate) struct CoverageClip {
    /// The clip rectangle in physical pixels.
    shape: Shape,
    /// The bands, top to bottom, which cover every row of the clip's pixels.
    bands: [Band; MAX_BANDS],
    /// The number of bands in use.
    count: usize,
    /// The left column of the clip's pixels.
    left: u32,
    /// The column after the clip's pixels.
    right: u32,
}

impl CoverageClip {
    /// Cuts the clip to the logical `rect` with corners `radii`, whose pixels
    /// on the surface are `whole` and whose pixels an operation can change
    /// are `visible`, into bands.
    ///
    /// Returns `None` when every pixel of `visible` lies wholly inside or
    /// wholly outside the clip, which holds when its edges fall on pixel
    /// boundaries inside `visible` and no corner is rounded.
    fn new(
        rect: Rect,
        radii: Corners,
        surface: Surface,
        whole: PixelRect,
        visible: PixelRect,
    ) -> Option<CoverageClip> {
        let shape = Shape::new(rect, radii, surface.scale)?;
        let (left, top) = (whole.x, whole.y);
        let (right, bottom) = (whole.x + whole.width, whole.y + whole.height);
        let column = |x: f32| x.clamp(left as f32, right as f32) as u32;
        let row = |y: f32| y.clamp(top as f32, bottom as f32) as u32;
        let (radius, vertical) = (shape.radius, shape.vertical);
        let corner =
            |horizontal: f32, x: f32, y: f32| (horizontal > 0.0).then(|| (column(x), row(y)));
        let top_left = corner(
            radius.top_left,
            (shape.x0 + radius.top_left).ceil(),
            (shape.y0 + vertical.top_left).ceil(),
        );
        let top_right = corner(
            radius.top_right,
            (shape.x1 - radius.top_right).floor(),
            (shape.y0 + vertical.top_right).ceil(),
        );
        let bottom_right = corner(
            radius.bottom_right,
            (shape.x1 - radius.bottom_right).floor(),
            (shape.y1 - vertical.bottom_right).floor(),
        );
        let bottom_left = corner(
            radius.bottom_left,
            (shape.x0 + radius.bottom_left).ceil(),
            (shape.y1 - vertical.bottom_left).floor(),
        );
        let head = (shape.y0 > 0.0 && shape.y0.fract() != 0.0 && top == visible.y).then_some(top);
        let tail = (shape.y1 < surface.height as f32
            && shape.y1.fract() != 0.0
            && bottom == visible.y + visible.height)
            .then_some(bottom - 1);
        let lead = (shape.x0 > 0.0 && shape.x0.fract() != 0.0 && left == visible.x).then_some(left);
        let lag = (shape.x1 < surface.width as f32
            && shape.x1.fract() != 0.0
            && right == visible.x + visible.width)
            .then_some(right - 1);
        if top_left.is_none()
            && top_right.is_none()
            && bottom_right.is_none()
            && bottom_left.is_none()
            && head.is_none()
            && tail.is_none()
            && lead.is_none()
            && lag.is_none()
        {
            return None;
        }
        let mut edges = [
            top,
            bottom,
            top_left.map_or(top, |corner| corner.1),
            top_right.map_or(top, |corner| corner.1),
            bottom_right.map_or(bottom, |corner| corner.1),
            bottom_left.map_or(bottom, |corner| corner.1),
            head.map_or(bottom, |row| row + 1),
            tail.unwrap_or(bottom),
        ];
        edges.sort_unstable();
        let mut clip = CoverageClip {
            shape,
            bands: [Band::default(); MAX_BANDS],
            count: 0,
            left,
            right,
        };
        for pair in edges.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            if start == end {
                continue;
            }
            let mut band = Band {
                top: start,
                bottom: end,
                left,
                right,
            };
            if let Some((x, y)) = top_left
                && end <= y
            {
                band.left = band.left.max(x);
            }
            if let Some((x, y)) = bottom_left
                && start >= y
            {
                band.left = band.left.max(x);
            }
            if let Some((x, y)) = top_right
                && end <= y
            {
                band.right = band.right.min(x);
            }
            if let Some((x, y)) = bottom_right
                && start >= y
            {
                band.right = band.right.min(x);
            }
            if let Some(lead) = lead {
                band.left = band.left.max(lead + 1);
            }
            if let Some(lag) = lag {
                band.right = band.right.min(lag);
            }
            if head.is_some_and(|row| band.top == row && band.bottom == row + 1)
                || tail.is_some_and(|row| band.top == row && band.bottom == row + 1)
                || band.left > band.right
            {
                band.left = right;
                band.right = right;
            }
            clip.bands[clip.count] = band;
            clip.count += 1;
        }
        Some(clip)
    }

    /// Returns the bands in use.
    fn bands(&self) -> &[Band] {
        &self.bands[..self.count]
    }
}

/// One operation of a [`RasterPlan`].
#[derive(Copy, Clone)]
pub(crate) struct PlannedOp {
    /// The index of the operation's [`DisplayItem::Op`] in the display list.
    pub(crate) index: usize,
    /// The physical pixels the operation can change, already intersected with
    /// every clip around it and clamped to the surface.
    pub(crate) area: PixelRect,
    /// The logical offset the operation's geometry is drawn at, the sum of
    /// the offset scopes around it.
    pub(crate) offset: Shift,
}

/// One step of a [`RasterPlan`].
#[derive(Copy, Clone)]
pub(crate) enum Step {
    /// A drawable operation.
    Op(PlannedOp),
    /// The start of a group drawn at `opacity`.
    Open {
        /// The opacity the group blends at, as the display list gives it,
        /// which the layer clamps to the range from 0.0 to 1.0.
        opacity: f32,
        /// The physical pixels the group's operations can change, or `None`
        /// when they change none.
        extent: Option<PixelRect>,
    },
    /// The start of a clip whose partly covered pixels need coverage.
    Coverage {
        /// The index of the clip in [`RasterPlan::coverage`].
        clip: usize,
        /// The physical pixels the clip's operations can change, or `None`
        /// when they change none.
        extent: Option<PixelRect>,
    },
    /// The transform of the operations from here on, as its index in
    /// [`RasterPlan::turns`], or `None` when they are upright.
    Turn(Option<usize>),
    /// A picture that was filtered before, and the pixels of it that show.
    Picture {
        /// Its scope in the display list.
        scope: usize,
        area: PixelRect,
    },
    /// The start of a clip under a transform.
    Cut {
        /// The index of the clip in [`RasterPlan::cuts`].
        cut: usize,
        /// The physical pixels the clip's operations can change, or `None`
        /// when they change none.
        extent: Option<PixelRect>,
    },
    /// The end of the group the last unclosed [`Step::Open`] started, or of
    /// the coverage clip the last unclosed [`Step::Coverage`] started.
    Close,
}

/// A display list's drawable operations with the pixels each can change,
/// and its groups and coverage clips with the pixels theirs can, collected
/// in one walk.
///
/// Replaying the list once per damage rectangle costs a walk of every item
/// and a bounds conversion of every operation per rectangle, and every clip
/// rescan costs a walk of its subtree. Collecting the operations once per
/// frame turns both into a single walk plus an integer intersection test per
/// operation and rectangle. On the scroll scene, where sixteen damage
/// rectangles cover a list of about two thousand items, that cut the raster
/// time from about 435 to 108 microseconds per frame, below the 156 of a
/// full repaint.
pub(crate) struct RasterPlan {
    /// The steps, in paint order, with every group closed.
    steps: Vec<Step>,
    /// The coverage clips the steps open, kept apart so a step stays small.
    coverage: Vec<CoverageClip>,
    /// The transforms that the steps draw under.
    turns: Vec<Turn>,
    /// The clips under a transform that the steps open.
    cuts: Vec<TurnedShape>,
    /// The index in `steps` of each group still open while the plan builds.
    open: Vec<usize>,
    /// The clip stack scratch of the walk, reused between builds and walks.
    pub(crate) clips: Vec<(Option<PixelRect>, bool)>,
    /// The offset stack scratch of the walk, reused between builds and walks.
    pub(crate) offsets: Vec<Shift>,
}

impl RasterPlan {
    /// Creates an empty plan.
    pub(crate) fn new() -> RasterPlan {
        RasterPlan {
            steps: Vec::new(),
            coverage: Vec::new(),
            turns: Vec::new(),
            cuts: Vec::new(),
            open: Vec::new(),
            clips: Vec::new(),
            offsets: Vec::new(),
        }
    }

    /// Collects the steps of `items` for a surface of `width` by `height`
    /// physical pixels at `scale`.
    ///
    /// A group's extent is the union of the areas of the operations inside
    /// it, nested groups included, and so is a coverage clip's. A group the
    /// list leaves open is closed at
    /// the end, and a close with no group open is dropped, so the steps
    /// always balance. The caller treats the index of a planned operation
    /// as an operation item, which holds because only [`DisplayItem::Op`]
    /// entries become [`Step::Op`].
    ///
    /// `root` is the part of the surface that the steps are for.
    pub(crate) fn build(
        &mut self,
        items: &[DisplayItem],
        surface: Surface,
        root: PixelRect,
        from: From<'_>,
    ) {
        self.steps.clear();
        self.coverage.clear();
        self.turns.clear();
        self.cuts.clear();
        self.open.clear();
        let steps = &mut self.steps;
        let coverage = &mut self.coverage;
        let (turns, cuts) = (&mut self.turns, &mut self.cuts);
        let open = &mut self.open;
        walk(
            |item| match item {
                Walked::Op {
                    index,
                    area,
                    offset,
                    ..
                } => {
                    steps.push(Step::Op(PlannedOp {
                        index,
                        area,
                        offset,
                    }));
                    if let Some(&group) = open.last() {
                        widen(steps, group, area);
                    }
                }
                Walked::Open(opacity) => {
                    open.push(steps.len());
                    steps.push(Step::Open {
                        opacity,
                        extent: None,
                    });
                }
                Walked::Coverage(clip) => {
                    open.push(steps.len());
                    steps.push(Step::Coverage {
                        clip: coverage.len(),
                        extent: None,
                    });
                    coverage.push(clip);
                }
                Walked::Turn(turn) => {
                    steps.push(Step::Turn(turn.map(|turn| {
                        turns.push(turn);
                        turns.len() - 1
                    })));
                }
                Walked::Picture { scope, area } => {
                    steps.push(Step::Picture { scope, area });
                    if let Some(&group) = open.last() {
                        widen(steps, group, area);
                    }
                }
                Walked::Cut(cut) => {
                    open.push(steps.len());
                    steps.push(Step::Cut {
                        cut: cuts.len(),
                        extent: None,
                    });
                    cuts.push(cut);
                }
                Walked::Close => close(steps, open),
            },
            &mut self.clips,
            &mut self.offsets,
            items,
            surface,
            root,
            from,
        );
        while !self.open.is_empty() {
            close(&mut self.steps, &mut self.open);
        }
    }

    /// Returns the steps in paint order.
    pub(crate) fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Returns the transform of a [`Step::Turn`].
    pub(crate) fn turn(&self, index: Option<usize>) -> Option<Turn> {
        index.map(|index| self.turns[index])
    }

    /// Returns the clips that [`Step::Cut`] steps index.
    pub(crate) fn cuts(&self) -> &[TurnedShape] {
        &self.cuts
    }

    /// Returns the coverage clips that [`Step::Coverage`] steps index.
    pub(crate) fn coverage(&self) -> &[CoverageClip] {
        &self.coverage
    }
}

/// Adds `area` to the extent of the group or coverage clip whose start is
/// `steps[group]`.
fn widen(steps: &mut [Step], group: usize, area: PixelRect) {
    if let Step::Open { extent, .. } | Step::Coverage { extent, .. } | Step::Cut { extent, .. } =
        &mut steps[group]
    {
        *extent = Some(extent.map_or(area, |extent| extent.union(area)));
    }
}

/// Closes the innermost group of `open`, if one is open, and adds its
/// extent to the group or coverage clip around it, which draws its pixels.
fn close(steps: &mut Vec<Step>, open: &mut Vec<usize>) {
    let Some(group) = open.pop() else {
        return;
    };
    steps.push(Step::Close);
    if let (
        Some(&parent),
        Step::Open {
            extent: Some(area), ..
        }
        | Step::Coverage {
            extent: Some(area), ..
        }
        | Step::Cut {
            extent: Some(area), ..
        },
    ) = (open.last(), steps[group])
    {
        widen(steps, parent, area);
    }
}

/// The layers the open groups and coverage clips draw into while a rectangle
/// is repainted.
///
/// Buffers of closed layers are kept for the next frame, but only as many
/// and as large as the last frame used, so a frame that opens no layer
/// frees them. A window-sized fade would otherwise hold its pixels for the
/// rest of the process: 13 MiB of an idle 1920x1080 window after the
/// startup splash faded out.
pub(crate) struct Layers {
    /// The open layers, innermost last.
    open: Vec<Layer>,
    /// Buffers of closed layers, kept for the next group or coverage clip.
    spare: Vec<Vec<u8>>,
    /// The most layers open at once since the last [`Layers::settle`].
    deepest: usize,
    /// The largest layer, in bytes, since the last [`Layers::settle`].
    largest: usize,
}

/// One open group's pixels, or the side pixels of one open coverage clip.
struct Layer {
    /// Premultiplied RGBA8 pixels, row-major with no padding: those of
    /// `region` for a group, and those of each piece in turn for a coverage
    /// clip.
    pixels: Vec<u8>,
    /// The part of the surface the layer covers, or `None` when it changes
    /// no pixel of the rectangle being repainted.
    region: Option<PixelRect>,
    /// What the layer is.
    kind: LayerKind,
}

/// The most pieces a coverage clip's layer holds: a left and a right one
/// per band.
const MAX_PIECES: usize = 2 * MAX_BANDS;

/// How a closed layer reaches the pixels under it.
// Layers live in a stack that is reused between frames, and boxing the large
// variant would allocate every time a coverage clip opens.
#[allow(clippy::large_enum_variant)]
enum LayerKind {
    /// A group, blended at this opacity, out of 255.
    Group(u32),
    /// A clip under a transform, blended by how much of each pixel it covers.
    Cut(TurnedShape),
    /// A coverage clip. Only the pixels of its bands' side spans are held,
    /// as `pieces`, and the rest of what it clips draws straight into the
    /// layer under it.
    Coverage {
        /// The clip.
        clip: CoverageClip,
        /// The parts of the corner boxes inside the layer's region, each
        /// with the byte offset of its pixels.
        pieces: [(PixelRect, usize); MAX_PIECES],
        /// The number of pieces in use.
        count: usize,
    },
}

impl Layers {
    /// Creates an empty stack.
    pub(crate) fn new() -> Layers {
        Layers {
            open: Vec::new(),
            spare: Vec::new(),
            deepest: 0,
            largest: 0,
        }
    }

    /// Ends a frame: keeps as many spare buffers as layers were open at
    /// once since the last call, each no larger than the largest of them.
    pub(crate) fn settle(&mut self) {
        self.spare.truncate(self.deepest);
        for pixels in &mut self.spare {
            pixels.clear();
            pixels.shrink_to(self.largest);
        }
        self.deepest = 0;
        self.largest = 0;
    }

    /// Takes a spare buffer, or a new one, holding `length` transparent
    /// bytes for the layer about to open.
    fn take(&mut self, length: usize) -> Vec<u8> {
        let mut pixels = self.spare.pop().unwrap_or_default();
        pixels.clear();
        pixels.resize(length, 0);
        self.deepest = self.deepest.max(self.open.len() + 1);
        self.largest = self.largest.max(length);
        pixels
    }

    /// Opens a transparent layer over `region` that blends at `opacity`.
    pub(crate) fn open(&mut self, region: Option<PixelRect>, opacity: f32) {
        let pixels = self.take(region.map_or(0, |region| region.area() as usize * 4));
        let opacity = if opacity.is_nan() {
            255
        } else {
            (opacity.clamp(0.0, 1.0) * 255.0).round() as u32
        };
        self.open.push(Layer {
            pixels,
            region,
            kind: LayerKind::Group(opacity),
        });
    }

    /// Opens a clip under a transform for the operations inside it that change
    /// `region`.
    #[cold]
    pub(crate) fn open_cut(&mut self, cut: &TurnedShape, region: Option<PixelRect>) {
        self.open(region, 1.0);
        self.open.last_mut().expect("the layer was opened").kind = LayerKind::Cut(*cut);
    }

    /// Opens `clip` for the operations inside it that change `region`.
    ///
    /// The parts of its bands' side spans inside `region` get transparent
    /// pixels, and nothing else does.
    pub(crate) fn open_coverage(&mut self, clip: &CoverageClip, region: Option<PixelRect>) {
        let mut pieces = [(PixelRect::default(), 0); MAX_PIECES];
        let mut count = 0;
        let mut length = 0;
        if let Some(region) = region {
            for band in clip.bands() {
                let corners = [
                    (clip.left, band.left.min(clip.right)),
                    (band.right.max(band.left), clip.right),
                ];
                for (start, end) in corners {
                    let piece = PixelRect {
                        x: start,
                        y: band.top,
                        width: end.saturating_sub(start),
                        height: band.bottom - band.top,
                    };
                    if let Some(piece) = piece.intersect(region) {
                        pieces[count] = (piece, length);
                        count += 1;
                        length += piece.area() as usize * 4;
                    }
                }
            }
        }
        let pixels = self.take(length);
        self.open.push(Layer {
            pixels,
            region,
            kind: LayerKind::Coverage {
                clip: *clip,
                pieces,
                count,
            },
        });
    }

    /// Closes the innermost layer and blends it into the layers under it,
    /// or into `base` when it was the outermost.
    ///
    /// A group blends at its opacity. A coverage clip blends its band
    /// pixels through the coverage of its clip shape, computed from each
    /// pixel's position on the surface like the fill of a rounded
    /// rectangle.
    pub(crate) fn close(&mut self, base: &mut Canvas<'_>) {
        let Some(layer) = self.open.pop() else {
            return;
        };
        if let Some(region) = layer.region {
            match &layer.kind {
                LayerKind::Group(opacity) => {
                    let opacity = *opacity;
                    route(&mut self.open, base, region, &mut |target, part| {
                        composite(&layer.pixels, region, target, part, |_| move |_| opacity);
                    });
                }
                LayerKind::Cut(cut) => {
                    route(&mut self.open, base, region, &mut |target, part| {
                        composite(&layer.pixels, region, target, part, |y| {
                            let row = cut.coverage(y);
                            move |x| (row(x) * 255.0 + 0.5) as u32
                        });
                    });
                }
                LayerKind::Coverage {
                    clip,
                    pieces,
                    count,
                } => {
                    let curves = Curves::new(clip.shape);
                    for &(piece, start) in &pieces[..*count] {
                        let pixels = &layer.pixels[start..start + piece.area() as usize * 4];
                        route(&mut self.open, base, piece, &mut |target, part| {
                            composite(pixels, piece, target, part, |y| {
                                let row = curves.row(y);
                                move |x| (row.coverage(x) * 255.0 + 0.5) as u32
                            });
                        });
                    }
                }
            }
        }
        self.spare.push(layer.pixels);
    }

    /// Draws `area` of a finished picture, whose pixels cover `region`, into the
    /// innermost open layer, or into `base` when no layer is open.
    pub(crate) fn picture(
        &mut self,
        base: &mut Canvas<'_>,
        pixels: &[u8],
        region: PixelRect,
        area: PixelRect,
    ) {
        route(&mut self.open, base, area, &mut |target, part| {
            composite(pixels, region, target, part, |_| |_| 255);
        });
    }

    /// Draws `op` into `area` of the innermost open layer, or of `base` when
    /// no layer is open. A layer that covers none of `area` takes nothing.
    pub(crate) fn draw(
        &mut self,
        base: &mut Canvas<'_>,
        op: &PaintOp,
        area: PixelRect,
        offset: Shift,
    ) {
        route(&mut self.open, base, area, &mut |canvas, part| {
            canvas.draw(op, part, offset);
        });
    }
}

/// Hands `draw` the canvases that `area` of the innermost of `open` lands
/// in, each with the part of `area` it holds, or `base` when no layer is
/// open.
///
/// A group's layer holds all of its region. A coverage clip's layer holds
/// the parts of its bands' side spans, and the rest of `area` goes on to
/// the layers under it, which is why a coverage clip costs nothing where
/// its coverage is whole.
fn route(
    open: &mut [Layer],
    base: &mut Canvas<'_>,
    area: PixelRect,
    draw: &mut dyn FnMut(&mut Canvas<'_>, PixelRect),
) {
    let Some((layer, below)) = open.split_last_mut() else {
        draw(base, area);
        return;
    };
    let Some(area) = layer.region.and_then(|region| area.intersect(region)) else {
        return;
    };
    match &layer.kind {
        LayerKind::Group(_) | LayerKind::Cut(_) => {
            let region = layer.region.unwrap_or(area);
            draw(&mut base.over(&mut layer.pixels, region), area);
        }
        LayerKind::Coverage {
            clip,
            pieces,
            count,
        } => {
            for &(piece, start) in &pieces[..*count] {
                if let Some(part) = area.intersect(piece) {
                    let pixels = &mut layer.pixels[start..start + piece.area() as usize * 4];
                    draw(&mut base.over(pixels, piece), part);
                }
            }
            for band in clip.bands() {
                if let Some(part) = band.middle().and_then(|middle| area.intersect(middle)) {
                    route(below, base, part, draw);
                }
            }
        }
    }
}

/// Blends the pixels of `source`, which cover `region`, over `part` of
/// `target`, each at the alpha out of 255 that `alpha` gives for its row and
/// then for its column on the surface.
fn composite<A: Fn(u32) -> u32>(
    source: &[u8],
    region: PixelRect,
    target: &mut Canvas<'_>,
    part: PixelRect,
    alpha: impl Fn(u32) -> A,
) {
    let length = part.width as usize * 4;
    for y in part.y..part.y + part.height {
        let from =
            ((y - region.y) as usize * region.width as usize + (part.x - region.x) as usize) * 4;
        let start = target.index(part.x, y);
        let source = source[from..from + length].as_chunks::<4>().0;
        let row = target.pixels[start..start + length].as_chunks_mut::<4>().0;
        let alpha = alpha(y);
        for ((x, target), source) in (part.x..).zip(row).zip(source) {
            if source[3] != 0 {
                blend_image(target, *source, alpha(x));
            }
        }
    }
}

/// Where a path goes.
#[derive(Copy, Clone)]
struct PathPlace {
    /// The pixels of the surface that its bounds cover.
    bounds: PixelRect,
    /// The place of its coordinates on the surface, in logical pixels.
    origin: Point,
    /// The pixels to draw.
    area: PixelRect,
}

/// Glyph access for serial drawing or a band with resident masks.
pub(crate) enum GlyphMasks<'a> {
    /// Serial drawing can rasterize cache misses.
    Live(&'a mut GlyphCache),
    /// Bands share one cache, warmed before dispatch.
    #[cfg(not(target_family = "wasm"))]
    Resident(&'a GlyphCache),
}

impl GlyphMasks<'_> {
    /// Borrows the same cache for a layer drawn inside this canvas.
    fn reborrow(&mut self) -> GlyphMasks<'_> {
        match self {
            Self::Live(cache) => GlyphMasks::Live(cache),
            #[cfg(not(target_family = "wasm"))]
            Self::Resident(cache) => GlyphMasks::Resident(cache),
        }
    }
}

/// The pixels a draw lands in and the scale that logical coordinates
/// convert with.
pub(crate) struct Canvas<'a> {
    /// Premultiplied RGBA8 pixels, row-major with no padding.
    pub(crate) pixels: &'a mut [u8],
    /// The width of the pixels, in physical pixels.
    pub(crate) width: u32,
    /// The surface column of the pixels' first column.
    pub(crate) left: u32,
    /// The surface row of the pixels' first row.
    pub(crate) top: u32,
    /// The width and height of the whole surface, which the pixels lie in.
    pub(crate) surface: (u32, u32),
    /// Physical pixels per logical pixel.
    pub(crate) scale: f32,
    /// The cache of rasterized glyph masks, shared across frames.
    pub(crate) glyphs: GlyphMasks<'a>,
    /// The caller's external content. Worker canvases never hold the table.
    pub(crate) externals: Option<&'a ExternalTable>,
    /// The pixels a path is rasterized into, shared across frames.
    pub(crate) paths: &'a mut PathScratch,
    /// The masks of the frame's blurred strokes.
    pub(crate) glows: &'a [ShownGlow],
    /// The transform that operations are drawn under.
    pub(crate) turn: Option<Turn>,
}

impl Canvas<'_> {
    /// Fills `rect` with `color`, replacing what was there.
    pub(crate) fn clear(&mut self, rect: PixelRect, color: Color) {
        let alpha = u32::from(color.a);
        let pixel = [
            premultiply(color.r, alpha),
            premultiply(color.g, alpha),
            premultiply(color.b, alpha),
            color.a,
        ];
        for y in rect.y..rect.y + rect.height {
            let start = self.index(rect.x, y);
            let row = &mut self.pixels[start..start + rect.width as usize * 4];
            row.as_chunks_mut::<4>().0.fill(pixel);
        }
    }

    /// Draws `op` into `area`, the part of the operation's bounds inside the
    /// clip and the rectangle being repainted.
    ///
    /// `offset` is the logical translation the offset scopes around the
    /// operation apply to it: the operation's geometry is drawn moved by it,
    /// while `area` is where the moved operation can land.
    pub(crate) fn draw(&mut self, op: &PaintOp, area: PixelRect, offset: Shift) {
        if let Some(turn) = self.turn {
            self.draw_turned(op, area, offset, turn);
            return;
        }
        match *op {
            PaintOp::FillRect {
                rect,
                radius,
                ref brush,
            } => {
                if let Some(shape) = Shape::new(offset.rect(rect), radius, self.scale) {
                    match brush.color() {
                        Some(color) => self.fill_shape(area, shape, color),
                        None => self.shade(area, (&Curves::new(shape), None), (brush, offset)),
                    }
                }
            }
            PaintOp::Shadow {
                rect,
                radius,
                blur,
                color,
            } => self.shadow(area, offset.rect(rect), radius, blur, color),
            PaintOp::InnerShadow {
                rect,
                radius,
                hole,
                hole_radius,
                blur,
                color,
            } => {
                let Some(shape) = Shape::new(offset.rect(rect), radius, self.scale) else {
                    return;
                };
                let hole = Shape::new(offset.rect(hole), Corners::all(hole_radius), self.scale);
                let inset = InsetShape::new(shape, hole, deviation(blur) * self.scale);
                self.fill(area, color, |y| {
                    let row = inset.row(y);
                    (row.clear(), move |x| row.coverage(x))
                });
            }
            PaintOp::StrokeRect {
                rect,
                radius,
                width,
                ref brush,
            } => {
                if !width.is_finite() || width <= 0.0 {
                    return;
                }
                self.ring(area, rect, radius, Edges::all(width), (brush, offset));
            }
            PaintOp::StrokeSides {
                rect,
                radius,
                widths,
                ref brush,
            } => {
                let side = |width: f32| {
                    if width.is_finite() && width > 0.0 {
                        width
                    } else {
                        0.0
                    }
                };
                let widths = Edges {
                    top: side(widths.top),
                    right: side(widths.right),
                    bottom: side(widths.bottom),
                    left: side(widths.left),
                };
                if widths == Edges::all(0.0) {
                    return;
                }
                self.ring(area, rect, radius, widths, (brush, offset));
            }
            PaintOp::Glyphs {
                origin,
                ref brush,
                ref run,
            } => self.draw_glyphs(run, origin, brush, area, offset),
            PaintOp::Image {
                rect,
                radius,
                ref image,
                tint,
            } => self.draw_image(offset.rect(rect), radius, image, tint, area),
            PaintOp::Path(ref paint) => {
                let glow = ShownGlow::of(op, self.glows);
                if paint.fill.is_some() || glow.is_none() {
                    self.draw_path(paint, area, offset);
                }
                if let Some(ShownGlow { rect, mask, .. }) = glow {
                    let color = paint
                        .stroke
                        .as_ref()
                        .and_then(|stroke| stroke.brush.color());
                    self.draw_image(offset.rect(*rect), Corners::ZERO, mask, color, area);
                }
            }
            PaintOp::External { rect, radius, id } => {
                if let Some(image) = self
                    .externals
                    .and_then(|table| table.get(id))
                    .and_then(|content| content.fallback.as_ref())
                {
                    self.draw_image(offset.rect(rect), radius, image, None, area);
                }
            }
            // An operation added after this renderer draws nothing here.
            _ => {}
        }
    }

    /// Blends a Gaussian-blurred rounded rectangle into `area` using an
    /// error-function approximation and a rounded-corner distance correction.
    /// Nonpositive or nonfinite blur draws the ordinary rounded fill instead.
    fn shadow(&mut self, area: PixelRect, rect: Rect, radius: f32, blur: f32, color: Color) {
        let Some(shape) = Shape::new(rect, Corners::all(radius), self.scale) else {
            return;
        };
        if !blur.is_finite() || blur <= 0.0 {
            self.fill_shape(area, shape, color);
            return;
        }
        let shadow = ShadowShape::new(
            shape.x1 - shape.x0,
            shape.y1 - shape.y0,
            shape.radius.top_left,
            (blur * 0.5 * self.scale).max(1e-5),
        );
        let center_x = shape.x0 * 0.5 + shape.x1 * 0.5;
        let center_y = shape.y0 * 0.5 + shape.y1 * 0.5;
        self.fill(area, color, |y| {
            let shadow = &shadow;
            let down = (y as f32 + 0.5 - center_y).abs();
            let coverage = move |x: u32| shadow.coverage((x as f32 + 0.5 - center_x).abs(), down);
            (0..0, coverage)
        });
    }

    /// Draws `paint` without a blurred stroke, moved by the logical `offset`,
    /// into `area`.
    ///
    /// The path is rasterized with tiny-skia into a scratch buffer that
    /// covers the paint's bounds on the surface, and the part of it inside
    /// `area` blends over the pixels. The buffer's place depends on the
    /// paint and the surface alone, never on `area`, so a damaged repaint
    /// gives the same bytes as a full one: rasterizing just the area would
    /// move the path by the area's corner, which rounds its coordinates
    /// differently.
    fn draw_path(&mut self, paint: &Arc<PathPaint>, area: PixelRect, offset: Shift) {
        if !paint.path.is_drawable() {
            return;
        }
        let scale = self.scale;
        let bounds = offset.rect(paint.bounds());
        let origin = offset.point(Point::default());
        let (surface_width, surface_height) = self.surface;
        let x0 = ((bounds.x0 * scale).floor().max(0.0) as u32).min(surface_width);
        let y0 = ((bounds.y0 * scale).floor().max(0.0) as u32).min(surface_height);
        let x1 = ((bounds.x1 * scale).ceil().max(0.0) as u32).min(surface_width);
        let y1 = ((bounds.y1 * scale).ceil().max(0.0) as u32).min(surface_height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let place = PathPlace {
            bounds: PixelRect {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            },
            origin,
            area,
        };
        let sharp = |stroke: &&Stroke| stroke.draws() && stroke.deviation().is_none();
        let fill = paint.fill.as_ref();
        let stroke = paint.stroke.as_ref().filter(sharp);
        let shaded = |brush: Option<&Brush>| brush.and_then(Brush::gradient).is_some();
        if shaded(fill) || shaded(stroke.map(|stroke| &stroke.brush)) {
            self.draw_parts(paint, (fill, None), place);
            self.draw_parts(paint, (None, stroke), place);
        } else {
            self.draw_parts(paint, (fill, stroke), place);
        }
    }

    /// Draws the fill, the stroke or both of `paint`. Both only when neither is a
    /// gradient, which colors all that the buffer holds.
    fn draw_parts(
        &mut self,
        paint: &Arc<PathPaint>,
        (fill, stroke): (Option<&Brush>, Option<&Stroke>),
        place: PathPlace,
    ) {
        let Some(brush) = fill.or(stroke.map(|stroke| &stroke.brush)) else {
            return;
        };
        let shade = brush.gradient().map(Shade::new);
        let PathPlace {
            bounds,
            origin,
            area,
        } = place;
        let Some(area) = area.intersect(bounds) else {
            return;
        };
        let scale = self.scale;
        let key = PathKey {
            paint: Arc::clone(paint),
            parts: (fill.is_some(), stroke.is_some()),
            bounds,
            origin,
            scale,
        };
        let kept = match self.paths.source(&key, area) {
            Source::Kept(at) => Some(at),
            Source::New(keeps) => {
                if !self.rasterize(paint, (fill, stroke), place) {
                    return;
                }
                let (width, height) = self.surface;
                let most = u64::from(width) * u64::from(height);
                keeps.filter(|at| self.paths.keep(*at, most))
            }
        };
        let ink = |target: &mut [u8; 4], x: u32, y: u32, pixel: [u8; 4]| match &shade {
            Some(shade) => {
                let color = shade.at(Point {
                    x: (x as f32 + 0.5) / scale - origin.x,
                    y: (y as f32 + 0.5) / scale - origin.y,
                });
                blend_image(target, color, u32::from(pixel[3]));
            }
            None => blend_image(target, pixel, 255),
        };
        let from = area.x - bounds.x;
        for y in area.y..area.y + area.height {
            let start = self.index(area.x, y);
            let row = &mut self.pixels[start..start + area.width as usize * 4];
            let row = row.as_chunks_mut::<4>().0;
            if let Some(at) = kept {
                for &(x, pixel) in self.paths.row(at, y - bounds.y, from, from + area.width) {
                    ink(&mut row[(x - from) as usize], bounds.x + x, y, pixel);
                }
                continue;
            }
            let source = ((y - bounds.y) * bounds.width + from) as usize;
            let source = &self.paths.pixels()[source..source + area.width as usize];
            for (x, (target, pixel)) in (area.x..).zip(row.iter_mut().zip(source)) {
                if pixel[3] != 0 {
                    ink(target, x, y, *pixel);
                }
            }
        }
    }

    /// Rasterizes the fill, the stroke or both of `paint` into the path buffer
    /// and returns whether there is something in it.
    fn rasterize(
        &mut self,
        paint: &PathPaint,
        (fill, stroke): (Option<&Brush>, Option<&Stroke>),
        place: PathPlace,
    ) -> bool {
        let PathPlace { bounds, origin, .. } = place;
        let scale = self.scale;
        let transform = tiny_skia::Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            origin.x * scale - bounds.x as f32,
            origin.y * scale - bounds.y as f32,
        );
        self.rasterize_through(paint, (fill, stroke), bounds, transform)
    }

    /// Rasterizes parts of `paint` through `transform` into the path buffer, made
    /// for the pixels of `bounds`, and returns whether there is something in it.
    pub(crate) fn rasterize_through(
        &mut self,
        paint: &PathPaint,
        (fill, stroke): (Option<&Brush>, Option<&Stroke>),
        bounds: PixelRect,
        transform: tiny_skia::Transform,
    ) -> bool {
        let Some(path) = skia_path(&paint.path) else {
            return false;
        };
        let pixels = self.paths.take(bounds.area() as usize * 4);
        let pixmap = tiny_skia::PixmapMut::from_bytes(pixels, bounds.width, bounds.height);
        let Some(mut pixmap) = pixmap else {
            return false;
        };
        let solid = |brush: &Brush| skia_paint(brush.color().unwrap_or(Color::WHITE));
        if let Some(brush) = fill {
            let rule = match paint.fill_rule {
                FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
                _ => tiny_skia::FillRule::Winding,
            };
            pixmap.fill_path(&path, &solid(brush), rule, transform, None);
        }
        if let Some(stroke) = stroke {
            pixmap.stroke_path(
                &path,
                &solid(&stroke.brush),
                &skia_stroke(stroke, &paint.path),
                transform,
                None,
            );
        }
        true
    }

    /// Draws `image` stretched over a rounded rectangle, into `area`.
    ///
    /// Each pixel of the area inside the shape is shaded with the image
    /// sampled bilinearly at the pixel's center mapped into image space, and
    /// multiplied by the rounded-rect coverage, which the fill path computes
    /// from the pixel's absolute position. Nothing here reads the edges of
    /// `area`, so a damaged repaint gives the same bytes as a full one.
    /// A tint replaces sampled RGB with its color premultiplied by the
    /// sampled alpha multiplied by the tint alpha.
    fn draw_image(
        &mut self,
        rect: Rect,
        radius: Corners,
        image: &smudge_core::image::Image,
        tint: Option<Color>,
        area: PixelRect,
    ) {
        let Some(shape) = Shape::new(rect, radius, self.scale) else {
            return;
        };
        let (img_width, img_height) = (image.width(), image.height());
        if img_width == 0 || img_height == 0 {
            return;
        }
        // The image stretches over the shape's bounds, so one texel is
        // `bounds / pixels` physical pixels wide, and a pixel center maps to
        // the sample position between the texel centers it sits between.
        let to_source_x = img_width as f32 / (shape.x1 - shape.x0);
        let to_source_y = img_height as f32 / (shape.y1 - shape.y0);
        let pixels = image.pixels();
        let curves = Curves::new(shape);
        for y in area.y..area.y + area.height {
            let v = (y as f32 + 0.5 - shape.y0) * to_source_y - 0.5;
            let row = curves.row(y);
            for x in area.x..area.x + area.width {
                let coverage = row.coverage(x);
                if coverage == 0.0 {
                    continue;
                }
                let u = (x as f32 + 0.5 - shape.x0) * to_source_x - 0.5;
                let mut sample = sample_bilinear(pixels, img_width, img_height, u, v);
                if let Some(tint) = tint {
                    let alpha = u32::from(premultiply(sample[3], u32::from(tint.a)));
                    sample = [
                        premultiply(tint.r, alpha),
                        premultiply(tint.g, alpha),
                        premultiply(tint.b, alpha),
                        alpha as u8,
                    ];
                }
                let cov = (coverage * 255.0 + 0.5) as u32;
                let start = self.index(x, y);
                let target = &mut self.pixels[start..start + 4];
                blend_image(
                    target.try_into().expect("a pixel is four bytes"),
                    sample,
                    cov,
                );
            }
        }
    }

    /// Blits every glyph of `run`, drawn at `origin`, that reaches into
    /// `area`, the part of the run's ink bounds inside the clip, with the run
    /// drawn moved by the logical `offset`.
    ///
    /// Each glyph is drawn from its cached alpha mask in `ink`, or
    /// a color glyph from its cached premultiplied image at the text alpha and its own
    /// physical position. A glyph's entry depends on the glyph, its variable
    /// instance, its quantized size, embolden and slant, its subpixel x phase
    /// and, for a color glyph that uses it, the RGB of `ink` only, so the same
    /// text blits the same bytes whichever part of the surface is drawn. Glyphs whose ink bounds claim no pixels draw nothing, which keeps
    /// a run inside the damage its bounds produced even when a font's metrics
    /// disagree with its outlines.
    ///
    /// A glyph whose size or position is not finite, whose size exceeds
    /// [`MAX_GLYPH_SIZE`] physical pixels, or whose origin lies more than
    /// [`PLACEMENT_LIMIT`] physical pixels from the surface origin draws
    /// nothing, and so does a glyph whose mask, widened and slanted, would be
    /// wider or taller than the largest mask the cache rasterizes.
    fn draw_glyphs(
        &mut self,
        run: &GlyphRun,
        origin: Point,
        brush: &Brush,
        area: PixelRect,
        offset: Shift,
    ) {
        let ink = brush.stand_in();
        let Some(placement) = GlyphPlacement::new(run, origin, ink, self.scale, offset) else {
            return;
        };
        let shade = brush
            .gradient()
            .map(|own| PlacedShade::new(own, offset, self.scale));
        let Canvas {
            pixels,
            width,
            left,
            top,
            glyphs,
            ..
        } = self;
        let instance = match glyphs {
            GlyphMasks::Live(cache) => cache.instance(&run.coords),
            #[cfg(not(target_family = "wasm"))]
            GlyphMasks::Resident(cache) => {
                let Some(instance) = cache.resident_instance(&run.coords) else {
                    return;
                };
                instance
            }
        };
        for (key, origin_x, y) in placement.positions(instance) {
            let entry = match glyphs {
                GlyphMasks::Live(cache) => cache.entry(key, &run.font, &run.coords, ink),
                #[cfg(not(target_family = "wasm"))]
                GlyphMasks::Resident(cache) => cache.resident_entry(key, ink),
            };
            let Some(entry) = entry else { continue };
            let (mask_width, mask_height) = (entry.width(), entry.height());
            if mask_width == 0 || mask_height == 0 {
                continue;
            }

            // The mask is placed at the glyph's baseline origin, offset by its
            // bearings. Intersecting with `area` keeps every write inside the
            // run's ink bounds and the clip, which is what the damage covers.
            let x0 = origin_x + i64::from(entry.left());
            let y0 = y + i64::from(entry.top());
            let x1 = x0 + i64::from(mask_width);
            let y1 = y0 + i64::from(mask_height);
            let ix0 = x0.max(i64::from(area.x));
            let iy0 = y0.max(i64::from(area.y));
            let ix1 = x1.min(i64::from(area.x) + i64::from(area.width));
            let iy1 = y1.min(i64::from(area.y) + i64::from(area.height));
            if ix0 >= ix1 || iy0 >= iy1 {
                continue;
            }

            let mut mask_offset = ((iy0 - y0) as usize) * mask_width as usize + (ix0 - x0) as usize;
            let columns = (ix1 - ix0) as usize;
            let row_bytes = columns * 4;
            let color = entry.pixels() == Pixels::Color;
            for y in iy0..iy1 {
                let start = ((y as usize - *top as usize) * *width as usize
                    + (ix0 as usize - *left as usize))
                    * 4;
                let row = &mut pixels[start..start + row_bytes];
                let targets = row.as_chunks_mut::<4>().0;
                if color {
                    let source = &entry.data()[mask_offset * 4..(mask_offset + columns) * 4];
                    for (target, &sample) in targets.iter_mut().zip(source.as_chunks::<4>().0) {
                        if sample[3] != 0 {
                            blend_image(target, sample, u32::from(ink.a));
                        }
                    }
                } else {
                    let coverage = &entry.data()[mask_offset..mask_offset + columns];
                    if let Some(shade) = &shade {
                        shade.blend_row(targets.iter_mut(), (ix0 as u32, y as u32), coverage);
                        mask_offset += mask_width as usize;
                        continue;
                    }
                    blend_mask(targets, ink, coverage);
                }
                mask_offset += mask_width as usize;
            }
        }
    }

    /// Draws the border inside the logical `rect` whose sides are `widths`
    /// thick: the coverage of the rounded rectangle less that of the shape
    /// [`Shape::inset`] leaves inside it, or the whole rectangle when nothing
    /// is left inside.
    fn ring(
        &mut self,
        area: PixelRect,
        rect: Rect,
        radius: Corners,
        widths: Edges<f32>,
        (brush, offset): (&Brush, Shift),
    ) {
        let Some(outer) = Shape::new(offset.rect(rect), radius, self.scale) else {
            return;
        };
        let scale = self.scale;
        let by = Edges {
            top: widths.top * scale,
            right: widths.right * scale,
            bottom: widths.bottom * scale,
            left: widths.left * scale,
        };
        let Some(inner) = outer.inset(by) else {
            match brush.color() {
                Some(color) => self.fill_shape(area, outer, color),
                None => self.shade(area, (&Curves::new(outer), None), (brush, offset)),
            }
            return;
        };
        let curves = (Curves::new(outer), Curves::new(inner));
        let Some(color) = brush.color() else {
            self.shade(area, (&curves.0, Some(&curves.1)), (brush, offset));
            return;
        };
        self.fill(area, color, |y| {
            let (outer, inner) = (curves.0.row(y), curves.1.row(y));
            let coverage = move |x| (outer.coverage(x) - inner.coverage(x)).max(0.0);
            (outer.steady_around(&inner), coverage)
        });
    }

    /// Blends `color` into the pixels of `area` that `shape` covers.
    fn fill_shape(&mut self, area: PixelRect, shape: Shape, color: Color) {
        let curves = Curves::new(shape);
        self.fill(area, color, |y| {
            let row = curves.row(y);
            (row.steady(), move |x| row.coverage(x))
        });
    }

    /// Blends `color` into every pixel of `area`, weighted by its coverage.
    ///
    /// `row` returns, for a row, a run of pixels that all share one coverage,
    /// and what gives the coverage of the pixel in a column. The coverage is
    /// then computed once for the whole run. Which pixels fall in the run
    /// depends only on their position, so a pixel gets the same value whichever
    /// part of the surface is drawn. Filling the run this way took a full
    /// repaint of a 1920 by 1080 scene of 200 rounded, bordered panels from
    /// 18.6 ms to 2.9 ms in a release build.
    pub(crate) fn fill<C: Fn(u32) -> f32>(
        &mut self,
        area: PixelRect,
        color: Color,
        row: impl Fn(u32) -> (Range<u32>, C),
    ) {
        if color.a == 0 {
            return;
        }
        let to_alpha = |coverage: f32| (coverage * f32::from(color.a) + 0.5) as u32;
        let right = area.x + area.width;
        for y in area.y..area.y + area.height {
            let (run, coverage) = row(y);
            let start = run.start.clamp(area.x, right);
            let end = run.end.clamp(start, right);
            let row_start = self.index(area.x, y);
            let row = &mut self.pixels[row_start..row_start + area.width as usize * 4];
            let (before, rest) = row.split_at_mut((start - area.x) as usize * 4);
            let (middle, after) = rest.split_at_mut((end - start) as usize * 4);

            for (x, target) in (area.x..).zip(before.as_chunks_mut::<4>().0) {
                put(target, color, to_alpha(coverage(x)));
            }
            if start < end {
                let middle = middle.as_chunks_mut::<4>().0;
                match to_alpha(coverage(start)) {
                    0 => {}
                    255 => middle.fill([color.r, color.g, color.b, 255]),
                    alpha => middle
                        .iter_mut()
                        .for_each(|target| blend(target, color, alpha)),
                }
            }
            for (x, target) in (end..).zip(after.as_chunks_mut::<4>().0) {
                put(target, color, to_alpha(coverage(x)));
            }
        }
    }

    /// Returns the byte offset of the surface pixel `(x, y)`.
    pub(crate) fn index(&self, x: u32, y: u32) -> usize {
        ((y - self.top) as usize * self.width as usize + (x - self.left) as usize) * 4
    }

    /// Returns a canvas that draws into `pixels`, which cover `rect` of the
    /// same surface, with this canvas's glyphs, external content, path
    /// scratch and glows.
    fn over<'b>(&'b mut self, pixels: &'b mut [u8], rect: PixelRect) -> Canvas<'b> {
        Canvas {
            pixels,
            width: rect.width,
            left: rect.x,
            top: rect.y,
            surface: self.surface,
            scale: self.scale,
            glyphs: self.glyphs.reborrow(),
            externals: self.externals,
            paths: self.paths,
            glows: self.glows,
            turn: self.turn,
        }
    }
}

/// The cache key and physical placement shared by warming and drawing a run.
pub(crate) struct GlyphPlacement<'a> {
    run: &'a GlyphRun,
    origin: Point,
    scale: f32,
    offset: Shift,
    size: i32,
    native_ppem: bool,
    mask_cutoff: u16,
    embolden: i32,
    skew: i32,
}

impl<'a> GlyphPlacement<'a> {
    /// Quantizes a drawable run's size and synthesis to the cache key units.
    pub(crate) fn new(
        run: &'a GlyphRun,
        origin: Point,
        ink: Color,
        scale: f32,
        offset: Shift,
    ) -> Option<Self> {
        let size_px = run.size * scale;
        if ink.a == 0
            || !run.size.is_finite()
            || run.size <= 0.0
            || !size_px.is_finite()
            || size_px <= 0.0
            || size_px > MAX_GLYPH_SIZE
        {
            return None;
        }
        let size = (size_px * 64.0).round() as i32;
        if size <= 0 {
            return None;
        }
        let (embolden, skew) = run.synthesis();
        Some(Self {
            run,
            origin,
            scale,
            offset,
            size,
            native_ppem: size_px.fract() == 0.0,
            mask_cutoff: size_px.ceil() as u16,
            embolden: (embolden * scale * 64.0).round() as i32,
            skew: (skew * 64.0).round() as i32,
        })
    }

    /// Returns the key of a glyph at a quarter-pixel phase.
    #[inline]
    pub(crate) fn key(&self, glyph_id: u32, subpixel: u32, instance: u32) -> MaskKey {
        MaskKey {
            font_id: self.run.font.id,
            font_index: self.run.font.index,
            glyph_id,
            instance,
            size: self.size,
            native_ppem: self.native_ppem,
            mask_cutoff: self.mask_cutoff,
            embolden: self.embolden,
            skew: self.skew,
            subpixel,
            foreground: None,
        }
    }

    /// Yields the mask key and integer origin for each glyph that can be placed.
    pub(crate) fn positions(&self, instance: u32) -> impl Iterator<Item = (MaskKey, i64, i64)> {
        self.run.glyphs.iter().filter_map(move |glyph| {
            let at = Point {
                x: self.origin.x + glyph.x,
                y: self.origin.y + glyph.y,
            };
            let [x, y] = self.offset.pixels(at, self.scale);
            let y = (y + 0.5).floor();
            let limit = f64::from(PLACEMENT_LIMIT);
            if !(-limit..=limit).contains(&x) || !(-limit..=limit).contains(&y) {
                return None;
            }
            let origin_x = x.floor();
            let subpixel = ((x - origin_x) * 4.0) as u32 % 4;
            let key = self.key(glyph.id, subpixel, instance);
            Some((key, origin_x as i64, y as i64))
        })
    }
}

/// Warms all masks a band can read for `run`. An unreadable mask prevents dispatch.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn warm_glyphs(
    cache: &mut GlyphCache,
    run: &GlyphRun,
    origin: Point,
    ink: Color,
    scale: f32,
    offset: Shift,
    is_turned: bool,
) -> bool {
    let Some(placement) = GlyphPlacement::new(run, origin, ink, scale, offset) else {
        return true;
    };
    let instance = cache.instance(&run.coords);
    if is_turned {
        return run.glyphs.iter().all(|glyph| {
            let key = placement.key(glyph.id, 0, instance);
            cache.entry(key, &run.font, &run.coords, ink).is_some()
        });
    }
    placement
        .positions(instance)
        .all(|(key, _, _)| cache.entry(key, &run.font, &run.coords, ink).is_some())
}

/// Returns whether the first operation of `items` replaces every pixel of
/// `rect`, so that nothing of what was there shows.
///
/// Only an opaque, square fill outside every clip, offset and group counts.
pub(crate) fn hides(items: &[DisplayItem], scale: f32, rect: PixelRect) -> bool {
    let Some(DisplayItem::Op(PaintOp::FillRect {
        rect: fill,
        radius,
        brush,
    })) = items.first()
    else {
        return false;
    };
    brush.is_opaque()
        && Shape::new(*fill, *radius, scale).is_some_and(|shape| {
            shape.radius == Corners::ZERO
                && shape.x0 <= rect.x as f32
                && shape.y0 <= rect.y as f32
                && shape.x1 >= (rect.x + rect.width) as f32
                && shape.y1 >= (rect.y + rect.height) as f32
        })
}

/// A rectangle in physical pixels whose corners are quarter ellipses.
///
/// Each corner's ellipse is centered `radius` in and `vertical` down or up
/// from its corner, and the two corners along each side together fit that
/// side, so no two corners overlap. A corner with either radius at zero is
/// square. A filled shape's corners are quarter circles at most half the
/// shorter side. The inner edge of a border can have elliptical corners, and
/// a corner whose ellipse reaches past the edge across from it, which then
/// cuts it off.
#[derive(Copy, Clone)]
pub(crate) struct Shape {
    /// The left edge.
    pub(crate) x0: f32,
    /// The top edge.
    pub(crate) y0: f32,
    /// The right edge.
    pub(crate) x1: f32,
    /// The bottom edge.
    pub(crate) y1: f32,
    /// The horizontal radius of each corner.
    pub(crate) radius: Corners,
    /// The vertical radius of each corner.
    pub(crate) vertical: Corners,
}

impl Shape {
    /// Converts a logical rectangle and its logical radii to physical pixels.
    ///
    /// Returns `None` when the rectangle is empty or holds a coordinate that is
    /// not finite.
    pub(crate) fn new(rect: Rect, radius: Corners, scale: f32) -> Option<Shape> {
        let scaled = Corners {
            top_left: radius.top_left * scale,
            top_right: radius.top_right * scale,
            bottom_right: radius.bottom_right * scale,
            bottom_left: radius.bottom_left * scale,
        };
        Shape::fitted(
            rect.x0 * scale,
            rect.y0 * scale,
            rect.x1 * scale,
            rect.y1 * scale,
            scaled,
        )
    }

    /// Returns the shape that lies each side's pixels of `by` inside this
    /// one, or `None` when nothing is left inside.
    ///
    /// Each inner corner is the quarter ellipse centered where this shape's
    /// corner circle is centered, reaching the two inner sides: its
    /// horizontal radius is this corner's radius less the width of the side
    /// beside it, and its vertical radius this radius less the width of the
    /// side above or below it. It is square when either comes to zero or
    /// less. Equal sides give quarter circles `by` inside this shape's, and
    /// the inner shape always lies inside this one.
    pub(crate) fn inset(&self, by: Edges<f32>) -> Option<Shape> {
        let (x0, y0) = (self.x0 + by.left, self.y0 + by.top);
        let (x1, y1) = (self.x1 - by.right, self.y1 - by.bottom);
        let finite = x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite();
        if !finite || x0 >= x1 || y0 >= y1 {
            return None;
        }
        let radius = self.radius;
        let corner = |radius: f32, across: f32, down: f32| {
            let (horizontal, vertical) = (radius - across, radius - down);
            if horizontal > 0.0 && vertical > 0.0 {
                (horizontal, vertical)
            } else {
                (0.0, 0.0)
            }
        };
        let top_left = corner(radius.top_left, by.left, by.top);
        let top_right = corner(radius.top_right, by.right, by.top);
        let bottom_right = corner(radius.bottom_right, by.right, by.bottom);
        let bottom_left = corner(radius.bottom_left, by.left, by.bottom);
        Some(Shape {
            x0,
            y0,
            x1,
            y1,
            radius: Corners {
                top_left: top_left.0,
                top_right: top_right.0,
                bottom_right: bottom_right.0,
                bottom_left: bottom_left.0,
            },
            vertical: Corners {
                top_left: top_left.1,
                top_right: top_right.1,
                bottom_right: bottom_right.1,
                bottom_left: bottom_left.1,
            },
        })
    }

    /// Builds a shape from physical edges with quarter circle corners,
    /// clamping each radius to between zero and half the shorter side.
    fn fitted(x0: f32, y0: f32, x1: f32, y1: f32, radius: Corners) -> Option<Shape> {
        let finite = x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite();
        if !finite || x0 >= x1 || y0 >= y1 {
            return None;
        }
        let limit = (x1 - x0).min(y1 - y0) / 2.0;
        let fit = |radius: f32| radius.max(0.0).min(limit);
        let radius = Corners {
            top_left: fit(radius.top_left),
            top_right: fit(radius.top_right),
            bottom_right: fit(radius.bottom_right),
            bottom_left: fit(radius.bottom_left),
        };
        Some(Shape {
            x0,
            y0,
            x1,
            y1,
            radius,
            vertical: radius,
        })
    }
}

/// Returns the standard deviation of a `blur`, which is zero for one that draws
/// without.
pub(crate) fn deviation(blur: f32) -> f32 {
    if blur.is_finite() && blur > 0.0 {
        (blur * 0.5).max(1e-5)
    } else {
        0.0
    }
}

/// A blurred rounded rectangle around the origin.
pub(crate) struct ShadowShape {
    inv_std_dev: f32,
    min_edge: f32,
    /// How far the straight sides reach from the center, less `corner`.
    straight: (f32, f32),
    corner: f32,
    exponent: f32,
    inv_exponent: f32,
    strength: f32,
}

impl ShadowShape {
    /// Prepares a rectangle with a corner radius of at most half its shorter
    /// side, blurred by a positive standard deviation.
    pub(crate) fn new(width: f32, height: f32, radius: f32, std_dev: f32) -> ShadowShape {
        let inv_std_dev = std_dev.recip();
        let min_edge = width.min(height);
        let r0 = radius.hypot(std_dev * 1.15).min(min_edge * 0.5);
        let r1 = radius.hypot(std_dev * 2.0).min(min_edge * 0.5);
        let exponent = 2.0 * r1 / r0;
        let delta = 1.25
            * std_dev
            * ((-(0.5 * inv_std_dev * width).powi(2)).exp()
                - (-(0.5 * inv_std_dev * height).powi(2)).exp());
        let width = width + delta.min(0.0);
        let height = height - delta.max(0.0);
        ShadowShape {
            inv_std_dev,
            min_edge,
            straight: (width * 0.5 - r1, height * 0.5 - r1),
            corner: r1,
            exponent,
            inv_exponent: exponent.recip(),
            strength: 0.5 * erf7(inv_std_dev * 0.5 * (width.max(height) - 0.5 * radius)),
        }
    }

    /// Returns how much the shadow covers a point at these distances from the
    /// center, from 0 to 1.
    pub(crate) fn coverage(&self, across: f32, down: f32) -> f32 {
        let x0 = across - self.straight.0;
        let y0 = down - self.straight.1;
        let d_pos = (x0.max(0.0).powf(self.exponent) + y0.max(0.0).powf(self.exponent))
            .powf(self.inv_exponent);
        let d = d_pos + x0.max(y0).min(0.0) - self.corner;
        let inner = erf7(self.inv_std_dev * (self.min_edge + d));
        (self.strength * (inner - erf7(self.inv_std_dev * d))).clamp(0.0, 1.0)
    }
}

/// Approximates the error function while bounding intermediate powers.
fn erf7(x: f32) -> f32 {
    let y = (x * std::f32::consts::FRAC_2_SQRT_PI).clamp(-100.0, 100.0);
    let yy = y * y;
    let z = y + (0.24295 + (0.03395 + 0.0104 * yy) * yy) * (y * yy);
    z / (1.0 + z * z).sqrt()
}

/// Blends `ink` into a row of pixels through the coverage of a glyph.
fn blend_mask(targets: &mut [[u8; 4]], ink: Color, coverage: &[u8]) {
    let covered = targets.iter_mut().zip(coverage);
    let covered = covered.filter(|(_, coverage)| **coverage != 0);
    if ink.a == 255 {
        covered.for_each(|(target, coverage)| blend(target, ink, u32::from(*coverage)));
    } else {
        covered.for_each(|(target, coverage)| {
            blend(
                target,
                ink,
                u32::from(premultiply(*coverage, u32::from(ink.a))),
            );
        });
    }
}

/// Draws `color` at `alpha` into a premultiplied pixel.
fn put(target: &mut [u8; 4], color: Color, alpha: u32) {
    match alpha {
        0 => {}
        255 => *target = [color.r, color.g, color.b, 255],
        _ => blend(target, color, alpha),
    }
}

/// Blends straight-alpha `color` at `alpha` over a premultiplied pixel.
///
/// It works on two channels at a time, each in 16 bits of its own. The sum of
/// a channel is at most 255 * 255 + 127, for which `(sum + 1 + (sum >> 8)) >> 8`
/// equals `sum / 255`, and no step carries into the other channel.
#[inline]
fn blend(target: &mut [u8; 4], color: Color, alpha: u32) {
    const LOW: u32 = 0x00ff_00ff;
    let rest = 255 - alpha;
    let mix = |source: u32, target: u32| {
        let sum = source * alpha + target * rest + 0x007f_007f;
        ((sum + 0x0001_0001 + ((sum >> 8) & LOW)) >> 8) & LOW
    };
    let source = u32::from_le_bytes([color.r, color.g, color.b, 255]);
    let below = u32::from_le_bytes(*target);
    let even = mix(source & LOW, below & LOW);
    let odd = mix((source >> 8) & LOW, (below >> 8) & LOW);
    *target = (even | (odd << 8)).to_le_bytes();
}

/// Samples a premultiplied RGBA8 image bilinearly at `u` and `v`, which are
/// in texel coordinates where texel `i`'s center sits at `i`.
///
/// Coordinates outside the image clamp to the edge texels, so a rect that
/// reaches past the image stretches its edge texels.
pub(crate) fn sample_bilinear(pixels: &[u8], width: u32, height: u32, u: f32, v: f32) -> [u8; 4] {
    // Clamping the coordinate, not the texel pair, keeps the fraction in
    // step with the clamped texel pair at the edges.
    let (fw, fh) = (width as f32, height as f32);
    let u = u.clamp(0.0, fw - 1.0);
    let v = v.clamp(0.0, fh - 1.0);
    // The index clamp is redundant for dimensions up to 2^24, where the
    // dimension and its last texel index are both exactly representable in
    // f32, and keeps a larger image inside its buffer past that.
    let left = (u.floor() as u32).min(width - 1);
    let top = (v.floor() as u32).min(height - 1);
    let right = (left + 1).min(width - 1);
    let bottom = (top + 1).min(height - 1);
    let fx = u - u.floor();
    let fy = v - v.floor();
    let texel = |x: u32, y: u32| {
        let start = (y as usize * width as usize + x as usize) * 4;
        [
            pixels[start],
            pixels[start + 1],
            pixels[start + 2],
            pixels[start + 3],
        ]
    };
    let a = texel(left, top);
    let b = texel(right, top);
    let c = texel(left, bottom);
    let d = texel(right, bottom);
    let mut sample = [0u8; 4];
    for i in 0..4 {
        let top_row = f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx;
        let bottom_row = f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx;
        sample[i] = (top_row * (1.0 - fy) + bottom_row * fy + 0.5) as u8;
    }
    sample
}

/// Blends a premultiplied RGBA `sample` over a premultiplied pixel at
/// `alpha`, the shape's coverage in 0..=255.
///
/// The coverage scales the premultiplied sample, and the pixel keeps the
/// part of itself that the effective source alpha, the sample's own alpha
/// times the coverage, leaves.
pub(crate) fn blend_image(target: &mut [u8; 4], sample: [u8; 4], alpha: u32) {
    let a = (u32::from(sample[3]) * alpha + 127) / 255;
    let rest = 255 - a;
    let mix =
        |source: u32, target: u8| ((source * 255 + u32::from(target) * rest + 127) / 255) as u8;
    for i in 0..3 {
        let src = (u32::from(sample[i]) * alpha + 127) / 255;
        target[i] = mix(src, target[i]);
    }
    target[3] = mix(a, target[3]);
}

/// Returns `channel` multiplied by `alpha` out of 255, rounded.
pub(crate) fn premultiply(channel: u8, alpha: u32) -> u8 {
    ((u32::from(channel) * alpha + 127) / 255) as u8
}
/// Builds a tiny-skia path from `path`, or `None` when it has no segment
/// tiny-skia can draw.
pub(crate) fn skia_path(path: &Path) -> Option<tiny_skia::Path> {
    let mut builder = tiny_skia::PathBuilder::new();
    for segment in path.segments() {
        match *segment {
            Segment::MoveTo(to) => builder.move_to(to.x, to.y),
            Segment::LineTo(to) => builder.line_to(to.x, to.y),
            Segment::QuadTo(control, to) => builder.quad_to(control.x, control.y, to.x, to.y),
            Segment::CubicTo(first, second, to) => {
                builder.cubic_to(first.x, first.y, second.x, second.y, to.x, to.y);
            }
            Segment::Close => builder.close(),
            // A segment added after this renderer draws nothing here.
            _ => {}
        }
    }
    builder.finish()
}

/// Builds an antialiased tiny-skia paint of `color`.
pub(crate) fn skia_paint(color: Color) -> tiny_skia::Paint<'static> {
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    paint
}

/// Builds the tiny-skia stroke `stroke` describes.
pub(crate) fn skia_stroke(stroke: &Stroke, path: &Path) -> tiny_skia::Stroke {
    tiny_skia::Stroke {
        width: stroke.width,
        miter_limit: stroke.effective_miter_limit(),
        line_cap: match stroke.cap {
            LineCap::Round => tiny_skia::LineCap::Round,
            LineCap::Square => tiny_skia::LineCap::Square,
            _ => tiny_skia::LineCap::Butt,
        },
        line_join: match stroke.join {
            LineJoin::Round => tiny_skia::LineJoin::Round,
            LineJoin::Bevel => tiny_skia::LineJoin::Bevel,
            _ => tiny_skia::LineJoin::Miter,
        },
        dash: stroke.dash.as_ref().and_then(|dash| {
            tiny_skia::StrokeDash::new(dash.pattern(path)?.collect(), dash.start())
        }),
    }
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
