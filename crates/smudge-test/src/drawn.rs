//! Runs of glyphs together with where and in which color a list draws them.

use std::ops::Deref;
use std::sync::Arc;

use smudge_core::geometry::{Color, Point};
use smudge_core::paint::{DisplayItem, DisplayList, GlyphRun, PaintOp, PositionedGlyph};

/// A run of glyphs with the origin and the color of its operation.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnRun {
    /// Where the positions in the run count from.
    pub origin: Point,
    /// The color that the glyphs paint with.
    pub color: Color,
    /// The run, which operations can share.
    pub run: Arc<GlyphRun>,
}

impl DrawnRun {
    /// Returns the operation that draws the run.
    pub fn op(self) -> PaintOp {
        PaintOp::Glyphs {
            origin: self.origin,
            color: self.color,
            run: self.run,
        }
    }

    /// Returns the glyphs where the operation draws them.
    pub fn placed(&self) -> impl Iterator<Item = PositionedGlyph> + '_ {
        self.glyphs.iter().map(|glyph| PositionedGlyph {
            id: glyph.id,
            x: self.origin.x + glyph.x,
            y: self.origin.y + glyph.y,
        })
    }
}

impl Deref for DrawnRun {
    type Target = GlyphRun;

    fn deref(&self) -> &GlyphRun {
        &self.run
    }
}

/// Returns `runs` as they are drawn at `origin` in `color`.
pub fn drawn_at(
    runs: impl IntoIterator<Item = GlyphRun>,
    origin: Point,
    color: Color,
) -> Vec<DrawnRun> {
    let drawn = |run| DrawnRun {
        origin,
        color,
        run: Arc::new(run),
    };
    runs.into_iter().map(drawn).collect()
}

/// Returns the operations that draw `runs` at `origin` in `color`.
pub fn glyph_ops(
    runs: impl IntoIterator<Item = GlyphRun>,
    origin: Point,
    color: Color,
) -> Vec<PaintOp> {
    let runs = drawn_at(runs, origin, color).into_iter();
    runs.map(DrawnRun::op).collect()
}

/// Returns the runs of glyphs that `list` draws, in paint order. Their origins
/// leave out the scopes around them.
pub fn drawn_runs(list: &DisplayList) -> Vec<DrawnRun> {
    let runs = list.items().iter().filter_map(|item| match item {
        DisplayItem::Op(PaintOp::Glyphs { origin, color, run }) => Some(DrawnRun {
            origin: *origin,
            color: *color,
            run: Arc::clone(run),
        }),
        _ => None,
    });
    runs.collect()
}
