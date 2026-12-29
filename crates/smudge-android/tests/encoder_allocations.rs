//! A frame must not allocate to encode a scene that the encoder has seen, text
//! included.
//!
//! The encoder is private to its crate, which is empty on the host, so this
//! file compiles the module itself.
#![cfg(unix)]

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayList, External, ExternalTable, PaintOp};
use smudge_core::path::{Dash, Path, PathPaint, Stroke};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, Overflow, px};
use smudge_core::widget::panel;
use smudge_test::allocations::{CountingAllocator, allocations};
use smudge_test::drawn::glyph_ops;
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

#[path = "../src/covers.rs"]
mod covers;

#[path = "../src/paths.rs"]
mod paths;

#[path = "../src/pictures.rs"]
mod pictures;

#[path = "../src/pieces.rs"]
mod pieces;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// A view that hides, and over it rows of every operation, inside clips, offsets and groups, which outgrow the memory the encoder starts with.
fn scene(view: PaintOp) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(view);
    let image = Image::from_premultiplied_rgba(2, 1, vec![90; 8]).expect("a whole image");
    let stroke = Stroke::new(2.0, Color::BLACK).with_dash(Dash::new([3.0, 1.0]));
    let circle = Path::circle(Point { x: 20.0, y: 10.0 }, 8.0);
    let glow = Stroke::new(2.0, Color::BLACK).with_blur(6.0);
    let glow = Arc::new(PathPaint::stroked(circle.clone(), glow));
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
                brush: color.into(),
            });
        }
        list.push_op(PaintOp::StrokeSides {
            rect,
            radius: Corners::all(4.0),
            widths: Edges::all(1.5),
            brush: color.into(),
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
        list.push_op(PaintOp::Path(glow.clone()));
        list.pop_clip();
        list.pop_clip();
        list.pop_offset();
    }
    let layout = TextLayout::new("Hello, 123", &TextStyle::default(), None);
    list.extend_ops(&glyph_ops(
        layout.paint_runs(),
        Point { x: 5.3, y: 40.0 },
        Color::BLACK,
    ));
    list.finish();
    list
}

/// Three cards, which stay the same, above a bar with the width `beside`.
fn cards(beside: RwSignal<f32>) -> App {
    let config = AppConfig {
        viewport: Size::new(150.0, 100.0),
        scale: 2.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let line = || panel().height(px(4.0)).background(Color::BLACK);
    let card = move || {
        panel()
            .column()
            .corner_radius(4.0)
            .overflow(Overflow::Clip)
            .background(Color::rgb(200, 220, 240))
            .children([line(), line(), line()])
    };
    let mut app = App::new(config, move || {
        let bar = panel().height(px(5.0)).background(Color::BLACK);
        panel()
            .column()
            .children([card(), card(), card()])
            .child(bar.width(move || Length::px(beside.get())))
    });
    app.mark_pieces();
    app
}

#[test]
fn a_thousand_frames_of_a_known_scene_allocate_nothing() {
    let source = Rc::new(encode::Source::new(7));
    source.yields.set(true);
    let place: Rc<dyn Any> = Rc::new(encode::Place {
        source: Rc::clone(&source),
        width: 0,
        mirrored: false,
        slot: 1,
    });
    let mut externals = ExternalTable::default();
    let id = externals.insert(Rc::new(External::new(7, 0, None, Some(place))));
    let list = scene(PaintOp::External {
        rect: Rect::new(0.0, 0.0, 50.0, 50.0),
        radius: Corners::ZERO,
        id,
    });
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
    encoder.encode(&frame, None, (300, 200));
    assert_eq!(source.shown.get(), 0, "the view hides");

    let beside = RwSignal::new(5.0);
    let mut app = cards(beside.clone());
    let mut encoder = encode::Encoder::new();
    for width in [6.0, 7.0] {
        beside.set(width);
        encoder.encode(&app.frame(), None, (300, 200));
    }
    beside.set(8.0);
    let frame = app.frame();
    encoder.encode(&frame, None, (300, 200));
    let commands = encoder.ints()[wire::BITMAPS].get() as usize;
    let commands = encoder.ints()[wire::HEADER..commands].iter();
    let placed = commands.filter(|command| command.get() == wire::PIECE);
    assert!(placed.count() >= 3, "every card is a part");
    let before = allocations();
    for _ in 0..1000 {
        encoder.encode(&frame, None, (300, 200));
    }
    assert_eq!(allocations() - before, 0, "with parts");
}
