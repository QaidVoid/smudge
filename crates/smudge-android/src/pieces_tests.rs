use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::brush::Gradient;
use smudge_core::element::{Element, for_each};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::paint::PaintOp;
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Length, Overflow, px};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::pieces::without_pieces;
use smudge_text::{TextLayout, TextStyle, TextSystem};

use crate::atlas::Atlas;
use crate::bitmaps::Pixels;
use crate::encode::Encoder;
use crate::wire;

const SIZE: (u32, u32) = (211, 190);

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
    /// How many parts the last picture brought.
    kept: usize,
    /// How many it drew.
    placed: usize,
}

/// One shape of a picture, with its clips around it.
#[derive(Debug)]
struct Shape {
    ints: Vec<i32>,
    floats: Vec<f32>,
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
                    while ints[at] != wire::END {
                        at += 1;
                    }
                    at += 1;
                    self.paths.insert(number, ints[start + 1..at].to_vec());
                }
                wire::GRADIENT => {
                    let (from, count) = (ints[at] as usize, ints[at + 3] as usize);
                    let mut made = ints[at + 1..at + 4 + count].to_vec();
                    let lengths = &floats[from..from + 4 + count];
                    made.extend(lengths.iter().map(|length| (length * 64.0).round() as i32));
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
                wire::DROP => drop(self.parts.remove(&number).expect("a part to drop")),
                _ => panic!("unknown change {change}"),
            }
        }
        self.placed = 0;
        let mut shapes = Vec::new();
        let surface = [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32];
        let streams = (ints[wire::HEADER..split].to_vec(), floats);
        self.run(&streams, [0.0; 2], &mut vec![(surface, 0)], &mut shapes);
        shapes
    }

    /// Adds the shapes of `streams` moved by `by`, each cut to the pixels that
    /// `clips` show, whose second half is the alpha of a group. What reaches the
    /// end of the layout can end there or at the end of the surface, so nothing
    /// counts beyond that. A clip that ends less than [`NEAR`] behind a pixel
    /// shows nothing of the next one.
    fn run(
        &mut self,
        (ints, floats): &Streams,
        by: [f32; 2],
        clips: &mut Vec<([f32; 4], i32)>,
        shapes: &mut Vec<Shape>,
    ) {
        let (mut at, mut f) = (0, 0);
        while at < ints.len() {
            let command = ints[at];
            at += 1;
            let shown = clips.last().expect("the surface").0;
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
                    let layer = command != wire::CLIP && ints[at] == 1;
                    at += usize::from(command != wire::CLIP);
                    let own = edges(&take(4));
                    if command == wire::CLIP_CORNERS {
                        take(4);
                    }
                    let [x0, y0, x1, y1] = own;
                    let whole = [
                        (x0 + NEAR).floor(),
                        (y0 + NEAR).floor(),
                        (x1 - NEAR).ceil(),
                        (y1 - NEAR).ceil(),
                    ];
                    for _ in 0..=usize::from(layer) {
                        clips.push((cut(whole, shown), 0));
                    }
                    continue;
                }
                wire::GROUP => {
                    take(4);
                    clips.push((shown, ints[at]));
                    at += 1;
                    continue;
                }
                wire::RESTORE => {
                    clips.pop();
                    continue;
                }
                wire::RECT => (1, 0),
                wire::ROUND => (1, 1),
                wire::CORNERS => (1, 4),
                wire::RING => (1, 16),
                wire::RING_CUT => (1, 20),
                wire::IMAGE => (3, 4),
                wire::FILL_PATH | wire::STROKE_PATH => {
                    let count = if command == wire::FILL_PATH { 3 } else { 5 };
                    let mut place = take(if command == wire::FILL_PATH { 3 } else { 5 });
                    (place[0], place[1]) = (place[0] + by[0], place[1] + by[1]);
                    let mut own = self.paths[&ints[at]].clone();
                    own.push(command);
                    own.extend(&ints[at + 1..at + count]);
                    if let Some(gradient) = self.paths.get(&ints[at + 2]) {
                        let place = own.len() - (count - 2);
                        own.splice(place..=place, gradient.iter().copied());
                    }
                    at += count;
                    shapes.push(Shape {
                        ints: own,
                        floats: place,
                        pixels: Vec::new(),
                        sliver: false,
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
                        let mut own = vec![command, ints[at + 1]];
                        let mut lengths = seen.to_vec();
                        let mut pixels = Vec::new();
                        if command == wire::GLYPHS {
                            pixels = self.pixels(number, from);
                        } else {
                            own.push(self.bitmaps[&number].2.len() as i32);
                            lengths.extend(from);
                        }
                        shapes.push(Shape {
                            ints: own,
                            floats: lengths,
                            pixels,
                            sliver: false,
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
            lengths[2] = lengths[2].min(SIZE.0 as f32);
            lengths[3] = lengths[3].min(SIZE.1 as f32);
            let mut own_ints = vec![command, ints[at]];
            if command == wire::IMAGE {
                own_ints = vec![
                    command,
                    ints[at + 1],
                    self.bitmaps[&ints[at]].2.len() as i32,
                ];
            }
            at += own;
            let seen = cut(own_edges, shown);
            if seen[0] < seen[2] && seen[1] < seen[3] {
                own_ints.extend(clips.iter().map(|clip| clip.1).filter(|alpha| *alpha > 0));
                shapes.push(Shape {
                    ints: own_ints,
                    floats: lengths,
                    pixels: Vec::new(),
                    sliver: (seen[2] - seen[0]).min(seen[3] - seen[1]) < NEAR,
                });
            }
        }
    }

    /// The pixels of a bitmap between four edges.
    fn pixels(&self, number: i32, from: [f32; 4]) -> Vec<u8> {
        let (width, depth, bytes) = &self.bitmaps[&number];
        let [x0, y0, x1, y1] = from.map(|edge| edge.round() as usize);
        let rows = (y0..y1).flat_map(|y| (y * width + x0) * depth..(y * width + x1) * depth);
        rows.map(|at| bytes[at]).collect()
    }
}

fn cut(edges: [f32; 4], shown: [f32; 4]) -> [f32; 4] {
    [
        edges[0].max(shown[0]),
        edges[1].max(shown[1]),
        edges[2].min(shown[2]),
        edges[3].min(shown[3]),
    ]
}

/// Returns whether two shapes look the same. The last row of a glyph can be cut
/// off in one place and not in another, where the bounds of its text end on a
/// pixel but for the rounding.
fn same(one: &Shape, other: &Shape) -> bool {
    let glyph = one.ints[0] == wire::GLYPHS;
    let (short, long) = if one.pixels.len() < other.pixels.len() {
        (&one.pixels, &other.pixels)
    } else {
        (&other.pixels, &one.pixels)
    };
    one.ints == other.ints
        && one.floats.len() == other.floats.len()
        && (one.floats.iter().zip(&other.floats).enumerate()).all(|(at, (one, other))| {
            (one - other).abs()
                < if glyph && at % 2 == 1 {
                    1.0 + NEAR
                } else {
                    NEAR
                }
        })
        && (long.starts_with(short) || long.ends_with(short))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    key: u32,
    height: f32,
    shade: u8,
    opacity: f32,
    kind: u32,
}

impl Row {
    fn new(key: u32) -> Row {
        Row {
            key,
            height: 30.0 + (key % 3) as f32 * 7.3,
            shade: 40,
            opacity: 1.0,
            kind: key % 4,
        }
    }
}

/// Draws what the kind of a row says, over the whole width.
struct Content {
    kind: u32,
    shade: u8,
    text: String,
    image: Image,
}

impl Widget for Content {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let Rect { x0, y0, x1, y1 } = cx.content;
        let color = Color::rgb(self.shade, 80, 160);
        let inner = Rect::new(x0 + 3.0, y0 + 2.5, x1 - 3.0, y1 - 2.5);
        let radius = Corners::all(4.0);
        if self.kind > 0 {
            out.push(PaintOp::Shadow {
                rect: inner,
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
            color,
        });
        out.push(PaintOp::StrokeRect {
            rect: inner,
            radius,
            width: 1.2,
            color: Color::BLACK,
        });
        if self.kind > 1 {
            out.push(PaintOp::Image {
                rect: Rect::new(x0 + 8.0, y0 + 5.0, x0 + 24.0, y0 + 21.0),
                radius,
                image: self.image.clone(),
                tint: None,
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
        let layout = TextLayout::new(&self.text, &TextStyle::default(), None);
        let start = Point {
            x: x0 + 11.0 + 2.0 * self.kind as f32,
            y: y0 + 3.0,
        };
        for run in layout.glyph_runs_at(start, Color::BLACK) {
            out.push(PaintOp::Glyphs(run.into()));
        }
    }
}

#[derive(Clone)]
struct Knobs {
    rows: RwSignal<Vec<Row>>,
    offset: RwSignal<f32>,
    beside: RwSignal<f32>,
}

impl Knobs {
    fn new(rows: u32) -> Knobs {
        Knobs {
            rows: RwSignal::new((0..rows).map(Row::new).collect()),
            offset: RwSignal::new(0.0),
            beside: RwSignal::new(5.0),
        }
    }
}

/// A scrolled column of rows above a bar with the width `beside`.
fn page(knobs: &Knobs, image: Image, pinned: bool) -> Element<Panel> {
    let Knobs {
        rows,
        offset,
        beside,
    } = knobs.clone();
    let list = for_each(
        move || rows.get(),
        |row| {
            (
                row.key,
                row.shade,
                row.height.to_bits(),
                row.opacity.to_bits(),
            )
        },
        move |row| {
            let text = format!(
                "row {} glyphs {}",
                row.key,
                char::from(b'A' + (row.key % 26) as u8)
            );
            let content = Content {
                kind: row.kind,
                shade: row.shade,
                text,
                image: image.clone(),
            };
            panel()
                .height(px(row.height))
                .shrink(0.0)
                .opacity(row.opacity)
                .overflow(Overflow::Clip)
                .corner_radius(3.0)
                .background(Color::rgb(220, 220, 230))
                .child(Element::new(content).height(px(row.height)))
        },
    );
    let mut column = panel().column().shrink(0.0);
    if pinned {
        column = column.pin_child(|| Some((0, 0.0)));
    }
    panel()
        .column()
        .child(
            panel()
                .column()
                .grow(1.0)
                .min_height(px(0.0))
                .overflow(Overflow::Scroll)
                .corner_radius(9.0)
                .scroll_offset(move || Point {
                    x: 0.0,
                    y: offset.get(),
                })
                .child(column.padding(px(19.0)).child(list.column())),
        )
        .child(
            panel()
                .height(px(6.0))
                .width(move || Length::px(beside.get()))
                .background(Color::BLACK),
        )
}

/// The app twice on two phones, of which only one keeps parts.
struct Phones {
    app: App,
    keeps: (Encoder, Java),
    plain: (Encoder, Java),
}

impl Phones {
    fn new(knobs: &Knobs, scale: f32, limit: usize, pinned: bool) -> Phones {
        TextSystem::bundled_only().install();
        let image = Image::from_premultiplied_rgba(2, 1, vec![90; 8]).expect("a whole image");
        let config = AppConfig {
            viewport: Size::new(SIZE.0 as f32 / scale, SIZE.1 as f32 / scale),
            scale,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        };
        let built = knobs.clone();
        let mut app = App::new(config, move || page(&built, image, pinned));
        app.mark_pieces();
        let phone = || {
            let mut encoder = Encoder::new();
            encoder.atlas = Atlas::new(limit);
            (encoder, Java::default())
        };
        Phones {
            app,
            keeps: phone(),
            plain: phone(),
        }
    }

    /// Runs a frame and compares both pictures. Returns how many parts the one
    /// that keeps them brought and drew.
    fn frame(&mut self) -> (usize, usize) {
        let frame = self.app.frame();
        let plain = without_pieces(frame.list);
        let plain = FrameOutput {
            list: &plain,
            ..frame
        };
        let mut shapes = [(&mut self.keeps, &frame), (&mut self.plain, &plain)].map(
            |((encoder, java), frame)| {
                encoder.encode(frame, None, SIZE);
                java.draw(encoder)
            },
        );
        assert_eq!(self.keeps.0.skipped(), self.plain.0.skipped());
        let [keeps, plain] = &mut shapes;
        for shape in plain {
            match keeps.iter().position(|kept| same(kept, shape)) {
                Some(place) => drop(keeps.swap_remove(place)),
                None => assert!(shape.sliver, "missing with parts: {shape:?}"),
            }
        }
        let more = keeps.iter().find(|shape| !shape.sliver);
        assert!(more.is_none(), "only with parts: {more:?}");
        (self.keeps.1.kept, self.keeps.1.placed)
    }
}

const LIMIT: usize = 1 << 20;

#[test]
fn a_part_reaches_java_once_and_a_scroll_only_places_it() {
    let knobs = Knobs::new(20);
    let mut phones = Phones::new(&knobs, 2.0, LIMIT, false);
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
fn a_drag_that_stops_and_goes_brings_no_row_again() {
    let knobs = Knobs::new(40);
    let mut phones = Phones::new(&knobs, 2.0, LIMIT, false);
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
    let mut phones = Phones::new(&knobs, 2.0, LIMIT, false);
    phones.frame();
    knobs.beside.set(6.0);
    let kept = phones.frame().0;
    phones.keeps.0.forget();
    phones.keeps.1 = Java::default();
    knobs.beside.set(7.0);
    assert_eq!(phones.frame().0, kept);
}

#[derive(Clone, Debug)]
enum Change {
    Scroll(f32),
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
        4 => (1.0f32..60.0).prop_map(Beside),
        1 => row.clone().prop_map(Rotate),
        1 => row.clone().prop_map(Remove),
        1 => (row.clone(), 100u32..160).prop_map(|(at, key)| Insert(at, key)),
        1 => (row.clone(), 20.0f32..50.0).prop_map(|(at, to)| Height(at, to)),
        1 => (row.clone(), any::<u8>()).prop_map(|(at, to)| Shade(at, to)),
        1 => (row, prop::sample::select(vec![0.5f32, 1.0])).prop_map(|(at, to)| Opacity(at, to)),
    ]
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
        scale in prop::sample::select(vec![1.0f32, 1.5, 2.0, 2.625]),
        limit in prop::sample::select(vec![1usize << 16, 1 << 17, LIMIT]),
        pinned in any::<bool>(),
        steps in prop::collection::vec(change(), 1..40),
    ) {
        let knobs = Knobs::new(14);
        let mut phones = Phones::new(&knobs, scale, limit, pinned);
        phones.frame();
        for step in &steps {
            apply(&knobs, step);
            phones.frame();
        }
    }
}

#[test]
fn a_part_whose_edge_meets_the_end_of_the_layout_reaches_the_end_of_the_surface() {
    let knobs = Knobs::new(14);
    let mut phones = Phones::new(&knobs, 2.625, LIMIT, false);
    phones.frame();
    for change in [
        Change::Height(1, 20.634_243),
        Change::Scroll(1.979_989_2),
        Change::Scroll(-2.348_854_5),
    ] {
        apply(&knobs, &change);
        phones.frame();
    }
}
