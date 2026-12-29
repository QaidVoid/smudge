use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use proptest::prelude::*;
use smudge_core::app::FrameOutput;
use smudge_core::brush::{Brush, Gradient};
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::paint::{DisplayList, External, ExternalTable, PaintOp};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::style::Edges;
use smudge_core::transform::{Affine, Transform};
use smudge_test::drawn::glyph_ops;
use smudge_test::places::{line_at, placed_rows, without_places};
use smudge_text::{TextLayout, TextStyle, TextSystem};

use super::{Encoder, Place, Source};
use crate::wire;

const RED: Color = Color::rgb(255, 0, 0);
const RED_ARGB: i32 = 0xffff_0000_u32 as i32;
const CLEAR: Color = Color::rgba(0, 0, 0, 0);

fn list(build: impl FnOnce(&mut DisplayList)) -> DisplayList {
    let mut list = DisplayList::new();
    build(&mut list);
    list
}

fn encode(encoder: &mut Encoder, list: &DisplayList, clear_color: Color, scale: f32) {
    let frame = FrameOutput {
        list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: true,
        clear_color,
        scale,
    };
    encoder.encode(&frame, None, (100, 80));
}

/// The commands and the floats of the picture, as Java reads them.
fn streams(encoder: &Encoder) -> (Vec<i32>, Vec<f32>) {
    let ints: Vec<_> = encoder.ints().iter().map(Cell::get).collect();
    let floats: Vec<_> = encoder.floats().iter().map(Cell::get).collect();
    (
        ints[wire::HEADER..ints[wire::INTS] as usize].to_vec(),
        floats[..ints[wire::FLOATS] as usize].to_vec(),
    )
}

/// The commands of a picture without the changes of its bitmaps.
fn commands_of(build: impl FnOnce(&mut DisplayList)) -> Vec<i32> {
    let mut encoder = Encoder::new();
    encode(&mut encoder, &list(build), CLEAR, 2.0);
    let end = encoder.ints()[wire::BITMAPS].get() as usize;
    let ints = encoder.ints()[wire::HEADER..end].iter();
    ints.map(Cell::get).collect()
}

/// The streams of a list on a surface of 100 by 80 pixels, without a clear.
fn drawn(scale: f32, build: impl FnOnce(&mut DisplayList)) -> (Vec<i32>, Vec<f32>) {
    let mut encoder = Encoder::new();
    encode(&mut encoder, &list(build), CLEAR, scale);
    streams(&encoder)
}

fn fill(x0: f32, y0: f32, x1: f32, y1: f32) -> PaintOp {
    rounded(Rect::new(x0, y0, x1, y1), Corners::ZERO)
}

fn rounded(rect: Rect, radius: Corners) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius,
        brush: RED.into(),
    }
}

fn border(rect: Rect, radius: f32, width: f32) -> PaintOp {
    PaintOp::StrokeRect {
        rect,
        radius: Corners::all(radius),
        width,
        brush: RED.into(),
    }
}

fn nothing() -> (Vec<i32>, Vec<f32>) {
    (Vec::new(), Vec::new())
}

#[test]
fn a_fill_keeps_its_edges_at_a_fractional_scale() {
    let drawn = drawn(2.625, |list| list.push_op(fill(1.0, 2.0, 3.0, 5.0)));
    let expected = (vec![wire::RECT, RED_ARGB], vec![2.625, 5.25, 7.875, 13.125]);
    assert_eq!(drawn, expected);
}

#[test]
fn the_shape_of_the_corners_chooses_the_command() {
    let rect = Rect::new(0.0, 0.0, 20.0, 10.0);
    let equal = drawn(2.0, |list| list.push_op(rounded(rect, Corners::all(3.0))));
    assert_eq!(
        equal,
        (vec![wire::ROUND, RED_ARGB], vec![0.0, 0.0, 40.0, 20.0, 6.0])
    );
    let differing = Corners {
        top_left: 1.0,
        top_right: 100.0,
        bottom_right: -4.0,
        bottom_left: f32::NAN,
    };
    let differing = drawn(2.0, |list| list.push_op(rounded(rect, differing)));
    assert_eq!(
        differing,
        (
            vec![wire::CORNERS, RED_ARGB],
            vec![0.0, 0.0, 40.0, 20.0, 2.0, 10.0, 0.0, 0.0]
        ),
        "a radius ends at half the shorter side, and a wrong one is square"
    );
}

#[test]
fn a_border_lies_inside_its_rectangle() {
    let rect = Rect::new(0.0, 0.0, 20.0, 20.0);
    let (ints, floats) = drawn(2.0, |list| list.push_op(border(rect, 5.0, 2.0)));
    assert_eq!(ints, [wire::RING, RED_ARGB]);
    assert_eq!(
        floats,
        [
            [0.0, 0.0, 40.0, 40.0],
            [10.0; 4],
            [4.0, 4.0, 36.0, 36.0],
            [6.0; 4],
            [6.0; 4],
        ]
        .concat()
    );
}

#[test]
fn a_corner_between_two_widths_is_an_ellipse_or_square() {
    let sides = PaintOp::StrokeSides {
        rect: Rect::new(0.0, 0.0, 40.0, 40.0),
        radius: Corners::all(8.0),
        widths: Edges {
            left: 2.0,
            top: 4.0,
            right: 8.0,
            bottom: f32::NAN,
        },
        brush: RED.into(),
    };
    let (ints, floats) = drawn(1.0, |list| list.push_op(sides));
    assert_eq!(ints, [wire::RING, RED_ARGB]);
    assert_eq!(floats[8..12], [2.0, 4.0, 32.0, 40.0]);
    assert_eq!(floats[12..16], [6.0, 0.0, 0.0, 6.0], "horizontal radii");
    assert_eq!(floats[16..20], [4.0, 0.0, 0.0, 8.0], "vertical radii");
}

#[test]
fn a_wide_side_cuts_the_corners_of_the_other_one_and_keeps_their_centers() {
    let sides = |left, top, right, bottom| PaintOp::StrokeSides {
        rect: Rect::new(0.0, 0.0, 100.0, 100.0),
        radius: Corners::all(40.0),
        widths: Edges {
            left,
            top,
            right,
            bottom,
        },
        brush: RED.into(),
    };
    for (widths, whole, across, down, inner) in [
        (
            [5.0, 5.0, 84.0, 5.0],
            [5.0, 5.0, 40.0, 95.0],
            [35.0, 0.0, 0.0, 35.0],
            [35.0, 0.0, 0.0, 35.0],
            [5.0, 5.0, 16.0, 95.0],
        ),
        (
            [10.0, 90.0, 10.0, 0.0],
            [10.0, 60.0, 90.0, 100.0],
            [0.0, 0.0, 30.0, 30.0],
            [0.0, 0.0, 40.0, 40.0],
            [10.0, 90.0, 90.0, 100.0],
        ),
    ] {
        let [left, top, right, bottom] = widths;
        let (ints, floats) = drawn(1.0, |list| list.push_op(sides(left, top, right, bottom)));
        assert_eq!(ints, [wire::RING_CUT, RED_ARGB], "{widths:?}");
        assert_eq!(floats[8..], [whole, across, down, inner].concat());
    }
}

