//! How much of each pixel a shape covers, one row of pixels at a time.

use std::ops::Range;

use super::Shape;

/// A shape with what its rows need, worked out once for all of them.
pub(crate) struct Curves {
    /// The left, top, right and bottom edge.
    edges: [f32; 4],
    /// The columns that lie wholly between the left and the right edge.
    columns: Range<u32>,
    /// The corners from the top left one clockwise, which is the order in
    /// which a pixel in the boxes of several corners looks for its own.
    corners: [Corner; 4],
}

/// The quarter ellipse of one corner.
struct Corner {
    /// The horizontal place of its center, where the corner's box ends.
    x: f32,
    /// The vertical place of its center, where the corner's box ends.
    y: f32,
    /// The horizontal radius, which is zero for a square corner.
    across: f32,
    /// The vertical radius.
    down: f32,
    /// Whether the corner is one of the two at the left.
    is_left: bool,
}

/// What the pixels of one row share.
#[derive(Clone, Copy)]
pub(crate) struct Row<'a> {
    /// The shape.
    curves: &'a Curves,
    /// How much of the row's height the shape covers.
    down: f32,
    /// The vertical place of the pixel centers.
    y: f32,
    /// A bit for each corner whose box the row crosses, in their order.
    crossed: u8,
}

/// Returns the first whole number from `x` on, or zero before that.
fn ceil(x: f32) -> u32 {
    let whole = x as u32;
    whole.saturating_add(u32::from((whole as f32) < x))
}

impl Curves {
    /// Prepares the rows of `shape`.
    pub(super) fn new(shape: Shape) -> Curves {
        let Shape { x0, y0, x1, y1, .. } = shape;
        let (radius, vertical) = (shape.radius, shape.vertical);
        let corner = |x, y, across, down, is_left| Corner {
            x,
            y,
            across,
            down,
            is_left,
        };
        let (across, down) = (radius.top_left, vertical.top_left);
        let top_left = corner(x0 + across, y0 + down, across, down, true);
        let (across, down) = (radius.top_right, vertical.top_right);
        let top_right = corner(x1 - across, y0 + down, across, down, false);
        let (across, down) = (radius.bottom_right, vertical.bottom_right);
        let bottom_right = corner(x1 - across, y1 - down, across, down, false);
        let (across, down) = (radius.bottom_left, vertical.bottom_left);
        let bottom_left = corner(x0 + across, y1 - down, across, down, true);
        Curves {
            edges: [x0, y0, x1, y1],
            columns: ceil(x0)..x1 as u32,
            corners: [top_left, top_right, bottom_right, bottom_left],
        }
    }

    /// Prepares the pixels of row `y`.
    #[inline]
    pub(crate) fn row(&self, y: u32) -> Row<'_> {
        let [_, y0, _, y1] = self.edges;
        let top = y as f32;
        let y = top + 0.5;
        let [top_left, top_right, bottom_right, bottom_left] = &self.corners;
        let bit = |is_crossed: bool, corner: &Corner, bit: u8| {
            u8::from(is_crossed && corner.across > 0.0) << bit
        };
        Row {
            curves: self,
            down: (y1.min(top + 1.0) - y0.max(top)).clamp(0.0, 1.0),
            y,
            crossed: bit(y < top_left.y, top_left, 0)
                | bit(y < top_right.y, top_right, 1)
                | bit(y > bottom_right.y, bottom_right, 2)
                | bit(y > bottom_left.y, bottom_left, 3),
        }
    }
}

impl<'a> Row<'a> {
    /// Returns whether the row lies above or below the shape.
    pub(super) fn is_empty(&self) -> bool {
        self.down == 0.0
    }

