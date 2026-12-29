//! Damage accumulation in physical pixel tiles.
//!
//! The paint pass reports logical bounds and their clips. After rounding and
//! clipping in physical pixels, the accumulator bounds damage within each
//! touched tile. Runs of adjacent tiles share one repaint rectangle, and
//! identical runs in consecutive rows can share it too.

use crate::filter::grown;
use crate::geometry::{PixelRect, Rect};
use crate::moves::{self, MOST};
use crate::sort::sort_by_key;

const TILE_SIZE: u32 = 32;
const MAX_GRID_TILES: u64 = 256 * 1024;
const FULL_FRAME_RATIO: (u64, u64) = (3, 5);

/// A logical rectangle a node painted, with the clip it was drawn under.
///
/// The two are kept apart because a renderer applies a clip in physical
/// pixels: it draws a pixel when any part of it lies inside the clip. Damage
/// that intersected the two in logical space first would miss the pixels a
/// clip edge only partly covers.
#[derive(Copy, Clone, Debug)]
struct ClippedRect {
    /// The union of the node's paint operation bounds, before clipping.
    bounds: Rect,
    /// The rectangle the node was clipped to.
    clip: Rect,
    /// A second clip nested inside `clip`, such as the rectangle inside a
    /// node's border that its inner operations draw in.
    inside: Option<Rect>,
    /// The number of the scroll that moved it, or 0.
    scroll: u8,
}

/// Collects logical damage rectangles and turns them into a small set of
/// physical pixel rectangles that cover every damaged pixel.
///
/// The buffers are reused across frames, so a steady frame does not allocate
/// once they have grown to the size it needs.
#[derive(Debug, Default)]
pub(crate) struct DamageAccumulator {
    /// Logical rectangles added since the last clear, each with the clip it
    /// was drawn under, in the order they were added.
    clipped: Vec<ClippedRect>,
    /// Whether the whole surface must be repainted.
    full: bool,
    /// Whether any damage stands for the whole surface.
    whole: bool,
    /// The physical rectangles produced by the last [`DamageAccumulator::finish`].
    out: Vec<PixelRect>,
    /// The pixel area the rectangles covered after conversion and before the
    /// merge step, recorded by the last [`DamageAccumulator::finish`].
    pre_merge_pixels: u64,
    /// Physical input rectangles retained separately from the merged output.
    physical: Vec<PixelRect>,
    /// Tile scratch reused across frames.
    grid: TileGrid,
    /// Sorted slab edges used for surfaces that exceed the tile table.
    union_edges: Vec<u32>,
    /// The number of the scroll that moves what is added now, or 0.
    pub(crate) scroll: u8,
    /// The pixels that surround what each scroll moved, by its number less one,
    /// as the last [`DamageAccumulator::finish`] found them.
    hulls: [PixelRect; MOST],
    /// The damage that no scroll made, found then as well.
    others: Vec<PixelRect>,
    /// What [`DamageAccumulator::set_readers`] took last.
    readers: Vec<(PixelRect, u32)>,
}

impl DamageAccumulator {
    /// Creates an accumulator with nothing to repaint.
    pub(crate) fn new() -> DamageAccumulator {
        DamageAccumulator::default()
    }

    /// Adds the part of `bounds` that a renderer can draw inside `clip`.
    ///
    /// A renderer draws a pixel when any part of it lies inside the clip, so
    /// the intersection is taken after both rectangles are rounded outward to
    /// physical pixels. A node that a clip cuts off entirely, whose bounds
    /// only touch the clip edge, still damages the pixels that edge passes
    /// through.
    ///
    /// A pair where either rectangle covers no area is ignored. A rectangle
    /// whose coordinates are not finite is dropped when the damage is finished,
    /// because it maps to no pixel.
    pub(crate) fn add_clipped(&mut self, bounds: Rect, clip: Rect) {
        if bounds.is_empty() || clip.is_empty() {
            return;
        }
        self.clipped.push(ClippedRect {
            bounds,
            clip,
            inside: None,
            scroll: self.scroll,
        });
    }

    /// Adds the part of `bounds` that a renderer can draw inside both `clip`
    /// and `inside`, a clip nested within it.
    ///
    /// Each clip is rounded outward to physical pixels on its own before the
    /// intersection, as a renderer applies nested clips, so this covers every
    /// pixel the nested clips let through. It behaves like
    /// [`DamageAccumulator::add_clipped`] otherwise.
    pub(crate) fn add_clipped_inside(&mut self, bounds: Rect, clip: Rect, inside: Rect) {
        if bounds.is_empty() || clip.is_empty() || inside.is_empty() {
            return;
        }
        self.clipped.push(ClippedRect {
            bounds,
            clip,
            inside: Some(inside),
            scroll: self.scroll,
        });
    }