#[test]
fn a_border_without_an_inside_fills_and_one_without_a_width_is_gone() {
    let rect = Rect::new(0.0, 0.0, 20.0, 20.0);
    let wide = drawn(1.0, |list| list.push_op(border(rect, 0.0, 10.0)));
    assert_eq!(
        wide,
        (vec![wire::RECT, RED_ARGB], vec![0.0, 0.0, 20.0, 20.0])
    );
    for width in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let none = drawn(1.0, |list| list.push_op(border(rect, 0.0, width)));
        assert_eq!(none, nothing(), "a width of {width}");
    }
}

#[test]
fn an_operation_that_shows_nothing_writes_nothing() {
    let transparent = PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        radius: Corners::ZERO,
        brush: CLEAR.into(),
    };
    let hidden = [
        transparent,
        fill(5.0, 5.0, 5.0, 9.0),
        fill(9.0, 5.0, 5.0, 9.0),
        fill(0.0, f32::NAN, 5.0, 9.0),
        fill(0.0, 0.0, f32::INFINITY, 9.0),
        fill(200.0, 0.0, 210.0, 9.0),
    ];
    for op in hidden {
        let text = format!("{op:?}");
        assert_eq!(drawn(1.0, |list| list.push_op(op)), nothing(), "{text}");
    }
    assert_eq!(
        drawn(f32::NAN, |list| list.push_op(fill(0.0, 0.0, 5.0, 5.0))),
        nothing()
    );
}

#[test]
fn what_reaches_the_end_of_the_layout_reaches_the_last_pixel() {
    let (ints, floats) = drawn(2.625, |list| {
        list.push_group(0.5);
        list.push_offset(Point { x: 8.0, y: 0.0 });
        list.push_clip(Rect::new(-8.0, 0.0, 30.0, 30.0));
        list.push_op(fill(-8.0, 0.0, 29.0, 30.0));
        list.push_op(fill(29.0, 29.0, 30.0, 30.0));
        list.pop_clip();
        list.pop_offset();
        list.pop_group();
        list.push_op(fill(0.0, 0.0, 39.0, 31.0));
    });
    assert_eq!(ints[2], wire::CLIP, "the edges are whole pixels");
    let surface = [0.0, 0.0, 100.0, 80.0];
    assert_eq!(floats[..4], surface, "the group");
    assert_eq!(floats[4..8], surface, "the clip");
    assert_eq!(floats[8..12], [0.0, 0.0, 97.125, 80.0]);
    assert_eq!(floats[12..16], [97.125, 76.125, 100.0, 80.0]);
    assert_eq!(floats[16..], [0.0, 0.0, 102.375, 81.375]);
    let (_, shorter) = drawn(2.75, |list| list.push_op(fill(0.0, 0.0, 36.0, 29.0)));
    assert_eq!(shorter, surface, "at another density");
    let (_, scrolled) = drawn(2.625, |list| {
        list.push_offset(Point { x: -0.5, y: -0.5 });
        list.push_op(fill(0.0, 0.0, 38.5, 30.5));
    });
    assert_eq!(scrolled[2..], surface[2..], "below an offset");
}

#[test]
fn what_is_empty_at_the_end_of_the_layout_stays_empty() {
    for (x, y) in [(33.0, 0.0), (0.0, 26.0)] {
        let empty = Rect::new(x, y, 33.0, 26.0);
        assert_eq!(
            drawn(3.0, |list| list.push_op(rounded(empty, Corners::ZERO))),
            nothing(),
            "a fill at {x}, {y}"
        );
        assert_eq!(
            drawn(3.0, |list| {
                list.push_clip(empty);
                list.push_op(fill(0.0, 0.0, 33.0, 26.0));
                list.pop_clip();
            }),
            nothing(),
            "a clip at {x}, {y}"
        );
    }
}

#[test]
fn offsets_add_up_and_end() {
    let (_, floats) = drawn(2.0, |list| {
        list.push_offset(Point { x: 1.0, y: 2.0 });
        list.push_offset(Point { x: 10.0, y: 0.5 });
        list.push_op(fill(0.0, 0.0, 1.0, 1.0));
        list.pop_offset();
        list.push_op(fill(0.0, 0.0, 1.0, 1.0));
        list.pop_offset();
        list.push_op(fill(0.0, 0.0, 1.0, 1.0));
    });
    assert_eq!(
        floats,
        [
            [22.0, 5.0, 24.0, 7.0],
            [2.0, 4.0, 4.0, 6.0],
            [0.0, 0.0, 2.0, 2.0]
        ]
        .concat()
    );
}

#[test]
fn a_clip_names_what_its_edges_need() {
    let whole = Rect::new(2.0, 2.0, 20.0, 20.0);
    let inside = |clip: fn(&mut DisplayList, Rect), rect| {
        drawn(1.0, |list| {
            clip(list, rect);
            list.push_op(fill(0.0, 0.0, 50.0, 50.0));
            list.pop_clip();
        })
    };
    let straight = |list: &mut DisplayList, rect| list.push_clip(rect);
    let round = |list: &mut DisplayList, rect| list.push_rounded_clip(rect, Corners::all(4.0));
    let part = Rect::new(2.5, 2.0, 20.0, 20.0);
    let (ints, floats) = inside(straight, whole);
    assert_eq!(ints, [wire::CLIP, wire::RECT, RED_ARGB, wire::RESTORE]);
    assert_eq!(floats[..4], [2.0, 2.0, 20.0, 20.0]);
    let (ints, floats) = inside(straight, part);
    assert_eq!(ints[0], wire::CLIP_PART);
    assert_eq!(floats[..4], [2.5, 2.0, 20.0, 20.0]);
    let (ints, floats) = inside(round, whole);
    assert_eq!(ints[0], wire::CLIP_CORNERS);
    assert_eq!(floats[..8], [2.0, 2.0, 20.0, 20.0, 4.0, 4.0, 4.0, 4.0]);
}

/// Returns whether a clip around `ops` draws them into a layer.
fn layered(scale: f32, clip: Rect, radius: f32, ops: &[PaintOp]) -> bool {
    let (ints, _) = drawn(scale, |list| {
        list.push_rounded_clip(clip, Corners::all(radius));
        ops.iter().for_each(|op| list.push_op(op.clone()));
        list.pop_clip();
    });
    let layer = ints[1] == 1;
    let ends = ints.iter().rev().take_while(|int| **int == wire::RESTORE);
    assert_eq!(ends.count(), if layer { 2 } else { 1 }, "{ints:?}");
    layer
}

