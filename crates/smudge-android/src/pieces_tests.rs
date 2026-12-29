use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::brush::Gradient;
use smudge_core::element::{Element, Placement, for_each};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::paint::{External, PaintOp};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, Overflow, pct, px};
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_core::timer::VirtualClock;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::drawn::glyph_ops;
use smudge_test::gradients::brush;
use smudge_test::pieces::without_pieces;
use smudge_text::{FontFamily, TextLayout, TextStyle, TextSystem};
use smudge_widgets::ScrollExt;

use crate::atlas::Atlas;
use crate::bitmaps::Pixels;
use crate::encode::{Encoder, Place, Source};
use crate::pictures::Pictures;
use crate::wire;

/// The sizes and scales that the surface changes between.
const VIEWS: [((u32, u32), f32); 6] = [
    ((211, 190), 1.0),
    ((211, 190), 1.5),
    ((211, 190), 2.0),
    ((211, 190), 2.625),
    ((301, 160), 3.0),
    ((422, 380), 2.0),
];

/// What stands for a clip with a layer and for one without.
const LAYER: i32 = -2;
const CLIP: i32 = -1;

/// How far apart lengths may be that are rounded in another place.
const NEAR: f32 = 0.02;

/// The commands and the floats of a picture or of a part of it.
type Streams = (Vec<i32>, Vec<f32>);

/// The width of a bitmap, the bytes of a pixel and its bytes.
type Bitmap = (usize, usize, Vec<u8>);

/// What Java keeps between two pictures.
#[derive(Default)]
struct Java {
    parts: HashMap<i32, Streams>,
    bitmaps: HashMap<i32, Bitmap>,
    paths: HashMap<i32, Vec<i32>>,
    /// The edges of the points of each path from its first one.
    outlines: HashMap<i32, [f32; 4]>,
    /// The places of the hosted views in the last picture.
    hosted: Vec<Vec<i32>>,
    /// The size of the last picture.
    size: [f32; 2],
    /// How many parts the last picture brought.
    kept: usize,
    /// How many it drew.
    placed: usize,
    /// The colors of the rectangles outside of the parts.
    loose: Vec<i32>,
}

/// One of the open clips and groups.
#[derive(Clone)]
struct Clip {
    /// The pixels that it and the ones around it show.
    shown: [f32; 4],
    /// The alpha of a group, or zero for a clip.
    alpha: i32,
    /// The edges, the radii and whether it has a layer, for a clip that covers
    /// some pixels only in part.
    soft: Option<([f32; 4], [f32; 4], bool)>,
    /// How many shapes came before it.
    first: usize,
}

/// One shape of a picture, with its clips around it.
#[derive(Debug)]
struct Shape {
    ints: Vec<i32>,
    floats: Vec<f32>,
    /// The clips that cut some of its pixels.
    around: (Vec<i32>, Vec<f32>),
    /// The pixels that it can change.
    seen: [f32; 4],
    /// What a glyph copies.
    pixels: Vec<u8>,
    /// Whether so little of it shows that a length rounded in another place
    /// hides it.
    sliver: bool,
}

fn copy<T: Copy>(cells: &[Cell<T>]) -> Vec<T> {
    cells.iter().map(Cell::get).collect()
}

impl Java {
    /// Takes the picture over and returns its shapes.
    fn draw(&mut self, encoder: &Encoder) -> Vec<Shape> {
        let (ints, floats) = (copy(encoder.ints()), copy(encoder.floats()));
        let (split, end) = (ints[wire::BITMAPS] as usize, ints[wire::INTS] as usize);
        let mut at = split;
        self.kept = 0;
        self.hosted.clear();
        while at < end {
            let (change, number) = (ints[at], ints[at + 1]);
            at += 2;
            match change {
                wire::BITMAP | wire::REFILL => {
                    let bytes = match encoder.bitmap(number).expect("a changed bitmap") {
                        Pixels::Own(pixels) => copy(pixels),
                        Pixels::Image(image) => image.pixels().to_vec(),
                    };
                    if change == wire::REFILL {
                        self.bitmaps.get_mut(&number).expect("a bitmap").2 = bytes;
                    } else {
                        let depth = if ints[at + 2] == 0 { 1 } else { 4 };
                        self.bitmaps
                            .insert(number, (ints[at] as usize, depth, bytes));
                        at += 3;
                    }
                }
                wire::FREE => drop(self.bitmaps.remove(&number).expect("a bitmap to free")),
                wire::PATH => {
                    let start = at;
                    at += 3;
                    let dashes = match ints[at - 1] {
                        0 => 0,
                        dashes => 1 + dashes as usize,
                    };
                    let mut lengths = dashes;
                    while ints[at] != wire::END {
                        lengths += match ints[at] {
                            wire::MOVE | wire::LINE => 2,
                            wire::QUAD => 4,
                            wire::CUBIC => 6,
                            _ => 0,
                        };
                        at += 1;
                    }
                    at += 1;
                    let from = ints[start] as usize;
                    let points = floats[from + dashes..from + lengths].chunks(2);
                    let outline = points.fold([0.0_f32; 4], |[x0, y0, x1, y1], to| {
                        [x0.min(to[0]), y0.min(to[1]), x1.max(to[0]), y1.max(to[1])]
                    });
                    self.outlines.insert(number, outline);
                    let mut made = ints[start + 1..at].to_vec();
                    made.extend(
                        floats[from..from + lengths]
                            .iter()
                            .map(|length| part(*length)),
                    );
                    self.paths.insert(number, made);
                }
                wire::GRADIENT => {
                    let (from, count) = (ints[at] as usize, ints[at + 3] as usize);
                    let mut made = ints[at + 1..at + 4 + count].to_vec();
                    let lengths = &floats[from..from + 4 + count];
                    made.extend(lengths.iter().map(|length| part(*length)));
                    self.paths.insert(number, made);
                    at += 4 + count;
                }
                wire::PATH_FREE => drop(self.paths.remove(&number).expect("a path to free")),
                wire::KEEP => {
                    let [first, count, float, floats_count] =
                        [0, 1, 2, 3].map(|place| ints[at + place] as usize);
                    let part = (
                        ints[first..first + count].to_vec(),
                        floats[float..float + floats_count].to_vec(),
                    );
                    self.parts.insert(number, part);
                    self.kept += 1;
                    at += 6;
                }
                wire::PLACE => {
                    self.hosted.push(ints[at - 1..at + 7].to_vec());
                    at += 7;
                }
                wire::DROP => drop(self.parts.remove(&number).expect("a part to drop")),
                _ => panic!("unknown change {change}"),
            }
        }
        self.placed = 0;
        self.loose.clear();
        let mut shapes = Vec::new();
        self.size = [ints[wire::WIDTH] as f32, ints[wire::HEIGHT] as f32];
        let surface = [0.0, 0.0, self.size[0], self.size[1]];
        let streams = (ints[wire::HEADER..split].to_vec(), floats);
        let whole = Clip {
            shown: surface,
            alpha: 0,
            soft: None,
            first: 0,
        };
        self.run(&streams, [0.0; 2], &mut vec![whole], &mut shapes);
        shapes
    }

