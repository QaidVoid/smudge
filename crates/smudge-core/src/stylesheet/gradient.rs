//! The gradient functions of a stylesheet.

use crate::box_gradient::Line;
use crate::brush::BoxGradient;
use crate::geometry::Color;
use crate::style::Length;
use crate::theme::ColorValue;

use super::color::CssColor;
use super::property::component_color;
use super::value::{
    CssLength, comma_values, comment_boundaries, function, length, numeric_prefix, space_values,
};

/// A gradient whose colors and `em` lengths wait for the node they apply to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CssGradient {
    line: Line,
    repeats: bool,
    radius: Option<CssLength>,
    center: [CssLength; 2],
    stops: Vec<(CssColor, Option<CssLength>)>,
}

impl CssGradient {
    pub(super) fn resolve(
        &self,
        color: &dyn Fn(&CssColor) -> Color,
        length: &dyn Fn(CssLength) -> Length,
    ) -> BoxGradient {
        let color = |own: &CssColor| ColorValue::Literal(color(own));
        let mut line = self.line;
        if let Line::Circle(end) = &mut line {
            *end = self.radius.map(length);
        }
        BoxGradient {
            line,
            center: self.center.map(length),
            repeats: self.repeats,
            stops: self
                .stops
                .iter()
                .map(|(own, offset)| (color(own), offset.map(length)))
                .collect(),
        }
    }
}

/// Returns the gradient that `input` writes, or `None` when it is something
/// else, such as a color.
pub(super) fn gradient(input: &str) -> Option<Result<CssGradient, String>> {
    let input = comment_boundaries(input).ok()?;
    let (name, inner) = function(&input)?;
    let name = name.to_ascii_lowercase();
    name.ends_with("-gradient").then(|| parse(&name, inner))
}

fn parse(name: &str, inner: &str) -> Result<CssGradient, String> {
    let (repeats, kind) = match name.strip_prefix("repeating-") {
        Some(kind) => (true, kind),
        None => (false, name),
    };
    let line = match (kind, repeats) {
        ("linear-gradient", _) => Line::Angle(180.0),
        ("radial-gradient", _) => Line::Circle(None),
        ("conic-gradient", false) => Line::Turn(0.0),
        _ => return Err(format!("'{name}()' is not supported")),
    };
    let mut gradient = CssGradient {
        line,
        repeats,
        radius: None,
        center: [CssLength::Percent(50.0); 2],
        stops: Vec::new(),
    };
    let mut parts = comma_values(inner)?;
    let first = space_values(parts.first().ok_or("a gradient needs colors")?)?;
    let mut words = first.iter();
    if words.any(|word| word.eq_ignore_ascii_case("in")) {
        let method = words.next().unwrap_or(&"");
        return Err(format!(
            "the interpolation method 'in {method}' is not supported, because gradients are interpolated in sRGB"
        ));
    }
    if gradient.shape(&first)? {
        parts.remove(0);
    }
    for part in parts {
        gradient.stop(&space_values(part)?)?;
    }
    if gradient.stops.len() < 2 {
        return Err("a gradient needs at least two colors".into());
    }
    Ok(gradient)
}

