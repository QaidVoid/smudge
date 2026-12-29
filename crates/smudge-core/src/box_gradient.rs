//! Gradients that fit the box they paint.
//!
//! A style names a gradient before it knows how large the box is. So its angle
//! and its colors count from the box, as in a stylesheet, and every paint turns
//! it into a [`Gradient`] with places of its own.

use std::rc::Rc;

use crate::brush::{Extend, Gradient};
use crate::geometry::{Color, Point, Rect};
use crate::style::Length;
use crate::theme::{ColorValue, Theme};

/// A gradient of a style, which stretches with the box of the element.
///
/// [`Element::background_gradient`](crate::element::Element::background_gradient),
/// [`Element::border_gradient`](crate::element::Element::border_gradient) and
/// [`Element::text_gradient`](crate::element::Element::text_gradient) take one,
/// and a stylesheet writes one as `linear-gradient()`, `radial-gradient()` or
/// `conic-gradient()`. Its colors can be theme tokens. They are interpolated in
/// sRGB with the alpha multiplied in, like those of every [`Gradient`].
///
/// ```
/// use smudge_core::brush::BoxGradient;
/// use smudge_core::geometry::Color;
/// use smudge_core::style::pct;
/// use smudge_core::theme::ColorToken;
/// use smudge_core::widget::panel;
///
/// let shine = BoxGradient::linear(180.0)
///     .with_color(ColorToken::ACCENT)
///     .with_color_at(Color::rgb(20, 30, 90), pct(80.0));
/// let card = panel().background_gradient(shine);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct BoxGradient {
    pub(crate) line: Line,
    pub(crate) center: [Length; 2],
    pub(crate) repeats: bool,
    pub(crate) stops: Vec<(ColorValue, Option<Length>)>,
}

/// The line that the colors lie along.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Line {
    /// Through the center in this direction, in degrees clockwise from up.
    Angle(f32),
    /// Into a corner, to the right for one and to the left for minus one, and
    /// down for one and up for minus one.
    Corner(f32, f32),
    /// From the center to the farthest corner, or this far.
    Circle(Option<Length>),
    /// Around the center from this direction, in degrees clockwise from up.
    Turn(f32),
}

impl BoxGradient {
    fn new(line: Line) -> BoxGradient {
        BoxGradient {
            line,
            center: [Length::pct(50.0); 2],
            repeats: false,
            stops: Vec::new(),
        }
    }

    /// Creates a gradient across the box, still without colors. The angle is in
    /// degrees clockwise from up, so 90 runs to the right and 180 down. The ends
    /// lie where the corners of the box get exactly the first and the last
    /// color.
    pub fn linear(angle: f32) -> BoxGradient {
        BoxGradient::new(Line::Angle(angle))
    }

    /// Creates a gradient in circles from the center of the box to its farthest
    /// corner, still without colors.
    pub fn radial() -> BoxGradient {
        BoxGradient::new(Line::Circle(None))
    }

    /// Creates a gradient once around the center of the box, still without
    /// colors. It starts at `angle`, in degrees clockwise from up, and turns
    /// clockwise.
    pub fn conic(angle: f32) -> BoxGradient {
        BoxGradient::new(Line::Turn(angle))
    }

    /// Returns the gradient with its center at this place from the top left of
    /// the box, in pixels or in percent of the box. A linear gradient has none.
    pub fn with_center(mut self, x: Length, y: Length) -> BoxGradient {
        self.center = [x, y];
        self
    }

    /// Returns a radial gradient that ends `radius` logical pixels from its
    /// center. It changes no other gradient.
    pub fn with_radius(mut self, radius: f32) -> BoxGradient {
        if let Line::Circle(end) = &mut self.line {
            *end = Some(Length::px(radius));
        }
        self
    }

    /// Returns the gradient with another color, in the middle between those next
    /// to it, or at an end when it is the first or the last.
    pub fn with_color(mut self, color: impl Into<ColorValue>) -> BoxGradient {
        self.stops.push((color.into(), None));
        self
    }

    /// Returns the gradient with another color at `offset`, in percent of its
    /// line or in pixels along it. One before the color ahead of it counts as the
    /// same place as that, and two colors at one place make a hard edge. Around a
    /// conic gradient only percent have a meaning.
    pub fn with_color_at(mut self, color: impl Into<ColorValue>, offset: Length) -> BoxGradient {
        self.stops.push((color.into(), Some(offset)));
        self
    }

    /// Returns the gradient with its colors starting again beyond the last one.
    /// A conic gradient has no such place.
    pub fn repeating(mut self) -> BoxGradient {
        self.repeats = true;
        self
    }