    /// Adds the shapes of `streams` moved by `by`, each cut to the pixels that
    /// `clips` show. What reaches the
    /// end of the layout can end there or at the end of the surface, so nothing
    /// counts beyond that. A clip that ends less than [`NEAR`] behind a pixel
    /// shows nothing of the next one.
    fn run(
        &mut self,
        (ints, floats): &Streams,
        by: [f32; 2],
        clips: &mut Vec<Clip>,
        shapes: &mut Vec<Shape>,
    ) {
        let (mut at, mut f) = (0, 0);
        while at < ints.len() {
            let command = ints[at];
            at += 1;
            let shown = clips.last().expect("the surface").shown;
            let mut take = |count: usize| {
                f += count;
                floats[f - count..f].to_vec()
            };
            let edges = |of: &[f32]| [of[0] + by[0], of[1] + by[1], of[2] + by[0], of[3] + by[1]];
            let (own, more) = match command {
                wire::CLEAR => {
                    at += 1;
                    continue;
                }
                wire::KEPT => {
                    f += ints[at + 1] as usize;
                    at += 2 + ints[at] as usize;
                    continue;
                }
                wire::PIECE => {
                    let part = self.parts.get(&ints[at]).expect("a kept part").clone();
                    let origin = [ints[at + 1] as f32, ints[at + 2] as f32];
                    let depth = clips.len();
                    self.placed += 1;
                    self.run(&part, origin, clips, shapes);
                    assert_eq!(clips.len(), depth, "a part ends its own clips");
                    at += 3;
                    continue;
                }
                wire::CLIP | wire::CLIP_PART | wire::CLIP_CORNERS => {
                    let mode = if command == wire::CLIP { 0 } else { ints[at] };
                    let layer = mode == 1;
                    at += usize::from(command != wire::CLIP);
                    let mut own = edges(&take(4));
                    let mut radii = [0.0; 4];
                    if command == wire::CLIP_CORNERS {
                        radii.copy_from_slice(&take(4));
                    }
                    if mode == 2 {
                        assert_eq!(radii, [0.0; 4], "a view knows no round corners");
                        own = own.map(f32::round);
                    }
                    let soft = command != wire::CLIP && mode != 2;
                    let soft = soft.then_some((own, radii, layer));
                    let [x0, y0, x1, y1] = own;
                    let whole = [
                        (x0 + NEAR).floor(),
                        (y0 + NEAR).floor(),
                        (x1 - NEAR).ceil(),
                        (y1 - NEAR).ceil(),
                    ];
                    for entry in 0..=usize::from(layer) {
                        clips.push(Clip {
                            shown: cut(whole, shown),
                            alpha: 0,
                            soft: soft.filter(|_| entry == 0),
                            first: shapes.len(),
                        });
                    }
                    continue;
                }
                wire::GROUP => {
                    take(4);
                    clips.push(Clip {
                        shown,
                        alpha: ints[at],
                        soft: None,
                        first: shapes.len(),
                    });
                    at += 1;
                    continue;
                }
                wire::RESTORE => {
                    clips.pop();
                    continue;
                }
                wire::HOSTED => {
                    let number = ints[at];
                    at += 1;
                    assert_eq!(by, [0.0; 2], "a part holds no view");
                    let place = self.hosted.iter().find(|place| place[0] == number);
                    let place = place.expect("a place for the view");
                    let place = [1, 2, 3, 4].map(|side| place[side] as f32);
                    let seen = cut(place, shown);
                    shapes.push(Shape {
                        ints: vec![command, number],
                        floats: place.to_vec(),
                        around: around(clips, seen),
                        seen,
                        pixels: Vec::new(),
                        sliver: narrow(seen),
                    });
                    continue;
                }
                wire::RECT => (1, 0),
                wire::ROUND => (1, 1),
                wire::CORNERS => (1, 4),
                wire::RING => (1, 16),
                wire::RING_CUT => (1, 20),
                wire::IMAGE => (3, 4),
                wire::FILL_PATH | wire::STROKE_PATH | wire::MASK_PATH => {
                    let count = if command == wire::STROKE_PATH { 5 } else { 3 };
                    let mut place = take(count);
                    (place[0], place[1]) = (place[0] + by[0], place[1] + by[1]);
                    let [x, y, scale] = [place[0], place[1], place[2]];
                    let reach = place.get(3).unwrap_or(&0.0) * 0.5 * scale;
                    let [x0, y0, x1, y1] = self.outlines[&ints[at]].map(|edge| edge * scale);
                    let seen = [
                        x + x0 - reach,
                        y + y0 - reach,
                        x + x1 + reach,
                        y + y1 + reach,
                    ];
                    let seen = cut(seen, shown);
                    let first = clips.last().expect("the surface").first;
                    let unseen = shapes[first..].iter().all(|shape| shape.sliver);
                    let masks_nothing = command == wire::MASK_PATH && unseen;
                    if seen[0] >= seen[2] || seen[1] >= seen[3] {
                        at += count;
                        continue;
                    }
                    let mut own = self.paths[&ints[at]].clone();
                    own.extend([command, faded(clips, ints[at + 1])]);
                    own.extend(&ints[at + 2..at + count]);
                    if let Some(gradient) = self.paths.get(&ints[at + 2]) {
                        let place = own.len() - (count - 2);
                        own.splice(place..=place, gradient.iter().copied());
                    }
                    at += count;
                    shapes.push(Shape {
                        ints: own,
                        floats: place,
                        around: around(clips, seen),
                        seen,
                        pixels: Vec::new(),
                        sliver: masks_nothing || narrow(seen),
                    });
                    continue;
                }
                wire::GLYPHS | wire::STRETCH => {
                    let (number, count) = (ints[at], ints[at + 2] as usize);
                    let quads = take(16 * count);
                    for quad in 0..count {
                        let place = &quads[8 * quad..][..8];
                        let from = &quads[8 * (count + quad)..][..8];
                        let own = edges(&[place[0], place[1], place[6], place[7]]);
                        let seen = cut(own, shown);
                        if seen[0] >= seen[2] || seen[1] >= seen[3] {
                            continue;
                        }
                        let source = |at: f32, axis: usize| {
                            let long = own[axis + 2] - own[axis];
                            let part = (at - own[axis]) / long;
                            from[axis] + part * (from[6 + axis] - from[axis])
                        };
                        let from = [0, 1, 2, 3].map(|side| source(seen[side], side % 2));
                        let mut own = vec![command, faded(clips, ints[at + 1])];
                        let mut lengths = seen.to_vec();
                        let mut pixels = Vec::new();
                        if command == wire::GLYPHS {
                            pixels = self.pixels(number, from);
                        } else {
                            own.extend(self.content(number));
                            lengths.extend(from);
                        }
                        shapes.push(Shape {
                            ints: own,
                            floats: lengths,
                            around: around(clips, seen),
                            seen,
                            pixels,
                            sliver: narrow(seen),
                        });
                    }
                    at += 3;
                    continue;
                }
                _ => panic!("unknown command {command}"),
            };
            let mut lengths = take(4 + more);
            let own_edges = edges(&lengths);
            if matches!(command, wire::RING | wire::RING_CUT) {
                let inner = edges(&lengths[8..12]);
                lengths[8..12].copy_from_slice(&inner);
            }
            if command == wire::RING_CUT {
                let inner = edges(&lengths[20..24]);
                lengths[20..24].copy_from_slice(&inner);
            }
            lengths[..4].copy_from_slice(&own_edges);
            lengths[2] = lengths[2].min(self.size[0]);
            lengths[3] = lengths[3].min(self.size[1]);
            let mut own_ints = vec![command];
            if command == wire::IMAGE {
                own_ints.push(faded(clips, ints[at + 1]));
                own_ints.extend(self.content(ints[at]));
            } else {
                own_ints.push(faded(clips, ints[at]));
                if by == [0.0; 2] {
                    self.loose.push(ints[at]);
                }
            }
            at += own;
            let seen = cut(own_edges, shown);
            if seen[0] < seen[2] && seen[1] < seen[3] {
                shapes.push(Shape {
                    ints: own_ints,
                    floats: lengths,
                    around: around(clips, seen),
                    seen,
                    pixels: Vec::new(),
                    sliver: narrow(seen),
                });
            }
        }
    }

