//! A frame must not allocate to draw groups, once their layers exist, nor to
//! draw a list without any, nor to draw a clip whose edge falls inside a
//! pixel once its boundary buffer exists, nor to draw a glow that did not
//! change. Path frames must keep reusing the buffer they rasterize into, and a
//! part of a path that stays the same must draw without any allocation.
//!
//! This file is its own test binary so that its counting allocator sees no
//! other test's allocations while it measures.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use smudge_core::app::FrameOutput;
use smudge_core::brush::Gradient;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_cpu::CpuRenderer;

/// How many allocations have been made.
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

/// A wrapper around the system allocator that counts allocations.
struct Counting;

// SAFETY: forwarding to the system allocator with an atomic counter update,
// which is thread-safe and keeps the allocator contract.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller of this allocator hook guarantees a valid layout,
        // and the system allocator upholds the pointer contract for it.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` came from `alloc` above with the same layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A square of `color` at `x`, `y`.
fn square(x: f32, y: f32, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect: Rect::new(x, y, x + 20.0, y + 20.0),
        radius: Corners::all(3.0),
        brush: color.into(),
    }
}

/// A full-bleed rectangle of `color` over the frame's surface.
fn bleed(color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 40.0, 51.2),
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

/// Renders `list` twice through two damage rectangles at `scale`, and
/// returns how many allocations the second frame made.
fn second_frame_allocations(list: &DisplayList, scale: f32) -> usize {
    warm_frame_allocations(list, scale, 1)[0]
}

/// Renders `list` through two damage rectangles at `scale`, once to warm up
/// and then `frames` times, and returns how many allocations each of those
/// frames made.
fn warm_frame_allocations(list: &DisplayList, scale: f32, frames: usize) -> Vec<usize> {
    let mut renderer = CpuRenderer::new(64, 64);
    let damage = [
        PixelRect {
            x: 0,
            y: 0,
            width: 64,
            height: 30,
        },
        PixelRect {
            x: 0,
            y: 30,
            width: 64,
            height: 34,
        },
    ];
    let frame = FrameOutput {
        externals: &ExternalTable::default(),
        list,
        damage: &damage,
        full: false,
        clear_color: Color::WHITE,
        scale,
    };
    renderer.render(&frame);
    let mut counts = vec![0; frames];
    for count in &mut counts {
        let before = ALLOCATIONS.load(Ordering::Relaxed);
        renderer.render(&frame);
        *count = ALLOCATIONS.load(Ordering::Relaxed) - before;
    }
    counts
}

#[test]
fn frames_with_and_without_groups_allocate_nothing_once_warm() {
    let mut plain = DisplayList::new();
    plain.push_op(square(4.0, 4.0, Color::rgb(200, 40, 40)));
    plain.push_op(square(14.0, 24.0, Color::rgb(40, 40, 200)));
    plain.finish();
    assert_eq!(
        second_frame_allocations(&plain, 1.0),
        0,
        "a list without groups"
    );

    let mut grouped = DisplayList::new();
    grouped.push_op(square(4.0, 4.0, Color::rgb(200, 40, 40)));
    grouped.push_group(0.5);
    grouped.push_op(square(14.0, 24.0, Color::rgb(40, 40, 200)));
    grouped.push_group(0.5);
    grouped.push_op(square(30.0, 30.0, Color::rgb(40, 200, 40)));
    grouped.pop_group();
    grouped.pop_group();
    grouped.finish();
    assert_eq!(
        second_frame_allocations(&grouped, 1.0),
        0,
        "a list with nested groups"
    );

    let mut fractional = DisplayList::new();
    fractional.push_clip(Rect::new(0.0, 0.0, 40.0, 2.0));
    fractional.push_op(bleed(Color::rgb(200, 40, 40)));
    fractional.pop_clip();
    fractional.finish();
    assert_eq!(
        second_frame_allocations(&fractional, 1.25),
        0,
        "a clip whose edge falls inside a pixel"
    );

    let line = |at: f32| {
        Path::polyline([
            Point { x: at, y: at },
            Point { x: 30.0, y: 20.0 },
            Point { x: 60.0, y: at },
        ])
    };
    let shine = Gradient::linear(Point::default(), Point { x: 60.0, y: 0.0 })
        .with_stop(0.0, Color::BLACK)
        .with_stop(1.0, Color::WHITE);
    let mut glows = DisplayList::new();
    for stroke in [Stroke::new(3.0, Color::BLACK), Stroke::new(3.0, shine)] {
        let glow = PathPaint::stroked(line(10.0), stroke.with_blur(8.0));
        glows.push_op(PaintOp::Path(Arc::new(glow)));
    }
    glows.finish();
    assert_eq!(
        second_frame_allocations(&glows, 1.0),
        0,
        "glows that stay the same"
    );

    let mut path = DisplayList::new();
    path.push_op(PaintOp::Path(Arc::new(PathPaint::filled(
        Path::polygon([
            Point { x: 2.0, y: 2.0 },
            Point { x: 60.0, y: 20.0 },
            Point { x: 10.0, y: 60.0 },
        ]),
        Color::BLACK,
    ))));
    path.finish();
    let counts = warm_frame_allocations(&path, 1.0, 100);
    assert!(
        counts.iter().all(|count| *count == counts[0]),
        "a repeated path never replaces its buffer, {counts:?}"
    );

    let line = Path::polyline((0..60).map(|at| Point {
        x: at as f32 * 2.0,
        y: 30.0 + (at * 17 % 80) as f32,
    }));
    let mut plot = DisplayList::new();
    let stroke = Stroke::new(2.0, Color::BLACK);
    plot.push_op(PaintOp::Path(Arc::new(PathPaint::stroked(line, stroke))));
    plot.finish();
    let mut renderer = CpuRenderer::new(128, 128);
    let mut draw = |x| {
        renderer.render(&FrameOutput {
            externals: &ExternalTable::default(),
            list: &plot,
            damage: &[PixelRect {
                x,
                y: 0,
                width: 3,
                height: 128,
            }],
            full: false,
            clear_color: Color::WHITE,
            scale: 1.0,
        });
    };
    (0..2).for_each(&mut draw);
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    (2..120).for_each(&mut draw);
    let after = ALLOCATIONS.load(Ordering::Relaxed);
    assert_eq!(after - before, 0, "parts of a line that stays the same");
}
