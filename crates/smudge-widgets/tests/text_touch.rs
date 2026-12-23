//! Selecting by touch in a text field that lies in a scrolling list.

use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::Element;
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::InputEvent;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, TextAffinity, TextOffset};
use smudge_core::style::{Edges, Length, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::text_area;
use smudge_widgets::{
    ListScroll, ScrollExt, column, number_field, scroll, virtual_list_keyed_with_scroll,
};

const LONG: Duration = Duration::from_millis(500);
const TICK: Duration = Duration::from_millis(16);

/// The selected bytes in the only text field of the app, in text order.
fn selection(harness: &mut Harness) -> (usize, usize) {
    let nodes = harness.app().semantics_nodes();
    let selection = nodes
        .iter()
        .find_map(|node| node.text_selection)
        .expect("a text field");
    let (anchor, focus) = (selection.anchor.byte, selection.focus.byte);
    (anchor.min(focus), anchor.max(focus))
}

/// The boxes of the handles that show, from left to right.
fn handles(harness: &mut Harness) -> Vec<Rect> {
    let mut boxes = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.ends_with("Knob") && !rect.is_empty() {
            boxes.push(rect);
        }
    });
    boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    boxes
}

/// Where a handle touches the text.
fn tip(handle: Rect) -> Point {
    Point {
        x: (handle.x0 + handle.x1) * 0.5,
        y: handle.y0,
    }
}

/// Where a finger grabs the handle that hangs to the left or to the right of
/// its tip.
fn grip(handle: Rect, right: bool) -> Point {
    let tip = tip(handle);
    Point {
        x: (tip.x + if right { 10.0 } else { -10.0 }).max(1.0),
        y: tip.y + 12.0,
    }
}

fn moved(point: Point, x: f32, y: f32) -> Point {
    Point {
        x: point.x + x,
        y: point.y + y,
    }
}

/// A list of fields that scrolls, with the offset of the list.
fn fields(first: &str) -> (Harness, RwSignal<f32>) {
    let offset = RwSignal::new(0.0_f32);
    let shown = offset.clone();
    let first = String::from(first);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let mut list = column().child(panel().height(px(40.0)).shrink(0.0));
        list = list.child(
            text_area(RwSignal::new(first.clone()))
                .width(px(200.0))
                .shrink(0.0),
        );
        for _ in 0..20 {
            list = list.child(panel().height(px(40.0)).shrink(0.0));
        }
        panel()
            .column()
            .child(panel().height(px(20.0)).shrink(0.0))
            .child(scroll(list).offset(shown.clone()).height(px(120.0)))
    });
    harness.settle();
    (harness, offset)
}

#[test]
fn a_pan_that_starts_on_a_field_scrolls_the_list_and_selects_nothing() {
    let (mut harness, offset) = fields("hello brave new world");
    let point = Point { x: 60.0, y: 70.0 };
    harness.touch_down(1, point);
    harness.touch_move(1, moved(point, 0.0, -30.0));
    harness.settle();
    harness.touch_cancel(1);
    harness.settle();
    assert!(offset.get() > 10.0);
    let (start, end) = selection(&mut harness);
    assert_eq!(start, end);
    assert!(handles(&mut harness).is_empty());

    offset.set(0.0);
    harness.settle();
    harness.touch_down(1, point);
    harness.advance(LONG);
    harness.touch_move(1, moved(point, 60.0, -9.0));
    harness.settle();
    assert_eq!(offset.get(), 0.0, "the drag belongs to the selection");
    let (start, end) = selection(&mut harness);
    assert!(end - start > 6, "{start}..{end}");
    harness.touch_up(1, point);
}

#[test]
fn a_sideways_swipe_over_a_field_in_a_list_does_not_focus_it() {
    let (mut harness, _) = fields("hello brave new world");
    let point = Point { x: 60.0, y: 70.0 };
    harness.touch_down(1, point);
    harness.touch_move(1, moved(point, 60.0, 0.0));
    harness.touch_up(1, moved(point, 60.0, 0.0));
    harness.settle();
    harness.type_text("X");
    let nodes = harness.app().semantics_nodes();
    let field = nodes
        .iter()
        .find(|node| node.role == Role::MultilineTextInput);
    let value = field.and_then(|node| node.value.clone());
    assert_eq!(value.as_deref(), Some("hello brave new world"));
}