    /// The width of a bitmap, the bytes of a pixel and a hash of its bytes.
    fn content(&self, number: i32) -> [i32; 4] {
        let (width, depth, bytes) = &self.bitmaps[&number];
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let hash = hasher.finish();
        [
            *width as i32,
            *depth as i32,
            hash as i32,
            (hash >> 32) as i32,
        ]
    }

    /// The pixels of a bitmap between four edges.
    fn pixels(&self, number: i32, from: [f32; 4]) -> Vec<u8> {
        let (width, depth, bytes) = &self.bitmaps[&number];
        let [x0, y0, x1, y1] = from.map(|edge| edge.round() as usize);
        let rows = (y0..y1).flat_map(|y| (y * width + x0) * depth..(y * width + x1) * depth);
        rows.map(|at| bytes[at]).collect()
    }
}

/// Returns whether a length rounded in another place hides an area.
fn narrow([x0, y0, x1, y1]: [f32; 4]) -> bool {
    (x1 - x0).min(y1 - y0) < NEAR
}

/// A length in 64ths, as the paths and gradients of two pictures are compared.
fn part(length: f32) -> i32 {
    (length * 64.0).round() as i32
}

/// The color with the opacity of the groups around it. A line of text that the
/// surface cuts can need the layer that the whole line in a part does without.
fn faded(clips: &[Clip], color: i32) -> i32 {
    let [own, rest @ ..] = color.to_be_bytes();
    let groups = clips.iter().rev().filter(|clip| clip.alpha > 0);
    let alpha = groups.fold(i32::from(own), |own, clip| (own * clip.alpha + 127) / 255);
    i32::from_be_bytes([alpha as u8, rest[0], rest[1], rest[2]])
}

/// Which soft clips around a shape have a layer, and the edges and radii of
/// each, for those that cover some pixel of `seen` only in part.
fn around(clips: &[Clip], seen: [f32; 4]) -> (Vec<i32>, Vec<f32>) {
    let (mut kinds, mut lengths) = (Vec::new(), Vec::new());
    for clip in clips {
        if let Some((edges, radii, layer)) = clip.soft
            && cuts(edges, radii, seen)
        {
            kinds.push(if layer { LAYER } else { CLIP });
            lengths.extend([edges, radii].concat());
        }
    }
    (kinds, lengths)
}