    /// Returns the color for everything that can take only one, such as the text
    /// of descendants: the first that is not fully transparent.
    pub fn stand_in(&self) -> ColorValue {
        let clear = ColorValue::Literal(Color::TRANSPARENT);
        let shows =
            |color: &ColorValue| !matches!(color, ColorValue::Literal(color) if color.a == 0);
        let mut colors = self.stops.iter().map(|(color, _)| *color);
        colors.find(shows).unwrap_or(clear)
    }

    /// Returns the gradient with each token replaced by its color in `theme`.
    pub(crate) fn in_theme(&self, theme: &Theme) -> Rc<BoxGradient> {
        let mut own = self.clone();
        for (color, _) in &mut own.stops {
            *color = color.provisional(theme).into();
        }
        Rc::new(own)
    }

    /// Returns the gradient as it paints the box `area`.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when `theme` does not define the token of a color,
    /// as [`ColorValue::resolve`] does.
    pub fn resolve(&self, area: Rect, theme: &Theme) -> Gradient {
        let (width, height) = (area.width(), area.height());
        let along = |length: Length, whole: f32| match length {
            Length::Px(length) => length,
            Length::Percent(part) => whole * part / 100.0,
            _ => f32::NAN,
        };
        let center = Point {
            x: area.x0 + along(self.center[0], width),
            y: area.y0 + along(self.center[1], height),
        };
        let towards = |x: f32, y: f32| {
            let length = x.hypot(y);
            let (x, y) = (x / length, y / length);
            let half = ((width * x).abs() + (height * y).abs()) / 2.0;
            (Point { x, y }, half * 2.0)
        };
        let (line, length) = match self.line {
            Line::Angle(angle) => {
                let (x, y) = (angle % 360.0).to_radians().sin_cos();
                towards(x, -y)
            }
            Line::Corner(right, down) => towards(height * right, width * down),
            Line::Circle(end) => {
                let across = (center.x - area.x0).abs().max((area.x1 - center.x).abs());
                let down = (center.y - area.y0).abs().max((area.y1 - center.y).abs());
                let corner = across.hypot(down);
                (
                    Point::default(),
                    end.map_or(corner, |end| along(end, width)),
                )
            }
            Line::Turn(_) => (Point::default(), 1.0),
        };
        let offsets = self.offsets(&|offset| along(offset, length) / length);
        let mut span = (0.0, 1.0);
        if let ([first, .., last], false) = (&offsets[..], matches!(self.line, Line::Turn(_))) {
            let first = if length > 0.0 && line != Point::default() {
                *first
            } else {
                0.0
            };
            if (self.repeats || first < 0.0 || *last > 1.0) && *last > first {
                span = (first, *last);
            }
        }
        let gradient = match self.line {
            Line::Circle(_) => Gradient::radial(center, length * span.1),
            Line::Turn(angle) => Gradient::conic(center, (angle % 360.0 - 90.0).to_radians()),
            Line::Angle(_) | Line::Corner(..) => {
                let at = |part: f32| Point {
                    x: (area.x0 + area.x1) / 2.0 + line.x * length * (part - 0.5),
                    y: (area.y0 + area.y1) / 2.0 + line.y * length * (part - 0.5),
                };
                Gradient::linear(at(span.0), at(span.1))
            }
        };
        let extend = if self.repeats {
            Extend::Repeat
        } else {
            Extend::Pad
        };
        let colors = self.stops.iter().zip(offsets);
        colors.fold(
            gradient.with_extend(extend),
            |gradient, ((color, _), at)| {
                gradient.with_stop((at - span.0) / (span.1 - span.0), color.resolve(theme))
            },
        )
    }

    /// Returns the place of each color, which `part` gives for those that have
    /// one. The others lie evenly between their neighbors.
    fn offsets(&self, part: &dyn Fn(Length) -> f32) -> Vec<f32> {
        let end = self.stops.len().saturating_sub(1);
        let mut least = f32::NEG_INFINITY;
        let places = self.stops.iter().enumerate().map(|(at, (_, offset))| {
            let own = offset.map(part).filter(|place| place.is_finite());
            let place = own
                .or((at == 0).then_some(0.0))
                .or((at == end).then_some(1.0))?;
            least = least.max(place);
            Some(least)
        });
        let places: Vec<Option<f32>> = places.collect();
        let mut before = (0, 0.0);
        let mut offsets = Vec::with_capacity(places.len());
        for (at, place) in places.iter().enumerate() {
            let place = place.unwrap_or_else(|| {
                let next = places[at..].iter().position(Option::is_some).unwrap_or(0) + at;
                let to = places[next].unwrap_or(1.0);
                before.1
                    + (to - before.1) * (at - before.0) as f32 / (next - before.0).max(1) as f32
            });
            if places[at].is_some() {
                before = (at, place);
            }
            offsets.push(place);
        }
        offsets
    }
}

#[cfg(test)]
#[path = "box_gradient_tests.rs"]
mod tests;
