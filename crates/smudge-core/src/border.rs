//! Borders whose sides have colors of their own.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use crate::brush::Brush;
use crate::geometry::{Corners, Point, Rect};
use crate::paint::PaintOp;
use crate::path::{Path, PathPaint};
use crate::style::Edges;

/// Pushes the border inside `rect`, with a brush for each side that draws.
///
/// Sides next to each other with the same brush are one shape. Two different
/// ones meet along a line across their corner, which a wider side moves away
/// from itself.
pub(crate) fn push_sides(
    rect: Rect,
    radius: Corners,
    widths: Edges<f32>,
    brushes: Edges<Option<Brush>>,
    out: &mut Vec<PaintOp>,
) {
    let widths = [widths.top, widths.right, widths.bottom, widths.left].map(|width| {
        if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        }
    });
    let brushes = [brushes.top, brushes.right, brushes.bottom, brushes.left]
        .map(|brush| brush.filter(|brush| brush.color().is_none_or(|color| color.a > 0)));
    let brush = |side: usize| {
        brushes[side % 4]
            .as_ref()
            .filter(|_| widths[side % 4] > 0.0)
    };
    let mut wide = (0..4).filter(|&side| widths[side] > 0.0).map(brush);
    // An opaque border is drawn whole first, so that nothing behind it shows
    // where two smoothed edges meet.
    let whole = wide.clone().next().flatten().filter(|&first| {
        wide.clone().all(|own| own == Some(first))
            || wide.all(|own| own.is_some_and(Brush::is_opaque))
    });
    if let Some(whole) = whole {
        let [top, right, bottom, left] = widths;
        out.push(PaintOp::StrokeSides {
            rect,
            radius,
            widths: Edges {
                top,
                right,
                bottom,
                left,
            },
            brush: whole.clone(),
        });
    }
    let ring = Ring::new(rect, radius, widths);
    let starts = (0..4).filter(|&side| brush(side) != brush(side + 3));
    for start in starts {
        let Some(own) = brush(start).filter(|own| Some(*own) != whole) else {
            continue;
        };
        let end = (start + 1..start + 4).find(|&side| brush(side) != Some(own));
        let path = ring.sides(start, end.unwrap_or(start + 4));
        out.push(PaintOp::Path(Arc::new(PathPaint::filled(
            path,
            own.clone(),
        ))));
    }
}

/// The corners of a border, clockwise from the upper left one. Each lies
/// between the side before it and the side with its number, which starts there.
struct Ring([Corner; 4]);

#[derive(Clone, Copy)]
struct Corner {
    /// Where the outer and the inner curve have their center.
    center: Point,
    outer: f32,
    /// The radii of the inner curve, or the point of a square inner corner.
    inner: Result<Point, Point>,
    /// The angle where the curves start, and the one where the sides meet.
    start: f32,
    split: f32,
}

impl Ring {
    fn new(rect: Rect, radius: Corners, widths: [f32; 4]) -> Ring {
        let most = (rect.width().min(rect.height()) / 2.0).max(0.0);
        let [top, right, bottom, left] = widths;
        let x0 = (rect.x0 + left).min(rect.x1);
        let y0 = (rect.y0 + top).min(rect.y1);
        let inner = Rect::new(
            x0,
            y0,
            (rect.x1 - right).max(x0),
            (rect.y1 - bottom).max(y0),
        );
        let corner = |index: usize, radius: f32, across: f32, along: f32| {
            let outer = radius.max(0.0).min(most);
            let is_left = index == 0 || index == 3;
            let is_top = index < 2;
            let pick = |low: bool, from: f32, to: f32| if low { from } else { to };
            let radii = Point {
                x: outer - across,
                y: outer - along,
            };
            let start = PI + index as f32 * FRAC_PI_2;
            let (before, own) = (widths[(index + 3) % 4], widths[index]);
            let share = if before + own > 0.0 {
                before / (before + own)
            } else {
                0.5
            };
            Corner {
                center: Point {
                    x: pick(is_left, rect.x0 + outer, rect.x1 - outer),
                    y: pick(is_top, rect.y0 + outer, rect.y1 - outer),
                },
                outer,
                inner: if radii.x > 0.0 && radii.y > 0.0 {
                    Ok(radii)
                } else {
                    Err(Point {
                        x: pick(is_left, inner.x0, inner.x1),
                        y: pick(is_top, inner.y0, inner.y1),
                    })
                },
                start,
                split: start + share * FRAC_PI_2,
            }
        };
        Ring([
            corner(0, radius.top_left, left, top),
            corner(1, radius.top_right, right, top),
            corner(2, radius.bottom_right, right, bottom),
            corner(3, radius.bottom_left, left, bottom),
        ])
    }

    /// Returns the shape of the sides from `from` up to `to`, which is at most
    /// four further.
    fn sides(&self, from: usize, to: usize) -> Path {
        let part = |at: usize| {
            let corner = self.0[at % 4];
            let start = if at == from {
                corner.split
            } else {
                corner.start
            };
            let end = if at == to {
                corner.split
            } else {
                corner.start + FRAC_PI_2
            };
            (corner, start, end)
        };
        let mut path = Path::new();
        for (corner, start, end) in (from..=to).map(part) {
            let outer = Point {
                x: corner.outer,
                y: corner.outer,
            };
            path = path.arc(corner.center, outer, start, end - start);
        }
        for (corner, start, end) in (from..=to).rev().map(part) {
            path = match corner.inner {
                Ok(radii) => path.arc(corner.center, radii, end, start - end),
                Err(point) => path.line_to(point),
            };
        }
        path.close()
    }
}

#[cfg(test)]
#[path = "border_tests.rs"]
mod tests;
