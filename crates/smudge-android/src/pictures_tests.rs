use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayList, External, ExternalTable, PaintOp};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_cpu::CpuRenderer;

use super::Pictures;
use crate::encode::Encoder;
use crate::wire;

/// Java's side: the bytes of the bitmaps under their numbers.
#[derive(Default)]
struct Java {
    bitmaps: HashMap<i32, (usize, usize, Vec<u8>)>,
    /// How many bitmaps it made.
    made: usize,
}

fn copy<T: Copy>(cells: &[Cell<T>]) -> Vec<T> {
    cells.iter().map(Cell::get).collect()
}

impl Java {
    /// Takes the picture over and returns its commands and floats.
    fn fetch(&mut self, encoder: &mut Encoder) -> (Vec<i32>, Vec<f32>) {
        let ints = copy(encoder.ints());
        let split = ints[wire::BITMAPS] as usize;
        let mut records = &ints[split..ints[wire::INTS] as usize];
        while let [change, number, rest @ ..] = records {
            records = rest;
            if *change == wire::BITMAP {
                let (data, len) = encoder.bitmap(*number).expect("a new bitmap").memory();
                assert!(!data.is_null());
                let depth = if rest[2] == 0 { 1 } else { 4 };
                assert_eq!(len, (rest[0] * rest[1]) as usize * depth);
                let bytes = bytes(encoder, *number);
                let size = (rest[0] as usize, rest[1] as usize);
                self.bitmaps.insert(*number, (size.0, size.1, bytes));
                self.made += 1;
                records = &rest[3..];
            } else {
                assert_eq!(*change, wire::FREE, "no picture here has another change");
                self.bitmaps.remove(number);
            }
        }
        let floats = copy(&encoder.floats()[..ints[wire::FLOATS] as usize]);
        (ints[wire::HEADER..split].to_vec(), floats)
    }

    fn bytes(&self) -> usize {
        self.bitmaps.values().map(|(_, _, bytes)| bytes.len()).sum()
    }
}

fn bytes(encoder: &Encoder, number: i32) -> Vec<u8> {
    match encoder.bitmap(number).expect("a new bitmap") {
        crate::bitmaps::Pixels::Own(pixels) => pixels.iter().map(std::cell::Cell::get).collect(),
        crate::bitmaps::Pixels::Image(image) => image.pixels().to_vec(),
    }
}

const WHOLE: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: 200,
    height: 160,
};

fn frame<'a>(list: &'a DisplayList, externals: &'a ExternalTable, scale: f32) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals,
        damage: &[WHOLE],
        full: true,
        clear_color: Color::rgba(0, 0, 0, 0),
        scale,
    }
}

fn encode(encoder: &mut Encoder, ops: impl IntoIterator<Item = PaintOp>) {
    let mut list = DisplayList::new();
    ops.into_iter().for_each(|op| list.push_op(op));
    list.finish();
    encoder.encode(
        &frame(&list, &ExternalTable::default(), 1.0),
        None,
        (200, 160),
    );
}

fn gradient(width: u32, height: u32) -> Image {
    let pixels = (0..width * height).flat_map(|at| [at as u8, 0, 40, (at / 3) as u8]);
    Image::from_premultiplied_rgba(width, height, pixels.collect()).expect("a whole image")
}

fn shown(image: &Image, tint: Option<Color>) -> PaintOp {
    PaintOp::Image {
        rect: Rect::new(10.0, 10.0, 50.0, 40.0),
        radius: Corners::all(4.0),
        image: image.clone(),
        tint,
    }
}

fn shadow(rect: Rect, radius: f32, blur: f32) -> PaintOp {
    PaintOp::Shadow {
        rect,
        radius,
        blur,
        color: Color::BLACK,
    }
}