/// Returns whether an outline covers some pixel of `seen` only in part.
fn cuts([left, top, right, bottom]: [f32; 4], radii: [f32; 4], seen: [f32; 4]) -> bool {
    let [x0, y0, x1, y1] = seen;
    if x0 < left - NEAR || y0 < top - NEAR || x1 > right + NEAR || y1 > bottom + NEAR {
        return true;
    }
    let corners = [
        (left, top, 1.0, 1.0),
        (right, top, -1.0, 1.0),
        (right, bottom, -1.0, -1.0),
        (left, bottom, 1.0, -1.0),
    ];
    corners
        .iter()
        .zip(radii)
        .any(|((x, y, across, down), radius)| {
            let (to_x, to_y) = (x + across * radius, y + down * radius);
            overlap([x.min(to_x), y.min(to_y), x.max(to_x), y.max(to_y)], seen)
        })
}

/// Returns whether two areas share more than what a rounding can move.
fn overlap(one: [f32; 4], other: [f32; 4]) -> bool {
    let [x0, y0, x1, y1] = cut(one, other);
    x1 - x0 > NEAR && y1 - y0 > NEAR
}

fn cut(edges: [f32; 4], shown: [f32; 4]) -> [f32; 4] {
    [
        edges[0].max(shown[0]),
        edges[1].max(shown[1]),
        edges[2].min(shown[2]),
        edges[3].min(shown[3]),
    ]
}

/// Returns whether two shapes look the same.
///
/// A part tells of its overlaps by one rectangle, so `one`, which comes from a
/// picture with parts, can lie in a layer that `other` does without.
fn same(one: &Shape, other: &Shape) -> bool {
    let near = |one: &[f32], other: &[f32]| {
        let mut pairs = one.iter().zip(other);
        one.len() == other.len() && pairs.all(|(one, other)| (one - other).abs() < NEAR)
    };
    if one.ints != other.ints
        || one.around.0.len() != other.around.0.len()
        || !(one.around.0.iter().zip(&other.around.0))
            .all(|(one, other)| one == other || (*one, *other) == (LAYER, CLIP))
        || !near(&one.around.1, &other.around.1)
    {
        return false;
    }
    near(&one.floats, &other.floats) && one.pixels == other.pixels
}

/// Returns whether the picture changes when two shapes change places. It does
/// not for masks in one color.
fn order_matters(one: &Shape, other: &Shape) -> bool {
    let text = [one, other].map(|shape| {
        let [x0, y0, x1, y1] = shape.seen;
        let mask = shape.pixels.len() as f32 == (x1 - x0) * (y1 - y0);
        (shape.ints[0] == wire::GLYPHS && mask).then_some(shape.ints[1])
    });
    let alike = text[0].is_some() && text[0] == text[1];
    !alike && overlap(one.seen, other.seen)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    key: u32,
    height: f32,
    shade: u8,
    opacity: f32,
    size: f32,
    kind: u32,
}

const KINDS: u32 = 7;

impl Row {
    fn new(key: u32) -> Row {
        Row {
            key,
            height: 30.0 + (key % 3) as f32 * 7.25,
            shade: 40,
            opacity: 1.0,
            size: 14.0,
            kind: key % KINDS,
        }
    }
}

/// Draws what the kind of a row says, over the whole width. The text of one kind
/// hangs over the next row.
struct Content {
    kind: u32,
    shade: u8,
    size: f32,
    text: String,
    image: Image,
    /// The number of a view of Android's own between the shapes and the text.
    view: Option<i32>,
}

impl Widget for Content {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let Rect { x0, y0, x1, y1 } = cx.content;
        let color = Color::rgb(self.shade, 80, 160);
        let inner = Rect::new(x0 + 3.0, y0 + 2.5, x1 - 3.0, y1 - 2.5);
        assert!(!inner.is_empty(), "a row has room for its shapes");
        let radius = Corners::all(4.0);
        if self.kind > 0 {
            let down = 1.5 * self.kind as f32;
            out.push(PaintOp::Shadow {
                rect: Rect::new(inner.x0, inner.y0 + down, inner.x1 + 1.0, inner.y1 + down),
                radius: 4.0,
                blur: 5.0,
                color: Color::BLACK,
            });
        }
        out.push(PaintOp::FillRect {
            rect: inner,
            radius: if self.kind == 2 {
                Corners::ZERO
            } else {
                radius
            },
            brush: brush(color, inner),
        });
        out.push(PaintOp::StrokeRect {
            rect: inner,
            radius,
            width: 1.2,
            brush: brush(Color::rgb(self.shade / 5, 0, 0), inner),
        });
        if self.kind > 1 {
            out.push(PaintOp::Image {
                rect: Rect::new(x0 + 8.0, y0 + 5.0, x0 + 24.0, y0 + 21.0),
                radius,
                image: self.image.clone(),
                tint: (self.kind > 4).then_some(color),
            });
        }
        if self.kind > 2 {
            let circle = Path::circle(
                Point {
                    x: x1 - 15.0,
                    y: y0 + 13.0,
                },
                6.0,
            );
            let stroke = Stroke::new(1.5, Color::BLACK);
            let top = Point { x: 0.0, y: y0 };
            let shine = Gradient::linear(
                top,
                Point {
                    x: 0.0,
                    y: y0 + 20.0,
                },
            )
            .with_stop(0.0, Color::WHITE)
            .with_stop(1.0, color);
            let paint = PathPaint::filled(circle, shine).with_stroke(stroke);
            out.push(PaintOp::Path(Arc::new(paint)));
        }
        if self.kind == 4 {
            let points = [
                (9.0, 9.0),
                (40.0, 25.0),
                (60.0, 9.0),
                (x1 - x0 - 17.0, 25.0),
            ];
            let points = points.map(|(x, y)| Point {
                x: x0 + x,
                y: y0 + y,
            });
            let glow = Stroke::new(3.0, color).with_blur(6.0);
            let paint = PathPaint::stroked(Path::polyline(points), glow);
            out.push(PaintOp::Path(Arc::new(paint)));
        }
        if let Some(number) = self.view {
            let source = Rc::new(Source::new(number));
            let place = Rc::new(Place {
                source,
                width: 0,
                mirrored: false,
                slot: 1,
            });
            out.push(PaintOp::External {
                rect: Rect::new(x0 + 5.0, y0 + 4.0, x1 - 9.0, y1 - 4.0),
                radius: Corners::ZERO,
                id: cx.register_external(Rc::new(External::new(1, 0, None, Some(place)))),
            });
        }
        let mut style = TextStyle {
            size: self.size,
            ..TextStyle::default()
        };
        if self.kind == 5 {
            style.family = FontFamily::named(smudge_test::COLR_FAMILY);
        }
        let ink = brush(Color::rgb(self.shade / 3, 0, 0), inner);
        let layout = TextLayout::new(&self.text, &style, None);
        let start = Point {
            x: x0 + 11.0 + 2.0 * self.kind as f32,
            y: if self.kind == 1 { y1 - 9.0 } else { y0 + 3.0 },
        };
        out.extend(glyph_ops(layout.paint_runs(), start, ink));
    }
}