    /// Yields the corners whose boxes the row crosses.
    fn corners(self) -> impl Iterator<Item = &'a Corner> {
        let corners = self.curves.corners.iter().enumerate();
        corners
            .filter(move |(at, _)| self.crossed >> at & 1 != 0)
            .map(|(_, corner)| corner)
    }

    /// Returns a run of pixels that lie wholly between the left and the right
    /// edge and inside every corner's curve, which all share one coverage.
    #[inline]
    pub(crate) fn steady(&self) -> Range<u32> {
        if self.is_empty() {
            return 0..0;
        }
        let Range { mut start, mut end } = self.curves.columns;
        if self.crossed != 0 {
            for corner in self.corners() {
                if corner.is_left {
                    start = start.max(corner.first_inside(self.y));
                } else {
                    end = end.min(corner.last_inside(self.y));
                }
            }
        }
        start..end.max(start)
    }

    /// Returns a run of pixels of the band between this shape and the one
    /// inside it, which all share one coverage.
    #[inline]
    pub(crate) fn steady_around(&self, inner: &Row<'_>) -> Range<u32> {
        let mut run = self.steady();
        // A run inside the inner shape can reach into a corner of the outer
        // one when the sides differ, where the outer coverage falls below one,
        // so the run keeps clear of both.
        if !inner.is_empty() {
            let hole = inner.steady();
            run.start = run.start.max(hole.start);
            run.end = run.end.min(hole.end).max(run.start);
        }
        run
    }

    /// Returns how much of the row's pixel in column `x` the shape covers,
    /// from 0 to 1.
    ///
    /// Along the straight edges this is the exact area of the pixel inside the
    /// shape. Inside a corner's box it is also limited by the distance from
    /// the pixel center to the corner's curve, which approximates the area
    /// the curve cuts off. A square corner has no box, so its pixels keep the
    /// exact area.
    #[inline]
    pub(crate) fn coverage(&self, x: u32) -> f32 {
        let [x0, _, x1, _] = self.curves.edges;
        let left = x as f32;
        let area = (x1.min(left + 1.0) - x0.max(left)).clamp(0.0, 1.0) * self.down;
        if area == 0.0 || self.crossed == 0 {
            return area;
        }
        let center = left + 0.5;
        let corner = self.corners().find(|corner| {
            if corner.is_left {
                center < corner.x
            } else {
                center > corner.x
            }
        });
        corner.map_or(area, |corner| {
            area.min((corner.depth(center, self.y) + 0.5).clamp(0.0, 1.0))
        })
    }
}

impl Corner {
    /// Returns a column from which on the row at `y` lies wholly inside the
    /// curve of this left corner.
    ///
    /// Toward the end of the corner's box the distance to a circle's center
    /// never grows, rounding included. A column that the curve leaves whole is
    /// therefore followed by such columns only.
    fn first_inside(&self, y: f32) -> u32 {
        let end = ceil(self.x);
        let guess = ceil(self.x - self.reach(y) - 0.5);
        let mut near = guess..end.min(guess.saturating_add(2));
        near.find(|x| self.is_whole(*x, y)).unwrap_or(end)
    }

    /// Returns a column up to which the row at `y` lies wholly inside the
    /// curve of this right corner.
    fn last_inside(&self, y: f32) -> u32 {
        let start = self.x as u32;
        let guess = (self.x + self.reach(y) + 0.5) as u32;
        let near = start.max(guess.saturating_sub(2))..guess;
        let found = near.rev().find(|x| self.is_whole(*x, y));
        found.map_or(start, |x| x + 1)
    }

    /// Returns about how far from the center the row at `y` stays half a pixel
    /// inside the curve. An ellipse has no such part here.
    fn reach(&self, y: f32) -> f32 {
        if self.across != self.down {
            return 0.0;
        }
        let (radius, dy) = (self.across - 0.5, y - self.y);
        (radius * radius - dy * dy).max(0.0).sqrt()
    }

    /// Returns whether the curve cuts nothing off the pixel in column `x`.
    fn is_whole(&self, x: u32, y: f32) -> bool {
        self.across == self.down && self.depth(x as f32 + 0.5, y) + 0.5 >= 1.0
    }

    /// Returns how far inside the curve the point `(x, y)` lies, which is
    /// negative outside it.
    #[inline]
    fn depth(&self, x: f32, y: f32) -> f32 {
        let (rx, ry) = (self.across, self.down);
        let (dx, dy) = (x - self.x, y - self.y);
        if rx == ry {
            // The squares fit an `f64` without overflow, and its square root is
            // rounded the same way on every platform, unlike `hypot`.
            let (dx, dy) = (f64::from(dx), f64::from(dy));
            return rx - (dx * dx + dy * dy).sqrt() as f32;
        }
        // The level of the ellipse's equation over the length of its
        // gradient, which is the distance to the curve near it.
        let (u, v) = (dx / rx, dy / ry);
        let gradient = 2.0 * ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
        if gradient > 0.0 {
            (1.0 - u * u - v * v) / gradient
        } else {
            rx.min(ry)
        }
    }
}

#[cfg(test)]
#[path = "coverage_tests.rs"]
mod tests;