/// Draws the parts of a stretched bitmap, smooth and without soft edges.
fn stretch(java: &Java, ints: &[i32], floats: &[f32]) -> Vec<u8> {
    let [command, number, _, count] = ints else {
        panic!("one command stretches a shadow: {ints:?}");
    };
    assert_eq!(*command, wire::STRETCH);
    let (width, height, mask) = &java.bitmaps[number];
    let pixel = |x: usize, y: usize| f32::from(mask[y.min(height - 1) * width + x.min(width - 1)]);
    let mut target = vec![0; 200 * 160];
    let (parts, sources) = floats.split_at(*count as usize * 8);
    for (part, source) in parts.chunks(8).zip(sources.chunks(8)) {
        let inside = |at: usize, from: f32, to: f32| {
            let center = at as f32 + 0.5;
            (center >= from && center < to).then_some((center - from) / (to - from))
        };
        for y in 0..160 {
            for x in 0..200 {
                let across = inside(x, part[0], part[6]);
                let Some((across, down)) = across.zip(inside(y, part[1], part[7])) else {
                    continue;
                };
                let u = (source[0] + (source[6] - source[0]) * across - 0.5).max(0.0);
                let v = (source[1] + (source[7] - source[1]) * down - 0.5).max(0.0);
                let (column, row) = (u as usize, v as usize);
                let line =
                    |y| pixel(column, y) * (1.0 - u.fract()) + pixel(column + 1, y) * u.fract();
                let value = line(row) * (1.0 - v.fract()) + line(row + 1) * v.fract();
                target[y * 200 + x] = value.round() as u8;
            }
        }
    }
    target
}

#[test]
fn a_shadow_has_the_pixels_of_the_cpu_renderer() {
    let cases = [
        (Rect::new(40.3, 30.7, 150.2, 120.4), 9.0, 12.0),
        (Rect::new(40.0, 30.0, 150.0, 120.0), 0.0, 2.0),
        (Rect::new(60.0, 60.0, 70.5, 130.0), 5.0, 24.0),
        (Rect::new(-20.0, 90.2, 40.0, 158.0), 30.0, 7.5),
        (Rect::new(80.1, 70.1, 83.3, 72.2), 1.0, 5.0),
        (Rect::new(40.3, 30.7, 90.2, 80.4), 24.9, 0.8),
        (Rect::new(-400.0, 0.0, 600.0, 1000.0), 500.0, 0.1),
        (Rect::new(-90.4, 20.3, 709.6, 820.3), 400.0, 2.0),
    ];
    for scale in [1.0, 1.25] {
        for (rect, radius, blur) in cases {
            let mut list = DisplayList::new();
            list.push_op(shadow(rect, radius, blur));
            list.finish();
            let externals = ExternalTable::default();
            let frame = frame(&list, &externals, scale);
            let mut encoder = Encoder::new();
            encoder.encode(&frame, None, (200, 160));
            let mut java = Java::default();
            let (ints, floats) = java.fetch(&mut encoder);
            let found = stretch(&java, &ints, &floats);
            let mut renderer = CpuRenderer::new(200, 160);
            renderer.render(&frame);
            let wanted = renderer.pixels().iter().skip(3).step_by(4);
            let apart = found.iter().zip(wanted).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(apart <= Some(3), "{apart:?} for {rect:?}, {radius}, {blur}");
        }
    }
}