#[derive(Clone)]
struct Knobs {
    rows: RwSignal<Vec<Row>>,
    offset: RwSignal<f32>,
    across: RwSignal<f32>,
    inside: RwSignal<f32>,
    open: RwSignal<bool>,
    beside: RwSignal<f32>,
    /// Whether some rows hold a view of Android's own. No clip around these has
    /// round corners, because such a view does not show there.
    views: bool,
    /// Whether the page scrolls with a scroll bar over the rows.
    bars: bool,
}

impl Knobs {
    fn new(rows: u32) -> Knobs {
        Knobs {
            rows: RwSignal::new((0..rows).map(Row::new).collect()),
            offset: RwSignal::new(0.0),
            across: RwSignal::new(0.0),
            inside: RwSignal::new(0.0),
            open: RwSignal::new(false),
            beside: RwSignal::new(5.0),
            views: false,
            bars: false,
        }
    }
}

/// A scrolled column of rows above a bar with the width `beside`. The rows are
/// wider than what shows of them, and some draw over their neighbors.
fn page(knobs: &Knobs, pinned: bool) -> Element<Panel> {
    let Knobs {
        rows,
        offset,
        across,
        inside,
        open,
        beside,
        views,
        bars,
    } = knobs.clone();
    let list = for_each(
        move || rows.get(),
        |row| {
            (
                row.key,
                row.shade,
                row.height.to_bits(),
                row.opacity.to_bits(),
                row.size.to_bits(),
            )
        },
        move |row| {
            let text = if row.kind == 5 {
                "\u{1F600}\u{2764}\u{2B50}\u{1F600}".to_owned()
            } else {
                let letter = char::from(b'A' + (row.key % 26) as u8);
                format!("row {} glyphs {letter}", row.key)
            };
            let shade = 40 + (row.key * 13 % 200) as u8;
            let pixels = [shade, 90, 90, 255, 90, shade, 90, 255];
            let image = Image::from_premultiplied_rgba(2, 1, pixels.to_vec());
            let view = (views && row.key % 5 == 2).then_some(row.key as i32 + 1);
            let content = Content {
                view,
                kind: row.kind,
                shade: row.shade,
                size: row.size,
                text,
                image: image.expect("a whole image"),
            };
            let content = Element::new(content).height(px(row.height));
            let content = if row.kind == 6 {
                let inside = inside.clone();
                panel()
                    .width(pct(100.0))
                    .overflow(Overflow::Scroll)
                    .scroll_offset(move || Point {
                        x: inside.get(),
                        y: 0.0,
                    })
                    .child(content.width(pct(150.0)).shrink(0.0))
            } else {
                panel().width(pct(100.0)).child(content.width(pct(100.0)))
            };
            panel()
                .height(px(row.height))
                .shrink(0.0)
                .opacity(row.opacity)
                .overflow(if row.kind == 1 {
                    Overflow::Visible
                } else {
                    Overflow::Clip
                })
                .corner_radius(if view.is_some() { 0.0 } else { 3.0 })
                .background(ColorToken::SURFACE_HOVER)
                .child(content)
        },
    );
    let mut column = panel().column().shrink(0.0);
    if pinned {
        column = column.pin_child(|| Some((0, 0.0)));
    }
    let column = column
        .padding(px(19.0))
        .child(list.column().margin_edges(Edges {
            right: -24.0,
            ..Edges::all(0.0)
        }));
    let page = panel().column();
    let page = if bars {
        page.child(
            smudge_widgets::scroll(column)
                .offset(offset)
                .grow(1.0)
                .min_height(px(0.0)),
        )
    } else {
        page.child(
            panel()
                .column()
                .grow(1.0)
                .min_height(px(0.0))
                .overflow(Overflow::Scroll)
                .corner_radius(if views { 0.0 } else { 9.0 })
                .scroll_offset(move || Point {
                    x: across.get(),
                    y: offset.get(),
                })
                .child(column),
        )
    };
    page.child(
        panel()
            .height(px(6.0))
            .width(move || Length::px(beside.get()))
            .background(Color::BLACK)
            .overlay(open, Placement::Above, || {
                panel()
                    .width(px(50.0))
                    .height(px(30.0))
                    .corner_radius(5.0)
                    .background(Color::rgba(90, 0, 0, 120))
            }),
    )
}

/// What the devtools draw over the page.
fn cover() -> Element<Panel> {
    let tab = Rect::new(20.0, 10.0, 70.0, 40.0);
    panel().child(
        panel()
            .margin(px(tab.x0))
            .width(px(tab.width()))
            .height(px(tab.height()))
            .corner_radius(5.0)
            .background(Color::rgba(0, 90, 0, 120)),
    )
}

/// The app twice on two phones, of which only one keeps parts.
struct Phones {
    app: App,
    clock: VirtualClock,
    /// What lies over the app, and whether it shows.
    cover: (App, bool),
    size: (u32, u32),
    keeps: (Encoder, Java),
    plain: (Encoder, Java),
}

