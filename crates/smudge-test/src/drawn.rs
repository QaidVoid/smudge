//! Runs of glyphs together with where and with what a list draws them.

use std::ops::Deref;
use std::sync::Arc;

use smudge_core::brush::Brush;
use smudge_core::geometry::{Color, Point};
use smudge_core::paint::{DisplayItem, DisplayList, GlyphRun, PaintOp, PositionedGlyph};

/// A run of glyphs with the origin and the brush of its operation.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnRun {
    /// Where the positions in the run count from.
    pub origin: Point,
    /// What the glyphs are painted with.
    pub brush: Brush,
    /// The run, which operations can share.
    pub run: Arc<GlyphRun>,
}

impl DrawnRun {
    /// Returns the operation that draws the run.
    pub fn op(self) -> PaintOp {
        PaintOp::Glyphs {
            origin: self.origin,
            brush: self.brush,
            run: self.run,
        }
    }

    /// Returns the one color of the glyphs, or the first of their gradient.
    pub fn color(&self) -> Color {
        self.brush.stand_in()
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

/// Returns `runs` as they are drawn at `origin` with `brush`.
pub fn drawn_at(
    runs: impl IntoIterator<Item = GlyphRun>,
    origin: Point,
    brush: impl Into<Brush>,
) -> Vec<DrawnRun> {
    let brush = brush.into();
    let drawn = |run| DrawnRun {
        origin,
        brush: brush.clone(),
        run: Arc::new(run),
    };
    runs.into_iter().map(drawn).collect()
}

/// Returns the operations that draw `runs` at `origin` with `brush`.
pub fn glyph_ops(
    runs: impl IntoIterator<Item = GlyphRun>,
    origin: Point,
    brush: impl Into<Brush>,
) -> Vec<PaintOp> {
    let runs = drawn_at(runs, origin, brush).into_iter();
    runs.map(DrawnRun::op).collect()
}

/// Returns the runs of glyphs that `list` draws, in paint order. Their origins
/// leave out the scopes around them.
pub fn drawn_runs(list: &DisplayList) -> Vec<DrawnRun> {
    let runs = list.items().iter().filter_map(|item| match item {
        DisplayItem::Op(PaintOp::Glyphs { origin, brush, run }) => Some(DrawnRun {
            origin: *origin,
            brush: brush.clone(),
            run: Arc::clone(run),
        }),
        _ => None,
    });
    runs.collect()
}
