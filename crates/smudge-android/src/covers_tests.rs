use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayList, External, ExternalTable, PaintOp};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::style::Edges;
use smudge_test::drawn::drawn_at;
use smudge_text::{TextLayout, TextStyle, TextSystem};

use crate::encode::{Encoder, Place, Source};
use crate::wire;

const RED: Color = Color::rgb(255, 0, 0);
const CLEAR: Color = Color::rgba(0, 0, 0, 0);

/// Where the picture has the view that hides, on a surface of 100 by 80.
const VIEW: Rect = Rect::new(10.0, 20.0, 60.0, 50.0);

fn source(number: i32, yields: bool) -> Rc<Source> {
    let source = Rc::new(Source::new(number));
    source.yields.set(yields);
    source
}

fn place(source: &Rc<Source>, slot: u32) -> Rc<dyn Any> {
    Rc::new(Place {
        source: Rc::clone(source),
        width: 0,
        mirrored: false,
        slot,
    })
}

/// Returns whether each view shows in a picture that `build` makes with an
/// operation for each of `places`.
fn shown<const N: usize>(
    places: [Rc<dyn Any>; N],
    build: impl FnOnce(&mut DisplayList, [&dyn Fn(Rect) -> PaintOp; N]),
) -> Vec<bool> {
    let mut externals = ExternalTable::default();
    let ops = places.map(|place| {
        let id = externals.insert(Rc::new(External::new(1, 0, None, Some(place))));
        move |rect| PaintOp::External {
            rect,
            radius: Corners::ZERO,
            id,
        }
    });
    let mut list = DisplayList::new();
    build(&mut list, ops.each_ref().map(|op| op as _));
    drawn_views(&list, &externals, 1.0)
}

/// Returns whether each view of a picture shows on a surface of 100 by 80 pixels.
fn drawn_views(list: &DisplayList, externals: &ExternalTable, scale: f32) -> Vec<bool> {
    let frame = FrameOutput {
        list,
        externals,
        damage: &[],
        full: true,
        clear_color: CLEAR,
        scale,
    };
    let mut encoder = Encoder::new();
    encoder.encode(&frame, None, (100, 80));
    let ints: Vec<_> = encoder.ints().iter().map(Cell::get).collect();
    let records = &ints[ints[wire::BITMAPS] as usize..];
    let records = records
        .chunks(9)
        .take_while(|record| record[0] == wire::PLACE);
    records.map(|record| record[6] != 0).collect()
}

/// Returns whether the view at [`VIEW`] hides below what `build` draws.
fn hides(build: impl FnOnce(&mut DisplayList)) -> bool {
    let shown = shown([place(&source(7, true), 1)], |list, [view]| {
        list.push_op(view(VIEW));
        build(list);
    });
    shown == [false]
}

fn below(op: PaintOp) -> bool {
    hides(|list| list.push_op(op))
}