impl CssGradient {
    /// Reads what stands before the colors, and returns whether anything does.
    fn shape(&mut self, words: &[&str]) -> Result<bool, String> {
        let is = |word: &str, name: &str| word.eq_ignore_ascii_case(name);
        match (&mut self.line, words) {
            (line @ Line::Angle(_), [to, sides @ ..]) if is(to, "to") => {
                let (mut right, mut down) = (0.0, 0.0);
                for side in sides {
                    let (axis, end) = match side.to_ascii_lowercase().as_str() {
                        "left" => (&mut right, -1.0),
                        "right" => (&mut right, 1.0),
                        "top" => (&mut down, -1.0),
                        "bottom" => (&mut down, 1.0),
                        _ => return Err(ONE_SIDE.into()),
                    };
                    if std::mem::replace(axis, end) != 0.0 {
                        return Err(ONE_SIDE.into());
                    }
                }
                *line = match (right, down) {
                    (0.0, 0.0) => return Err(ONE_SIDE.into()),
                    (0.0, down) => Line::Angle(90.0 + 90.0 * down),
                    (right, 0.0) => Line::Angle(90.0 * right),
                    (right, down) => Line::Corner(right, down),
                };
                Ok(true)
            }
            (Line::Angle(own), [word]) if let Some(turned) = angle(word) => {
                *own = turned;
                Ok(true)
            }
            (Line::Turn(own), words) => match words {
                [from, rest @ ..] if is(from, "from") => {
                    let turned = rest.first().and_then(|word| angle(word));
                    *own = turned.ok_or(ONE_TURN)?;
                    if rest.len() > 1 && !self.at(&rest[1..])? {
                        return Err(ONE_TURN.into());
                    }
                    Ok(true)
                }
                words => self.at(words),
            },
            (Line::Circle(_), words) => {
                let end = words.iter().position(|word| is(word, "at"));
                let (sizes, place) = words.split_at(end.unwrap_or(words.len()));
                let mut circle = false;
                for word in sizes {
                    if is(word, "circle") {
                        circle = true;
                    } else if is(word, "farthest-corner") {
                    } else if let Ok(radius) = length(word, false, false, false) {
                        if self.radius.replace(radius).is_some() {
                            return Err(ONLY_CIRCLES.into());
                        }
                    } else {
                        return Err(format!("'{word}' is not supported, because {ONLY_CIRCLES}"));
                    }
                }
                if !circle && self.radius.is_none() {
                    return Err(ONLY_CIRCLES.into());
                }
                self.at(place)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Reads the place of the center, and returns whether there is one.
    fn at(&mut self, words: &[&str]) -> Result<bool, String> {
        let [at, place @ ..] = words else {
            return Ok(false);
        };
        if !at.eq_ignore_ascii_case("at") {
            return Ok(false);
        }
        self.center = self::place(place).map_err(|error| format!("{error} after 'at'"))?;
        Ok(true)
    }

    fn stop(&mut self, words: &[&str]) -> Result<(), String> {
        let [color, places @ ..] = words else {
            return Err("expected a color between the commas of a gradient".into());
        };
        let turns = matches!(self.line, Line::Turn(_));
        let place = |word: &str| match angle(word).filter(|_| turns) {
            Some(angle) => Ok(CssLength::Percent(angle / 3.6)),
            None => length(word, true, false, true),
        };
        if places.is_empty() && place(color).is_ok() {
            return Err("a place without a color is not supported in a gradient".into());
        }
        let color = component_color(color)?;
        match places {
            [] => self.stops.push((color, None)),
            [one] => self.stops.push((color, Some(place(one)?))),
            [one, two] => {
                self.stops.push((color.clone(), Some(place(one)?)));
                self.stops.push((color, Some(place(two)?)));
            }
            _ => return Err("a color of a gradient has at most two places".into()),
        }
        Ok(())
    }
}

const ONE_SIDE: &str = "a gradient runs to one side or one corner, such as 'to bottom left'";
const ONE_TURN: &str = "expected an angle after 'from', and only 'at' and a place after it";
const ONLY_CIRCLES: &str =
    "a radial gradient is only supported as a circle, such as 'radial-gradient(circle, red, blue)'";

/// Reads a point of a box: one or two words, each a length or a side.
pub(super) fn place(words: &[&str]) -> Result<[CssLength; 2], String> {
    let mut center = [None; 2];
    for (word, own) in words.iter().zip([0, 1]) {
        let (axis, part) = match word.to_ascii_lowercase().as_str() {
            "left" => (0, 0.0),
            "right" => (0, 100.0),
            "top" => (1, 0.0),
            "bottom" => (1, 100.0),
            "center" => (own, 50.0),
            _ => {
                center[own] = Some(length(word, true, false, true)?);
                continue;
            }
        };
        let axis = if center[axis].is_some() {
            1 - axis
        } else {
            axis
        };
        center[axis] = Some(CssLength::Percent(part));
    }
    if words.is_empty() || words.len() > 2 || center.iter().flatten().count() != words.len() {
        return Err("expected one or two places".into());
    }
    Ok(center.map(|place| place.unwrap_or(CssLength::Percent(50.0))))
}

/// Returns an angle in degrees.
pub(super) fn angle(word: &str) -> Option<f32> {
    let (value, unit) = numeric_prefix(word)?;
    let whole = match unit.to_ascii_lowercase().as_str() {
        "deg" => 1.0,
        "grad" => 0.9,
        "rad" => 180.0 / std::f64::consts::PI,
        "turn" => 360.0,
        "" if value == 0.0 => 1.0,
        _ => return None,
    };
    let angle = (value * whole) as f32;
    angle.is_finite().then_some(angle)
}

#[cfg(test)]
#[path = "gradient_tests.rs"]
mod tests;