#[test]
fn shapes_that_overlap_on_a_soft_clip_edge_are_clipped_as_one() {
    let clip = Rect::new(0.0, 0.0, 40.0, 2.0);
    let (below, above) = (fill(0.0, 0.0, 30.0, 9.0), fill(10.0, 1.0, 40.0, 9.0));
    let both = [below.clone(), above];
    assert!(layered(1.25, clip, 0.0, &both), "the edge at 2.5 is soft");
    assert!(!layered(1.25, clip, 0.0, &both[..1]), "one shape is enough");
    let apart = [below.clone(), fill(30.0, 0.0, 40.0, 9.0)];
    assert!(!layered(1.25, clip, 0.0, &apart), "they only meet");
    let inside = [below.clone(), fill(5.0, 0.0, 9.0, 1.0)];
    assert!(
        !layered(1.25, clip, 0.0, &inside),
        "the edge shows only one"
    );

    let round = Rect::new(0.0, 0.0, 40.0, 40.0);
    let rows = |y: f32| [fill(0.0, y, 40.0, y + 9.0), fill(0.0, y, 40.0, y + 9.0)];
    assert!(
        layered(1.0, round, 8.0, &rows(2.0)),
        "both reach the corners"
    );
    assert!(!layered(1.0, round, 8.0, &rows(20.0)), "no corner is near");
}

#[test]
fn the_line_of_a_path_overlaps_its_fill_on_a_soft_clip_edge() {
    let corners = [(0.0, 0.0), (12.0, 0.0), (12.0, 40.0), (0.0, 40.0)];
    let path = Path::polygon(corners.map(|(x, y)| Point { x, y }));
    let line = PathPaint::stroked(path.clone(), Stroke::new(8.0, Color::WHITE));
    let both = PathPaint::filled(path, RED).with_stroke(Stroke::new(8.0, Color::WHITE));
    for (paint, layer) in [(line, 0), (both, 1)] {
        let (ints, _) = drawn(1.0, |list| {
            list.push_clip(Rect::new(0.0, 0.0, 10.5, 40.0));
            list.push_op(PaintOp::Path(Arc::new(paint)));
            list.pop_clip();
        });
        assert_eq!(ints[..2], [wire::CLIP_PART, layer]);
    }
}

#[test]
fn a_blurred_line_is_one_small_picture_that_moves_and_changes_its_color() {
    let mut encoder = Encoder::new();
    let mut commands = |by: f32, brush: Brush| {
        let path = Path::line(
            Point {
                x: 20.0 + by,
                y: 30.0,
            },
            Point {
                x: 70.0 + by,
                y: 30.0,
            },
        );
        let glow = PathPaint::stroked(path, Stroke::new(4.0, brush).with_blur(16.0));
        let list = list(|list| list.push_op(PaintOp::Path(Arc::new(glow))));
        encode(&mut encoder, &list, CLEAR, 2.0);
        let commands = encoder.ints()[wire::BITMAPS].get() as usize - wire::HEADER;
        let (ints, floats) = streams(&encoder);
        (ints[..commands].to_vec(), ints[commands..].to_vec(), floats)
    };
    let (drawn, brought, edges) = commands(0.0, RED.into());
    assert_eq!(drawn[0], wire::IMAGE);
    assert_eq!(drawn[2], RED_ARGB);
    let [change, number, width, height] = brought[..4] else {
        panic!("a bitmap comes with the picture");
    };
    assert_eq!((change, number), (wire::BITMAP, drawn[1]));
    assert!(
        width <= 60 && height <= 40,
        "{width} by {height} for 220 by 100"
    );
    let (moved, brought, moved_edges) = commands(3.0, Color::WHITE.into());
    assert_eq!(
        (moved[..2].to_vec(), &brought),
        (drawn[..2].to_vec(), &vec![])
    );
    assert_eq!(moved[2], -1, "white");
    for (place, by) in [(0, 6.0), (1, 0.0), (2, 6.0), (3, 0.0)] {
        assert_eq!(moved_edges[place], edges[place] + by, "edge {place}");
    }
    let shine = Gradient::linear(Point::default(), Point { x: 70.0, y: 0.0 })
        .with_stop(0.0, RED)
        .with_stop(1.0, Color::BLACK);
    let (colored, brought, _) = commands(0.0, shine.into());
    assert_eq!((colored[0], colored[2]), (wire::IMAGE, -1), "no tint");
    assert_eq!((brought[0], brought[4]), (wire::BITMAP, 1), "with colors");
}

#[test]
fn a_soft_clip_sees_through_the_clips_inside_and_takes_a_group_as_one_shape() {
    let picture = |group: bool| {
        let (ints, _) = drawn(1.0, |list| {
            list.push_clip(Rect::new(0.0, 0.0, 40.5, 40.0));
            if group {
                list.push_group(0.5);
            } else {
                list.push_clip(Rect::new(0.0, 0.0, 60.0, 30.0));
            }
            list.push_op(fill(0.0, 0.0, 50.0, 50.0));
            list.push_op(fill(20.0, 0.0, 50.0, 50.0));
            if group {
                list.pop_group();
            } else {
                list.pop_clip();
            }
            list.pop_clip();
        });
        ints[..2].to_vec()
    };
    assert_eq!(picture(false), [wire::CLIP_PART, 1]);
    assert_eq!(picture(true), [wire::CLIP_PART, 0]);
}

#[test]
fn an_offset_moves_shapes_by_whole_pixels() {
    let (_, floats) = drawn(1.0, |list| {
        for y in [-0.3, -0.6, -7.5] {
            list.push_offset(Point { x: 0.0, y });
            list.push_op(fill(0.0, 10.25, 5.0, 20.0));
            list.pop_offset();
        }
    });
    let tops: Vec<f32> = floats.chunks(4).map(|edges| edges[1]).collect();
    assert_eq!(tops, [10.25, 9.25, 2.25]);
}

#[test]
fn offsets_inside_each_other_are_rounded_once() {
    let (_, floats) = drawn(1.0, |list| {
        for _ in 0..2 {
            list.push_offset(Point { x: 0.0, y: -0.4 });
            list.push_op(fill(0.0, 10.0, 5.0, 20.0));
        }
        list.pop_offset();
        list.push_op(fill(0.0, 10.0, 5.0, 20.0));
        list.pop_offset();
    });
    let tops: Vec<f32> = floats.chunks(4).map(|edges| edges[1]).collect();
    assert_eq!(tops, [10.0, 9.0, 10.0]);
}

#[test]
fn a_clip_without_area_hides_everything_inside() {
    for rect in [
        Rect::new(5.0, 5.0, 5.0, 20.0),
        Rect::new(0.0, 0.0, f32::NAN, 20.0),
        Rect::new(300.0, 0.0, 400.0, 20.0),
    ] {
        let drawn = drawn(1.0, |list| {
            list.push_clip(rect);
            list.push_group(0.5);
            list.push_clip(Rect::new(0.0, 0.0, 50.0, 50.0));
            list.push_op(fill(0.0, 0.0, 50.0, 50.0));
            list.pop_clip();
            list.pop_group();
            list.pop_clip();
        });
        assert_eq!(drawn, nothing(), "{rect:?}");
    }
}

