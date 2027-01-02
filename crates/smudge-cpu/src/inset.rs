//! How much an inner shadow covers.

use std::ops::Range;

use crate::draw::coverage::{Curves, Row};
use crate::draw::{ShadowShape, Shape};

/// How far a blur reaches, in standard deviations.
const REACH: f32 = 3.0;

/// A rounded shape less its blurred hole, in physical pixels.
pub(crate) struct InsetShape {
    outer: Curves,
    hole: Hole,
}

enum Hole {
    None,
    Sharp(Curves),
    Soft(SoftHole),
}

/// A blurred hole.
pub(crate) struct SoftHole {
    shadow: ShadowShape,
    center: (f32, f32),
    /// The part that the blur does not reach: left, top, right and bottom.
    clear: [f32; 4],
}

impl SoftHole {
    /// Blurs `hole` by a positive standard `deviation`.
    pub(crate) fn new(hole: &Shape, deviation: f32) -> SoftHole {
        let radius = hole.radius.top_left;
        let margin = REACH * deviation + radius;
        SoftHole {
            shadow: ShadowShape::new(hole.x1 - hole.x0, hole.y1 - hole.y0, radius, deviation),
            center: (hole.x0 * 0.5 + hole.x1 * 0.5, hole.y0 * 0.5 + hole.y1 * 0.5),
            clear: [
                hole.x0 + margin,
                hole.y0 + margin,
                hole.x1 - margin,
                hole.y1 - margin,
            ],
        }
    }

    /// Returns how much is left around the hole at a point, from 0 to 1.
    pub(crate) fn left(&self, x: f32, y: f32) -> f32 {
        let [x0, y0, x1, y1] = self.clear;
        if x >= x0 && x <= x1 && y >= y0 && y <= y1 {
            return 0.0;
        }
        let (across, down) = ((x - self.center.0).abs(), (y - self.center.1).abs());
        1.0 - self.shadow.coverage(across, down)
    }
}

impl InsetShape {
    /// Cuts `hole` out of `outer`, blurred by `deviation`, which is zero for a
    /// sharp one.
    pub(crate) fn new(outer: Shape, hole: Option<Shape>, deviation: f32) -> InsetShape {
        InsetShape {
            outer: Curves::new(outer),
            hole: match hole {
                None => Hole::None,
                Some(hole) if deviation > 0.0 => Hole::Soft(SoftHole::new(&hole, deviation)),
                Some(hole) => Hole::Sharp(Curves::new(hole)),
            },
        }
    }

    /// Returns what covers the pixels in row `y`.
    pub(crate) fn row(&self, y: u32) -> InsetRow<'_> {
        InsetRow {
            outer: self.outer.row(y),
            hole: match &self.hole {
                Hole::None => HoleRow::None,
                Hole::Sharp(hole) => HoleRow::Sharp(hole.row(y)),
                Hole::Soft(hole) => HoleRow::Soft(hole, y as f32 + 0.5),
            },
        }
    }
}

/// One row of pixels of an [`InsetShape`].
pub(crate) struct InsetRow<'a> {
    outer: Row<'a>,
    hole: HoleRow<'a>,
}

enum HoleRow<'a> {
    None,
    Sharp(Row<'a>),
    Soft(&'a SoftHole, f32),
}

impl InsetRow<'_> {
    /// Returns the run of pixels where nothing is covered.
    pub(crate) fn clear(&self) -> Range<u32> {
        match &self.hole {
            HoleRow::None => 0..0,
            HoleRow::Sharp(hole) => {
                let run = hole.steady();
                if run.is_empty() || hole.coverage(run.start) < 1.0 {
                    0..0
                } else {
                    run
                }
            }
            HoleRow::Soft(hole, y) => {
                let [x0, y0, x1, y1] = hole.clear;
                if *y < y0 || *y > y1 || x0 >= x1 {
                    0..0
                } else {
                    (x0.ceil().max(0.0) as u32)..(x1.floor().max(0.0) as u32)
                }
            }
        }
    }

    /// Returns how much of the pixel in column `x` is covered, from 0 to 1.
    pub(crate) fn coverage(&self, x: u32) -> f32 {
        let outer = self.outer.coverage(x);
        if outer <= 0.0 {
            return 0.0;
        }
        outer
            * match &self.hole {
                HoleRow::None => 1.0,
                HoleRow::Sharp(hole) => 1.0 - hole.coverage(x),
                HoleRow::Soft(hole, y) => hole.left(x as f32 + 0.5, *y),
            }
    }
}

#[cfg(test)]
#[path = "inset_tests.rs"]
mod tests;