#[test]
fn an_inner_shadow_has_the_pixels_of_the_cpu_renderer_from_a_small_bitmap() {
    let corners = Corners {
        top_left: 14.0,
        top_right: 3.0,
        bottom_right: 22.0,
        bottom_left: 0.0,
    };
    let cases = [
        (
            Rect::new(20.3, 10.7, 180.2, 140.4),
            Corners::all(9.0),
            (3.0, 4.0),
            1.0,
            12.0,
        ),
        (
            Rect::new(20.0, 10.0, 180.0, 140.0),
            corners,
            (0.0, 2.0),
            0.0,
            6.0,
        ),
        (
            Rect::new(20.5, 10.5, 180.5, 140.0),
            Corners::ZERO,
            (0.0, 1.0),
            0.0,
            0.0,
        ),
        (
            Rect::new(60.0, 60.0, 70.5, 130.0),
            Corners::all(5.0),
            (0.0, 0.0),
            2.0,
            24.0,
        ),
        (
            Rect::new(40.0, 30.0, 90.0, 80.0),
            Corners::all(4.0),
            (80.0, 0.0),
            0.0,
            4.0,
        ),
        (
            Rect::new(40.0, 30.0, 90.0, 80.0),
            Corners::all(4.0),
            (0.0, 0.0),
            -2.0,
            5.0,
        ),
        (
            Rect::new(-900.0, -900.0, 4000.0, 120.0),
            Corners::all(400.0),
            (0.0, 0.0),
            0.0,
            9.0,
        ),
    ];
    for scale in [1.0, 1.25] {
        for (rect, radius, (x, y), spread, blur) in cases {
            let mut list = DisplayList::new();
            list.push_op(PaintOp::InnerShadow {
                rect,
                radius,
                hole: Rect::new(
                    rect.x0 + x + spread,
                    rect.y0 + y + spread,
                    rect.x1 + x - spread,
                    rect.y1 + y - spread,
                ),
                hole_radius: (radius.top_left - spread).max(0.0),
                blur,
                color: Color::BLACK,
            });
            list.finish();
            let externals = ExternalTable::default();
            let frame = frame(&list, &externals, scale);
            let mut encoder = Encoder::new();
            encoder.encode(&frame, None, (200, 160));
            let mut java = Java::default();
            let (ints, floats) = java.fetch(&mut encoder);
            let found = stretch(&java, &ints, &floats);
            let mut renderer = CpuRenderer::new(200, 160);
            renderer.render(&frame);
            let wanted = renderer.pixels().iter().skip(3).step_by(4);
            assert!(wanted.clone().any(|alpha| *alpha > 0), "{rect:?} shows");
            let apart = found.iter().zip(wanted).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(apart <= Some(2), "{apart:?} for {rect:?}, {spread}, {blur}");
            if spread == 0.0 && blur == 0.0 {
                let (width, height, _) = java.bitmaps[&ints[1]];
                assert!(width * height < 100, "{width} by {height}");
            }
        }
    }
}

#[test]
fn a_glow_at_the_end_of_the_layout_has_the_pixels_of_the_cpu_renderer() {
    for scale in [1.0, 1.25, 2.625, 3.0] {
        let [right, bottom] = [200.0, 160.0].map(|side: f32| (side / scale).round());
        for past in [0.0, 4.0, 9.0] {
            let stroke = || Stroke::new(3.0, Color::BLACK).with_blur(6.0);
            let line = |x: f32, y: f32| {
                let points = [(-40.0, -9.0), (-20.0, -25.0), (0.0, 0.0)];
                let points = points.map(|(across, down)| Point {
                    x: x + across,
                    y: y + down,
                });
                PathPaint::stroked(Path::polyline(points), stroke())
            };
            let reach = line(0.0, 0.0).bounds();
            let glow = line(right + past - reach.x1, bottom + past - reach.y1);
            let mut list = DisplayList::new();
            list.push_op(PaintOp::Path(Arc::new(glow)));
            list.finish();
            let externals = ExternalTable::default();
            let frame = frame(&list, &externals, scale);
            let mut encoder = Encoder::new();
            encoder.encode(&frame, None, (200, 160));
            let mut java = Java::default();
            let (ints, floats) = java.fetch(&mut encoder);
            assert_eq!(ints[0], wire::IMAGE);
            let (width, height, _) = java.bitmaps[&ints[1]];
            let corners = |[x0, y0, x1, y1]: [f32; 4]| [x0, y0, x1, y0, x0, y1, x1, y1];
            let edges = [floats[0], floats[1], floats[2], floats[3]];
            let whole = [0.0, 0.0, width as f32, height as f32];
            let part = [corners(edges), corners(whole)].concat();
            let found = stretch(&java, &[wire::STRETCH, ints[1], ints[2], 1], &part);
            let mut renderer = CpuRenderer::new(200, 160);
            renderer.render(&frame);
            let wanted: Vec<u8> = renderer
                .pixels()
                .iter()
                .skip(3)
                .step_by(4)
                .copied()
                .collect();
            assert!(wanted.iter().any(|alpha| *alpha > 60));
            let apart = found.iter().zip(&wanted).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(
                apart <= Some(3),
                "{apart:?} at {scale}, {past} past the end"
            );
        }
    }
}