#[test]
fn a_scope_that_draws_nothing_leaves_no_trace() {
    let (ints, floats) = drawn(1.0, |list| {
        list.push_op(fill(0.0, 0.0, 5.0, 5.0));
        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.push_group(0.5);
        list.push_op(fill(20.0, 20.0, 30.0, 30.0));
        list.pop_group();
        list.pop_clip();
        list.push_op(fill(0.0, 0.0, 6.0, 6.0));
    });
    assert_eq!(ints, [wire::RECT, RED_ARGB, wire::RECT, RED_ARGB]);
    assert_eq!(floats, [0.0, 0.0, 5.0, 5.0, 0.0, 0.0, 6.0, 6.0]);
}

#[test]
fn a_group_is_as_large_as_what_it_shows() {
    let (ints, floats) = drawn(1.0, |list| {
        list.push_group(0.5);
        list.push_op(fill(10.5, 10.0, 20.0, 20.0));
        list.push_clip(Rect::new(0.0, 0.0, 30.0, 25.0));
        list.push_op(fill(15.0, 15.0, 90.0, 90.0));
        list.pop_clip();
        list.pop_group();
    });
    assert_eq!(
        ints,
        [
            wire::GROUP,
            128,
            wire::RECT,
            RED_ARGB,
            wire::CLIP,
            wire::RECT,
            RED_ARGB,
            wire::RESTORE,
            wire::RESTORE,
        ]
    );
    assert_eq!(floats[..4], [10.0, 10.0, 30.0, 25.0]);
}

#[test]
fn the_opacity_decides_whether_a_group_needs_a_layer() {
    let group = |opacity| {
        drawn(1.0, |list| {
            list.push_group(opacity);
            list.push_op(fill(0.0, 0.0, 5.0, 5.0));
            list.pop_group();
        })
        .0
    };
    let bare = vec![wire::RECT, RED_ARGB];
    assert_eq!(group(1.0), bare);
    assert_eq!(group(7.0), bare);
    assert_eq!(group(f32::NAN), bare);
    assert_eq!(group(0.0), []);
    assert_eq!(group(-1.0), []);
    assert_eq!(group(0.001), []);
}

#[test]
fn a_group_around_one_shape_fades_the_color_of_the_shape() {
    let rect = Rect::new(5.0, 5.0, 45.0, 35.0);
    let shadow = PaintOp::Shadow {
        rect,
        radius: 4.0,
        blur: 6.0,
        color: Color::rgba(255, 0, 0, 102),
    };
    let stroke = Stroke::new(3.0, RED);
    let line = Path::new()
        .move_to(Point { x: 5.0, y: 5.0 })
        .line_to(Point { x: 45.0, y: 35.0 });
    let line = PaintOp::Path(Arc::new(PathPaint::stroked(line, stroke)));
    for (op, color) in [
        (fill(5.0, 5.0, 45.0, 35.0), 1),
        (rounded(rect, Corners::all(4.0)), 1),
        (border(rect, 4.0, 2.0), 1),
        (shadow, 2),
        (line, 2),
    ] {
        let (mut ints, floats) = drawn(1.0, |list| list.push_op(op.clone()));
        let [alpha, rest @ ..] = ints[color].to_be_bytes();
        let half = ((u32::from(alpha) * 128 + 127) / 255) as u8;
        ints[color] = i32::from_be_bytes([half, rest[0], rest[1], rest[2]]);
        let faded = drawn(1.0, |list| {
            list.push_group(0.5);
            list.push_op(op.clone());
            list.pop_group();
        });
        assert_eq!(faded, (ints, floats), "{op:?}");
    }
}

/// How many layers a line of text takes in groups of these opacities, and the
/// alphas of the colors that it is drawn in. Each letter moves to the left by
/// `closer` from the one before it.
fn faded_line(line: &str, closer: f32, groups: &[f32]) -> (usize, Vec<u8>) {
    TextSystem::bundled_only().install();
    let style = TextStyle {
        size: 12.0,
        ..TextStyle::default()
    };
    let mut runs = TextLayout::new(line, &style, None).paint_runs();
    for run in &mut runs {
        for (place, glyph) in run.glyphs.iter_mut().enumerate() {
            glyph.x -= closer * place as f32;
        }
    }
    let ints = commands_of(|list| {
        for opacity in groups {
            list.push_group(*opacity);
        }
        list.extend_ops(&glyph_ops(
            runs,
            Point { x: 1.0, y: 1.0 },
            Color::rgba(0, 0, 0, 200),
        ));
        for _ in groups {
            list.pop_group();
        }
    });
    let layers = ints.chunks(2).take_while(|ints| ints[0] == wire::GROUP);
    let layers = layers.count();
    let texts = ints[2 * layers..ints.len() - layers].chunks(4);
    (layers, texts.map(|ints| ints[2].to_be_bytes()[0]).collect())
}

#[test]
fn faded_letters_take_a_layer_only_where_they_touch() {
    for line in ["Towel", "LT, gyp", "12:04"] {
        assert_eq!(faded_line(line, 0.0, &[0.5]), (0, vec![100]), "{line}");
        assert_eq!(faded_line(line, 3.0, &[0.5]), (1, vec![200]), "{line}");
    }
}

#[test]
fn groups_around_each_other_fade_a_text_together() {
    assert_eq!(faded_line("Towel", 0.0, &[0.5, 0.5]), (0, vec![50]));
}

#[test]
fn a_group_of_a_text_and_a_shape_keeps_its_layer() {
    TextSystem::bundled_only().install();
    let runs = TextLayout::new("Row", &TextStyle::default(), None).paint_runs();
    let run = glyph_ops(runs, Point { x: 5.0, y: 4.0 }, Color::BLACK).remove(0);
    let below = fill(0.0, 0.0, 40.0, 30.0);
    for ops in [[run.clone(), below.clone()], [below, run]] {
        let ints = commands_of(|list| {
            list.push_group(0.5);
            ops.iter().for_each(|op| list.push_op(op.clone()));
            list.pop_group();
        });
        assert_eq!(ints[..2], [wire::GROUP, 128]);
        assert_eq!(ints.last(), Some(&wire::RESTORE));
    }
}

#[test]
fn deep_scopes_all_end_even_when_the_list_does_not_end_them() {
    let depth = 5000;
    let (ints, _) = drawn(1.0, |list| {
        for level in 0..depth {
            if level % 2 == 0 {
                list.push_clip(Rect::new(0.0, 0.0, 50.0, 50.0));
            } else {
                list.push_group(0.5);
            }
        }
        list.push_op(fill(0.0, 0.0, 5.0, 5.0));
        list.push_op(fill(0.0, 0.0, 6.0, 6.0));
    });
    let ends = ints.iter().rev().take_while(|int| **int == wire::RESTORE);
    assert_eq!(ends.count(), depth);
}