    /// Takes everything that `other` collected, which is empty then.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn append(&mut self, other: &mut DamageAccumulator) {
        self.full |= other.full;
        self.clipped.append(&mut other.clipped);
        other.clear();
    }

    /// Marks the whole surface as damaged when there are more than `most`
    /// rectangles, so that a surface which draws no frames collects no more.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn limit(&mut self, most: usize) {
        if self.clipped.len() > most {
            self.clipped.clear();
            self.full = true;
        }
    }

    /// Returns the rectangles of the last [`DamageAccumulator::finish`].
    pub(crate) fn finished(&self) -> &[PixelRect] {
        &self.out
    }

    /// Marks the whole surface as damaged.
    ///
    /// This overrides the rectangles added around it: the finished damage is
    /// one rectangle covering the surface.
    pub(crate) fn add_full(&mut self) {
        self.full = true;
    }

    /// Says whether the damage names its areas, as it does at first, or is
    /// the whole surface once anything in it is damaged.
    pub(crate) fn set_areas(&mut self, areas: bool) {
        self.whole = !areas;
    }

    /// Returns `true` when nothing needs repainting.
    ///
    /// Only the rectangles added so far are considered, so a rectangle that
    /// turns out to lie outside the surface still counts as damage here.
    pub(crate) fn is_empty(&self) -> bool {
        !self.full && self.clipped.is_empty()
    }

    /// Converts the collected rectangles to physical pixels, merges them, and
    /// clamps them to the surface.
    ///
    /// Every returned rectangle is non-empty and inside the surface. They do
    /// not overlap, and together they cover every pixel the inputs touch.
    /// A single clipped rectangle passes through unchanged. With multiple
    /// rectangles, the output becomes the full surface when the damage bounds
    /// inside the tiles cover more than three fifths of the surface. A surface
    /// too large for the tile table uses the exact union instead.
    ///
    /// Without areas, which [`DamageAccumulator::set_areas`] turns off, the
    /// output is the full surface as soon as one input touches a pixel of it.
    ///
    /// The internal buffers are retained across frames.
    pub(crate) fn finish(
        &mut self,
        scale: f32,
        surface_width: u32,
        surface_height: u32,
    ) -> &[PixelRect] {
        self.out.clear();
        self.grid.clear();
        self.pre_merge_pixels = 0;
        if moves::FOUND {
            self.hulls = Default::default();
            self.others.clear();
        }
        let Some(surface) = surface_rect(surface_width, surface_height) else {
            return &self.out;
        };
        if self.full {
            self.pre_merge_pixels = surface.area();
            self.out.push(surface);
            return &self.out;
        }
        let mut inputs = 0;
        let scrolled = moves::FOUND && self.clipped.iter().any(|rect| rect.scroll > 0);
        for rect in &self.clipped {
            let bounds = PixelRect::from_logical(rect.bounds, scale, surface_width, surface_height);
            let mut clip = PixelRect::from_logical(rect.clip, scale, surface_width, surface_height);
            if let Some(inside) = rect.inside {
                clip = clip.and_then(|clip| {
                    PixelRect::from_logical(inside, scale, surface_width, surface_height)
                        .and_then(|inside| inside.intersect(clip))
                });
            }
            if let (Some(bounds), Some(clip)) = (bounds, clip)
                && let Some(intersection) = bounds.intersect(clip)
            {
                if self.whole {
                    self.pre_merge_pixels = surface.area();
                    self.out.push(surface);
                    return &self.out;
                }
                self.pre_merge_pixels = self.pre_merge_pixels.saturating_add(intersection.area());
                inputs += 1;
                if scrolled && rect.scroll > 0 {
                    let hull = &mut self.hulls[usize::from(rect.scroll) - 1];
                    *hull = hull.union(intersection);
                } else if scrolled {
                    gather(&mut self.others, intersection);
                }
                gather(&mut self.out, intersection);
            }
        }
        if (self.read_behind() || inputs > 1) && !self.out.is_empty() {
            self.merge(surface);
        }
        &self.out
    }

    /// Takes the parts of the surface that show what lies behind them blurred, in
    /// paint order, each with how far a pixel behind it reaches.
    pub(crate) fn set_readers(&mut self, readers: impl Iterator<Item = (PixelRect, u32)>) {
        self.readers.clear();
        self.readers.extend(readers);
    }

    /// Adds what the damage changes in the parts that show it blurred, and
    /// returns whether there are any.
    fn read_behind(&mut self) -> bool {
        self.physical.clear();
        for &(area, reach) in &self.readers {
            for at in 0..self.out.len() {
                if let Some(changed) = grown(self.out[at], reach).intersect(area) {
                    self.physical.push(changed);
                }
            }
            for changed in self.physical.drain(..) {
                gather(&mut self.out, changed);
            }
        }
        !self.readers.is_empty()
    }

    /// Returns what surrounds the content that each scroll moved, and the damage
    /// that no scroll made, from the last [`DamageAccumulator::finish`]. The
    /// whole surface as damage tells neither.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub(crate) fn scrolled(&self) -> Option<(&[PixelRect; MOST], &[PixelRect])> {
        let scrolled = self.hulls.iter().any(|hull| hull.area() > 0);
        (scrolled && !self.full && !self.whole).then_some((&self.hulls, &self.others))
    }

    /// Returns a few rectangles that cover `rects`, which lie on the surface.
    #[cfg_attr(
        any(target_arch = "wasm32", target_os = "android"),
        allow(dead_code, reason = "a frame there has no moves")
    )]
    pub(crate) fn cover(&mut self, rects: &[PixelRect], width: u32, height: u32) -> &[PixelRect] {
        self.out.clear();
        self.grid.clear();
        for rect in rects {
            gather(&mut self.out, *rect);
        }
        if let Some(surface) = surface_rect(width, height) {
            self.merge(surface);
        }
        &self.out
    }

    /// Behaves like [`DamageAccumulator::finish`], and also returns the pixel
    /// area the rectangles covered after conversion and before the merge step
    /// collapsed them, counting an overlap once per rectangle.
    ///
    /// The frame pipeline records this with the time the call took, so a run
    /// can see what the merge step does to the damage.
    pub(crate) fn finish_measured(
        &mut self,
        scale: f32,
        surface_width: u32,
        surface_height: u32,
    ) -> (&[PixelRect], u64) {
        self.finish(scale, surface_width, surface_height);
        let pixels = self.pre_merge_pixels;
        (self.out.as_slice(), pixels)
    }

    /// Removes every collected rectangle, keeping the allocated capacity.
    pub(crate) fn clear(&mut self) {
        self.clipped.clear();
        self.out.clear();
        self.grid.clear();
        self.full = false;
    }

    fn merge(&mut self, surface: PixelRect) {
        let (num, denom) = FULL_FRAME_RATIO;
        let area = surface.area();
        let limit = area / denom * num + area % denom * num / denom;
        if self.out.iter().any(|rect| rect.area() > limit) {
            self.out.clear();
            self.out.push(surface);
            return;
        }
        if self.out.len() == 1 {
            return;
        }

        std::mem::swap(&mut self.out, &mut self.physical);
        self.out.clear();
        let columns = surface.width.div_ceil(TILE_SIZE);
        let rows = surface.height.div_ceil(TILE_SIZE);
        let tiles = u64::from(columns) * u64::from(rows);
        let covered = if tiles <= MAX_GRID_TILES {
            self.grid.merge(
                &self.physical,
                columns as usize,
                tiles as usize,
                &mut self.out,
                limit,
            )
        } else {
            exact_union(
                &mut self.physical,
                &mut self.union_edges,
                &mut self.out,
                limit,
            )
        };
        if covered > limit {
            self.out.clear();
            self.out.push(surface);
        }
    }
}

