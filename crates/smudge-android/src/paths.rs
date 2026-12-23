//! The free paths and their gradients that Java keeps, each under a number.
//!
//! Making a path in Java costs an object, so one with the same outline and
//! the same dashes is made once. Where it lies, how large it is and its colors
//! belong to the command that draws it. An outline therefore counts from its
//! first point, and equal ones in many places share a path. A gradient counts
//! from the first point of the path that it paints, so it moves with that. What
//! a picture does not draw goes with that picture.

use std::collections::HashMap;
use std::sync::Arc;

use smudge_core::brush::{Brush, Extend, Gradient, GradientShape};
use smudge_core::geometry::Point;
use smudge_core::path::{Dash, FillRule, PathPaint, Segment};

use crate::encode::{Stream, argb};
use crate::wire;

/// How many parts of a logical pixel tell two outlines apart. The same outline
/// differs by less in two places, because its lengths are rounded there.
const PARTS: f32 = 256.0;

fn dash(paint: &PathPaint) -> Option<&Dash> {
    paint.stroke.as_ref()?.dash.as_ref()
}

/// Returns the first point of a path, from which its outline counts.
fn first(paint: &PathPaint) -> Point {
    match paint.path.segments().first() {
        Some(Segment::MoveTo(to)) => *to,
        _ => Point::default(),
    }
}

/// Writes what tells an outline with its dashes apart.
fn describe(paint: &PathPaint, start: Point, into: &mut Vec<i32>) {
    into.clear();
    into.push(i32::from(paint.fill_rule == FillRule::EvenOdd));
    let count = into.len();
    into.push(0);
    if let Some(dash) = dash(paint) {
        let lengths = dash.lengths.iter().chain([&dash.offset]);
        into.extend(lengths.map(|length| (length + 0.0).to_bits() as i32));
    }
    into[count] = into.len() as i32;
    for segment in paint.path.segments() {
        let (kind, points) = parts(segment);
        into.push(kind);
        for point in points {
            into.extend(
                [point.x - start.x, point.y - start.y].map(|at| (at * PARTS).round() as i32),
            );
        }
    }
}

/// Writes what tells a gradient apart whose lengths count from `start`. They
/// are exact, because a gradient that repeats often shows the smallest
/// difference far away.
fn describe_gradient(gradient: &Gradient, start: Point, into: &mut Vec<i32>) {
    let (kind, place) = shape(gradient, start);
    into.clear();
    into.extend([GRADIENT, kind, extend(gradient)]);
    into.extend(place.map(|length| (length + 0.0).to_bits() as i32));
    for stop in gradient.stops() {
        into.extend([(stop.offset + 0.0).to_bits() as i32, argb(stop.color)]);
    }
}

/// Returns the number of a shape on the wire and its four lengths from `start`.
fn shape(gradient: &Gradient, start: Point) -> (i32, [f32; 4]) {
    let from = |at: Point| (at.x - start.x, at.y - start.y);
    match gradient.shape() {
        GradientShape::Linear { start, end } => {
            let ((x0, y0), (x1, y1)) = (from(start), from(end));
            (1, [x0, y0, x1, y1])
        }
        GradientShape::Radial { center, radius } => {
            let (x, y) = from(center);
            (2, [x, y, radius, 0.0])
        }
        GradientShape::Conic { center, angle } => {
            let (x, y) = from(center);
            (3, [x, y, angle.to_degrees(), 0.0])
        }
        _ => (0, [0.0; 4]),
    }
}

fn extend(gradient: &Gradient) -> i32 {
    match gradient.extend() {
        Extend::Repeat => 1,
        Extend::Reflect => 2,
        _ => 0,
    }
}

/// Returns the number of a segment on the wire and its points.
fn parts(segment: &Segment) -> (i32, impl Iterator<Item = Point>) {
    let none = Point::default();
    let (kind, points, count) = match *segment {
        Segment::MoveTo(to) => (wire::MOVE, [to, none, none], 1),
        Segment::LineTo(to) => (wire::LINE, [to, none, none], 1),
        Segment::QuadTo(control, to) => (wire::QUAD, [control, to, none], 2),
        Segment::CubicTo(first, second, to) => (wire::CUBIC, [first, second, to], 3),
        _ => (wire::CLOSE, [none; 3], 0),
    };
    (kind, points.into_iter().take(count))
}

/// What starts the description of a gradient. The one of a path starts with its
/// fill rule.
const GRADIENT: i32 = 2;

/// What Java makes for a number.
enum Made {
    /// The outline and the dashes of a path.
    Outline(Arc<PathPaint>),
    /// A gradient that counts from this point.
    Gradient(Arc<Gradient>, Point),
}

