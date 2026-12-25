//! SVG path data, as the `path()` function of a stylesheet holds it.

use crate::geometry::Point;
use crate::path::Path;

use super::value::{css_space, numeric_prefix};

/// The most bytes of path data one value holds, which bounds what a mark
/// costs to parse and to draw.
const LENGTH_LIMIT: usize = 4096;

type Pair = [f64; 2];

/// The curve before the current segment, whose last control point a smooth
/// curve of the same kind mirrors.
#[derive(Clone, Copy)]
enum Before {
    Cubic(Pair),
    Quadratic(Pair),
    Other,
}

struct Reader<'a>(&'a str);

impl Reader<'_> {
    fn spaces(&mut self) {
        self.0 = self.0.trim_start_matches(css_space);
    }

    /// Skips what may stand between two numbers and returns whether it held a
    /// comma.
    fn separator(&mut self) -> bool {
        self.spaces();
        let Some(rest) = self.0.strip_prefix(',') else {
            return false;
        };
        self.0 = rest;
        self.spaces();
        true
    }

    fn at_number(&self) -> bool {
        self.0
            .starts_with(|ch: char| ch.is_ascii_digit() || matches!(ch, '+' | '-' | '.'))
    }

    fn number(&mut self) -> Result<f64, &'static str> {
        let (number, rest) = numeric_prefix(self.0).ok_or("expected a number in the path data")?;
        self.0 = rest;
        Ok(number)
    }

    fn numbers<const N: usize>(&mut self) -> Result<[f64; N], &'static str> {
        let mut numbers = [0.0; N];
        for (index, number) in numbers.iter_mut().enumerate() {
            if index > 0 {
                self.separator();
            }
            *number = self.number()?;
        }
        Ok(numbers)
    }

    /// Reads a flag of an arc, one digit that needs no space after it.
    fn flag(&mut self) -> Result<bool, &'static str> {
        self.separator();
        let set = self.0.starts_with('1');
        self.0 = self
            .0
            .strip_prefix(['0', '1'])
            .ok_or("a flag of an arc is 0 or 1")?;
        Ok(set)
    }
}

fn point([x, y]: Pair) -> Point {
    Point {
        x: x as f32,
        y: y as f32,
    }
}

/// Reads the segments of `data`. Empty data is an empty path.
pub(super) fn parse(data: &str) -> Result<Path, &'static str> {
    if data.len() > LENGTH_LIMIT {
        return Err("path data exceeds 4096 bytes");
    }
    let mut reader = Reader(data);
    let mut path = Path::new();
    let (mut at, mut start) = ([0.0; 2], [0.0; 2]);
    let mut before = Before::Other;
    reader.spaces();
    while let Some(letter) = reader.0.chars().next() {
        let mut command = letter.to_ascii_uppercase();
        if !matches!(
            command,
            'M' | 'L' | 'H' | 'V' | 'C' | 'S' | 'Q' | 'T' | 'A' | 'Z'
        ) {
            return Err("expected a path command, one of M L H V C S Q T A Z");
        }
        if path.segments().is_empty() && command != 'M' {
            return Err("path data starts with M or m");
        }
        reader.0 = &reader.0[1..];
        reader.spaces();
        loop {
            let origin = if letter.is_ascii_lowercase() {
                at
            } else {
                [0.0; 2]
            };
            let place = |x: f64, y: f64| [origin[0] + x, origin[1] + y];
            let mirrored = |handle: Pair| [2.0 * at[0] - handle[0], 2.0 * at[1] - handle[1]];
            let mut next = Before::Other;
            let to = match command {
                'H' => [origin[0] + reader.number()?, at[1]],
                'V' => [at[0], origin[1] + reader.number()?],
                'C' | 'S' => {
                    let first = if command == 'C' {
                        let [x, y] = reader.numbers()?;
                        reader.separator();
                        place(x, y)
                    } else if let Before::Cubic(handle) = before {
                        mirrored(handle)
                    } else {
                        at
                    };
                    let [x2, y2, x, y] = reader.numbers()?;
                    let (second, to) = (place(x2, y2), place(x, y));
                    path = path.cubic_to(point(first), point(second), point(to));
                    next = Before::Cubic(second);
                    to
                }
                'Q' | 'T' => {
                    let control = if command == 'Q' {
                        let [x, y] = reader.numbers()?;
                        reader.separator();
                        place(x, y)
                    } else if let Before::Quadratic(handle) = before {
                        mirrored(handle)
                    } else {
                        at
                    };
                    let [x, y] = reader.numbers()?;
                    let to = place(x, y);
                    path = path.quad_to(point(control), point(to));
                    next = Before::Quadratic(control);
                    to
                }
                'A' => {
                    let [rx, ry, turn] = reader.numbers()?;
                    let large = reader.flag()?;
                    let sweep = reader.flag()?;
                    reader.separator();
                    let [x, y] = reader.numbers()?;
                    let to = place(x, y);
                    path = arc(
                        path,
                        at,
                        [rx.abs(), ry.abs()],
                        turn,
                        large != sweep,
                        sweep,
                        to,
                    );
                    to
                }
                'Z' => {
                    path = path.close();
                    start
                }
                _ => {
                    let [x, y] = reader.numbers()?;
                    place(x, y)
                }
            };
            match command {
                'M' => {
                    path = path.move_to(point(to));
                    start = to;
                    command = 'L';
                }
                'L' | 'H' | 'V' => path = path.line_to(point(to)),
                _ => {}
            }
            at = to;
            before = next;
            if command == 'Z' {
                reader.spaces();
                break;
            }
            let comma = reader.separator();
            if !reader.at_number() {
                if comma {
                    return Err("expected a number after the comma in the path data");
                }
                break;
            }
        }
    }
    if !path.segments().is_empty() && !path.is_drawable() {
        return Err("the path data reaches too far from its box");
    }
    Ok(path)
}