impl Phones {
    fn new(knobs: &Knobs, view: usize, limit: usize, pinned: bool) -> Phones {
        let mut fonts = TextSystem::bundled_only();
        fonts
            .register_font(smudge_test::COLR_FONT)
            .expect("the test font registers");
        fonts.install();
        let (size, scale) = VIEWS[view];
        let config = AppConfig {
            viewport: Size::new(size.0 as f32 / scale, size.1 as f32 / scale),
            scale,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        };
        let built = knobs.clone();
        let clock = VirtualClock::new(Instant::now());
        let time = clock.clone().into();
        let mut app = App::with_clock(config.clone(), time, move || page(&built, pinned));
        app.point_by_finger();
        app.mark_pieces();
        let clear = AppConfig {
            clear_color: Color::TRANSPARENT.into(),
            ..config
        };
        let phone = || {
            let mut encoder = Encoder::new();
            encoder.atlas = Atlas::new(limit);
            encoder.pictures = Pictures::new(limit / 64);
            (encoder, Java::default())
        };
        Phones {
            app,
            clock,
            cover: (App::new(clear, cover), false),
            size,
            keeps: phone(),
            plain: phone(),
        }
    }

    fn change(&mut self, knobs: &Knobs, change: &Change) {
        match *change {
            Change::View(view) => {
                let (size, scale) = VIEWS[view];
                let logical = Size::new(size.0 as f32 / scale, size.1 as f32 / scale);
                self.size = size;
                self.app.set_viewport(logical, scale);
                self.cover.0.set_viewport(logical, scale);
            }
            Change::Dark(dark) => {
                let scheme = if dark {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                };
                self.app.set_color_scheme(Some(scheme));
            }
            Change::Cover(shows) => self.cover.1 = shows,
            _ => apply(knobs, change),
        }
    }

    /// Drags the page by `down` within a refresh and lets go of it.
    fn drag(&mut self, down: f32) {
        let button = PointerButton::Primary;
        let pointer = Pointer::touch(PointerId(1));
        let mut position = Point { x: 30.0, y: 60.0 };
        self.app.handle_event(InputEvent::PointerDown {
            position,
            button,
            pointer,
        });
        for _ in 0..2 {
            self.clock.advance(Duration::from_millis(8));
            position.y += down / 2.0;
            self.app
                .handle_event(InputEvent::PointerMoved { position, pointer });
        }
        self.app.handle_event(InputEvent::PointerUp {
            position,
            button,
            pointer,
        });
    }

    /// Runs a frame and compares both pictures. Returns how many parts the one
    /// that keeps them brought and drew.
    fn frame(&mut self) -> (usize, usize) {
        let (size, shows) = (self.size, self.cover.1);
        let cover = self.cover.0.frame();
        let cover = shows.then_some(&cover);
        let frame = self.app.frame();
        let plain = without_pieces(frame.list);
        let plain = FrameOutput {
            list: &plain,
            ..frame
        };
        let shapes = [(&mut self.keeps, &frame), (&mut self.plain, &plain)].map(
            |((encoder, java), frame)| {
                encoder.encode(frame, cover, size);
                java.draw(encoder)
            },
        );
        assert_eq!(self.keeps.0.skipped(), self.plain.0.skipped());
        assert_eq!(self.keeps.1.hosted, self.plain.1.hosted);
        let [keeps, plain] = &shapes;
        let mut free = vec![true; keeps.len()];
        let mut places = Vec::new();
        for shape in plain {
            let mut kept = keeps.iter().zip(&free);
            match kept.position(|(kept, free)| *free && same(kept, shape)) {
                Some(place) => {
                    free[place] = false;
                    places.push((place, shape));
                }
                None => assert!(shape.sliver, "missing with parts: {shape:?}"),
            }
        }
        let mut more = keeps.iter().zip(&free).filter(|(_, free)| **free);
        let more = more.find(|(shape, _)| !shape.sliver);
        assert!(more.is_none(), "only with parts: {more:?}");
        for (at, (place, shape)) in places.iter().enumerate() {
            let below = places[..at].iter();
            let over = below.filter(|(before, _)| before > place);
            let mut wrong = over.filter(|(_, before)| order_matters(before, shape));
            let wrong = wrong.next();
            assert!(wrong.is_none(), "{wrong:?} lies over {shape:?} with parts");
        }
        (self.keeps.1.kept, self.keeps.1.placed)
    }
}

const LIMIT: usize = 1 << 20;

#[test]
fn a_part_reaches_java_once_and_a_scroll_only_places_it() {
    let knobs = Knobs::new(20);
    let mut phones = Phones::new(&knobs, 2, LIMIT, false);
    assert_eq!(phones.frame(), (0, 0), "nothing was drawn before");
    knobs.beside.set(6.0);
    let (kept, placed) = phones.frame();
    assert_eq!(kept, placed);
    assert!(kept > 1);
    knobs.offset.set(1.0);
    phones.frame();
    knobs.offset.set(2.0);
    let (again, placed) = phones.frame();
    assert_eq!(again, 0);
    assert!(placed > 1);
}

#[test]
fn a_row_with_a_hosted_view_moves_among_kept_ones() {
    let mut knobs = Knobs::new(20);
    knobs.views = true;
    for (view, (_, scale)) in VIEWS.into_iter().enumerate() {
        knobs.offset.set(40.0);
        let mut phones = Phones::new(&knobs, view, LIMIT, false);
        phones.frame();
        let places = |phones: &Phones| -> Vec<_> {
            let drawn = phones.keeps.1.hosted.iter().filter(|place| place[5] == 1);
            drawn.map(|place| (place[0], place[2])).collect()
        };
        let before = places(&phones);
        assert_eq!(before[0].0, 3, "the first row with a view shows it");
        let mut brought = 0;
        for step in 1..=8 {
            knobs.offset.set(40.0 + step as f32);
            let (kept, placed) = phones.frame();
            brought += kept;
            assert!(placed > 1, "the rows without a view are parts");
        }
        let moved = before[0].1 - places(&phones)[0].1;
        assert_eq!(moved, (8.0 * scale).round() as i32);
        assert!(brought <= 8, "{brought} parts");
    }
}