#[test]
fn images_and_shadows_stay_within_the_limit_and_every_picture_has_its_own() {
    let mut encoder = Encoder::new();
    encoder.pictures = Pictures::new(40_000);
    let images: Vec<Image> = (0..12).map(|_| gradient(50, 40)).collect();
    let mut java = Java::default();
    for step in 0..100_usize {
        let picked = [step % 12, step * 5 % 12, step * 7 % 12];
        let blur = 1.0 + (step % 30) as f32;
        let rect = Rect::new(60.0, 60.0, 60.0 + blur * 2.0, 90.0);
        let ops = picked.map(|at| shown(&images[at], None));
        encode(
            &mut encoder,
            ops.into_iter().chain([shadow(rect, 3.0, blur)]),
        );
        let (ints, _) = java.fetch(&mut encoder);
        for number in ints.chunks(4).map(|command| command[1]) {
            assert!(java.bitmaps.contains_key(&number), "picture {step}");
        }
        for (command, at) in ints.chunks(4).zip(picked) {
            assert_eq!(java.bitmaps[&command[1]].2, images[at].pixels());
        }
        assert!(java.bytes() <= 40_000, "{} after {step}", java.bytes());
    }
    assert!(java.made > 100, "the limit made images go and come back");
}

#[test]
fn a_picture_that_needs_more_than_the_limit_keeps_all_its_images() {
    let mut encoder = Encoder::new();
    encoder.pictures = Pictures::new(20_000);
    let images: Vec<Image> = (0..6).map(|_| gradient(50, 40)).collect();
    let mut java = Java::default();
    for _ in 0..3 {
        encode(&mut encoder, images.iter().map(|image| shown(image, None)));
        java.fetch(&mut encoder);
        assert_eq!((java.bitmaps.len(), java.made), (6, 6));
    }
    encode(&mut encoder, [shown(&images[3], None)]);
    java.fetch(&mut encoder);
    assert_eq!(
        java.bytes(),
        2 * 8000,
        "the rest goes with the next picture"
    );
}

#[test]
fn an_image_that_the_app_drops_is_freed() {
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let (kept, dropped) = (gradient(10, 10), gradient(20, 10));
    encode(&mut encoder, [shown(&kept, None), shown(&dropped, None)]);
    java.fetch(&mut encoder);
    encode(&mut encoder, []);
    java.fetch(&mut encoder);
    assert_eq!(java.bitmaps.len(), 2, "the app can show both again");
    drop(dropped);
    encode(&mut encoder, []);
    java.fetch(&mut encoder);
    assert_eq!(java.bytes(), 10 * 10 * 4);
}

#[test]
fn an_image_that_was_drawn_plain_and_tinted_is_freed_with_the_app_s_last_clone() {
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let image = gradient(10, 10);
    let tint = Some(Color::WHITE);
    encode(&mut encoder, [shown(&image, None), shown(&image, tint)]);
    java.fetch(&mut encoder);
    assert_eq!(java.bitmaps.len(), 2);
    encode(&mut encoder, []);
    java.fetch(&mut encoder);
    drop(image);
    encode(&mut encoder, []);
    java.fetch(&mut encoder);
    assert_eq!(java.bitmaps.len(), 0);
}

#[test]
fn a_long_scroll_keeps_a_few_times_what_shows() {
    let images: Vec<Image> = (0..60).map(|_| gradient(500, 400)).collect();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    for shows in images.windows(3) {
        encode(&mut encoder, shows.iter().map(|image| shown(image, None)));
        java.fetch(&mut encoder);
        assert!(java.bytes() <= 9 * 500 * 400 * 4, "{}", java.bytes());
    }
}

