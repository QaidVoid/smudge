//! A frame must not allocate to encode a scene that the encoder has seen, text
//! included.
//!
//! The encoder is private to its crate, which is empty on the host, so this
//! file compiles the module itself.
#![cfg(unix)]

use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::path::{Dash, Path, PathPaint, Stroke};
use smudge_core::style::Edges;
use smudge_test::allocations::{CountingAllocator, allocations};
use smudge_text::{TextLayout, TextStyle};

#[allow(dead_code, reason = "The encoder does not use the table of methods.")]
#[path = "../src/wire.rs"]
mod wire;

#[allow(dead_code, reason = "The host reads what the encoder wrote.")]
#[path = "../src/encode.rs"]
mod encode;

#[path = "../src/atlas.rs"]
mod atlas;

#[path = "../src/bitmaps.rs"]
mod bitmaps;

#[path = "../src/paths.rs"]
mod paths;

#[path = "../src/pictures.rs"]
mod pictures;

#[path = "../src/pieces.rs"]
mod pieces;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Rows of every operation, inside clips, offsets and groups, which outgrow the memory the encoder starts with.
fn scene() -> DisplayList {
    let mut list = DisplayList::new();
    let image = Image::from_premultiplied_rgba(2, 1, vec![90; 8]).expect("a whole image");
    let stroke = Stroke::new(2.0, Color::BLACK).with_dash(Dash::new([3.0, 1.0]));
    let circle = Path::circle(Point { x: 20.0, y: 10.0 }, 8.0);
    let path = Arc::new(PathPaint::filled(circle, Color::WHITE).with_stroke(stroke));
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
        list.push_op(PaintOp::Shadow {
            rect,
            radius: 4.0,
            blur: 6.0,
            color,
        });
        for tint in [None, Some(color)] {
            list.push_op(PaintOp::Image {
                rect,
                radius: Corners::all(4.0),
                image: image.clone(),
                tint,
            });
        }
        list.push_op(PaintOp::Path(path.clone()));
        list.pop_clip();
        list.pop_clip();
        list.pop_offset();
    }
    let layout = TextLayout::new("Hello, 123", &TextStyle::default(), None);
    for run in layout.glyph_runs_at(Point { x: 5.3, y: 40.0 }, Color::BLACK) {
        list.push_op(PaintOp::Glyphs(run.into()));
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
    assert!(encoder.bitmap(3).is_some(), "the text has a strip");
    assert_ne!(encoder.memory(), first, "the scene outgrows the memory");
    let before = allocations();
    for _ in 0..1000 {
        encoder.encode(&frame, Some(&frame), (300, 200));
    }
    assert_eq!(allocations() - before, 0);
}
