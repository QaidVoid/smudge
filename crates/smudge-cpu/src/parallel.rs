//! Native dispatch for large damaged regions, using disjoint rows of the surface.

use std::thread;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, PixelRect};
use smudge_core::paint::{DisplayItem, PaintOp};

use super::{Format, Painter, Scratch, ShownGlow, paint_rect, serial_canvas};
use crate::draw::{Canvas, GlyphMasks, PlannedOp, RasterPlan, Step, Surface, warm_glyphs};
use crate::filters::Pictures;
use crate::glyph_cache::GlyphCache;

/// Height of a tile row, in physical pixels.
const ROWS: u32 = 32;
/// Minimum damaged area that can use more than one thread.
const MIN_PIXELS: u64 = 500_000;
/// Counts the caller and all spawned workers.
pub(super) const MAX_WORKERS: usize = 4;

/// A partition into contiguous row ranges, with gaps allowed only outside damage.
pub(super) struct Bands {
    rows: [PixelRect; MAX_WORKERS],
    count: usize,
}

impl Bands {
    /// Splits large damage at tile row boundaries. Empty ranges get no worker.
    pub(super) fn new(
        surface: Surface,
        damage: &[PixelRect],
        limit: Option<usize>,
    ) -> Option<Self> {
        if limit.is_some_and(|limit| limit < 2)
            || u64::from(surface.width) * u64::from(surface.height) < MIN_PIXELS
        {
            return None;
        }
        let mut pixels = 0u64;
        let mut largest = 0;
        let mut top = surface.height;
        let mut bottom = 0;
        for rect in damage
            .iter()
            .filter(|rect| rect.width > 0 && rect.height > 0)
        {
            let area = rect.area();
            pixels = pixels.saturating_add(area);
            largest = largest.max(area);
            top = top.min(rect.y);
            bottom = bottom.max(rect.y + rect.height);
        }
        if pixels < MIN_PIXELS || (largest < MIN_PIXELS && !disjoint_damage(damage)) {
            return None;
        }
        let first_tile = top / ROWS;
        let tiles = bottom.div_ceil(ROWS) - first_tile;
        let count = limit
            .unwrap_or_else(|| thread::available_parallelism().map_or(1, usize::from))
            .min(MAX_WORKERS)
            .min(tiles as usize);
        if count < 2 {
            return None;
        }
        let mut rows = [PixelRect::default(); MAX_WORKERS];
        let mut active = 0;
        let mut start = top;
        for index in 1..=count as u32 {
            let end = if index == count as u32 {
                bottom
            } else {
                (first_tile + tiles * index / count as u32) * ROWS
            };
            let band = PixelRect {
                x: 0,
                y: start,
                width: surface.width,
                height: end - start,
            };
            if damage.iter().any(|rect| rect.intersect(band).is_some()) {
                rows[active] = band;
                active += 1;
            }
            start = end;
        }
        (active > 1).then_some(Self {
            rows,
            count: active,
        })
    }

    /// Lends the pixel slice of `band`, consuming the skipped rows and the
    /// band. The last row of the surface can end without its padding.
    fn take<'a>(
        remaining: &mut &'a mut [u8],
        from: &mut u32,
        band: PixelRect,
        row: u32,
    ) -> &'a mut [u8] {
        let stride = row as usize * 4;
        let start = (band.y - *from) as usize * stride;
        let end = (start + band.height as usize * stride).min(remaining.len());
        let (used, rest) = std::mem::take(remaining).split_at_mut(end);
        *remaining = rest;
        *from = band.y + band.height;
        &mut used[start..]
    }
}

/// Only the read-only, thread-safe parts of a frame reach a worker.
struct RasterJob<'a> {
    row: u32,
    surface: Surface,
    items: &'a [DisplayItem],
    plan: &'a RasterPlan,
    damage: &'a [PixelRect],
    clear: Color,
    glyphs: &'a GlyphCache,
    glows: &'a [ShownGlow],
    pictures: Pictures<'a>,
    finish: Format,
}

impl RasterJob<'_> {
    /// Replays the plan within a band, in the original damage rectangle order.
    fn paint(&self, pixels: &mut [u8], band: PixelRect, scratch: &mut Scratch) {
        let mut canvas = Canvas {
            pixels,
            width: self.row,
            left: 0,
            top: band.y,
            surface: (self.surface.width, self.surface.height),
            scale: self.surface.scale,
            glyphs: GlyphMasks::Resident(self.glyphs),
            externals: None,
            paths: &mut scratch.paths,
            glows: self.glows,
            turn: None,
        };
        for part in self.damage.iter().filter_map(|rect| rect.intersect(band)) {
            paint_rect(
                &mut canvas,
                &mut scratch.layers,
                self.items,
                self.clear,
                self.plan,
                part,
                self.pictures,
            );
            self.finish.finish(&mut canvas, part);
        }
    }
}

