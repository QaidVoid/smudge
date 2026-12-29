//! Turning, scaling, skewing and moving what is drawn.
//!
//! A [`Transform`] is what a style says about a node. It changes how the node
//! and everything in it are drawn and where the pointer finds them, and leaves
//! the layout as it is, so nothing around the node moves. An [`Affine`] is the
//! map of points that comes out of it, which is what a display list carries.
//!
//! ```
//! use smudge_core::transform::Transform;
//! use smudge_core::widget::panel;
//!
//! let card = panel().transform(Transform::new().rotate(-6.0).scale(1.1));
//! # let _ = card;
//! ```

use crate::geometry::{Point, Rect};
use crate::style::bounded_or;

/// How a node is drawn: scaled first, then skewed, then rotated, then moved.
///
/// The order is the same whichever order the methods are called in. A node
/// inside another one takes the transform of that one on top of its own, which
/// is the way to get any other order.
///
/// The point that a scale, a skew and a rotation leave in place is the center of
/// the node, or what
/// [`Element::transform_origin`](crate::element::Element::transform_origin)
/// sets. A number that is not a number counts as if it was not set, and a huge
/// one as a billion. With a scale of zero the node draws nothing, and the
/// pointer does not find it.
///
/// ```
/// use smudge_core::geometry::{Point, Rect};
/// use smudge_core::transform::Transform;
///
/// let turned = Transform::new().rotate(90.0).translate(10.0, 0.0);
/// let map = turned.around(Point { x: 50.0, y: 50.0 });
/// let corner = map.point(Point { x: 100.0, y: 50.0 });
/// assert!((corner.x - 60.0).abs() < 1e-3 && (corner.y - 100.0).abs() < 1e-3);
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Transform {
    /// The distance to the right and down, the degrees of the rotation, those
    /// of the two skews, and the two scales.
    pub(crate) parts: [f32; 7],
}

impl Default for Transform {
    fn default() -> Transform {
        Transform::new()
    }
}

impl Transform {
    /// Returns the transform that leaves everything where it is.
    pub const fn new() -> Transform {
        Transform {
            parts: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0],
        }
    }

    /// Moves the node by `x` to the right and `y` down, in logical pixels.
    #[must_use]
    pub const fn translate(mut self, x: f32, y: f32) -> Transform {
        self.parts[0] = x;
        self.parts[1] = y;
        self
    }

    /// Rotates the node clockwise by `degrees`.
    #[must_use]
    pub const fn rotate(mut self, degrees: f32) -> Transform {
        self.parts[2] = degrees;
        self
    }

    /// Slants the node: `x` degrees move its lower edge to the right against
    /// the upper one, and `y` degrees move its right edge down against the left
    /// one.
    #[must_use]
    pub const fn skew(mut self, x: f32, y: f32) -> Transform {
        self.parts[3] = x;
        self.parts[4] = y;
        self
    }

    /// Draws the node `factor` times as large.
    #[must_use]
    pub const fn scale(self, factor: f32) -> Transform {
        self.scale_xy(factor, factor)
    }

    /// Draws the node `x` times as wide and `y` times as high. A negative factor
    /// mirrors it.
    #[must_use]
    pub const fn scale_xy(mut self, x: f32, y: f32) -> Transform {
        self.parts[5] = x;
        self.parts[6] = y;
        self
    }

    /// Returns the map of points that leaves `origin` in place, apart from the
    /// distance that the transform moves everything.
    pub fn around(self, origin: Point) -> Affine {
        let part = |at: usize, unset: f32| f64::from(bounded_or(self.parts[at], unset));
        let (sin, cos) =
            quarter(part(2, 0.0)).unwrap_or_else(|| part(2, 0.0).to_radians().sin_cos());
        let tilt = |degrees: f64| match quarter(degrees) {
            Some((0.0, _)) => 0.0,
            _ => degrees.to_radians().tan(),
        };
        let (across, down) = (tilt(part(3, 0.0)), tilt(part(4, 0.0)));
        let (wide, high) = (part(5, 1.0), part(6, 1.0));
        let linear = [
            (cos - sin * down) * wide,
            (sin + cos * down) * wide,
            (cos * across - sin) * high,
            (sin * across + cos) * high,
        ];
        let (x, y) = (f64::from(origin.x), f64::from(origin.y));
        let [xx, xy, yx, yy] = linear;
        Affine::narrow([
            xx,
            xy,
            yx,
            yy,
            x + part(0, 0.0) - (xx * x + yx * y),
            y + part(1, 0.0) - (xy * x + yy * y),
        ])
    }
}

/// Returns the sine and the cosine of a whole number of quarter turns, which
/// are exact.
fn quarter(degrees: f64) -> Option<(f64, f64)> {
    let turns = degrees / 90.0;
    (turns.fract() == 0.0).then(|| match turns.rem_euclid(4.0) as u8 {
        0 => (0.0, 1.0),
        1 => (1.0, 0.0),
        2 => (0.0, -1.0),
        _ => (-1.0, 0.0),
    })
}

/// A map of points that keeps straight lines straight and parallel ones
/// parallel.
///
/// The point `(x, y)` goes to `(xx * x + yx * y + dx, xy * x + yy * y + dy)`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Affine {
    /// How far a step to the right goes to the right.
    pub xx: f32,
    /// How far a step to the right goes down.
    pub xy: f32,
    /// How far a step down goes to the right.
    pub yx: f32,
    /// How far a step down goes down.
    pub yy: f32,
    /// How far to the right the origin goes.
    pub dx: f32,
    /// How far down the origin goes.
    pub dy: f32,
}

