//! The free paths that Java keeps, each under a number.
//!
//! Making a path in Java costs an object, so one with the same outline and
//! the same dashes is made once. Where it lies, how large it is and its colors
//! belong to the command that draws it. An outline therefore counts from its
//! first point, and equal ones in many places share a path. A path that a
//! picture does not draw goes with that picture.

use std::collections::HashMap;
use std::sync::Arc;

use smudge_core::geometry::Point;
use smudge_core::path::{Dash, FillRule, PathPaint, Segment};

use crate::encode::Stream;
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

/// The place of a path in Java's table.
struct Slot {
    number: usize,
    /// The number of the last picture that drew it.
    used: u64,
}

/// The paths of the last picture by what [`describe`] writes for them.
#[derive(Default)]
pub(crate) struct Paths {
    slots: HashMap<Box<[i32]>, Slot>,
    /// The description of the current path.
    key: Vec<i32>,
    /// The paths that the picture brings, with their numbers.
    made: Vec<(usize, Arc<PathPaint>)>,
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
        if let Some(slot) = self.slots.get_mut(self.key.as_slice()) {
            slot.used = self.picture;
            return (slot.number, start);
        }
        let count = self.slots.len() + self.free.len();
        let number = self.free.pop().unwrap_or(count);
        let used = self.picture;
        self.slots
            .insert(self.key.as_slice().into(), Slot { number, used });
        self.made.push((number, paint.clone()));
        (number, start)
    }

    /// Ends the picture, and writes which paths it brings and which it lets
    /// go. A new path gets the number of an old one only in a later picture.
    pub(crate) fn write(&mut self, ints: &mut Stream<i32>, floats: &mut Stream<f32>) {
        for (number, paint) in self.made.drain(..) {
            write(&paint, number, ints, floats);
        }
        let (free, picture) = (&mut self.free, self.picture);
        self.slots.retain(|_, slot| {
            let kept = slot.used == picture;
            if !kept {
                ints.put([wire::PATH_FREE, slot.number as i32]);
                free.push(slot.number);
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

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
