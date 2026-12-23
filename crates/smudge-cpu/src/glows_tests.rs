use smudge_core::brush::Gradient;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::image::Image;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};

use super::{Glows, LIMIT};
use crate::draw::{skia_paint, skia_path, skia_stroke};

/// How many pixels of the exact drawing one physical pixel has.
const EXACT: usize = 3;

fn glow(path: Path, width: f32, deviation: f32) -> PathPaint {
    let stroke = Stroke::new(width, Color::BLACK)
        .with_join(LineJoin::Round)
        .with_cap(LineCap::Round)
        .with_blur(2.0 * deviation);
    PathPaint::stroked(path, stroke)
}

/// A surface around everything that these tests draw.
const SURFACE: Rect = Rect::new(-2000.0, -2000.0, 2000.0, 2000.0);

/// Samples a mask between its pixels.
fn sample((rect, image): &(Rect, Image), x: f32, y: f32) -> f32 {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let place = |at: f32, from: f32, to: f32, pixels: usize| {
        let at = (at - from) / (to - from) * pixels as f32 - 0.5;
        let first = at.floor();
        let clamped = |at: f32| at.clamp(0.0, (pixels - 1) as f32) as usize;
        (clamped(first), clamped(first + 1.0), at - first)
    };
    if x < rect.x0 || x >= rect.x1 || y < rect.y0 || y >= rect.y1 {
        return 0.0;
    }
    let (left, right, across) = place(x, rect.x0, rect.x1, width);
    let (above, below, down) = place(y, rect.y0, rect.y1, height);
    let pixel = |x: usize, y: usize| f32::from(image.pixels()[(y * width + x) * 4 + 3]);
    let row = |y| pixel(left, y) * (1.0 - across) + pixel(right, y) * across;
    row(above) * (1.0 - down) + row(below) * down
}

/// Draws a stroke with many pixels and blurs it without a shortcut. Returns the
/// levels of a square of `side` physical pixels.
fn exact(paint: &PathPaint, side: usize, scale: f32) -> Vec<f32> {
    let fine = side * EXACT;
    let stroke = paint.stroke.as_ref().expect("a stroke");
    let mut line = tiny_skia::Pixmap::new(fine as u32, fine as u32).expect("a small picture");
    let scale = scale * EXACT as f32;
    line.stroke_path(
        &skia_path(&paint.path).expect("a path"),
        &skia_paint(Color::BLACK),
        &skia_stroke(stroke, &paint.path),
        tiny_skia::Transform::from_scale(scale, scale),
        None,
    );
    let deviation = stroke.deviation().expect("a blur") * scale;
    let weights: Vec<f32> = (0..=(4.0 * deviation) as i32)
        .map(|at| (-0.5 * (at as f32 / deviation).powi(2)).exp())
        .collect();
    let all = 2.0 * weights.iter().sum::<f32>() - weights[0];
    let pass = |pixels: &[f32]| -> Vec<f32> {
        let sum = |x: usize, y: usize| {
            let from = x as i32 + 1 - weights.len() as i32;
            let reached = from.max(0)..(x + weights.len()).min(fine) as i32;
            let part = |at: i32| {
                pixels[at as usize * fine + y] * weights[(at - x as i32).unsigned_abs() as usize]
            };
            reached.map(part).sum::<f32>() / all
        };
        (0..fine * fine)
            .map(|at| sum(at % fine, at / fine))
            .collect()
    };
    let pixels: Vec<f32> = line
        .pixels()
        .iter()
        .map(|pixel| f32::from(pixel.alpha()))
        .collect();
    let blurred = pass(&pass(&pixels));
    let pixel = |x: usize, y: usize| {
        let block = (0..EXACT * EXACT).map(|at| (x * EXACT + at % EXACT, y * EXACT + at / EXACT));
        block.map(|(x, y)| blurred[y * fine + x]).sum::<f32>() / (EXACT * EXACT) as f32
    };
    (0..side * side)
        .map(|at| pixel(at % side, at / side))
        .collect()
}

