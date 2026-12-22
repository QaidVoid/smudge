//! A frame must not allocate to encode a scene that the encoder has seen.
//!
//! The encoder is private to its crate, which is empty on the host, so this
//! file compiles the module itself.
#![cfg(unix)]

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::style::Edges;
use smudge_test::allocations::{CountingAllocator, allocations};

#[allow(dead_code, reason = "The encoder does not use the table of methods.")]
#[path = "../src/wire.rs"]
mod wire;

#[allow(dead_code, reason = "The host reads what the encoder wrote.")]
#[path = "../src/encode.rs"]
mod encode;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Rows of every kind of shape, inside clips, offsets and groups, which
/// outgrow the memory the encoder starts with.
fn scene() -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..500 {
        let rect = Rect::new(2.0, 2.0, 90.0, 20.0);
        let color = Color::rgb(200, 40, 40);
        list.push_offset(Point {
            x: 0.0,
            y: (row % 40) as f32,
        });
        list.push_clip(rect);
        list.push_rounded_clip(rect, Corners::all(3.0));
        list.push_group(0.5);
        for radius in [0.0, 4.0] {
            list.push_op(PaintOp::FillRect {
                rect,
                radius: Corners::all(radius),
                color,
            });
        }
        list.push_op(PaintOp::StrokeSides {
            rect,
            radius: Corners::all(4.0),
            widths: Edges::all(1.5),
            color,
        });
        list.pop_group();
        list.pop_clip();
        list.pop_clip();
        list.pop_offset();
    }
    list.finish();
    list
}

#[test]
fn a_thousand_frames_of_a_known_scene_allocate_nothing() {
    let list = scene();
    let externals = ExternalTable::default();
    let frame = FrameOutput {
        list: &list,
        externals: &externals,
        damage: &[],
        full: true,
        clear_color: Color::WHITE,
        scale: 2.625,
    };
    let mut encoder = encode::Encoder::new();
    let first = encoder.memory();
    encoder.encode(&frame, Some(&frame), (300, 200));
    assert_ne!(encoder.memory(), first, "the scene outgrows the memory");
    let before = allocations();
    for _ in 0..1000 {
        encoder.encode(&frame, Some(&frame), (300, 200));
    }
    assert_eq!(allocations() - before, 0);
}