/// Retains the tile table and tracks occupied cells so empty rows need not be
/// visited when clearing the grid or emitting runs.
#[derive(Debug, Default)]
struct TileGrid {
    /// Per-tile bounds, with zero width for unoccupied tiles.
    bounds: Vec<PixelRect>,
    /// Flat indices of tiles that must be emitted and cleared.
    occupied: Vec<usize>,
    /// Runs in the previous row, eligible for vertical merging.
    previous: Vec<Run>,
    /// Runs gathered for the row being emitted.
    current: Vec<Run>,
}

/// An occupied column span in a single tile row.
#[derive(Debug)]
struct Run {
    /// First occupied column.
    start: usize,
    /// Last occupied column, inclusive.
    end: usize,
    /// Index of the output rectangle carrying this run.
    output: usize,
}

impl TileGrid {
    fn clear(&mut self) {
        for index in self.occupied.drain(..) {
            self.bounds[index] = PixelRect::default();
        }
    }

    fn merge(
        &mut self,
        inputs: &[PixelRect],
        columns: usize,
        tiles: usize,
        out: &mut Vec<PixelRect>,
        limit: u64,
    ) -> u64 {
        if self.bounds.len() < tiles {
            self.bounds.resize(tiles, PixelRect::default());
        }
        let mut covered = 0;
        for rect in inputs {
            covered += self.mark(*rect, columns);
            if covered > limit {
                return covered;
            }
        }
        self.emit_runs(columns, out);
        covered
    }