#[test]
fn ends_without_a_beginning_change_nothing() {
    let drawn = drawn(1.0, |list| {
        list.pop_clip();
        list.pop_group();
        list.pop_offset();
        list.push_op(fill(0.0, 0.0, 5.0, 5.0));
    });
    assert_eq!(
        drawn,
        (vec![wire::RECT, RED_ARGB], vec![0.0, 0.0, 5.0, 5.0])
    );
}

#[test]
fn the_overlay_follows_the_app_on_the_same_surface() {
    let below = list(|list| {
        list.push_offset(Point { x: 50.0, y: 0.0 });
        list.push_op(fill(0.0, 0.0, 5.0, 5.0));
    });
    let above = list(|list| list.push_op(fill(0.0, 0.0, 6.0, 6.0)));
    let externals = ExternalTable::default();
    let frame = |list, clear_color| FrameOutput {
        list,
        externals: &externals,
        damage: &[],
        full: true,
        clear_color,
        scale: 1.0,
    };
    let mut encoder = Encoder::new();
    let over = frame(&above, CLEAR);
    encoder.encode(&frame(&below, Color::rgb(1, 2, 3)), Some(&over), (100, 80));
    let (ints, floats) = streams(&encoder);
    assert_eq!(
        ints,
        [
            wire::CLEAR,
            0xff01_0203_u32 as i32,
            wire::RECT,
            RED_ARGB,
            wire::RECT,
            RED_ARGB
        ]
    );
    assert_eq!(floats[4..], [0.0, 0.0, 6.0, 6.0]);
    assert_eq!(
        encoder.ints()[wire::WIDTH..=wire::HEIGHT],
        [100, 80].map(Cell::new)
    );
}

#[test]
fn a_picture_larger_than_the_memory_arrives_whole() {
    let mut encoder = Encoder::new();
    let first = encoder.memory();
    let (ints, floats) = (encoder.ints().len(), encoder.floats().len());
    let count = ints.max(floats) * 3;
    let many = list(|list| {
        for index in 0..count {
            list.push_op(fill(0.0, 0.0, 1.0 + (index % 90) as f32, 5.0));
        }
    });
    encode(&mut encoder, &many, CLEAR, 1.0);
    assert_ne!(encoder.memory(), first, "Java learns that the memory moved");
    let (ints, floats) = streams(&encoder);
    assert_eq!(ints, [wire::RECT, RED_ARGB].repeat(count));
    let widths = floats.chunks(4).map(|edges| edges[2]);
    assert!(widths.eq((0..count).map(|index| 1.0 + (index % 90) as f32)));

    let grown = encoder.memory();
    encode(&mut encoder, &many, CLEAR, 1.0);
    encode(&mut encoder, &DisplayList::new(), CLEAR, 1.0);
    assert_eq!(encoder.memory(), grown, "the memory stays where it is");
}

#[test]
fn a_place_encodes_like_coordinates_that_hold_it() {
    TextSystem::bundled_only().install();
    let runs = TextLayout::new("Row gy", &TextStyle::default(), None).paint_runs();
    let text = glyph_ops(runs, Point { x: 5.0, y: 4.0 }, Color::BLACK).remove(0);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for scroll in (0..100).map(|step| step as f32 * 0.4) {
            let list = placed_rows(&text, Point { x: 0.0, y: scroll });
            let [placed, flat] = [&list, &without_places(&list)].map(|list| {
                let mut encoder = Encoder::new();
                encode(&mut encoder, list, CLEAR, scale);
                streams(&encoder)
            });
            assert!(!placed.1.is_empty(), "the rows show");
            assert_eq!(placed, flat, "scale {scale}, scrolled by {scroll}");
        }
    }
}

#[test]
fn a_row_at_a_far_place_encodes_where_the_scroll_brings_it() {
    let [near, far] = [0.0, 16_777_216.0].map(|place| {
        let mut encoder = Encoder::new();
        encode(&mut encoder, &line_at(place), CLEAR, 1.0);
        streams(&encoder)
    });
    assert!(!near.1.is_empty(), "the line shows");
    assert_eq!(far, near);
}

/// The integers of a list on a surface of 100 by 80 pixels, whose content of
/// the app itself has `source`, and whether a hosted view was left out.
fn with_external(
    source: Rc<dyn Any>,
    scale: f32,
    build: impl FnOnce(&mut DisplayList, &dyn Fn(Rect, Corners) -> PaintOp),
) -> (Vec<i32>, bool) {
    let mut externals = ExternalTable::default();
    let id = externals.insert(Rc::new(External::new(1, 0, None, Some(source))));
    let external = |rect, radius| PaintOp::External { rect, radius, id };
    let list = list(|list| build(list, &external));
    let frame = FrameOutput {
        list: &list,
        externals: &externals,
        damage: &[],
        full: true,
        clear_color: CLEAR,
        scale,
    };
    let mut encoder = Encoder::new();
    encoder.encode(&frame, None, (100, 80));
    (streams(&encoder).0, encoder.hides())
}

fn seven() -> Rc<dyn Any> {
    Rc::new(Place {
        source: Rc::new(Source::new(7)),
        width: 0,
        mirrored: false,
        slot: 1,
    })
}

const SLOT: Rect = Rect::new(10.0, 20.0, 60.0, 50.0);

#[test]
fn a_hosted_view_is_drawn_between_what_comes_before_and_after_it() {
    let (ints, hides) = with_external(seven(), 1.0, |list, view| {
        list.push_op(fill(0.0, 0.0, 100.0, 80.0));
        list.push_op(view(SLOT, Corners::ZERO));
        list.push_op(fill(20.0, 20.0, 30.0, 30.0));
        list.push_op(view(SLOT, Corners::ZERO));
    });
    let drawn = [wire::RECT, RED_ARGB, wire::HOSTED, 7, wire::RECT, RED_ARGB];
    assert_eq!(ints[..6], drawn);
    assert_eq!(ints[6..], [wire::PLACE, 7, 10, 20, 60, 50, 1, 0, 0]);
    assert!(!hides);
}

#[test]
fn content_that_only_another_renderer_knows_leaves_no_trace() {
    let (ints, hides) = with_external(Rc::new("a texture"), 1.0, |list, external| {
        list.push_group(0.5);
        list.push_op(fill(0.0, 0.0, 50.0, 50.0));
        list.push_op(external(SLOT, Corners::all(4.0)));
        list.pop_group();
    });
    let (without, _) = drawn(1.0, |list| {
        list.push_group(0.5);
        list.push_op(fill(0.0, 0.0, 50.0, 50.0));
        list.pop_group();
    });
    assert_eq!((ints, hides), (without, false));
}

#[test]
fn a_hosted_view_outside_of_its_clip_keeps_its_place_and_is_not_drawn() {
    let (ints, hides) = with_external(seven(), 1.0, |list, view| {
        list.push_clip(Rect::new(0.0, 60.0, 100.0, 80.0));
        list.push_op(view(SLOT, Corners::ZERO));
        list.pop_clip();
    });
    assert_eq!(ints, [wire::PLACE, 7, 10, 20, 60, 50, 0, 0, 0]);
    assert!(!hides);
}

