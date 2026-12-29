use std::rc::Rc;

use smudge_core::app::FrameOutput;
use smudge_core::brush::Gradient;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::paint::{DisplayList, External, ExternalTable, PaintOp};

use super::Bars;

const NIGHT: Color = Color::rgb(24, 26, 32);
const HEADER: Rect = Rect::new(0.0, 0.0, 100.0, 60.0);
const ALL: Rect = Rect::new(0.0, 0.0, 100.0, 200.0);

fn fill(rect: Rect, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

/// What `bars` reads from a picture over white, on a screen of 100 by 200
/// logical pixels with bars of 24 and 16.
fn next(bars: &mut Bars, build: impl FnOnce(&mut DisplayList)) -> [bool; 2] {
    let mut list = DisplayList::new();
    build(&mut list);
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: false,
        clear_color: Color::WHITE,
        scale: 2.0,
    };
    bars.read(&frame, (200, 400), [24.0, 16.0])
}

fn read(build: impl FnOnce(&mut DisplayList)) -> [bool; 2] {
    next(&mut Bars::default(), build)
}

#[test]
fn the_last_rectangle_behind_a_whole_bar_decides() {
    assert_eq!(read(|_| {}), [true, true]);
    assert_eq!(read(|list| list.push_op(fill(ALL, NIGHT))), [false, false]);
    let header = read(|list| {
        list.push_op(fill(ALL, NIGHT));
        list.push_op(fill(HEADER, Color::WHITE));
    });
    assert_eq!(header, [true, false]);
    let footer = Rect::new(0.0, 184.2, 100.0, 200.0);
    let below = read(|list| list.push_op(fill(footer, NIGHT)));
    assert_eq!(below, [true, false], "a rounded edge still counts");
}

#[test]
fn what_covers_a_part_or_no_plain_rectangle_does_not_count() {
    for part in [
        Rect::new(0.0, 0.0, 100.0, 20.0),
        Rect::new(20.0, 0.0, 100.0, 60.0),
        Rect::new(0.0, 4.0, 100.0, 60.0),
    ] {
        assert_eq!(read(|list| list.push_op(fill(part, NIGHT))), [true, true]);
    }
    let rounded = PaintOp::FillRect {
        rect: HEADER,
        radius: Corners::all(8.0),
        brush: NIGHT.into(),
    };
    assert_eq!(read(|list| list.push_op(rounded)), [true, true]);
    let id = ExternalTable::default().insert(Rc::new(External::new(1, 0, None, None)));
    let hosted = PaintOp::External {
        rect: ALL,
        radius: Corners::ZERO,
        id,
    };
    let above = read(|list| {
        list.push_op(fill(ALL, NIGHT));
        list.push_op(hosted);
    });
    assert_eq!(above, [false, false]);
    let cut = read(|list| {
        list.push_clip(Rect::new(0.0, 0.0, 50.0, 200.0));
        list.push_op(fill(ALL, NIGHT));
        list.pop_clip();
    });
    assert_eq!(cut, [true, true]);
    let cut = read(|list| {
        list.push_rounded_clip(ALL, Corners::all(8.0));
        list.push_op(fill(ALL, NIGHT));
        list.pop_clip();
    });
    assert_eq!(cut, [true, true]);
}

#[test]
fn what_scrolls_does_not_count_and_a_row_with_a_place_does() {
    let scrolled = read(|list| {
        list.push_offset(Point { x: 0.0, y: -10.0 });
        list.push_op(fill(ALL, NIGHT));
        list.pop_offset();
        list.push_op(fill(Rect::new(0.0, 180.0, 100.0, 200.0), NIGHT));
    });
    assert_eq!(scrolled, [true, false]);
    let placed = read(|list| {
        list.push_place(Point { x: 0.0, y: 140.0 });
        list.push_op(fill(HEADER, NIGHT));
        list.pop_place();
    });
    assert_eq!(placed, [true, false]);
}

#[test]
fn a_group_counts_as_much_as_it_shows() {
    for (opacity, light) in [(0.1, true), (0.9, false)] {
        let group = read(|list| {
            list.push_group(opacity);
            list.push_op(fill(ALL, Color::WHITE));
            list.push_op(fill(ALL, Color::BLACK));
            list.pop_group();
        });
        assert_eq!(group, [light; 2], "{opacity}");
    }
}

#[test]
fn a_fade_changes_the_icons_once_in_each_direction() {
    let mut bars = Bars::default();
    let mut shade = |alpha: u8| {
        next(&mut bars, |list| {
            list.push_op(fill(ALL, Color::rgba(0, 0, 0, alpha)));
        })
    };
    let there: Vec<u8> = (0..=200).collect();
    let back: Vec<u8> = (0..=200).rev().collect();
    for (fade, ends) in [(there, false), (back, true)] {
        let mut last = !ends;
        let mut changes = 0;
        for alpha in fade {
            for near in [alpha, alpha.saturating_sub(4), alpha + 4] {
                let [top, bottom] = shade(near);
                assert_eq!(top, bottom);
                changes += u32::from(top != last);
                last = top;
            }
        }
        assert_eq!((changes, last), (1, ends));
    }
}

#[test]
fn icons_are_dark_where_black_shows_better() {
    for (color, light) in [
        (Color::WHITE, true),
        (Color::rgb(255, 214, 10), true),
        (Color::rgb(120, 200, 120), true),
        (Color::BLACK, false),
        (Color::rgb(40, 90, 220), false),
        (NIGHT, false),
    ] {
        let icons = read(|list| list.push_op(fill(ALL, color)));
        assert_eq!(icons, [light; 2], "{color:?}");
    }
}

#[test]
fn a_gradient_counts_with_its_color_behind_each_bar() {
    let down = Gradient::linear(Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 180.0 });
    let down = down.with_stop(0.0, NIGHT).with_stop(1.0, Color::WHITE);
    let shown = |place: f32| {
        read(|list| {
            list.push_place(Point { x: 0.0, y: place });
            list.push_op(PaintOp::FillRect {
                rect: Rect::new(0.0, -place, 100.0, 200.0 - place),
                radius: Corners::ZERO,
                brush: down.clone().into(),
            });
            list.pop_place();
        })
    };
    assert_eq!(shown(0.0), [false, true]);
    assert_eq!(shown(-180.0), [true, true], "the gradient lies above");
}