#[test]
fn a_stretched_mask_is_the_blurred_stroke() {
    let point = |x, y| Point { x, y };
    let line = Path::line(point(30.3, 40.0), point(70.0, 40.0));
    let corner = Path::polyline([point(25.0, 70.0), point(45.0, 25.0), point(72.0, 66.0)]);
    let curve = Path::new().move_to(point(30.0, 60.0)).cubic_to(
        point(40.0, 10.0),
        point(60.0, 90.0),
        point(70.0, 40.0),
    );
    for (name, path, scale) in [
        ("line", line, 1.0),
        ("corner", corner, 1.5),
        ("curve", curve, 1.0),
    ] {
        for (width, deviation, limit) in [
            (0.5, 4.5, 4.0),
            (3.0, 1.0, 12.0),
            (3.0, 4.0, 4.0),
            (12.0, 2.3, 4.0),
        ] {
            let paint = glow(path.clone(), width, deviation);
            let found = Glows::default()
                .draw(&paint, scale, SURFACE)
                .expect("a glow");
            let side = (100.0 * scale) as usize;
            let exact = exact(&paint, side, scale);
            let apart = exact.iter().enumerate().map(|(at, exact)| {
                let place = |at: usize| (at as f32 + 0.5) / scale;
                (sample(&found, place(at % side), place(at / side)) - exact).abs()
            });
            let most = apart.fold(0.0, f32::max);
            assert!(
                most <= limit,
                "{name} of {width} blurred by {deviation} at {scale} is {most} off"
            );
        }
    }
}

#[test]
fn a_glow_that_moves_or_changes_its_color_keeps_its_mask() {
    let path = |by: f32| {
        let point = |x, y| Point {
            x: x + by,
            y: y + by,
        };
        Path::polyline([point(1.1, 2.2), point(40.7, 9.3), point(80.0, 5.0)])
    };
    let mut glows = Glows::default();
    let (rect, image) = glows
        .draw(&glow(path(0.0), 3.0, 4.0), 2.0, SURFACE)
        .expect("a glow");
    let mut other = glow(path(1000.3), 3.0, 4.0);
    other.stroke.as_mut().expect("a stroke").brush = Color::WHITE.into();
    let (moved, same) = glows.draw(&other, 2.0, SURFACE).expect("a glow");
    assert_eq!(same.id(), image.id());
    assert!((moved.x0 - rect.x0 - 1000.3).abs() < 1e-3);
    for changed in [glow(path(0.0), 3.1, 4.0), glow(path(0.0), 3.0, 4.1)] {
        let (_, other) = glows.draw(&changed, 2.0, SURFACE).expect("a glow");
        assert_ne!(other.id(), image.id());
    }
}

#[test]
fn a_line_that_grows_lets_its_old_masks_go() {
    let mut glows = Glows::default();
    let still = glow(Path::circle(Point { x: 50.0, y: 50.0 }, 40.0), 3.0, 4.0);
    let kept = glows.draw(&still, 1.0, SURFACE).expect("a glow").1.id();
    for step in 0..300 {
        glows.begin();
        assert_eq!(
            glows.draw(&still, 1.0, SURFACE).expect("a glow").1.id(),
            kept
        );
        let end = Point {
            x: 300.0 + step as f32,
            y: 200.0,
        };
        let line = glow(Path::line(Point::default(), end), 3.0, 4.0);
        let largest = glows
            .draw(&line, 1.0, SURFACE)
            .expect("a glow")
            .1
            .pixels()
            .len();
        assert!(glows.bytes <= LIMIT + 2 * largest, "{} bytes", glows.bytes);
    }
}

#[test]
fn a_huge_path_has_a_mask_only_around_the_surface() {
    let at = |x: f32, y: f32| Point { x, y };
    let paint = glow(Path::line(at(0.0, 20.0), at(900_000.0, 20.0)), 20.0, 1.0);
    let mut glows = Glows::default();
    let mut seen = |left: f32| {
        let surface = Rect::new(left, 0.0, left + 400.0, 300.0);
        let glow = glows.draw(&paint, 1.0, surface).expect("a glow");
        assert!(glow.0.x0 <= left && glow.0.x1 >= left + 400.0);
        assert!(glow.1.width() <= 2048);
        let across = |y: f32| sample(&glow, left + 200.0, y).round();
        let levels = [across(9.0), across(11.0), across(20.0), across(31.0)];
        (levels, glow.1.id())
    };
    let (levels, first) = seen(5000.0);
    let near = glow(Path::line(at(-90.0, 20.0), at(90.0, 20.0)), 20.0, 1.0);
    let near = Glows::default().draw(&near, 1.0, SURFACE).expect("a glow");
    for (y, level) in [9.0, 11.0, 20.0, 31.0].into_iter().zip(levels) {
        let expected = sample(&near, 0.0, y);
        assert!(
            (level - expected).abs() <= 4.0,
            "{level} at {y}, not {expected}"
        );
    }
    assert_eq!(seen(5001.0).1, first, "a small scroll keeps the mask");
    assert_ne!(seen(9000.0).1, first);
}

