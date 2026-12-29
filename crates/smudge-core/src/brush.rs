//! What a shape is painted with: one color or a gradient.
//!
//! A [`Brush`] is a [`Color`] or a [`Gradient`]. A gradient has a
//! [`GradientShape`] in the same coordinates as what it paints, two or more
//! colors at their offsets along that shape, and an [`Extend`] for what lies
//! beyond its ends. Every renderer draws it the same way: colors are
//! interpolated in sRGB with the alpha multiplied in, so a gradient into
//! [`Color::TRANSPARENT`] has no dark fringe.
//!
//! ```
//! use smudge_core::brush::{Brush, Gradient};
//! use smudge_core::geometry::{Color, Point};
//! use smudge_core::path::{Path, PathPaint, Stroke};
//!
//! let (from, to) = (Point { x: 0.0, y: 20.0 }, Point { x: 200.0, y: 20.0 });
//! let fading = Gradient::linear(from, to)
//!     .with_stop(0.0, Color::TRANSPARENT)
//!     .with_stop(1.0, Color::rgb(80, 150, 255));
//! let line = PathPaint::stroked(Path::line(from, to), Stroke::new(3.0, fading));
//! assert_eq!(line.stroke.unwrap().brush.color(), None);
//! ```

use std::f32::consts::TAU;
use std::sync::Arc;

use crate::geometry::{Color, Point};

pub use crate::box_gradient::BoxGradient;

/// The shortest line or radius, in logical pixels, along which a gradient still
/// changes its color.
const SHORTEST: f32 = 1.0e-3;

/// One color or a gradient. Everything that takes a brush takes a [`Color`] or
/// a [`Gradient`] as well.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Brush {
    /// The same color everywhere.
    Solid(Color),
    /// Colors that change from place to place. The gradient is shared, so a
    /// clone costs no copy of its stops.
    Gradient(Arc<Gradient>),
}

impl Brush {
    /// Returns the color that this brush paints everywhere, or `None` when it
    /// differs from place to place.
    ///
    /// A gradient without stops paints nothing, so its color is
    /// [`Color::TRANSPARENT`], and so is that of a gradient whose shape has a
    /// coordinate, a radius or an angle that is not finite. One stop gives its color to everything. A
    /// linear or radial gradient without a length has only what lies beyond
    /// its end, the color of the last stop.
    pub fn color(&self) -> Option<Color> {
        match self {
            Brush::Solid(color) => Some(*color),
            Brush::Gradient(gradient) => gradient.color(),
        }
    }

    /// Returns the gradient of a brush whose color differs from place to
    /// place.
    pub fn gradient(&self) -> Option<&Gradient> {
        match self {
            Brush::Gradient(gradient) if gradient.color().is_none() => Some(gradient),
            _ => None,
        }
    }

    /// Returns whether the brush leaves something to see.
    pub fn draws(&self) -> bool {
        match self.color() {
            Some(color) => color.a > 0,
            None => self
                .gradient()
                .is_some_and(|gradient| gradient.stops.iter().any(|stop| stop.color.a > 0)),
        }
    }

    /// Returns whether nothing shows through what the brush paints.
    pub fn is_opaque(&self) -> bool {
        match (self.color(), self) {
            (Some(color), _) => color.is_opaque(),
            (None, Brush::Gradient(gradient)) => {
                gradient.stops.iter().all(|stop| stop.color.is_opaque())
            }
            _ => false,
        }
    }

    /// Returns the color for what can take only one, such as a color glyph with
    /// parts in the color of the text: the one color of the brush, or the first
    /// of its gradient that is not fully transparent.
    pub fn stand_in(&self) -> Color {
        match (self.color(), self) {
            (None, Brush::Gradient(gradient)) => {
                let mut colors = gradient.stops.iter().map(|stop| stop.color);
                colors.find(|color| color.a > 0)
            }
            (color, _) => color,
        }
        .unwrap_or(Color::TRANSPARENT)
    }

    /// Returns the brush moved by `by`, for a shape that moves with it.
    pub fn translated(&self, by: Point) -> Brush {
        match self.gradient() {
            Some(gradient) => gradient.translated(by).into(),
            None => self.clone(),
        }
    }
}

impl From<Color> for Brush {
    fn from(color: Color) -> Brush {
        Brush::Solid(color)
    }
}

impl From<Gradient> for Brush {
    fn from(gradient: Gradient) -> Brush {
        Brush::Gradient(Arc::new(gradient))
    }
}