fn fill(rect: Rect, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

fn border(rect: Rect, width: f32, color: Color) -> PaintOp {
    PaintOp::StrokeRect {
        rect,
        radius: Corners::ZERO,
        width,
        brush: color.into(),
    }
}

fn path(rect: Rect) -> Path {
    let at = |x, y| Point { x, y };
    Path::line(at(rect.x0, rect.y0), at(rect.x1, rect.y1))
}

#[test]
fn what_paints_on_a_view_hides_it() {
    let inside = Rect::new(30.0, 30.0, 36.0, 36.0);
    assert!(below(fill(inside, RED)));
    assert!(below(fill(inside, Color::rgba(0, 0, 0, 1))));
    assert!(below(PaintOp::Path(Arc::new(PathPaint::stroked(
        path(inside),
        Stroke::new(1.0, RED)
    )))));
    let image = Image::from_premultiplied_rgba(1, 1, vec![255; 4]).expect("one pixel");
    let picture = |tint| PaintOp::Image {
        rect: inside,
        radius: Corners::ZERO,
        image: image.clone(),
        tint,
    };
    assert!(below(picture(None)));
    assert!(!below(picture(Some(CLEAR))));
    assert!(!below(fill(inside, CLEAR)));
    assert!(!below(PaintOp::Path(Arc::new(PathPaint::stroked(
        path(inside),
        Stroke::new(1.0, CLEAR)
    )))));
    assert!(!below(PaintOp::Shadow {
        rect: inside,
        radius: 0.0,
        blur: 8.0,
        color: RED,
    }));
}

#[test]
fn text_hides_a_view_with_its_ink_alone() {
    TextSystem::bundled_only().install();
    let layout = TextLayout::new("Hello", &TextStyle::default(), None);
    let [run, clear] =
        [RED, CLEAR].map(|color| drawn_at(layout.paint_runs(), Point::default(), color).remove(0));
    let high = run.ink_bounds.height();
    let at = |y: f32| {
        let run = run.clone();
        let y = y - run.ink_bounds.y0;
        hides(|list| {
            list.push_offset(Point { x: 20.0, y });
            list.push_op(run.op());
            list.pop_offset();
        })
    };
    assert!(at(VIEW.y0));
    assert!(!hides(|list| {
        list.push_offset(Point { x: 20.0, y: 25.0 });
        list.push_op(clear.clone().op());
        list.pop_offset();
    }));
    assert!(!at(VIEW.y0 - high + 1.0));
    assert!(!at(VIEW.y1 - 1.0));
}

#[test]
fn what_is_beside_or_below_a_view_leaves_it() {
    for rect in [
        Rect::new(0.0, 0.0, 100.0, 20.4),
        Rect::new(0.0, 49.6, 100.0, 80.0),
        Rect::new(0.0, 0.0, 10.4, 80.0),
    ] {
        assert!(!below(fill(rect, RED)));
    }
    let shown = shown([place(&source(7, true), 1)], |list, [view]| {
        list.push_op(fill(VIEW, RED));
        list.push_op(view(VIEW));
    });
    assert_eq!(shown, [true]);
}

#[test]
fn a_line_over_a_view_leaves_it() {
    assert!(!below(fill(Rect::new(56.0, 0.0, 60.0, 80.0), RED)));
    assert!(!below(fill(Rect::new(0.0, 30.0, 100.0, 34.0), RED)));
    assert!(below(fill(Rect::new(55.0, 0.0, 60.0, 80.0), RED)));
    assert!(below(fill(Rect::new(58.0, 0.0, 80.0, 80.0), RED)));
}

#[test]
fn a_border_hides_a_view_where_it_is_wide() {
    let around = Rect::new(5.0, 15.0, 65.0, 55.0);
    assert!(!below(border(VIEW, 4.0, RED)));
    assert!(!below(border(around, 5.0, RED)));
    assert!(below(border(around, 8.0, RED)));
    assert!(!below(border(around, 8.0, CLEAR)));
    assert!(!hides(|list| {
        list.push_offset(Point { x: 20.0, y: 10.0 });
        list.push_op(border(Rect::new(-15.0, 5.0, 45.0, 45.0), 5.0, RED));
        list.pop_offset();
    }));
    let sided = |widths| {
        below(PaintOp::StrokeSides {
            rect: VIEW,
            radius: Corners::ZERO,
            widths,
            brush: RED.into(),
        })
    };
    assert!(!sided(Edges::all(2.0)));
    for side in 0..4 {
        let width = |at| if at == side { 6.0 } else { 1.0 };
        assert!(sided(Edges {
            left: width(0),
            top: width(1),
            right: width(2),
            bottom: width(3),
        }));
    }
}

#[test]
fn the_arc_of_a_wide_border_covers_and_what_it_surrounds_does_not() {
    let ring = |view: Rect, color: Color| {
        let shown = shown([place(&source(7, true), 1)], |list, [host]| {
            list.push_op(host(view));
            list.push_op(PaintOp::StrokeRect {
                rect: Rect::new(0.0, 0.0, 80.0, 80.0),
                radius: Corners::all(100.0),
                width: 8.0,
                brush: color.into(),
            });
        });
        shown == [false]
    };
    assert!(ring(Rect::new(12.0, 12.0, 16.0, 16.0), RED));
    assert!(ring(Rect::new(24.0, 9.0, 34.0, 13.0), RED));
    assert!(ring(Rect::new(60.0, 60.0, 68.0, 68.0), RED));
    assert!(!ring(Rect::new(18.0, 18.0, 62.0, 62.0), RED));
    assert!(!ring(Rect::new(35.0, 8.0, 45.0, 72.0), RED));
    assert!(!ring(Rect::new(12.0, 12.0, 16.0, 16.0), CLEAR));
}

#[test]
fn only_what_is_on_the_window_covers() {
    let mut externals = ExternalTable::default();
    let view = External::new(1, 0, None, Some(place(&source(7, true), 1)));
    let id = externals.insert(Rc::new(view));
    let mut list = DisplayList::new();
    list.push_op(PaintOp::External {
        rect: Rect::new(40.0, 0.0, 60.0, 20.0),
        radius: Corners::ZERO,
        id,
    });
    list.push_op(fill(Rect::new(52.0, 0.0, 58.0, 20.0), RED));
    assert_eq!(drawn_views(&list, &externals, 1.0), [false]);
    assert_eq!(drawn_views(&list, &externals, 2.0), [true]);
}

#[test]
fn the_picture_that_stands_in_for_other_content_covers() {
    let mut externals = ExternalTable::default();
    let mut add = |external| externals.insert(Rc::new(external));
    let image = Image::from_premultiplied_rgba(1, 1, vec![255; 4]).expect("one pixel");
    let texture = || -> Option<Rc<dyn Any>> { Some(Rc::new("a texture")) };
    let view = add(External::new(1, 0, None, Some(place(&source(7, true), 1))));
    let drawn = add(External::new(2, 0, Some(image), texture()));
    let blank = add(External::new(3, 0, None, texture()));
    let op = |id| PaintOp::External {
        rect: VIEW,
        radius: Corners::ZERO,
        id,
    };
    for (above, shows) in [(drawn, false), (blank, true)] {
        let mut list = DisplayList::new();
        list.push_op(op(view));
        list.push_op(op(above));
        assert_eq!(drawn_views(&list, &externals, 1.0), [shows]);
    }
}

#[test]
fn what_the_scopes_around_it_hide_or_move_away_covers_nothing() {
    let all = Rect::new(0.0, 0.0, 100.0, 80.0);
    let beside = Rect::new(60.0, 0.0, 100.0, 80.0);
    assert!(!hides(|list| {
        list.push_clip(beside);
        list.push_clip(all);
        list.push_op(fill(all, RED));
        list.pop_clip();
        list.pop_clip();
    }));
    assert!(hides(|list| {
        list.push_rounded_clip(beside, Corners::all(4.0));
        list.pop_clip();
        list.push_op(fill(all, RED));
    }));
    for (opacity, covers) in [(0.0, false), (0.001, false), (0.1, true)] {
        let hidden = hides(|list| {
            list.push_group(opacity);
            list.push_group(1.0);
            list.push_op(fill(all, RED));
            list.pop_group();
            list.push_op(fill(all, RED));
            list.pop_group();
        });
        assert_eq!(hidden, covers);
    }
    assert!(hides(|list| {
        list.push_group(0.0);
        list.pop_group();
        list.push_op(fill(all, RED));
    }));
    let away = Point { x: 0.0, y: 60.0 };
    assert!(!hides(|list| {
        list.push_offset(away);
        list.push_op(fill(all, RED));
        list.pop_offset();
        list.push_place(away);
        list.push_op(fill(all, RED));
        list.pop_place();
    }));
    assert!(hides(|list| {
        list.push_place(away);
        list.pop_place();
        list.push_op(fill(Rect::new(0.0, 0.0, 100.0, 30.0), RED));
    }));
}

#[test]
fn only_the_part_of_a_view_that_shows_can_be_covered() {
    let shown = shown([place(&source(7, true), 1)], |list, [view]| {
        list.push_clip(Rect::new(0.0, 0.0, 100.0, 40.0));
        list.push_op(view(VIEW));
        list.pop_clip();
        list.push_op(fill(Rect::new(0.0, 40.0, 100.0, 80.0), RED));
    });
    assert_eq!(shown, [true]);
}

#[test]
fn a_view_that_did_not_ask_for_it_shows_below_everything() {
    let places = [place(&source(7, false), 1), place(&source(8, true), 1)];
    let shown = shown(places, |list, [stays, hides]| {
        list.push_op(stays(VIEW));
        list.push_op(hides(VIEW));
        list.push_op(fill(VIEW, RED));
    });
    assert_eq!(shown, [true, false]);
}

#[test]
fn a_view_hides_below_another_one_that_shows() {
    let top = source(8, false);
    let places = || [place(&source(7, true), 1), place(&top, 1), place(&top, 2)];
    let both = shown(places(), |list, [view, top, _]| {
        list.push_op(view(VIEW));
        list.push_op(top(VIEW));
    });
    assert_eq!(both, [false, true]);
    let elsewhere = shown(places(), |list, [view, top, again]| {
        list.push_op(top(Rect::new(70.0, 0.0, 100.0, 80.0)));
        list.push_op(view(VIEW));
        list.push_op(again(VIEW));
    });
    assert_eq!(elsewhere, [true, true]);
}

#[test]
fn a_view_stays_when_only_another_element_for_it_is_covered() {
    let view = source(7, true);
    let shown = shown(
        [place(&view, 1), place(&view, 2)],
        |list, [first, second]| {
            let empty = Rect::new(70.0, 20.0, 90.0, 50.0);
            list.push_op(first(VIEW));
            list.push_op(second(empty));
            list.push_op(fill(empty, RED));
        },
    );
    assert_eq!(shown, [true]);
}

#[test]
fn a_view_that_is_covered_is_in_no_element_until_it_shows_again() {
    let source = source(7, true);
    let draw = |covered: bool| {
        shown([place(&source, 3)], |list, [view]| {
            list.push_op(view(VIEW));
            if covered {
                list.push_op(fill(VIEW, RED));
            }
        });
        source.shown.get()
    };
    assert_eq!([draw(false), draw(true), draw(false)], [3, 0, 3]);
}