#[test]
fn a_path_with_a_change_that_its_mask_shows_gets_another_one() {
    let line = |middle: f32| {
        let at = |x: f32, y: f32| Point { x, y };
        glow(
            Path::polyline([at(0.0, 0.0), at(0.25, middle), at(0.5, 0.0)]),
            0.005,
            0.001,
        )
    };
    let mut glows = Glows::default();
    let mut id = |middle| {
        let glow = glows.draw(&line(middle), 512.0, SURFACE).expect("a glow");
        glow.1.id()
    };
    assert_ne!(id(0.0), id(0.0018));
}

#[test]
fn the_points_of_the_paths_count_for_what_is_kept() {
    let mut glows = Glows::default();
    for turn in 0..40 {
        glows.begin();
        let at = |step: usize| Point {
            x: (step % 7) as f32,
            y: (step % 5) as f32 + turn as f32 / 8.0,
        };
        let paint = glow(Path::polyline((0..100_000).map(at)), 1.0, 4.0);
        glows.draw(&paint, 1.0, SURFACE).expect("a glow");
    }
    let keys: usize = glows.masks.keys().map(|key| 4 * key.len()).sum();
    assert!(keys <= 2 * LIMIT, "{keys} bytes of points");
}

#[test]
fn a_mask_that_somebody_holds_is_not_made_again() {
    let mut glows = Glows::default();
    let large = |turn: usize| {
        let radius = 400.0 + turn as f32;
        glow(Path::circle(Point::default(), radius), 3.0, 1.0)
    };
    let (_, held) = glows.draw(&large(0), 1.0, SURFACE).expect("a glow");
    for turn in 1..6 {
        glows.begin();
        glows.draw(&large(turn), 1.0, SURFACE).expect("a glow");
    }
    let (_, again) = glows.draw(&large(0), 1.0, SURFACE).expect("a glow");
    assert_eq!(again.id(), held.id());
}

#[test]
fn a_gradient_colors_the_mask_and_moves_with_its_path() {
    let glow = |by: f32, end: Color| {
        let at = |x: f32| Point { x: x + by, y: 20.0 };
        let gradient = Gradient::linear(at(10.0), at(90.0))
            .with_stop(0.0, Color::rgb(255, 0, 0))
            .with_stop(1.0, end);
        let stroke = Stroke::new(8.0, gradient).with_blur(8.0);
        PathPaint::stroked(Path::line(at(10.0), at(90.0)), stroke)
    };
    let mut glows = Glows::default();
    let blue = Color::rgb(0, 0, 255);
    let (rect, image) = glows.draw(&glow(0.0, blue), 1.0, SURFACE).expect("a glow");
    let middle = image.height() / 2 * image.width();
    let pixel = |across: f32| {
        let x = ((across - rect.x0) / rect.width() * image.width() as f32) as u32;
        let at = (middle + x) as usize * 4;
        [0, 1, 2, 3].map(|channel| image.pixels()[at + channel])
    };
    let ([red, _, none, alpha], [low, _, high, _]) = (pixel(14.0), pixel(86.0));
    assert!(red > 100 && none < 20 && alpha.abs_diff(red + none) <= 2);
    assert!(high > 100 && low < 20);
    let (_, moved) = glows.draw(&glow(7.0, blue), 1.0, SURFACE).expect("a glow");
    assert_eq!(moved.id(), image.id());
    let mut longer = glow(0.0, blue);
    let gradient = Gradient::linear(Point { x: 10.0, y: 20.0 }, Point { x: 90.001, y: 20.0 });
    let gradient = gradient.with_stop(0.0, Color::rgb(255, 0, 0));
    longer.stroke.as_mut().expect("a stroke").brush = gradient.with_stop(1.0, blue).into();
    for changed in [glow(0.0, Color::BLACK), longer] {
        let (_, other) = glows.draw(&changed, 1.0, SURFACE).expect("a glow");
        assert_ne!(other.id(), image.id());
    }
}