#[test]
fn a_scroll_bar_that_fades_brings_no_row_again() {
    let mut knobs = Knobs::new(20);
    knobs.bars = true;
    let mut phones = Phones::new(&knobs, 2, LIMIT, false);
    phones.frame();
    for _ in 0..4 {
        phones.drag(-20.0);
        phones.frame();
    }
    let (mut brought, mut fading) = (0, 0);
    for _ in 0..150 {
        phones.clock.advance(Duration::from_millis(16));
        let offset = knobs.offset.get();
        let before = phones.keeps.1.loose.clone();
        let (kept, placed) = phones.frame();
        if phones.keeps.1.loose != before && knobs.offset.get() == offset {
            brought += kept;
            fading += 1;
            assert!(placed > 1);
        }
    }
    assert!(fading > 3, "{fading} pictures with a bar that fades");
    assert_eq!(brought, 0);
}

#[test]
fn a_drag_that_stops_and_goes_brings_no_row_again() {
    let knobs = Knobs::new(40);
    let mut phones = Phones::new(&knobs, 2, LIMIT, false);
    phones.frame();
    let mut brought = 0;
    for step in 0..120 {
        if step % 4 < 2 {
            knobs.offset.update(|offset| *offset += 1.5);
        }
        knobs
            .beside
            .update(|beside| *beside = 5.0 + (step % 2) as f32);
        brought += phones.frame().0;
    }
    assert!(brought <= 2 * 8, "{brought} parts for eight rows");
}

#[test]
fn a_part_comes_again_when_the_pixels_of_its_text_go() {
    let knobs = Knobs::new(20);
    let mut phones = Phones::new(&knobs, 2, LIMIT, false);
    phones.frame();
    knobs.beside.set(6.0);
    let kept = phones.frame().0;
    phones.keeps.0.forget();
    phones.keeps.1 = Java::default();
    knobs.beside.set(7.0);
    assert_eq!(phones.frame().0, kept);
}

#[test]
fn a_part_keeps_its_bitmaps_and_lets_them_go() {
    let knobs = Knobs::new(14);
    let mut phones = Phones::new(&knobs, 2, LIMIT, false);
    phones.keeps.0.pictures = Pictures::new(0);
    phones.plain.0.pictures = Pictures::new(0);
    let mut placed = 0;
    for step in 0..200 {
        if step % 4 == 0 {
            knobs.offset.update(|offset| *offset += 10.0);
        }
        knobs.beside.set(5.0 + (step % 2) as f32);
        placed += phones.frame().1;
    }
    assert!(placed > 200, "{placed}");
    knobs.rows.set(Vec::new());
    phones.frame();
    let [keeps, plain] = [&phones.keeps, &phones.plain].map(|(_, java)| java);
    assert_eq!(keeps.bitmaps.len(), plain.bitmaps.len());
    assert_eq!((keeps.parts.len(), keeps.paths.len()), (0, 0));
}

#[test]
fn a_kept_part_ends_where_a_new_one_does_at_the_end_of_the_layout() {
    for view in 0..VIEWS.len() {
        let knobs = Knobs::new(14);
        let mut phones = Phones::new(&knobs, view, LIMIT, false);
        for _ in 0..9 {
            for quarters in 0..24 {
                knobs.across.set(quarters as f32 / 4.0);
                phones.frame();
            }
            knobs.offset.update(|offset| *offset += 60.0);
        }
    }
}

#[test]
fn a_new_color_scheme_brings_the_parts_again() {
    let knobs = Knobs::new(14);
    let mut phones = Phones::new(&knobs, 2, LIMIT, false);
    phones.change(&knobs, &Change::Dark(false));
    phones.frame();
    knobs.beside.set(6.0);
    let kept = phones.frame().0;
    assert!(kept > 1);
    phones.change(&knobs, &Change::Dark(true));
    phones.frame();
    knobs.beside.set(7.0);
    assert_eq!(phones.frame().0, kept);
}

#[test]
fn another_scale_brings_the_parts_again() {
    let knobs = Knobs::new(14);
    let mut phones = Phones::new(&knobs, 0, LIMIT, false);
    phones.frame();
    knobs.beside.set(6.0);
    let kept = phones.frame().0;
    assert!(kept > 1);
    phones.change(&knobs, &Change::View(5));
    let brought = phones.frame().0;
    knobs.beside.set(7.0);
    assert_eq!(brought + phones.frame().0, kept);
}

/// Draws these operations.
struct Operations(Vec<PaintOp>);

impl Widget for Operations {
    fn paint(&self, _: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.extend_from_slice(&self.0);
    }
}

/// Draws a node with `operations` beside something that changes, on a square
/// surface with sides of `side`. Returns how many parts every picture brought
/// and how many the last one drew.
fn beside_a_change(operations: Vec<PaintOp>, side: u32) -> (Vec<usize>, usize) {
    let beside = RwSignal::new(5.0);
    let width = beside.clone();
    let config = AppConfig {
        viewport: Size::new(side as f32, side as f32),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || {
        let bar = panel().height(px(5.0)).background(Color::BLACK);
        panel()
            .column()
            .child(Element::new(Operations(operations.clone())).height(px(20.0)))
            .child(bar.width(move || Length::px(width.get())))
    });
    app.mark_pieces();
    let (mut encoder, mut java) = (Encoder::new(), Java::default());
    let brought = (0..9).map(|step| {
        beside.set(6.0 + step as f32);
        encoder.encode(&app.frame(), None, (side, side));
        java.draw(&encoder);
        java.kept
    });
    (brought.collect(), java.placed)
}

#[test]
fn a_small_card_is_a_part_and_a_row_of_text_is_none() {
    for (operations, wanted) in [(1, 0), (2, 0), (3, 0), (5, 1)] {
        let fill = PaintOp::FillRect {
            rect: Rect::new(0.0, 0.0, 40.0, 20.0),
            radius: Corners::all(3.0),
            brush: Color::BLACK.into(),
        };
        let (_, placed) = beside_a_change(vec![fill; operations], 100);
        assert_eq!(placed, wanted, "{operations} operations");
    }
}