/// The paths and the gradients of the last picture.
#[derive(Default)]
pub(crate) struct Paths {
    /// The number of each by what [`describe`] writes for it.
    numbers: HashMap<Box<[i32]>, usize>,
    /// The last picture that drew each number.
    used: Vec<u64>,
    /// The description of the current path.
    key: Vec<i32>,
    /// What the picture brings, with its numbers.
    made: Vec<(usize, Made)>,
    /// The numbers that no path has.
    free: Vec<usize>,
    /// The number of the current picture.
    picture: u64,
}

impl Paths {
    /// Starts the next picture.
    pub(crate) fn begin(&mut self) {
        self.picture += 1;
    }

    /// Returns the number of the path that `paint` draws, and the point on
    /// which its outline starts.
    pub(crate) fn number(&mut self, paint: &Arc<PathPaint>) -> (usize, Point) {
        let start = first(paint);
        describe(paint, start, &mut self.key);
        (self.find(|| Made::Outline(paint.clone())), start)
    }

    /// Returns the number of the gradient of `brush` on a path that starts at
    /// `start`, or `None` when it has one color.
    pub(crate) fn gradient(&mut self, brush: &Brush, start: Point) -> Option<usize> {
        let (Brush::Gradient(shared), Some(gradient)) = (brush, brush.gradient()) else {
            return None;
        };
        describe_gradient(gradient, start, &mut self.key);
        Some(self.find(|| Made::Gradient(shared.clone(), start)))
    }

    /// Returns the number of what the key describes, which `make` returns when
    /// Java does not have it.
    fn find(&mut self, make: impl FnOnce() -> Made) -> usize {
        if let Some(&number) = self.numbers.get(self.key.as_slice()) {
            self.used[number] = self.picture;
            return number;
        }
        let number = self.free.pop().unwrap_or(self.used.len());
        if number == self.used.len() {
            self.used.push(0);
        }
        self.used[number] = self.picture;
        self.numbers.insert(self.key.as_slice().into(), number);
        self.made.push((number, make()));
        number
    }

    /// Notes that a part which Java kept in the last picture draws the path
    /// `number` in this one.
    pub(crate) fn keep(&mut self, number: usize) {
        self.used[number] = self.picture;
    }

    /// Ends the picture, and writes which paths it brings and which it lets
    /// go. A new path gets the number of an old one only in a later picture.
    pub(crate) fn write(&mut self, ints: &mut Stream<i32>, floats: &mut Stream<f32>) {
        for (number, made) in self.made.drain(..) {
            match made {
                Made::Outline(paint) => write(&paint, number, ints, floats),
                Made::Gradient(gradient, start) => {
                    write_gradient(&gradient, start, number, ints, floats);
                }
            }
        }
        let (free, used, picture) = (&mut self.free, &self.used, self.picture);
        self.numbers.retain(|_, number| {
            let kept = used[*number] == picture;
            if !kept {
                ints.put([wire::PATH_FREE, *number as i32]);
                free.push(*number);
            }
            kept
        });
    }
}

/// Writes the outline and the dashes of a path that Java makes.
fn write(paint: &PathPaint, number: usize, ints: &mut Stream<i32>, floats: &mut Stream<f32>) {
    let rule = i32::from(paint.fill_rule == FillRule::EvenOdd);
    let place = floats.len() as i32;
    let mut lengths = 0;
    if let Some(dash) = dash(paint)
        && let Some(pattern) = dash.pattern(&paint.path)
    {
        floats.put([dash.start()]);
        for length in pattern {
            floats.put([length]);
            lengths += 1;
        }
    }
    ints.put([wire::PATH, number as i32, place, rule, lengths]);
    let start = first(paint);
    for segment in paint.path.segments() {
        let (kind, points) = parts(segment);
        ints.put([kind]);
        for point in points {
            floats.put([point.x - start.x, point.y - start.y]);
        }
    }
    ints.put([wire::END]);
}

/// Writes a gradient that Java makes.
fn write_gradient(
    gradient: &Gradient,
    start: Point,
    number: usize,
    ints: &mut Stream<i32>,
    floats: &mut Stream<f32>,
) {
    let (kind, place) = shape(gradient, start);
    let from = floats.len() as i32;
    let count = gradient.stops().len() as i32;
    ints.put([
        wire::GRADIENT,
        number as i32,
        from,
        kind,
        extend(gradient),
        count,
    ]);
    floats.put(place);
    for stop in gradient.stops() {
        ints.put([argb(stop.color)]);
        floats.put([stop.offset]);
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