#[test]
fn a_view_in_two_places_takes_the_first_where_it_can_be_drawn() {
    let placed = |hidden: usize| {
        let (ints, _) = with_external(seven(), 1.0, |list, view| {
            for place in 0..3 {
                list.push_group(if place < hidden { 0.5 } else { 1.0 });
                let left = 10.0 * place as f32;
                list.push_op(view(Rect::new(left, 0.0, left + 5.0, 5.0), Corners::ZERO));
                list.pop_group();
            }
        });
        let drawn = ints.iter().filter(|int| **int == wire::HOSTED).count();
        (drawn, ints[ints.len() - 9..].to_vec())
    };
    assert_eq!(placed(0), (1, vec![wire::PLACE, 7, 0, 0, 5, 5, 1, 0, 0]));
    assert_eq!(placed(1), (1, vec![wire::PLACE, 7, 10, 0, 15, 5, 1, 0, 0]));
    assert_eq!(placed(3), (0, vec![wire::PLACE, 7, 0, 0, 5, 5, 0, 0, 0]));
}

#[test]
fn a_clip_around_a_hosted_view_opens_no_layer_and_cuts_whole_pixels() {
    let clipped = |hosts: bool| {
        with_external(seven(), 1.0, |list, view| {
            list.push_clip(Rect::new(0.0, 0.5, 100.0, 40.5));
            list.push_op(fill(0.0, 0.0, 100.0, 80.0));
            if hosts {
                list.push_op(view(SLOT, Corners::ZERO));
            }
            list.push_op(fill(0.0, 0.0, 100.0, 80.0));
            list.pop_clip();
        })
        .0
    };
    assert_eq!(clipped(false)[..2], [wire::CLIP_PART, 1]);
    let hosts = clipped(true);
    assert_eq!(hosts[..2], [wire::CLIP_PART, 2]);
    let list = &hosts[..hosts.len() - 9];
    let ends = list.iter().filter(|int| **int == wire::RESTORE).count();
    assert_eq!(ends, 1);
}

#[test]
fn a_hosted_view_hides_only_while_it_is_faded_or_rounded() {
    let hidden = |build: &dyn Fn(&mut DisplayList, PaintOp), radius: f32| {
        let (ints, hides) = with_external(seven(), 1.0, |list, view| {
            build(list, view(SLOT, Corners::all(radius)));
        });
        assert_eq!(ints.contains(&wire::HOSTED), !hides);
        assert_eq!(ints[ints.len() - 3], i32::from(!hides));
        hides
    };
    let faded = |opacity: f32| {
        hidden(
            &|list, view| {
                list.push_group(opacity);
                list.push_op(view);
                list.pop_group();
            },
            0.0,
        )
    };
    assert_eq!([0.5, 0.99, 1.0].map(faded), [true, true, false]);
    let round = |list: &mut DisplayList, view| {
        list.push_rounded_clip(Rect::new(0.0, 0.0, 90.0, 70.0), Corners::all(8.0));
        list.push_op(view);
        list.pop_clip();
    };
    assert!(hidden(&round, 0.0));
    let alone = |list: &mut DisplayList, view| list.push_op(view);
    assert!(hidden(&alone, 4.0));
    assert!(!hidden(&alone, 0.0));
}

/// The edges of the views in two rows that touch, 100 logical pixels high, on
/// a phone that has scrolled `moved` physical pixels. The first row starts at
/// `place`.
fn views_in_rows(place: f32, moved: i32) -> [[i32; 2]; 2] {
    let scale = 2.625;
    [0.0, 100.0].map(|row| {
        let (ints, _) = with_external(seven(), scale, |list, view| {
            list.push_offset(Point {
                x: 0.0,
                y: -(moved as f32) / scale,
            });
            list.push_place(Point {
                x: 0.0,
                y: place + row,
            });
            list.push_op(view(Rect::new(0.0, 0.0, 20.0, 100.0), Corners::ZERO));
            list.pop_place();
            list.pop_offset();
        });
        let record = &ints[ints.len() - 8..];
        [record[2], record[4]]
    })
}

#[test]
fn hosted_views_in_rows_that_touch_do_so_and_keep_their_size_as_they_scroll() {
    for place in [0.0, 20.0, 101.0, 30_020.0] {
        let far = (place * 2.625) as i32;
        let at_rest = views_in_rows(place, far).map(|[top, bottom]| bottom - top);
        for moved in far - 60..far + 60 {
            let [first, second] = views_in_rows(place, moved);
            assert_eq!(first[1], second[0], "place {place}, moved by {moved}");
            let sizes = [first, second].map(|[top, bottom]| bottom - top);
            assert_eq!(sizes, at_rest, "place {place}, moved by {moved}");
        }
    }
}

#[test]
fn a_hosted_view_without_a_height_has_its_place_and_width_but_is_not_drawn() {
    let place = |top: f32| {
        let source = Rc::new(Place {
            source: Rc::new(Source::new(7)),
            width: 50,
            mirrored: true,
            slot: 1,
        });
        let flat = Rect::new(10.0, top, 60.0, top);
        let (ints, _) = with_external(source, 1.0, |list, view| {
            list.push_clip(Rect::new(0.0, 0.0, 100.0, 40.0));
            list.push_op(view(flat, Corners::ZERO));
            list.pop_clip();
        });
        assert!(!ints.contains(&wire::HOSTED));
        ints[ints.len() - 8..].to_vec()
    };
    assert_eq!(place(20.0), [7, 10, 20, 60, 20, 0, 50, 1]);
    assert_eq!(place(40.0), [7, 10, 40, 60, 40, 0, 50, 1]);
}

/// A gradient from red to blue across a rectangle.
fn shaded(rect: Rect) -> Brush {
    let gradient = Gradient::linear(Point { x: rect.x0, y: 0.0 }, Point { x: rect.x1, y: 0.0 });
    let gradient = gradient.with_stop(0.0, RED);
    gradient.with_stop(1.0, Color::rgb(0, 0, 255)).into()
}

const BLACK_ARGB: i32 = 0xff00_0000_u32 as i32;

#[test]
fn a_rectangle_with_a_gradient_is_a_path_between_the_same_edges() {
    let rect = Rect::new(10.0, 5.0, 30.0, 25.0);
    let op = PaintOp::FillRect {
        rect,
        radius: Corners::all(3.0),
        brush: shaded(rect),
    };
    let commands = commands_of(|list| list.push_op(op.clone()));
    assert_eq!(commands, [wire::FILL_PATH, 0, BLACK_ARGB, 1]);
    let faded = commands_of(|list| {
        list.push_group(0.5);
        list.push_op(op);
        list.pop_group();
    });
    assert_eq!(faded, [wire::FILL_PATH, 0, 0x8000_0000_u32 as i32, 1]);
}