#[test]
fn a_large_glow_in_a_part_is_brought_once() {
    let center = Point { x: 500.0, y: 500.0 };
    let glow = Stroke::new(3.0, Color::BLACK).with_blur(2.0);
    let paint = PathPaint::stroked(Path::circle(center, 450.0), glow);
    let glow = PaintOp::Path(Arc::new(paint));
    let (brought, placed) = beside_a_change(vec![glow; 5], 1000);
    assert_eq!((brought.iter().sum::<usize>(), placed), (1, 1));
}

#[derive(Clone, Debug)]
enum Change {
    View(usize),
    Dark(bool),
    Cover(bool),
    Open(bool),
    Inside(f32),
    Size(usize, f32),
    Scroll(f32),
    Across(f32),
    Beside(f32),
    Rotate(usize),
    Remove(usize),
    Insert(usize, u32),
    Height(usize, f32),
    Shade(usize, u8),
    Opacity(usize, f32),
}

fn change() -> impl Strategy<Value = Change> {
    use Change::*;
    let row = 0usize..12;
    prop_oneof![
        8 => (-9.0f32..14.0).prop_map(Scroll),
        6 => (-36i32..56).prop_map(|quarters| Scroll(quarters as f32 / 4.0)),
        2 => (0i32..24).prop_map(|quarters| Across(quarters as f32 / 4.0)),
        2 => (-6.0f32..9.0).prop_map(Inside),
        1 => (0..VIEWS.len()).prop_map(View),
        1 => any::<bool>().prop_map(Dark),
        1 => any::<bool>().prop_map(Cover),
        1 => any::<bool>().prop_map(Open),
        1 => (row.clone(), prop::sample::select(vec![11.0f32, 14.0, 18.5])).prop_map(|(at, to)| Size(at, to)),
        4 => (1.0f32..60.0).prop_map(Beside),
        1 => row.clone().prop_map(Rotate),
        1 => row.clone().prop_map(Remove),
        1 => (row.clone(), 100u32..160).prop_map(|(at, key)| Insert(at, key)),
        1 => (row.clone(), 20.0f32..50.0).prop_map(|(at, to)| Height(at, to)),
        1 => (row.clone(), 80u32..200).prop_map(|(at, to)| Height(at, to as f32 / 4.0)),
        1 => (row.clone(), any::<u8>()).prop_map(|(at, to)| Shade(at, to)),
        1 => (row, prop::sample::select(vec![0.5f32, 1.0])).prop_map(|(at, to)| Opacity(at, to)),
    ]
}

/// How far a finger drags the page, and how many milliseconds pass after it.
fn drag() -> impl Strategy<Value = (f32, u64)> {
    let far = prop_oneof![Just(0.0f32), -40.0f32..30.0];
    (far, prop::sample::select(vec![16, 50, 100, 800, 900]))
}

fn apply(knobs: &Knobs, change: &Change) {
    let edit = |at: usize, edit: &dyn Fn(&mut Row)| {
        knobs.rows.update(|rows| {
            let count = rows.len().max(1);
            if let Some(row) = rows.get_mut(at % count) {
                edit(row);
            }
        });
    };
    match *change {
        Change::Scroll(by) => knobs
            .offset
            .update(|offset| *offset = (*offset + by).max(0.0)),
        Change::Across(to) => knobs.across.set(to),
        Change::Inside(by) => knobs
            .inside
            .update(|inside| *inside = (*inside + by).max(0.0)),
        Change::Open(to) => knobs.open.set(to),
        Change::Size(at, to) => edit(at, &|row| row.size = to),
        Change::View(_) | Change::Dark(_) | Change::Cover(_) => {}
        Change::Beside(to) => knobs.beside.set(to),
        Change::Rotate(by) => knobs.rows.update(|rows| {
            let count = rows.len().max(1);
            rows.rotate_left(by % count);
        }),
        Change::Remove(at) => knobs.rows.update(|rows| {
            if !rows.is_empty() {
                rows.remove(at % rows.len());
            }
        }),
        Change::Insert(at, key) => knobs.rows.update(|rows| {
            if rows.iter().all(|row| row.key != key) {
                rows.insert(at % (rows.len() + 1), Row::new(key));
            }
        }),
        Change::Height(at, to) => edit(at, &|row| row.height = to),
        Change::Shade(at, to) => edit(at, &|row| row.shade = to),
        Change::Opacity(at, to) => edit(at, &|row| row.opacity = to),
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    /// A picture with kept parts has the shapes of one without them, also when
    /// the memory for the glyphs is short.
    #[test]
    fn kept_parts_change_nothing(
        view in 0..VIEWS.len(),
        limit in prop::sample::select(vec![1usize << 16, 1 << 17, LIMIT]),
        pinned in any::<bool>(),
        steps in prop::collection::vec(change(), 1..40),
        views in any::<bool>(),
        drags in prop::option::of(prop::collection::vec(drag(), 40)),
    ) {
        let mut knobs = Knobs::new(14);
        knobs.views = views;
        knobs.bars = drags.is_some();
        let mut phones = Phones::new(&knobs, view, limit, pinned);
        phones.frame();
        for (at, step) in steps.iter().enumerate() {
            phones.change(&knobs, step);
            phones.frame();
            if let Some((down, wait)) = drags.as_ref().map(|drags| drags[at]) {
                phones.drag(down);
                phones.frame();
                phones.clock.advance(Duration::from_millis(wait));
                phones.frame();
            }
        }
    }
}

#[test]
fn a_part_whose_edge_meets_the_end_of_the_layout_reaches_the_end_of_the_surface() {
    let knobs = Knobs::new(14);
    let mut phones = Phones::new(&knobs, 3, LIMIT, false);
    phones.frame();
    for change in [
        Change::Height(1, 20.634_243),
        Change::Scroll(1.979_989_2),
        Change::Scroll(-2.348_854_5),
    ] {
        phones.change(&knobs, &change);
        phones.frame();
    }
}
