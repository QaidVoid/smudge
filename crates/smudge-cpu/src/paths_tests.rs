use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::brush::Gradient;
use smudge_core::geometry::{Color, PixelRect, Point};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::path::{Path, PathPaint, Stroke};

use super::{MOST_PATHS, PathKey, PathScratch, Source, WINDOW};
use crate::CpuRenderer;

const SIDE: u32 = 160;

fn rect(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

fn zigzag(seed: u32) -> Path {
    Path::polyline((0..40).map(|at: u32| Point {
        x: at as f32 * 3.7 + 2.3,
        y: (at * 37 + seed * 11) as f32 % 131.0 + 7.6,
    }))
}

fn key(seed: u32) -> PathKey {
    let stroke = Stroke::new(2.0, Color::BLACK);
    PathKey {
        paint: Arc::new(PathPaint::stroked(zigzag(seed), stroke)),
        parts: (false, true),
        bounds: rect(0, 0, SIDE, SIDE),
        origin: Point::default(),
        scale: 1.0,
    }
}

/// Draws a part of the path as a renderer does, with ink on the first `ink`
/// pixels, and returns whether kept pixels were drawn.
fn paint(paths: &mut PathScratch, key: &PathKey, area: PixelRect, ink: usize) -> bool {
    match paths.source(key, area) {
        Source::Kept(_) => true,
        Source::New(keeps) => {
            let pixels = paths.take(key.bounds.area() as usize * 4);
            pixels[..ink * 4].fill(255);
            keeps.is_some_and(|at| paths.keep(at, key.bounds.area()))
        }
    }
}

const PART: PixelRect = PixelRect {
    x: 10,
    y: 0,
    width: 5,
    height: 90,
};

#[test]
fn a_path_is_kept_from_the_second_time_that_a_part_of_it_is_drawn() {
    let mut paths = PathScratch::default();
    let line = key(1);
    assert!(!paint(&mut paths, &line, PART, 300));
    assert_eq!(paths.kept(), 0);
    assert!(paint(&mut paths, &key(1), PART, 300));
    assert!(paint(&mut paths, &line, line.bounds, 300));
    assert_eq!(paths.kept(), 1);
    let columns = |row| paths.row(0, row, 137, 145).iter().map(|(x, _)| *x);
    assert_eq!(
        columns(0).collect::<Vec<_>>(),
        (137..145).collect::<Vec<_>>()
    );
    assert_eq!(columns(1).collect::<Vec<_>>(), [137, 138, 139]);
    assert_eq!(columns(159).count(), 0);
}

#[test]
fn a_path_that_changes_or_is_drawn_whole_is_not_kept() {
    let mut paths = PathScratch::default();
    for frame in 0..100 {
        assert!(!paint(&mut paths, &key(frame), PART, 300));
        assert!(!paint(&mut paths, &key(500), key(500).bounds, 300));
        paths.settle();
        assert!(paths.kept.len() <= MOST_PATHS);
    }
    assert_eq!(paths.kept(), 0);
}

#[test]
fn a_path_that_no_paint_draws_any_more_goes() {
    let mut paths = PathScratch::default();
    let (shown, gone) = (key(1), key(2));
    for line in [&shown, &shown, &gone, &gone] {
        paint(&mut paths, line, PART, 300);
    }
    assert_eq!(paths.kept(), 2);
    for _ in 0..WINDOW * 2 {
        assert!(paint(&mut paths, &shown, PART, 300));
        paths.settle();
    }
    assert_eq!(paths.kept(), 1);
}

#[test]
fn kept_paths_take_no_more_memory_than_the_surface() {
    let mut paths = PathScratch::default();
    let (filled, line) = (key(1), key(2));
    let most = filled.bounds.area() as usize / 2;
    for _ in 0..3 {
        assert!(!paint(&mut paths, &filled, PART, most + 1));
    }
    assert!(!paint(&mut paths, &line, PART, most));
    assert!(paint(&mut paths, &line, PART, most));
    for _ in 0..3 {
        assert!(!paint(&mut paths, &key(3), PART, 1));
    }
}

#[test]
fn a_part_of_a_kept_path_has_the_pixels_of_a_full_repaint() {
    let gradient = Gradient::linear(Point::default(), Point { x: 90.0, y: 60.0 })
        .with_stop(0.0, Color::rgba(200, 30, 60, 160))
        .with_stop(1.0, Color::rgb(20, 90, 240));
    let stroke = Stroke::new(2.5, Color::rgba(10, 120, 40, 140));
    let paints = [
        PathPaint::stroked(zigzag(1), stroke.clone()),
        PathPaint::filled(zigzag(2), Color::rgba(90, 20, 160, 90)).with_stroke(stroke.clone()),
        PathPaint::filled(zigzag(3), gradient.clone()).with_stroke(stroke),
        PathPaint::stroked(zigzag(4), Stroke::new(3.0, gradient)),
    ];
    let areas = [
        rect(0, 0, 9, SIDE),
        rect(31, 0, 1, SIDE),
        rect(0, 77, SIDE, 2),
        rect(SIDE - 7, 40, 7, 60),
        rect(50, 50, 40, 40),
    ];
    for scale in [1.0, 1.25] {
        for start in [Point::default(), Point { x: -20.3, y: 14.7 }] {
            let mut list = DisplayList::new();
            list.push_offset(start);
            for paint in &paints {
                list.push_op(PaintOp::Path(Arc::new(paint.clone())));
            }
            list.pop_offset();
            list.finish();
            let render = |renderer: &mut CpuRenderer, damage: &[PixelRect], clear_color| {
                renderer.render(&FrameOutput {
                    externals: &ExternalTable::default(),
                    list: &list,
                    damage,
                    full: false,
                    clear_color,
                    scale,
                });
            };
            let whole = [rect(0, 0, SIDE, SIDE)];
            let mut full = CpuRenderer::new(SIDE, SIDE);
            render(&mut full, &whole, Color::WHITE);
            let mut parts = CpuRenderer::new(SIDE, SIDE);
            for _ in 0..3 {
                render(&mut parts, &whole, Color::WHITE);
                for area in areas {
                    render(&mut parts, &[area], Color::BLACK);
                    render(&mut parts, &[area], Color::WHITE);
                }
                assert!(
                    parts.pixels() == full.pixels(),
                    "at {start:?} times {scale}"
                );
            }
        }
    }
}