#[test]
fn a_border_with_a_gradient_is_the_mask_of_it() {
    let rect = Rect::new(10.0, 5.0, 30.0, 25.0);
    let op = PaintOp::StrokeRect {
        rect,
        radius: Corners::ZERO,
        width: 2.0,
        brush: shaded(rect),
    };
    let commands = commands_of(|list| list.push_op(op));
    let expected = [
        [wire::GROUP, 255, wire::RING, BLACK_ARGB].as_slice(),
        &[wire::MASK_PATH, 0, BLACK_ARGB, 1, wire::RESTORE],
    ];
    assert_eq!(commands, expected.concat());
}

#[test]
fn letters_are_the_mask_of_a_gradient_and_emoji_keep_their_colors() {
    let mut fonts = TextSystem::bundled_only();
    let added = fonts.register_font(smudge_test::COLR_FONT);
    added.expect("the font is readable");
    fonts.install();
    let style = TextStyle {
        family: smudge_text::FontFamily::named(smudge_test::COLR_FAMILY),
        ..TextStyle::default()
    };
    let glyphs = |text: &str, style: &TextStyle| {
        let runs = TextLayout::new(text, style, None).paint_runs();
        let place = Rect::new(4.0, 4.0, 60.0, 20.0);
        let ops = glyph_ops(runs, place.origin(), shaded(place));
        commands_of(|list| list.extend_ops(&ops))
    };
    let letters = glyphs("ab", &TextStyle::default());
    assert_eq!(letters[..3], [wire::GROUP, 255, wire::GLYPHS]);
    assert_eq!(letters[4], BLACK_ARGB, "a mask, which has no color");
    assert_eq!(letters[6], wire::MASK_PATH);
    assert_eq!(letters[10..], [wire::RESTORE]);
    let emoji = glyphs("\u{1f600}", &style);
    assert_eq!(emoji[0], wire::GLYPHS, "no mask: {emoji:?}");
}

#[test]
fn a_gradient_that_shows_nothing_writes_nothing() {
    let rect = Rect::new(10.0, 5.0, 30.0, 25.0);
    let clear = |brush: Brush| {
        commands_of(|list| {
            list.push_op(PaintOp::FillRect {
                rect,
                radius: Corners::ZERO,
                brush: brush.clone(),
            });
            let (radius, width) = (Corners::ZERO, 0.0);
            list.push_op(PaintOp::StrokeRect {
                rect,
                radius,
                width,
                brush: shaded(rect),
            });
        })
    };
    let ends = [Point::default(), Point { x: 9.0, y: 9.0 }];
    let none = Gradient::linear(ends[0], ends[1]);
    let clear_stops = none
        .clone()
        .with_stop(0.0, Color::TRANSPARENT)
        .with_stop(1.0, Color::rgba(9, 9, 9, 0));
    for gradient in [none, clear_stops] {
        assert_eq!(clear(gradient.into()), []);
    }
}

/// Returns where the matrix at the start of `floats` brings a point.
fn turned(floats: &[f32], x: f32, y: f32) -> [f32; 2] {
    [0, 3].map(|row| floats[row] * x + floats[row + 1] * y + floats[row + 2])
}

fn tilt() -> Affine {
    let tilt = Transform::new().rotate(30.0).skew(10.0, 0.0);
    tilt.around(Point { x: 20.0, y: 20.0 })
}

#[test]
fn a_turned_shape_is_drawn_through_a_matrix_where_the_transform_puts_it() {
    let (ints, floats) = drawn(2.0, |list| {
        list.push_place(Point { x: 3.0, y: 4.0 });
        list.push_transform(tilt());
        list.push_op(fill(10.0, 12.0, 30.0, 20.0));
        list.pop_transform();
        list.pop_place();
        list.push_op(fill(0.0, 0.0, 5.0, 5.0));
    });
    let command = [wire::TURN, wire::RECT, RED_ARGB, wire::RESTORE];
    assert_eq!(ints, [&command[..], &[wire::RECT, RED_ARGB]].concat());
    let [x0, y0, x1, y1] = [0, 1, 2, 3].map(|edge| floats[9 + edge]);
    for (at, corner) in [([x0, y0], (10.0, 12.0)), ([x1, y1], (30.0, 20.0))] {
        let to = tilt().point(Point {
            x: corner.0,
            y: corner.1,
        });
        let [x, y] = turned(&floats, at[0], at[1]);
        let expected = [2.0 * (to.x + 3.0), 2.0 * (to.y + 4.0)];
        assert!(
            (x - expected[0]).abs() < 0.01 && (y - expected[1]).abs() < 0.01,
            "{x} {y} is not {expected:?}"
        );
    }
    assert_eq!(floats[13..], [0.0, 0.0, 10.0, 10.0]);
}

#[test]
fn a_transform_that_only_moves_encodes_like_a_place() {
    let by = Point { x: 2.5, y: 7.25 };
    let moved = drawn(1.5, |list| {
        list.push_transform(Affine::translation(by));
        list.push_op(fill(1.0, 2.0, 30.0, 20.0));
        list.pop_transform();
        list.push_op(fill(1.0, 2.0, 30.0, 20.0));
    });
    let placed = drawn(1.5, |list| {
        list.push_place(by);
        list.push_op(fill(1.0, 2.0, 30.0, 20.0));
        list.pop_place();
        list.push_op(fill(1.0, 2.0, 30.0, 20.0));
    });
    assert_eq!(moved, placed);
}

#[test]
fn what_a_transform_flattens_or_moves_away_leaves_no_trace() {
    let away = Affine::translation(Point { x: 900.0, y: 0.0 }).then(tilt());
    let maps = [
        Affine::scaling(0.0),
        Affine::scaling(f32::NAN),
        Affine::scaling(1e30).then(Affine::scaling(1e30)),
        away,
    ];
    for map in maps {
        let drawn = drawn(2.0, |list| {
            list.push_transform(map);
            list.push_clip(Rect::new(0.0, 0.0, 40.0, 40.0));
            list.push_op(fill(10.0, 12.0, 30.0, 20.0));
            list.pop_clip();
            list.pop_transform();
        });
        assert_eq!(drawn, nothing(), "{map:?}");
    }
}

#[test]
fn text_in_an_enlarged_node_takes_larger_letters_and_smooth_ones_when_turned() {
    TextSystem::bundled_only().install();
    let runs = TextLayout::new("o", &TextStyle::default(), None).paint_runs();
    let letter = glyph_ops(runs, Point { x: 5.0, y: 4.0 }, RED).remove(0);
    let encoded = |map: Affine| {
        drawn(1.0, |list| {
            list.push_transform(map);
            list.push_op(letter.clone());
            list.pop_transform();
        })
    };
    let ((ints, small), (_, large)) = (encoded(tilt()), encoded(Affine::scaling(2.0).then(tilt())));
    assert_eq!(ints[..2], [wire::TURN, wire::STRETCH]);
    let high = |floats: &[f32]| floats[9 + 7] - floats[9 + 1];
    assert!(high(&large) > 1.6 * high(&small));
}