/// Appends the arc of an ellipse with the radii `rx` and `ry`, turned by
/// `turn` degrees, from `from` to `to`. Radii too small to reach grow, and a
/// radius of zero draws a line.
fn arc(
    path: Path,
    from: Pair,
    [mut rx, mut ry]: Pair,
    turn: f64,
    positive: bool,
    sweep: bool,
    to: Pair,
) -> Path {
    if from == to {
        return path;
    }
    if rx == 0.0 || ry == 0.0 {
        return path.line_to(point(to));
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    let reach = (x / rx).hypot(y / ry);
    if reach > 1.0 {
        rx *= reach;
        ry *= reach;
    }
    let (ux, uy) = (x / rx, y / ry);
    let half = ux.hypot(uy).min(1.0);
    let away = ((1.0 - half * half).sqrt() / half) * if positive { 1.0 } else { -1.0 };
    let (cx, cy) = (away * uy, -away * ux);
    let begin = (uy - cy).atan2(ux - cx);
    let mut angle = (-uy - cy).atan2(-ux - cx) - begin;
    if sweep && angle < 0.0 {
        angle += std::f64::consts::TAU;
    } else if !sweep && angle > 0.0 {
        angle -= std::f64::consts::TAU;
    }
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let place = |x: f64, y: f64| {
        let (x, y) = ((x + cx) * rx, (y + cy) * ry);
        point([middle[0] + cos * x - sin * y, middle[1] + sin * x + cos * y])
    };
    let pieces = (angle.abs() / std::f64::consts::FRAC_PI_2)
        .ceil()
        .clamp(1.0, 4.0);
    let step = angle / pieces;
    let handle = 4.0 / 3.0 * (step / 4.0).tan();
    (0..pieces as u8).fold(path, |path, piece| {
        let (s0, c0) = (begin + step * f64::from(piece)).sin_cos();
        let (s1, c1) = (begin + step * f64::from(piece + 1)).sin_cos();
        let end = if piece + 1 == pieces as u8 {
            point(to)
        } else {
            place(c1, s1)
        };
        path.cubic_to(
            place(c0 - handle * s0, s0 + handle * c0),
            place(c1 + handle * s1, s1 - handle * c1),
            end,
        )
    })
}

#[cfg(test)]
#[path = "path_data_tests.rs"]
mod tests;