    fn mark(&mut self, rect: PixelRect, columns: usize) -> u64 {
        let right = rect.x + rect.width;
        let bottom = rect.y + rect.height;
        let mut added = 0;
        for row in rect.y / TILE_SIZE..=(bottom - 1) / TILE_SIZE {
            let top = rect.y.max(row * TILE_SIZE);
            let end_y = bottom.min((row * TILE_SIZE).saturating_add(TILE_SIZE));
            for col in rect.x / TILE_SIZE..=(right - 1) / TILE_SIZE {
                let left = rect.x.max(col * TILE_SIZE);
                let end_x = right.min((col * TILE_SIZE).saturating_add(TILE_SIZE));
                let part = PixelRect {
                    x: left,
                    y: top,
                    width: end_x - left,
                    height: end_y - top,
                };
                let index = row as usize * columns + col as usize;
                let tile = &mut self.bounds[index];
                if tile.width == 0 {
                    self.occupied.push(index);
                    *tile = part;
                    added += part.area();
                } else {
                    let merged = tile.union(part);
                    added += merged.area() - tile.area();
                    *tile = merged;
                }
            }
        }
        added
    }

    fn emit_runs(&mut self, columns: usize, out: &mut Vec<PixelRect>) {
        sort_by_key(&mut self.occupied, |at| *at);
        self.previous.clear();
        let mut next_row = 0;
        for mut row_tiles in self.occupied.chunk_by(|a, b| a / columns == b / columns) {
            let row = row_tiles[0] / columns;
            if row != next_row {
                self.previous.clear();
            }
            next_row = row + 1;
            self.current.clear();
            let mut previous = self.previous.iter().peekable();
            while let Some((&first, rest)) = row_tiles.split_first() {
                let mut last = first;
                let mut bounds = self.bounds[first];
                let mut count = 0;
                for &index in rest {
                    if index != last + 1 {
                        break;
                    }
                    last = index;
                    bounds = bounds.union(self.bounds[index]);
                    count += 1;
                }
                row_tiles = &rest[count..];
                let start = first % columns;
                let end = last % columns;
                while previous.next_if(|run| run.start < start).is_some() {}
                let output = if let Some(run) =
                    previous.next_if(|run| run.start == start && run.end == end)
                {
                    out[run.output] = out[run.output].union(bounds);
                    run.output
                } else {
                    out.push(bounds);
                    out.len() - 1
                };
                self.current.push(Run { start, end, output });
            }
            std::mem::swap(&mut self.previous, &mut self.current);
        }
    }
}

/// Unions rectangles in horizontal slabs defined by their vertical edges.
/// This keeps oversized surface dimensions from driving allocation or work.
fn exact_union(
    inputs: &mut [PixelRect],
    edges: &mut Vec<u32>,
    out: &mut Vec<PixelRect>,
    limit: u64,
) -> u64 {
    edges.clear();
    edges.extend(
        inputs
            .iter()
            .flat_map(|rect| [rect.y, rect.y + rect.height]),
    );
    sort_by_key(edges, |edge| *edge);
    edges.dedup();
    sort_by_key(inputs, |rect| rect.x);
    let mut covered = 0;
    for slab in edges.windows(2) {
        let (top, bottom) = (slab[0], slab[1]);
        let intervals = inputs
            .iter()
            .filter(|rect| rect.y <= top && rect.y + rect.height >= bottom);
        let mut last: Option<PixelRect> = None;
        for rect in intervals {
            let right = rect.x + rect.width;
            if let Some(span) = &mut last
                && rect.x <= span.x + span.width
            {
                span.width = (span.x + span.width).max(right) - span.x;
                continue;
            }
            if let Some(span) = last {
                covered += span.area();
                out.push(span);
            }
            last = Some(PixelRect {
                x: rect.x,
                y: top,
                width: rect.width,
                height: bottom - top,
            });
        }
        if let Some(span) = last {
            covered += span.area();
            out.push(span);
        }
        if covered > limit {
            break;
        }
    }
    covered
}

/// Returns the rectangle covering the whole surface, or `None` when the surface
/// has no pixel.
fn surface_rect(width: u32, height: u32) -> Option<PixelRect> {
    if width == 0 || height == 0 {
        return None;
    }
    Some(PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    })
}

/// Adds `rect` to `rects`, or grows one of the last ones by it where the two
/// cover a rectangle together.
///
/// A node that moves damages where it was and where it is, inside what the node
/// around it damaged just before. A scroll adds both for every node it moves,
/// so most of them end here instead of in every tile they touch.
fn gather(rects: &mut Vec<PixelRect>, rect: PixelRect) {
    const RECENT: usize = 3;
    for last in rects.iter_mut().rev().take(RECENT) {
        let both = last.union(rect);
        let shared = last.intersect(rect).map_or(0, PixelRect::area);
        if both.area() - last.area() == rect.area() - shared {
            *last = both;
            return;
        }
    }
    rects.push(rect);
}

#[cfg(test)]
#[path = "damage_tests.rs"]
mod tests;