#[test]
fn a_clip_under_a_transform_cuts_soft_and_shapes_that_overlap_there_as_one() {
    let commands = |count: usize| {
        commands_of(|list| {
            list.push_transform(tilt());
            list.push_clip(Rect::new(10.0, 10.0, 30.0, 30.0));
            for _ in 0..count {
                list.push_op(fill(5.0, 5.0, 25.0, 25.0));
            }
            list.pop_clip();
            list.pop_transform();
        })
    };
    assert_eq!(commands(1)[1..3], [wire::CLIP_PART, 0]);
    assert_eq!(commands(2)[1..3], [wire::CLIP_PART, 1]);
}

#[test]
fn a_hosted_view_hides_while_a_node_around_it_is_turned() {
    let (ints, hides) = with_external(seven(), 1.0, |list, view| {
        list.push_transform(Affine::scaling(0.5));
        list.push_op(view(SLOT, Corners::ZERO));
        list.pop_transform();
    });
    assert!(hides);
    assert_eq!(ints, [wire::PLACE, 7, 5, 10, 30, 25, 0, 0, 0]);
}

proptest! {
    #[test]
    fn no_transform_is_too_wild_for_the_encoder(
        maps in prop::collection::vec(prop::array::uniform6(prop::num::f32::ANY), 1..4),
        small in prop::collection::vec(prop::array::uniform6(-3.0f32..3.0), 0..3),
    ) {
        let (ints, floats) = drawn(1.5, |list| {
            for [xx, xy, yx, yy, dx, dy] in small.iter().chain(&maps).copied() {
                list.push_transform(Affine { xx, xy, yx, yy, dx, dy });
                list.push_rounded_clip(Rect::new(0.0, 0.0, 40.0, 40.0), Corners::all(5.0));
                list.push_op(fill(-5.0, 12.0, 30.0, 20.0));
            }
            for _ in 0..small.len() + maps.len() {
                list.pop_clip();
                list.pop_transform();
            }
        });
        prop_assert!(floats.iter().all(|float| float.is_finite()));
        let opened = ints.iter().filter(|int| **int == wire::TURN).count();
        prop_assert!(opened <= small.len() + maps.len());
    }
}

/// Splits a filter, whose command starts the numbers, into its own numbers and
/// the commands and floats inside of it.
fn filtered<'a>(ints: &'a [i32], floats: &'a [f32]) -> (&'a [f32], &'a [i32], &'a [f32]) {
    assert_eq!(ints[0], wire::FILTER);
    let [count, more] = [ints[1], ints[2]].map(|count| count as usize);
    let (own, rest) = floats.split_at(17);
    (own, &ints[3..3 + count], &rest[..more])
}

#[test]
fn a_filter_holds_its_commands_on_pixels_that_reach_past_the_view() {
    let (ints, floats) = drawn(2.0, |list| {
        list.push_place(Point { x: -4.0, y: 6.0 });
        list.push_filter(Filter::new().blur(3.0).brightness(0.5));
        list.push_op(fill(1.0, 2.0, 30.0, 20.0));
        list.pop_filter();
        list.pop_place();
        list.push_op(fill(0.0, 0.0, 5.0, 5.0));
    });
    let (own, inside, edges) = filtered(&ints, &floats);
    assert_eq!(own[..2], [-18.0, -18.0]);
    assert_eq!(own[4], 6.0);
    assert_eq!(own[5..9], [0.5, 0.0, 0.0, 0.0]);
    assert_eq!(inside, [wire::RECT, RED_ARGB]);
    assert_eq!(edges, [12.0, 34.0, 70.0, 70.0]);
    assert_eq!(ints[3 + inside.len()..], [wire::RECT, RED_ARGB]);
    assert_eq!(floats[21..], [0.0, 0.0, 10.0, 10.0]);
}

#[test]
fn a_filter_without_anything_in_it_leaves_no_trace() {
    let drawn = drawn(1.0, |list| {
        list.push_filter(Filter::new().blur(3.0));
        list.push_op(fill(900.0, 2.0, 930.0, 20.0));
        list.pop_filter();
    });
    assert_eq!(drawn, nothing());
}

#[test]
fn a_backdrop_names_the_part_of_the_view_that_it_reads() {
    let glass = |list: &mut DisplayList| {
        list.push_rounded_clip(Rect::new(20.0, 20.0, 40.0, 30.0), Corners::all(4.0));
        list.push_backdrop(Filter::new().blur(2.0));
        list.pop_clip();
    };
    let (ints, floats) = drawn(1.0, glass);
    assert_eq!(ints[2], wire::BACKDROP);
    assert_eq!(floats[8..13], [13.0, 13.0, 47.0, 37.0, 2.0]);
    assert_eq!(floats[25..], [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    let (_, turned) = drawn(1.0, |list| {
        list.push_transform(
            Transform::new()
                .rotate(90.0)
                .around(Point { x: 30.0, y: 25.0 }),
        );
        glass(list);
        list.pop_transform();
    });
    let near = |edge: usize, to: f32| (turned[17 + edge] - to).abs() <= 2.0;
    assert!(near(0, 18.0) && near(1, 8.0) && near(2, 42.0) && near(3, 42.0));

    let in_filter = commands_of(|list| {
        list.push_filter(Filter::new().blur(1.0));
        list.push_op(fill(0.0, 0.0, 40.0, 40.0));
        glass(list);
        list.pop_filter();
    });
    assert!(!in_filter.contains(&wire::BACKDROP));
}

#[test]
fn a_hosted_view_hides_while_a_node_around_it_is_filtered() {
    let (_, hides) = with_external(seven(), 1.0, |list, view| {
        list.push_filter(Filter::new().grayscale(1.0));
        list.push_op(view(SLOT, Corners::ZERO));
        list.pop_filter();
    });
    assert!(hides);
}

proptest! {
    #[test]
    fn no_filter_is_too_wild_for_the_encoder(
        maps in prop::collection::vec(prop::array::uniform6(prop::num::f32::ANY), 1..3),
        numbers in prop::collection::vec(prop::num::f32::ANY, 4),
    ) {
        let filter = Filter::new().blur(numbers[0]).contrast(numbers[1]);
        let filter = filter.saturate(numbers[2]).brightness(numbers[3]);
        let (_, floats) = drawn(1.5, |list| {
            for (at, [xx, xy, yx, yy, dx, dy]) in maps.iter().copied().enumerate() {
                list.push_op(fill(0.0, 0.0, 30.0, 20.0));
                list.push_transform(Affine { xx, xy, yx, yy, dx, dy });
                list.push_backdrop(filter);
                if at == 1 {
                    list.push_filter(filter);
                    list.push_op(fill(-5.0, 12.0, 30.0, 20.0));
                    list.push_backdrop(filter);
                    list.pop_filter();
                }
            }
            for _ in &maps {
                list.pop_transform();
            }
        });
        prop_assert!(floats.iter().all(|float| float.is_finite()));
    }
}