impl Default for Affine {
    fn default() -> Affine {
        Affine::IDENTITY
    }
}

impl Affine {
    /// The map that leaves every point where it is.
    pub const IDENTITY: Affine = Affine {
        xx: 1.0,
        xy: 0.0,
        yx: 0.0,
        yy: 1.0,
        dx: 0.0,
        dy: 0.0,
    };

    /// Returns the map that moves every point by `by`.
    pub const fn translation(by: Point) -> Affine {
        Affine {
            dx: by.x,
            dy: by.y,
            ..Affine::IDENTITY
        }
    }

    /// Returns the map that multiplies both coordinates by `factor`.
    pub const fn scaling(factor: f32) -> Affine {
        Affine {
            xx: factor,
            yy: factor,
            ..Affine::IDENTITY
        }
    }

    fn wide(self) -> [f64; 6] {
        [self.xx, self.xy, self.yx, self.yy, self.dx, self.dy].map(f64::from)
    }

    fn narrow(parts: [f64; 6]) -> Affine {
        let [xx, xy, yx, yy, dx, dy] = parts.map(|part| part as f32);
        Affine {
            xx,
            xy,
            yx,
            yy,
            dx,
            dy,
        }
    }

    /// Returns the map that does this one first and then `next`.
    ///
    /// ```
    /// use smudge_core::geometry::Point;
    /// use smudge_core::transform::Affine;
    ///
    /// let map = Affine::scaling(2.0).then(Affine::translation(Point { x: 5.0, y: 0.0 }));
    /// assert_eq!(map.point(Point { x: 1.0, y: 1.0 }), Point { x: 7.0, y: 2.0 });
    /// ```
    #[must_use]
    #[inline(never)]
    pub fn then(self, next: Affine) -> Affine {
        let [xx, xy, yx, yy, dx, dy] = self.wide();
        let [nxx, nxy, nyx, nyy, ndx, ndy] = next.wide();
        Affine::narrow([
            nxx * xx + nyx * xy,
            nxy * xx + nyy * xy,
            nxx * yx + nyx * yy,
            nxy * yx + nyy * yy,
            nxx * dx + nyx * dy + ndx,
            nxy * dx + nyy * dy + ndy,
        ])
    }

    /// Returns where `point` goes.
    pub fn point(self, point: Point) -> Point {
        let [xx, xy, yx, yy, dx, dy] = self.wide();
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        Point {
            x: (xx * x + yx * y + dx) as f32,
            y: (xy * x + yy * y + dy) as f32,
        }
    }

    /// Returns the smallest upright rectangle around where `rect` goes. One that
    /// has an end at infinity, or goes there, gives the whole plane.
    #[inline(never)]
    pub fn rect(self, rect: Rect) -> Rect {
        let corner = |x, y| self.point(Point { x, y });
        let corners = [
            corner(rect.x0, rect.y0),
            corner(rect.x1, rect.y0),
            corner(rect.x0, rect.y1),
            corner(rect.x1, rect.y1),
        ];
        if !corners
            .iter()
            .all(|at| at.x.is_finite() && at.y.is_finite())
        {
            return Rect::new(
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::INFINITY,
            );
        }
        let [first, rest @ ..] = corners;
        let mut around = Rect::new(first.x, first.y, first.x, first.y);
        for at in rest {
            around.x0 = around.x0.min(at.x);
            around.y0 = around.y0.min(at.y);
            around.x1 = around.x1.max(at.x);
            around.y1 = around.y1.max(at.y);
        }
        around
    }

    /// Returns the map that leads back, or `None` when there is none: a map
    /// that flattens everything, such as a scale of zero on one axis, or one
    /// with a number that is not finite.
    #[inline(never)]
    pub fn inverse(self) -> Option<Affine> {
        let [xx, xy, yx, yy, dx, dy] = self.wide();
        let whole = xx * yy - yx * xy;
        let back = Affine::narrow([
            yy / whole,
            -xy / whole,
            -yx / whole,
            xx / whole,
            (yx * dy - yy * dx) / whole,
            (xy * dx - xx * dy) / whole,
        ]);
        let linear = [xx, xy, yx, yy].iter().any(|part| *part != 0.0);
        (linear && whole != 0.0 && self.is_finite() && back.is_finite()).then_some(back)
    }

    /// Returns how far the map moves everything when that is all it does, so a
    /// renderer can draw what it holds as upright and sharp as elsewhere.
    pub fn moved(self) -> Option<Point> {
        let [xx, xy, yx, yy, ..] = self.wide();
        let moves = [xx, xy, yx, yy] == [1.0, 0.0, 0.0, 1.0] && self.is_finite();
        moves.then_some(Point {
            x: self.dx,
            y: self.dy,
        })
    }

    /// Returns how much longer the map makes a line, on average over every
    /// direction.
    pub(crate) fn stretch(self) -> f64 {
        let [xx, xy, yx, yy, ..] = self.wide();
        (xx * yy - yx * xy).abs().sqrt()
    }

    /// Returns whether every number of the map is finite.
    pub fn is_finite(self) -> bool {
        self.wide().iter().all(|part| part.is_finite())
    }
}

#[cfg(test)]
#[path = "transform_tests.rs"]
mod tests;