#[test]
fn handles_follow_the_list_and_hide_with_their_line() {
    let (mut harness, offset) = fields("hello brave new world");
    let point = Point { x: 60.0, y: 70.0 };
    harness.touch_down(1, point);
    harness.advance(LONG);
    harness.touch_up(1, point);
    harness.settle();
    let before = handles(&mut harness);
    assert_eq!(before.len(), 2);
    offset.set(20.0);
    harness.frame();
    let after = handles(&mut harness);
    assert_eq!(after.len(), 2);
    let moved = before[0].y0 - after[0].y0;
    assert!((moved - 20.0).abs() < 0.01, "in the same frame: {moved}");
    harness.assert_matches_full_repaint();
    offset.set(70.0);
    harness.frame();
    assert!(handles(&mut harness).is_empty(), "the line is out of sight");
    harness.assert_matches_full_repaint();
    offset.set(0.0);
    harness.frame();
    assert_eq!(handles(&mut harness), before);
}

#[test]
fn a_view_around_the_field_scrolls_for_a_handle_past_its_edge() {
    let text = (0..30)
        .map(|line| format!("row{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    for handle in [false, true] {
        let (mut harness, offset) = fields(&text);
        let point = Point { x: 10.0, y: 70.0 };
        harness.touch_down(1, point);
        harness.advance(LONG);
        let mut finger = point;
        if handle {
            harness.touch_up(1, point);
            harness.settle();
            finger = grip(handles(&mut harness)[1], true);
            harness.touch_down(1, finger);
        }
        let (_, before) = selection(&mut harness);
        harness.touch_move(1, Point { y: 170.0, ..finger });
        for _ in 0..40 {
            harness.advance(TICK);
        }
        let (_, first) = selection(&mut harness);
        let scrolled = offset.get();
        assert!(scrolled > 50.0, "{scrolled}");
        for _ in 0..20 {
            harness.advance(TICK);
        }
        let (_, second) = selection(&mut harness);
        assert!(
            before < first && first < second,
            "{before} {first} {second}"
        );
        harness.touch_up(1, finger);
    }
}

/// A text area higher than the view around it, which starts `header` below
/// the top of the window and ends at its bottom.
fn tall(header: f32) -> (Harness, RwSignal<f32>) {
    let text = (0..60)
        .map(|line| format!("row{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let offset = RwSignal::new(300.0_f32);
    let shown = offset.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let area = text_area(RwSignal::new(text.clone())).width(px(200.0));
        panel()
            .column()
            .child(panel().height(px(header)).shrink(0.0))
            .child(
                scroll(column().child(area.shrink(0.0)))
                    .offset(shown.clone())
                    .height(px(200.0 - header)),
            )
    });
    harness.settle();
    offset.set(300.0);
    harness.settle();
    (harness, offset)
}

#[test]
fn a_view_that_ends_at_the_window_scrolls_near_its_edge() {
    for (header, up) in [(0.0, false), (0.0, true), (60.0, true)] {
        for handle in [false, true] {
            let (mut harness, offset) = tall(header);
            let point = Point { x: 10.0, y: 130.0 };
            harness.touch_down(1, point);
            harness.advance(LONG);
            harness.settle();
            let mut finger = point;
            if handle {
                harness.touch_up(1, point);
                harness.settle();
                let boxes = handles(&mut harness);
                finger = grip(boxes[usize::from(!up)], !up);
                harness.touch_down(1, finger);
            }
            let to = Point {
                y: if up { header * 0.5 + 4.0 } else { 196.0 },
                ..finger
            };
            harness.touch_move(1, to);
            harness.settle();
            let start = offset.get();
            let before = selection(&mut harness);
            for _ in 0..40 {
                harness.advance(TICK);
                if handle {
                    let held = handles(&mut harness);
                    let seen = held
                        .iter()
                        .any(|handle| (header..=200.0).contains(&handle.y0));
                    assert!(seen, "the held handle stays in sight: {held:?}");
                }
            }
            let moved = if up {
                start - offset.get()
            } else {
                offset.get() - start
            };
            assert!(
                moved > 30.0,
                "header {header} up {up} handle {handle}: {moved}"
            );
            let after = selection(&mut harness);
            assert!(
                if up {
                    after.0 < before.0
                } else {
                    after.1 > before.1
                },
                "{before:?} then {after:?}"
            );
            harness.touch_up(1, to);
        }
    }
}

#[test]
fn a_mouse_near_the_edge_of_a_view_scrolls_nothing() {
    let (mut harness, offset) = tall(0.0);
    harness.button_down(Point { x: 10.0, y: 100.0 });
    harness.move_to(Point { x: 40.0, y: 196.0 });
    let start = offset.get();
    for _ in 0..20 {
        harness.advance(TICK);
    }
    assert_eq!(offset.get(), start);
}

#[test]
fn a_number_field_is_selected_as_a_whole() {
    let value = RwSignal::new(-25.0_f64);
    let mut harness = Harness::new(200.0, 60.0, 1.0, move || {
        panel().child(number_field("Level", value.clone(), -100.0..=100.0, 1.0))
    });
    harness.settle();
    let point = Point { x: 20.0, y: 30.0 };
    harness.touch_down(1, point);
    harness.advance(LONG);
    harness.touch_up(1, point);
    harness.settle();
    assert_eq!(selection(&mut harness), (0, 3));
}

/// Where the focused field says its carets, the text it has selected and its
/// visible part are in the window, and where its handles are.
fn told(harness: &mut Harness) -> (Vec<Rect>, Vec<Rect>) {
    let app = harness.app();
    let key = app.editor_key(app.root_surface()).expect("a focused field");
    let field = app.focused_editor(key).expect("the key is current");
    let (start, end) = field.span().selection();
    let carets = [0, start, end].map(|byte| {
        let affinity = TextAffinity::Downstream;
        let caret = field.caret_rect(TextOffset { byte, affinity });
        caret.expect("the field is laid out")
    });
    let mut parts = Vec::new();
    field.range_rects(start..end, &mut parts);
    let parts = parts.iter().map(|part| part.rect);
    let rects = carets.into_iter().chain(parts).chain([field.visible()]);
    let rects = rects
        .map(|rect| field.to_surface().map_rect(rect))
        .collect();
    (rects, handles(harness))
}

/// A row with a field, which is 60 logical pixels tall.
fn field_row() -> Element<Panel> {
    let field = text_area(RwSignal::new(String::from("hello brave new world")));
    panel()
        .column()
        .padding(px(10.0))
        .height(px(60.0))
        .shrink(0.0)
        .child(field.width(px(120.0)).height(px(40.0)))
}

/// The pixels leave out the scroll bar at the right edge.
#[test]
fn a_field_in_a_row_far_down_tells_and_draws_its_text_where_it_shows() {
    let index = ListScroll::new();
    let list = index.clone();
    let mut listed = Harness::new(200.0, 300.0, 1.0, move || {
        let row = |key: &u64| match key {
            800 => field_row(),
            _ => panel().height(px(60.0)),
        };
        let keys = || (0..1000).collect::<Rc<[u64]>>();
        virtual_list_keyed_with_scroll(keys, |key| *key, 60.0, row, None, &list).height(px(300.0))
    });
    let top = RwSignal::new(100.0);
    let above = top.clone();
    let mut alone = Harness::new(200.0, 300.0, 1.0, move || {
        let above = above.clone();
        let place = move || Edges {
            top: px(above.get()),
            right: px(0.0),
            bottom: Length::Auto,
            left: px(0.0),
        };
        let row = field_row().absolute().inset(place);
        panel().height(px(300.0)).clip(true).child(row)
    });
    let start = 800.0 * 60.0;
    listed.settle();
    index.seek(start - top.get());
    listed.settle();
    for harness in [&mut listed, &mut alone] {
        harness.settle();
        let word = Point { x: 60.0, y: 120.0 };
        harness.touch_down(1, word);
        harness.advance(LONG);
        harness.touch_up(1, word);
        harness.settle();
        assert_eq!(handles(harness).len(), 2);
        harness.move_to(Point { x: 180.0, y: 290.0 });
    }
    for by in [0.0, 7.0, -30.0, 100.0, 40.0] {
        listed.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: by },
        });
        top.set(top.get() - by);
        listed.settle();
        alone.settle();
        assert_eq!(index.offset(), start - top.get());
        assert_eq!(told(&mut listed), told(&mut alone), "at {}", top.get());
        let shown = (0..300).flat_map(|y| (0..180).map(move |x| (x, y)));
        let other = shown.filter(|(x, y)| listed.pixel(*x, *y) != alone.pixel(*x, *y));
        assert_eq!(other.collect::<Vec<_>>(), [], "at {}", top.get());
    }
}