/// The lines along which a [`Gradient`] has one color, and where its offsets
/// zero and one lie. All lengths are logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum GradientShape {
    /// The color changes along a line and is the same across it.
    Linear {
        /// Where the offset is zero.
        start: Point,
        /// Where the offset is one.
        end: Point,
    },
    /// The color changes with the distance from a point.
    Radial {
        /// Where the offset is zero.
        center: Point,
        /// The distance at which the offset is one.
        radius: f32,
    },
    /// The color changes with the direction from a point, once around it.
    Conic {
        /// The point that the colors turn around.
        center: Point,
        /// The direction in which the offset is zero, in radians clockwise from
        /// the right. The offset grows clockwise and is one after a full turn.
        angle: f32,
    },
}

/// What a [`Gradient`] shows before its offset zero and after its offset one.
/// A conic gradient has no such places.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Extend {
    /// The colors at the ends go on.
    #[default]
    Pad,
    /// The colors start again.
    Repeat,
    /// The colors run back and forth.
    Reflect,
}

/// A color at an offset of a [`Gradient`].
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GradientStop {
    /// Where the color is, from zero to one.
    pub offset: f32,
    /// The color there.
    pub color: Color,
}

/// Colors along a line, around a point or away from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    shape: GradientShape,
    stops: Vec<GradientStop>,
    extend: Extend,
}

impl Gradient {
    /// Creates a gradient along the line from `start` to `end`, still without
    /// colors.
    pub fn linear(start: Point, end: Point) -> Gradient {
        Gradient::new(GradientShape::Linear { start, end })
    }

    /// Creates a gradient from `center` out to `radius` logical pixels, still
    /// without colors.
    pub fn radial(center: Point, radius: f32) -> Gradient {
        Gradient::new(GradientShape::Radial { center, radius })
    }

    /// Creates a gradient once around `center`, still without colors. It starts
    /// at `angle`, in radians clockwise from the right, and turns clockwise.
    pub fn conic(center: Point, angle: f32) -> Gradient {
        let angle = angle % TAU;
        Gradient::new(GradientShape::Conic { center, angle })
    }

    fn new(shape: GradientShape) -> Gradient {
        Gradient {
            shape,
            stops: Vec::new(),
            extend: Extend::Pad,
        }
    }

    /// Returns the gradient with `color` at `offset`, after the stops it has.
    ///
    /// The offset is clamped to `0.0..=1.0`, and one before that of the last
    /// stop, or one that is not a number, counts as the same as that. Two stops
    /// at one offset make a hard edge there.
    pub fn with_stop(mut self, offset: f32, color: Color) -> Gradient {
        let last = self.stops.last().map_or(0.0, |stop| stop.offset);
        let offset = if offset.is_nan() {
            last
        } else {
            offset.clamp(last, 1.0)
        };
        self.stops.push(GradientStop { offset, color });
        self
    }

    /// Returns the gradient with `extend` beyond its ends.
    pub fn with_extend(mut self, extend: Extend) -> Gradient {
        self.extend = extend;
        self
    }

    /// Returns where the gradient lies.
    pub fn shape(&self) -> GradientShape {
        self.shape
    }

    /// Returns the colors, in the order of their offsets.
    pub fn stops(&self) -> &[GradientStop] {
        &self.stops
    }

    /// Returns what lies beyond the ends.
    pub fn extend(&self) -> Extend {
        self.extend
    }

    fn translated(&self, by: Point) -> Gradient {
        let moved = |at: Point| Point {
            x: at.x + by.x,
            y: at.y + by.y,
        };
        let shape = match self.shape {
            GradientShape::Linear { start, end } => GradientShape::Linear {
                start: moved(start),
                end: moved(end),
            },
            GradientShape::Radial { center, radius } => GradientShape::Radial {
                center: moved(center),
                radius,
            },
            GradientShape::Conic { center, angle } => GradientShape::Conic {
                center: moved(center),
                angle,
            },
        };
        Gradient {
            shape,
            ..self.clone()
        }
    }

    /// Returns the one color that [`Brush::color`] describes.
    fn color(&self) -> Option<Color> {
        let (first, last) = match self.stops.as_slice() {
            [] => return Some(Color::TRANSPARENT),
            [only] => (only, only),
            [first, .., last] => (first, last),
        };
        let (lengths, length) = match self.shape {
            GradientShape::Linear { start, end } => {
                let length = (end.x - start.x).hypot(end.y - start.y);
                ([start.x, start.y, end.x, end.y], length)
            }
            GradientShape::Radial { center, radius } => ([center.x, center.y, radius, 0.0], radius),
            GradientShape::Conic { center, angle } => ([center.x, center.y, angle, 0.0], TAU),
        };
        if !lengths.iter().all(|length| length.is_finite()) {
            return Some(Color::TRANSPARENT);
        }
        let same = std::ptr::eq(first, last) || length < SHORTEST;
        same.then_some(last.color)
    }
}

#[cfg(test)]
#[path = "brush_tests.rs"]
mod tests;