impl Painter {
    /// Paints disjoint bands, then draws any safe external tail on the caller.
    /// A failure leaves the full serial repaint responsible for the output.
    pub(super) fn paint_bands(
        &mut self,
        pixels: &mut [u8],
        row: u32,
        surface: Surface,
        frame: &FrameOutput<'_>,
        format: Format,
        (bands, pictures): (Bands, Pictures<'_>),
    ) -> Option<usize> {
        let items = frame.list.items();
        let plan = self.plan.steps();
        if !collect_external_tail(&mut self.external_tail, plan, frame)
            || !warm_cache(&mut self.glyphs, plan, items, surface.scale, frame.damage)
        {
            return None;
        }
        let defer_finish = !self.external_tail.is_empty();
        let job = RasterJob {
            row,
            surface,
            items,
            plan: &self.plan,
            damage: frame.damage,
            clear: frame.clear_color,
            glyphs: &self.glyphs,
            glows: &self.shown,
            pictures,
            finish: if defer_finish { Format::Rgba } else { format },
        };
        let started = thread::scope(|scope| {
            let mut remaining = &mut *pixels;
            let mut top = 0;
            let first = bands.rows[0];
            let caller_pixels = Bands::take(&mut remaining, &mut top, first, row);
            let job = &job;
            let mut started = true;
            for (&band, scratch) in bands.rows[1..bands.count].iter().zip(&mut self.workers) {
                let pixels = Bands::take(&mut remaining, &mut top, band, row);
                if thread::Builder::new()
                    .spawn_scoped(scope, move || job.paint(pixels, band, scratch))
                    .is_err()
                {
                    started = false;
                    break;
                }
            }
            if started {
                job.paint(caller_pixels, first, &mut self.scratch);
            }
            started
        });
        if !started {
            return None;
        }
        if defer_finish {
            let mut canvas = serial_canvas(
                pixels,
                row,
                surface,
                frame,
                &mut self.glyphs,
                &mut self.scratch.paths,
                &self.shown,
            );
            for &rect in frame.damage {
                for op in &self.external_tail {
                    if let Some(part) = op.area.intersect(rect)
                        && let DisplayItem::Op(item) = &items[op.index]
                    {
                        canvas.draw(item, part, op.offset);
                    }
                }
                format.finish(&mut canvas, rect);
            }
        }
        Some(bands.count)
    }
}

/// Finds external images that may be drawn after all worker operations.
/// A group, a transform or a coverage clip changes how the external blends, and later
/// overlapping drawing cannot move below it. With overlapping damage,
/// replaying an external per rectangle could blend it twice over the same
/// pixels.
fn collect_external_tail(
    tail: &mut Vec<PlannedOp>,
    plan: &[Step],
    frame: &FrameOutput<'_>,
) -> bool {
    tail.clear();
    let items = frame.list.items();
    let mut depth = 0;
    let mut is_turned = false;
    for step in plan {
        let op = match *step {
            Step::Op(op) => op,
            Step::Turn(turn) => {
                is_turned = turn.is_some();
                continue;
            }
            Step::Open { .. } | Step::Coverage { .. } | Step::Cut { .. } => {
                depth += 1;
                continue;
            }
            Step::Close => {
                depth -= 1;
                continue;
            }
            Step::Picture { area, .. } => {
                if tail.iter().any(|tail| tail.area.intersect(area).is_some()) {
                    return false;
                }
                continue;
            }
        };
        if let DisplayItem::Op(PaintOp::External { id, .. }) = &items[op.index] {
            let visible = frame
                .externals
                .get(*id)
                .is_some_and(|content| content.fallback.is_some())
                && frame
                    .damage
                    .iter()
                    .any(|rect| op.area.intersect(*rect).is_some());
            if visible {
                if depth != 0 || is_turned {
                    return false;
                }
                tail.push(op);
            }
        } else if tail.iter().any(|external| {
            external.area.intersect(op.area).is_some_and(|overlap| {
                frame
                    .damage
                    .iter()
                    .any(|rect| overlap.intersect(*rect).is_some())
            })
        }) {
            return false;
        }
    }
    tail.is_empty() || disjoint_damage(frame.damage)
}

/// Proves the rectangles do not overlap, with a fixed bound on comparisons.
/// Highly fragmented repairs take the serial path when this proof is needed.
fn disjoint_damage(damage: &[PixelRect]) -> bool {
    damage.len() <= 64
        && !damage.iter().enumerate().any(|(i, rect)| {
            damage[..i]
                .iter()
                .any(|previous| previous.intersect(*rect).is_some())
        })
}

/// Warms every glyph used in damaged pixels and rejects invalidation during
/// warming, so a worker only needs immutable cache lookups.
fn warm_cache(
    cache: &mut GlyphCache,
    plan: &[Step],
    items: &[DisplayItem],
    scale: f32,
    damage: &[PixelRect],
) -> bool {
    let epoch = cache.epoch();
    let mut is_turned = false;
    for step in plan {
        if let Step::Turn(turn) = step {
            is_turned = turn.is_some();
        }
        if let Step::Op(op) = step
            && let DisplayItem::Op(PaintOp::Glyphs { origin, brush, run }) = &items[op.index]
            && damage.iter().any(|rect| rect.intersect(op.area).is_some())
            && (!warm_glyphs(
                cache,
                run,
                *origin,
                brush.stand_in(),
                scale,
                op.offset,
                is_turned,
            ) || cache.epoch() != epoch)
        {
            return false;
        }
    }
    true
}