#[test]
fn images_that_scroll_keep_their_shaders() {
    let images: Vec<Image> = (0..12).map(|_| gradient(50, 40)).collect();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let mut shaders = HashMap::new();
    for step in 0..40_usize {
        let first = step % 20;
        let first = first.min(20 - first).min(8);
        let shows = images[first..first + 4].iter().enumerate();
        let ops = shows.map(|(row, image)| {
            let y = 30.0 * row as f32 - (step % 3) as f32;
            PaintOp::Image {
                rect: Rect::new(10.0, y, 40.0, y + 24.0),
                radius: Corners::ZERO,
                image: image.clone(),
                tint: None,
            }
        });
        encode(&mut encoder, ops.collect::<Vec<_>>());
        let (ints, _) = java.fetch(&mut encoder);
        for command in ints.chunks(4) {
            let before = shaders.insert(command[3], command[1]);
            assert!(before.is_none_or(|bitmap| bitmap == command[1]));
        }
    }
    assert_eq!(shaders.len(), 12, "one for each image");
}

#[test]
fn an_image_larger_than_any_bitmap_is_drawn_smaller() {
    let pixels = (0..9000 * 3).flat_map(|at| {
        if at % 9000 < 4500 {
            [255; 4]
        } else {
            [40, 0, 0, 60]
        }
    });
    let image = Image::from_premultiplied_rgba(9000, 3, pixels.collect()).expect("a whole image");
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let tint = Some(Color::WHITE);
    encode(&mut encoder, [shown(&image, None), shown(&image, tint)]);
    let (ints, _) = java.fetch(&mut encoder);
    let (width, height, colors) = &java.bitmaps[&ints[1]];
    assert_eq!((*width, *height, colors.len()), (4096, 1, 4096 * 4));
    assert_eq!(colors[..4], [255; 4]);
    assert_eq!(colors[4095 * 4..], [40, 0, 0, 60]);
    let (width, _, alpha) = &java.bitmaps[&ints[5]];
    assert_eq!((*width, alpha[0], alpha[4095]), (4096, 255, 60));
}

#[test]
fn a_tint_colors_the_alpha_of_an_image() {
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let image = gradient(10, 10);
    let tint = Color::rgba(1, 2, 3, 4);
    encode(
        &mut encoder,
        [shown(&image, Some(tint)), shown(&image, None)],
    );
    let (ints, floats) = java.fetch(&mut encoder);
    let (alpha, colors) = (ints[1], ints[5]);
    assert_eq!(ints[..4], [wire::IMAGE, alpha, 0x0401_0203, 0]);
    assert_eq!(ints[4..], [wire::IMAGE, colors, -1, 1]);
    assert_eq!(floats[..8], [10.0, 10.0, 50.0, 40.0, 4.0, 4.0, 4.0, 4.0]);
    let expected: Vec<u8> = image.pixels().iter().skip(3).step_by(4).copied().collect();
    assert_eq!(java.bitmaps[&alpha].2, expected);
    assert_eq!(java.bitmaps[&colors].2, image.pixels());
}

#[test]
fn content_from_elsewhere_shows_its_fallback() {
    let image = gradient(10, 10);
    let mut externals = ExternalTable::default();
    let with = externals.insert(Rc::new(External::new(1, 1, Some(image.clone()), None)));
    let without = externals.insert(Rc::new(External::new(2, 1, None, None)));
    let mut list = DisplayList::new();
    for id in [with, without] {
        list.push_op(PaintOp::External {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            radius: Corners::ZERO,
            id,
        });
    }
    list.finish();
    let mut encoder = Encoder::new();
    encoder.encode(&frame(&list, &externals, 1.0), None, (200, 160));
    let mut java = Java::default();
    let (ints, _) = java.fetch(&mut encoder);
    assert_eq!(ints, [wire::IMAGE, 0, -1, 0]);
    assert_eq!(java.bitmaps[&0].2, image.pixels());
    assert_eq!(encoder.skipped(), 0);
}
