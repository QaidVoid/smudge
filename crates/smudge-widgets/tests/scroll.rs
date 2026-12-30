//! Whole-frame behavior of the scroll view, driven through the headless
//! harness.
//!
//! The tests give the content rows distinct heights so their rectangles can be
//! told apart. They settle the harness after mounting and after every change,
//! because the view measures its heights when it paints, so the thumb and the
//! clamp follow a size one frame after the frame that painted it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, IntoElement, for_each};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Direction, Edges, Length, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextSystem, text_input};

use smudge_widgets::{ScrollAxis, ScrollExt, button, column, scroll};

/// A content row with a distinct height and fill, so its rectangle can be
/// told apart from its neighbors by height alone.
fn row(height: f32, color: Color) -> Element<Panel> {
    panel().height(px(height)).background(color)
}

/// One visible node: its depth, its widget type's short name and its
/// absolute rectangle.
#[derive(Clone, Debug)]
struct Node {
    /// The depth in the tree, with the root at zero.
    depth: usize,
    /// The last path segment of the widget's type name.
    name: String,
    /// The node's absolute rectangle.
    rect: Rect,
}

/// Every visible node, in paint order.
fn nodes(harness: &mut Harness) -> Vec<Node> {
    let mut nodes = Vec::new();
    harness.app().visit_nodes(|depth, type_name, rect| {
        let name = type_name.rsplit("::").next().unwrap_or(type_name);
        nodes.push(Node {
            depth,
            name: name.to_owned(),
            rect,
        });
    });
    nodes
}

/// The content rows of the three-row scene, told apart by height.
fn content_rows(harness: &mut Harness) -> Vec<Rect> {
    let heights = [60.0, 61.0, 62.0];
    let mut rows: Vec<Rect> = nodes(harness)
        .into_iter()
        .filter(|node| node.name == "Panel" && heights.contains(&node.rect.height()))
        .map(|node| node.rect)
        .collect();
    rows.sort_by_key(|rect| rect.y0 as i64);
    rows
}

/// The scrollbar thumb of a view that is a child of the root: the panel that
/// hangs from the track, a child of the view.
fn thumb(harness: &mut Harness) -> Option<Rect> {
    nodes(harness)
        .into_iter()
        .find(|node| node.name == "Panel" && node.depth == 3 && node.rect.width() == 4.0)
        .map(|node| node.rect)
}

/// Reports whether two logical positions are the same point.
fn same_point(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
}

/// Wheels the view by `down` logical pixels, scrolling down when positive.
fn wheel(harness: &mut Harness, down: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: down },
    });
}

/// The three rows 60, 61 and 62 logical pixels tall, 183 in all.
fn three_rows() -> Element<impl smudge_core::widget::Widget> {
    column().children([
        row(60.0, Color::rgb(200, 0, 0)),
        row(61.0, Color::rgb(0, 200, 0)),
        row(62.0, Color::rgb(0, 0, 200)),
    ])
}

/// A scroll view of the three rows in a viewport 100 pixels tall, settled.
///
/// The root is a column so the view stretches to the window's width; in a row
/// parent a view takes its content's width.
fn tall_view() -> Harness {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel()
            .column()
            .child(scroll(three_rows()).height(px(100.0)))
    });
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn wheel_down_moves_the_content_up_without_layout() {
    let mut harness = tall_view();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    let report = harness.frame();

    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -30.0 }),
        "the first row moved up by the wheel delta, at {:?}",
        rows[0]
    );
    assert!(
        !report.layout_ran,
        "a scroll moves the content and the thumb without a layout pass"
    );
    assert_eq!(harness.settle(), 0, "the scroll settled in its own frame");
    harness.assert_matches_full_repaint();
}

#[test]
fn two_wheel_events_before_a_frame_add_up() {
    let mut harness = tall_view();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    wheel(&mut harness, 30.0);
    harness.frame();

    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -60.0 }),
        "both steps moved the content, first row at {:?}",
        rows[0]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn wheel_clamps_at_the_end_of_the_content() {
    let mut harness = tall_view();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    harness.frame();
    wheel(&mut harness, 1_000.0);
    harness.frame();

    // The content is 183 pixels in a 100 pixel viewport, so the furthest the
    // view can scroll is 83.
    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "the view stopped at the end of the content, first row at {:?}",
        rows[0]
    );
    assert!(
        same_point(rows[2].origin(), Point { x: 0.0, y: 38.0 }),
        "the last row's bottom edge meets the viewport, at {:?}",
        rows[2]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn an_offset_signal_jumps_to_a_clamped_position() {
    let offset = RwSignal::new(0.0);
    let signal = offset.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel()
            .column()
            .child(scroll(three_rows()).offset(signal).height(px(100.0)))
    });
    harness.frame();
    harness.settle();

    offset.set(1_000.0);
    harness.frame();
    harness.settle();

    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "the jump clamped to the end of the content, first row at {:?}",
        rows[0]
    );
    assert_eq!(
        offset.read(|value| *value),
        83.0,
        "the view wrote the clamped offset back to the signal"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_view_mounted_with_an_offset_opens_at_that_offset() {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(three_rows())
                .offset(RwSignal::new(40.0))
                .height(px(100.0)),
        )
    });
    harness.frame();

    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -40.0 }),
        "the first frame already shows the offset, first row at {:?}",
        rows[0]
    );

    harness.settle();

    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -40.0 }),
        "measuring the heights keeps an offset that fits, first row at {:?}",
        rows[0]
    );
}

#[test]
fn a_view_below_and_beside_other_content_scrolls_its_own_rows() {
    let mut harness = Harness::new(160.0, 200.0, 1.0, || {
        panel()
            .column()
            .child(panel().height(px(30.0)))
            .child(scroll(three_rows()).margin(px(10.0)).height(px(100.0)))
    });
    harness.frame();
    harness.settle();
    let view = nodes(&mut harness)
        .into_iter()
        .find(|node| node.name == "ScrollView")
        .expect("the view is laid out")
        .rect;
    harness.move_to(Point { x: 80.0, y: 80.0 });

    wheel(&mut harness, 30.0);
    harness.frame();

    let after = nodes(&mut harness)
        .into_iter()
        .find(|node| node.name == "ScrollView")
        .expect("the view is laid out")
        .rect;
    assert_eq!(after, view, "the view itself does not move when it scrolls");
    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 10.0, y: 10.0 }),
        "the first row moved up by the delta inside the view, at {:?}",
        rows[0]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_bordered_and_padded_view_scrolls_its_last_row_to_its_content_box() {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(three_rows())
                .border(3.0)
                .border_color(Color::BLACK)
                .padding(px(5.0))
                .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 1_000.0);
    harness.frame();
    harness.settle();

    // The content box is 100 - 2 * 3 - 2 * 5 = 84 pixels tall and starts 8
    // pixels down, so the last row's bottom edge rests at 92.
    let rows = content_rows(&mut harness);
    assert!(
        (rows[2].y1 - 92.0).abs() < 0.01,
        "the last row ends at the bottom of the content box, at {:?}",
        rows[2]
    );
    let thumb = thumb(&mut harness).expect("the content overflows");
    assert!(
        (thumb.y1 - 97.0).abs() < 0.01,
        "the thumb ends at the inside of the bottom border, at {thumb:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_button_below_the_fold_clicks_after_scrolling_to_it() {
    TextSystem::bundled_only().install();
    let presses = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&presses);
    let offset = RwSignal::new(0.0);
    let signal = offset.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(row(80.0, Color::rgb(200, 0, 0)))
                    .child(row(80.0, Color::rgb(0, 200, 0)))
                    .child(button("Press me").on_press(move || {
                        counted.set(counted.get() + 1);
                    })),
            )
            .offset(signal)
            .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();

    // The button sits below the fold. Jumping past its end clamps the offset,
    // and the clamped value is what the button's position is measured with.
    let button_rect = nodes(&mut harness)
        .into_iter()
        .filter(|node| node.name == "Panel" && node.rect.y0 >= 160.0)
        .map(|node| node.rect)
        .next()
        .expect("the button is laid out below the fold");
    offset.set(1_000.0);
    harness.frame();
    harness.settle();
    let scrolled_by = offset.read(|value| *value);

    harness.click(Point {
        x: 60.0,
        y: (button_rect.y0 + button_rect.y1) / 2.0 - scrolled_by,
    });

    assert_eq!(presses.get(), 1, "the press hit the scrolled button");
}

#[test]
fn scrolling_damages_only_the_scroll_viewport() {
    let mut harness = Harness::new(120.0, 100.0, 1.0, || {
        panel()
            .row()
            .child(
                scroll(column().children([
                    row(40.0, Color::rgb(200, 0, 0)),
                    row(40.0, Color::rgb(0, 200, 0)),
                    row(40.0, Color::rgb(0, 0, 200)),
                ]))
                .size(Size {
                    width: 60.0,
                    height: 100.0,
                }),
            )
            .child(
                panel()
                    .width(px(60.0))
                    .height(px(100.0))
                    .background(Color::rgb(255, 220, 0)),
            )
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 30.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    let report = harness.frame();

    assert!(!report.damage.is_empty(), "the scroll changed pixels");
    assert!(!report.full, "a scroll is never a full repaint");
    for rect in &report.damage {
        assert!(
            rect.x + rect.width <= 60,
            "the damage left the scroll viewport: {rect:?}"
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn the_thumb_hides_while_the_content_fits() {
    let mut harness = Harness::new(120.0, 100.0, 1.0, || {
        panel()
            .column()
            .child(scroll(column().child(row(40.0, Color::rgb(200, 0, 0)))).height(px(100.0)))
    });
    harness.frame();
    harness.settle();

    assert!(
        thumb(&mut harness).is_none(),
        "the thumb is hidden while the content fits"
    );
}

#[test]
fn the_thumb_shows_the_position_at_both_ends() {
    let mut harness = tall_view();
    let at_top = thumb(&mut harness).expect("the thumb is visible when the content overflows");
    assert!(
        same_point(
            at_top.origin(),
            Point {
                x: 120.0 - 2.0 - 4.0,
                y: 0.0,
            }
        ),
        "the thumb starts at the top right, at {at_top:?}"
    );
    let expected_length = 100.0 * 100.0 / 183.0;
    assert!(
        (at_top.height() - expected_length).abs() <= 1.0,
        "the thumb is the viewport's share of the content, at {at_top:?}"
    );

    harness.move_to(Point { x: 60.0, y: 50.0 });
    wheel(&mut harness, 1_000.0);
    harness.frame();

    let at_end = thumb(&mut harness).expect("the thumb is still visible at the end");
    // The offset maps onto the track the thumb's length leaves, so its bottom
    // edge lands exactly on the viewport's bottom edge at the end.
    assert!(
        (at_end.y1 - 100.0).abs() < 0.01,
        "the thumb ended at the bottom of the viewport, at {at_end:?}"
    );
    assert_eq!(
        at_end.x0, at_top.x0,
        "the thumb stays at the right edge while it moves"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn the_thumb_follows_a_viewport_that_grows_past_the_content() {
    let height = RwSignal::new(100.0);
    let bound = height.clone();
    let mut harness = Harness::new(120.0, 300.0, 1.0, move || {
        panel()
            .column()
            .child(scroll(three_rows()).height(move || px(bound.get())))
    });
    harness.frame();
    harness.settle();
    assert!(
        thumb(&mut harness).is_some(),
        "the content overflows at first"
    );

    height.set(250.0);
    harness.frame();
    harness.settle();

    assert!(
        thumb(&mut harness).is_none(),
        "the thumb hides once the content fits the taller view"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn wheel_does_nothing_while_the_content_fits() {
    let mut harness = Harness::new(120.0, 100.0, 1.0, || {
        panel()
            .column()
            .child(scroll(column().child(row(40.0, Color::rgb(200, 0, 0)))).height(px(100.0)))
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    let report = harness.frame();

    assert_eq!(report.nodes_painted, 0, "nothing moved, so nothing paints");
    assert!(report.damage.is_empty(), "no change, so no damage");
    assert!(
        !report.layout_ran,
        "the offset never moved, so no layout runs"
    );
}

#[test]
fn a_wheel_frame_repaints_no_node() {
    let mut harness = tall_view();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    let report = harness.frame();

    assert_eq!(
        report.nodes_painted, 0,
        "the content and the thumb move without any node repainting"
    );
    assert!(
        !report.damage.is_empty(),
        "the scroll damages where the ink moved"
    );
    harness.assert_matches_full_repaint();
}

/// A view of two rows with a badge that hangs off the view itself, outside
/// the flow, settled.
fn badged_view() -> Harness {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(column().children([
                row(60.0, Color::rgb(200, 0, 0)),
                row(61.0, Color::rgb(0, 200, 0)),
            ]))
            .height(px(100.0))
            .child(
                panel()
                    .width(px(16.0))
                    .height(px(16.0))
                    .background(Color::rgb(0, 0, 200))
                    .absolute()
                    .inset(Edges {
                        top: Length::px(4.0),
                        left: Length::px(4.0),
                        right: Length::Auto,
                        bottom: Length::Auto,
                    }),
            ),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

/// The badge of the badged view: the 16 by 16 panel hanging off the view.
fn badge(harness: &mut Harness) -> Rect {
    nodes(harness)
        .into_iter()
        .find(|node| node.name == "Panel" && node.rect.width() == 16.0)
        .expect("the badge is mounted")
        .rect
}

#[test]
fn an_absolute_child_stays_put_while_the_content_scrolls() {
    let mut harness = badged_view();
    let before = badge(&mut harness);
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    let report = harness.frame();

    assert_eq!(
        badge(&mut harness),
        before,
        "the scroll leaves the badge where its insets put it"
    );
    let rows = content_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -21.0 }),
        "the content moved under the badge, clamped to the 21 pixels of range, first row at {:?}",
        rows[0]
    );
    assert_eq!(report.nodes_painted, 0, "nothing needed repainting");
    harness.assert_matches_full_repaint();
}

/// A view with a second view nested between its rows, settled.
fn nested_views() -> Harness {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(
                column()
                    .child(row(60.0, Color::rgb(200, 0, 0)))
                    .child(
                        scroll(
                            column()
                                .child(row(40.0, Color::rgb(0, 200, 0)))
                                .child(row(41.0, Color::rgb(0, 0, 200))),
                        )
                        .height(px(50.0)),
                    )
                    .child(row(62.0, Color::rgb(10, 10, 10))),
            )
            .height(px(163.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

/// The rows of the outer and the inner view of the nested scene, by height.
fn nested_rows(harness: &mut Harness) -> Vec<Rect> {
    let heights = [60.0, 62.0, 40.0];
    let mut rows: Vec<Rect> = nodes(harness)
        .into_iter()
        .filter(|node| node.name == "Panel" && heights.contains(&node.rect.height()))
        .map(|node| node.rect)
        .collect();
    rows.sort_by_key(|rect| rect.y0 as i64);
    rows
}

#[test]
fn a_nested_view_scrolls_alone() {
    let mut harness = nested_views();
    // The inner view spans 50 pixels from 60 down, under the first row.
    harness.move_to(Point { x: 60.0, y: 80.0 });

    wheel(&mut harness, 10.0);
    let report = harness.frame();

    let rows = nested_rows(&mut harness);
    // Rows top to bottom: the outer first row at 0, the inner first row at
    // 50 after its scroll, the outer last row at 110, below the inner view.
    assert!(
        same_point(rows[1].origin(), Point { x: 0.0, y: 50.0 }),
        "the inner view's content moved, at {:?}",
        rows[1]
    );
    assert!(
        same_point(rows[2].origin(), Point { x: 0.0, y: 110.0 }),
        "the outer view's content stayed put, at {:?}",
        rows[2]
    );
    assert_eq!(report.nodes_painted, 0, "neither view repainted a node");
    harness.assert_matches_full_repaint();
}

#[test]
fn the_input_method_area_stays_in_window_coordinates_inside_a_scrolled_view() {
    let bound = RwSignal::new(String::from("hello"));
    let for_input = bound.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(row(150.0, Color::rgb(200, 0, 0)))
                    .child(text_input(for_input.clone()).height(px(30.0))),
            )
            .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();

    // The input sits at 150, so the view's 80 pixels of range bring it to 70.
    harness.move_to(Point { x: 60.0, y: 50.0 });
    wheel(&mut harness, 80.0);
    harness.frame();
    harness.settle();
    harness.click(Point { x: 60.0, y: 85.0 });
    harness.settle();

    let area = harness.app().ime_area().expect("the input reports an area");
    assert!(
        area.y0 >= 70.0 && area.y1 <= 100.0,
        "the anchor sits inside the input's on-screen band 70 to 100, got {area:?}"
    );
}

#[test]
fn a_press_after_a_sideways_scroll_places_the_caret_under_the_pointer() {
    let bound = RwSignal::new(String::from("abcdef"));
    let for_input = bound.clone();
    let offset = RwSignal::new(0.0_f32);
    let for_view = offset.clone();
    let mut harness = Harness::new(200.0, 60.0, 1.0, move || {
        let for_view = for_view.clone();
        panel().column().child(
            panel()
                .clip(true)
                .scroll_offset(move || Point {
                    x: for_view.get(),
                    y: 0.0,
                })
                .child(
                    text_input(for_input.clone())
                        .width(px(150.0))
                        .height(px(30.0)),
                ),
        )
    });
    harness.frame();
    harness.settle();
    // A negative offset moves the input 30 pixels to the right, so a stale
    // origin would put this press well inside the text.
    offset.set(-30.0);
    harness.frame();
    harness.settle();

    let input = nodes(&mut harness)
        .into_iter()
        .find(|node| node.name == "TextInput")
        .expect("the input is mounted")
        .rect;
    harness.click(Point {
        x: input.x0 + 2.0,
        y: input.y0 + input.height() / 2.0,
    });
    harness.settle();
    harness.type_text("X");
    harness.settle();

    assert_eq!(
        bound.get(),
        "Xabcdef",
        "the press at the input's left edge put the caret before the text"
    );
}

/// Scrolls the settled `harness` by `step` 40 times, checks every frame
/// against a full repaint, and returns how many nodes the frames painted.
fn scroll_steps(harness: &mut Harness, step: f32) -> u32 {
    harness.move_to(Point { x: 60.0, y: 50.0 });
    let mut painted = 0;
    for _ in 0..40 {
        wheel(harness, step);
        painted += harness.frame().nodes_painted;
        harness.assert_matches_full_repaint();
    }
    painted
}

#[test]
fn fractional_wheel_steps_repaint_no_node() {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(column().children(
                (0..20).map(|i| row(10.3 + i as f32 * 0.17, Color::rgb(200, i * 10, 0))),
            ))
            .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();

    assert_eq!(
        scroll_steps(&mut harness, 0.37),
        0,
        "content that only scrolled keeps its operations at any step"
    );
}

#[test]
fn scrolling_clipping_cards_paints_only_the_cards_entering_or_leaving() {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(column().children((0..20).map(|i| {
                panel()
                    .clip(true)
                    .height(px(30.0))
                    .child(row(20.0, Color::rgb(0, i * 10, 200)))
            })))
            .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();

    // 40 steps of 3 move 120 pixels, which takes four cards out of the
    // view and four in, and each of their rows paints once as its clip
    // stops or starts being empty.
    assert_eq!(scroll_steps(&mut harness, 3.0), 8);
}

#[test]
fn a_scroll_and_a_repaint_in_one_frame_match_a_full_repaint() {
    let color = RwSignal::new(Color::rgb(0, 200, 0));
    let for_row = color.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        let for_row = for_row.clone();
        panel().column().child(
            scroll(
                column().children([
                    row(60.0, Color::rgb(200, 0, 0)),
                    panel()
                        .height(px(61.0))
                        .background(move || for_row.get().into()),
                    row(62.0, Color::rgb(0, 0, 200)),
                ]),
            )
            .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    color.set(Color::rgb(250, 120, 0));
    let report = harness.frame();

    assert_eq!(report.nodes_painted, 1, "only the recolored row paints");
    harness.assert_matches_full_repaint();
}

/// A view whose flowing content is split by a badge out of the flow, with its
/// offset bound to `offset`, settled.
fn split_view(offset: RwSignal<f32>) -> Harness {
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(row(150.0, Color::rgb(200, 0, 0)))
                .offset(offset.clone())
                .height(px(100.0))
                .child(
                    panel()
                        .width(px(16.0))
                        .height(px(16.0))
                        .background(Color::rgb(0, 0, 200))
                        .absolute()
                        .inset(Edges {
                            top: Length::px(4.0),
                            left: Length::px(4.0),
                            right: Length::Auto,
                            bottom: Length::Auto,
                        }),
                )
                .child(row(80.0, Color::rgb(0, 200, 0)).shrink(0.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn an_absolute_child_between_flowing_ones_stays_put_while_they_scroll() {
    let mut harness = split_view(RwSignal::new(0.0));
    let before = badge(&mut harness);
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, 30.0);
    let report = harness.frame();

    let after = nodes(&mut harness)
        .into_iter()
        .find(|node| node.name == "Panel" && node.rect.height() == 80.0)
        .expect("the flowing row after the badge is mounted")
        .rect;
    assert!(
        same_point(after.origin(), Point { x: 0.0, y: 120.0 }),
        "the flowing row after the badge scrolled with the content, at {after:?}"
    );
    assert_eq!(badge(&mut harness), before);
    assert_eq!(report.nodes_painted, 0);
    harness.assert_matches(&split_view(RwSignal::new(30.0)));
}

/// The rows of a log, keyed by themselves, from whole pixel heights.
///
/// A key identifies its row, so appends must not reuse a height the list
/// already used.
fn log_rows(heights: impl Fn() -> Vec<u64> + 'static) -> Element<impl smudge_core::widget::Widget> {
    for_each(
        heights,
        |height| *height,
        |height| row(height as f32, Color::rgb(200, 0, 0)),
    )
    .direction(Direction::Column)
}

/// A view 100 pixels tall over a signal of row heights, following `signal`.
///
/// The root is a column so the view stretches to the window's width.
fn following_view(following: RwSignal<bool>, heights: RwSignal<Vec<u64>>) -> Harness {
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(log_rows(move || heights.get()))
                .follow_end(following)
                .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

/// The content rows of a following view, told apart by height.
fn follow_rows(harness: &mut Harness) -> Vec<Rect> {
    let heights = [30.0, 60.0, 61.0, 62.0, 80.0, 81.0, 82.0];
    let mut rows: Vec<Rect> = nodes(harness)
        .into_iter()
        .filter(|node| node.name == "Panel" && heights.contains(&node.rect.height()))
        .map(|node| node.rect)
        .collect();
    rows.sort_by_key(|rect| rect.y0 as i64);
    rows
}

#[test]
fn an_append_while_following_shows_the_new_row_in_the_same_frame() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());

    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "the view starts at the end of the three rows, at {:?}",
        rows[0]
    );

    heights.update(|rows| rows.push(80));
    let report = harness.frame();

    let rows = follow_rows(&mut harness);
    assert!(
        (rows[3].y1 - 100.0).abs() < 0.01,
        "the appended row reaches the end of the viewport in the frame that \
         appended it, at {:?} (layout ran: {})",
        rows[3],
        report.layout_ran
    );
    assert!(
        following.read(|value| *value),
        "the view stayed at the end, so it stays following"
    );
    harness.assert_matches_full_repaint();

    harness.settle();
    harness.assert_matches_full_repaint();
}

#[test]
fn following_publishes_the_grown_end_one_frame_after_showing_it() {
    let height = RwSignal::new(400.0);
    let offset = RwSignal::new(0.0);
    let (read, down) = (height.clone(), offset.clone());
    let mut harness = Harness::new(180.0, 100.0, 1.0, move || {
        scroll(panel().height(move || px(read.get())).shrink(0.0))
            .follow_end(RwSignal::new(true))
            .offset(down)
    });
    harness.settle();
    assert_eq!(offset.get(), 300.0);
    height.set(800.0);
    for expected in [300.0, 700.0] {
        harness.frame();
        let bottom = nodes(&mut harness)
            .into_iter()
            .find(|node| node.name == "Panel" && node.rect.height() == 800.0)
            .unwrap()
            .rect
            .y1;
        assert_eq!((bottom, offset.get()), (100.0, expected));
    }
}

#[test]
fn following_a_shorter_viewport_shows_the_end_before_publishing_it() {
    let mut offsets = Vec::new();
    for (viewport, resized, height, final_height) in
        [(120.0, 100.0, 180.0, 180.0), (100.0, 80.0, 200.0, 250.0)]
    {
        let content = RwSignal::new(height);
        let offset = RwSignal::new(0.0);
        let (read, down) = (content.clone(), offset.clone());
        let mut harness = Harness::new(100.0, viewport, 1.0, move || {
            scroll(panel().height(move || px(read.get())).shrink(0.0))
                .follow_end(RwSignal::new(true))
                .offset(down)
        });
        harness.settle();
        if final_height != height {
            content.set(final_height);
        }
        harness.app().set_viewport(Size::new(100.0, resized), 1.0);
        for _ in 0..2 {
            harness.frame();
            let child = nodes(&mut harness)
                .into_iter()
                .find(|node| node.name == "Panel" && node.rect.height() == final_height)
                .unwrap();
            assert_eq!(child.rect.y1, resized);
            offsets.push(offset.get());
        }
    }
    assert_eq!(offsets, [60.0, 80.0, 100.0, 170.0]);
}

#[test]
fn scrolling_up_releases_following_and_a_later_append_does_not_move_the_view() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());
    harness.move_to(Point { x: 60.0, y: 50.0 });

    wheel(&mut harness, -30.0);
    harness.frame();
    harness.settle();

    assert!(
        !following.read(|value| *value),
        "a wheel step away from the end turns following off"
    );
    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -53.0 }),
        "the wheel step moved the view up by its delta, at {:?}",
        rows[0]
    );

    heights.update(|rows| rows.push(80));
    harness.frame();
    harness.settle();

    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -53.0 }),
        "an append while not following leaves the view where it was, at {:?}",
        rows[0]
    );
    assert!(
        !following.read(|value| *value),
        "the append does not turn following back on"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn scrolling_back_to_the_end_turns_following_on() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());
    harness.move_to(Point { x: 60.0, y: 50.0 });
    wheel(&mut harness, -30.0);
    harness.frame();
    harness.settle();

    wheel(&mut harness, 30.0);
    harness.frame();
    harness.settle();

    assert!(
        following.read(|value| *value),
        "a wheel step that lands on the end turns following on"
    );
    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "the view is back at the end, at {:?}",
        rows[0]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_wheel_step_that_lands_within_the_slack_snaps_to_the_end() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());
    harness.move_to(Point { x: 60.0, y: 50.0 });
    wheel(&mut harness, -30.0);
    harness.frame();
    harness.settle();

    wheel(&mut harness, 28.0);
    harness.frame();
    harness.settle();

    assert!(
        following.read(|value| *value),
        "a step that lands within four pixels of the end counts as at it"
    );
    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "the view snapped the rest of the way to the end, at {:?}",
        rows[0]
    );
}

#[test]
fn a_view_that_starts_following_with_short_content_stays_at_offset_zero() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 30]);
    let mut harness = following_view(following.clone(), heights.clone());

    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: 0.0 }),
        "short content leaves the view at the top, at {:?}",
        rows[0]
    );
    assert!(
        following.read(|value| *value),
        "the view follows, so the signal reads true"
    );

    heights.update(|rows| rows.push(80));
    harness.frame();
    harness.settle();

    let rows = follow_rows(&mut harness);
    assert!(
        (rows[2].y1 - 100.0).abs() < 0.01,
        "the growth carries the view to the new end, at {:?}",
        rows[2]
    );
}

#[test]
fn writing_true_while_not_following_jumps_to_the_end() {
    let following = RwSignal::new(false);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());

    following.set(true);
    harness.frame();
    harness.settle();

    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "a write of true jumps to the end, at {:?}",
        rows[0]
    );
    assert!(
        following.read(|value| *value),
        "the view stays following after the jump"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_following_view_receiving_appends_matches_a_full_repaint() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());

    for height in [80, 81, 82] {
        heights.update(|rows| rows.push(height));
        harness.frame();
        harness.assert_matches_full_repaint();
        harness.settle();
        harness.assert_matches_full_repaint();
    }

    let rows = follow_rows(&mut harness);
    assert_eq!(rows.len(), 6);
    assert!(
        (rows[5].y1 - 100.0).abs() < 0.01,
        "the view followed every append, last row at {:?}",
        rows[5]
    );
}

#[test]
fn a_hover_patch_the_pin_picks_up_settles_at_the_end_in_the_same_frame() {
    let following = RwSignal::new(true);
    let view = following.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(column().child(row(60.0, Color::rgb(200, 0, 0)).hover(|p| p.height(px(200.0)))))
                .follow_end(view)
                .height(px(100.0)),
        )
    });
    harness.move_to(Point { x: 60.0, y: 30.0 });
    let report = harness.frame();

    // The hover patch grows the row in the settle pass, after the pin read
    // the short extent. The pin runs once more after that pass, so the row
    // still reaches the bottom of the viewport in the frame that grew it.
    // The row sits above the viewport top, which sets it apart from the
    // window-sized root panel, whose height the growth also reaches.
    let grown = nodes(&mut harness)
        .into_iter()
        .find(|node| node.name == "Panel" && node.rect.height() == 200.0 && node.rect.y0 < 0.0)
        .expect("the hovered row is mounted");
    assert!(
        (grown.rect.y1 - 100.0).abs() < 0.01,
        "the grown row reaches the end of the viewport in the frame that \
         grew it, at {:?} (layout ran: {})",
        grown.rect,
        report.layout_ran
    );
    assert!(
        following.read(|value| *value),
        "the view stayed at the end, so it stays following"
    );

    harness.settle();
    harness.assert_matches_full_repaint();
}

#[test]
fn small_wheel_steps_up_release_following_and_add_up() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let mut harness = following_view(following.clone(), heights.clone());
    harness.move_to(Point { x: 60.0, y: 50.0 });

    for _ in 0..3 {
        wheel(&mut harness, -2.0);
        harness.frame();
        harness.settle();
    }

    assert!(
        !following.read(|value| *value),
        "an upward step releases following, however small"
    );
    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -77.0 }),
        "the three two-pixel steps add up to six pixels above the end, at {:?}",
        rows[0]
    );

    heights.update(|rows| rows.push(80));
    harness.frame();
    harness.settle();
    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -77.0 }),
        "an append after the release leaves the view where it was, at {:?}",
        rows[0]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn an_offset_written_while_following_is_overwritten_with_the_end() {
    let following = RwSignal::new(true);
    let offset = RwSignal::new(0.0);
    let heights = RwSignal::new(vec![60u64, 61, 62]);
    let mut harness = Harness::new(120.0, 200.0, 1.0, {
        let following = following.clone();
        let offset = offset.clone();
        move || {
            panel().column().child(
                scroll(log_rows(move || heights.get()))
                    .offset(offset)
                    .follow_end(following)
                    .height(px(100.0)),
            )
        }
    });
    harness.frame();
    harness.settle();
    let thumb_at_end = thumb(&mut harness).expect("the content overflows, so the thumb shows");

    offset.set(0.0);
    harness.frame();
    harness.settle();

    assert_eq!(
        offset.read(|value| *value),
        83.0,
        "the view still follows, so the signal reads the end again"
    );
    let rows = follow_rows(&mut harness);
    assert!(
        same_point(rows[0].origin(), Point { x: 0.0, y: -83.0 }),
        "the view stays at the end, at {:?}",
        rows[0]
    );
    assert_eq!(
        thumb(&mut harness),
        Some(thumb_at_end),
        "the thumb stays at the end with the view"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_following_view_stays_at_the_end_through_a_remount_and_an_offset_write() {
    let following = RwSignal::new(true);
    let heights = RwSignal::new(vec![60, 61, 62]);
    let offset = RwSignal::new(0.0_f32);
    let build = {
        let following = following.clone();
        let heights = heights.clone();
        let offset = offset.clone();
        move || {
            let heights = heights.clone();
            panel().column().child(
                scroll(log_rows(move || heights.get()))
                    .offset(offset.clone())
                    .follow_end(following.clone())
                    .height(px(100.0)),
            )
        }
    };
    let mut harness = Harness::new(120.0, 200.0, 1.0, build.clone());
    harness.frame();
    harness.settle();

    harness.app().remount(build);
    offset.set(0.0);
    harness.frame();

    let rows = follow_rows(&mut harness);
    assert!(
        (rows[2].y1 - 100.0).abs() < 0.01,
        "the first frame after the remount shows the end, at {:?}",
        rows[2]
    );
    assert!(following.read(|value| *value));
}

/// A view 100 pixels tall over 1,000 pixels of rows, under a parent that
/// takes presses, at the window's top with room below it, with its offset
/// in `offset`.
fn draggable_view(offset: RwSignal<f32>) -> Harness {
    let mut harness = Harness::new(200.0, 300.0, 1.0, move || {
        let offset = offset.clone();
        column().on_press(|| {}).child(
            scroll(column().children((0..20).map(|_| row(50.0, Color::rgb(90, 90, 90)))))
                .offset(offset)
                .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn a_drag_held_below_the_view_scrolls_it_until_the_pointer_returns() {
    let offset = RwSignal::new(0.0f32);
    let mut harness = draggable_view(offset.clone());

    harness.button_down(Point { x: 50.0, y: 50.0 });
    harness.move_to(Point { x: 50.0, y: 150.0 });
    for _ in 0..10 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    let scrolled = offset.get();
    assert!(
        scrolled > 0.0,
        "the drag past the bottom edge scrolled down"
    );

    harness.move_to(Point { x: 50.0, y: 50.0 });
    for _ in 0..10 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    assert_eq!(
        offset.get(),
        scrolled,
        "the pointer came back, so it stopped"
    );
    harness.button_up(Point { x: 50.0, y: 50.0 });
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_farther_past_the_edge_scrolls_faster_and_stops_on_release() {
    let near = RwSignal::new(0.0f32);
    let far = RwSignal::new(0.0f32);
    let mut near_view = draggable_view(near.clone());
    let mut far_view = draggable_view(far.clone());
    for (harness, below) in [(&mut near_view, 110.0), (&mut far_view, 180.0)] {
        harness.button_down(Point { x: 50.0, y: 50.0 });
        harness.move_to(Point { x: 50.0, y: below });
        for _ in 0..5 {
            harness.advance(std::time::Duration::from_millis(16));
        }
    }
    assert!(
        far.get() > near.get(),
        "the pointer farther out scrolled faster"
    );

    far_view.button_up(Point { x: 50.0, y: 180.0 });
    let released = far.get();
    for _ in 0..5 {
        far_view.advance(std::time::Duration::from_millis(16));
    }
    assert_eq!(far.get(), released, "the release stopped the scroll");
}

#[test]
fn a_drag_held_above_a_following_view_lets_go_of_its_end() {
    let offset = RwSignal::new(0.0f32);
    let following = RwSignal::new(true);
    let (bound_offset, bound_following) = (offset.clone(), following.clone());
    let mut harness = Harness::new(200.0, 300.0, 1.0, move || {
        column().padding(px(50.0)).on_press(|| {}).child(
            scroll(column().children((0..20).map(|_| row(50.0, Color::rgb(90, 90, 90)))))
                .offset(bound_offset.clone())
                .follow_end(bound_following.clone())
                .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    let end = offset.get();

    harness.button_down(Point { x: 80.0, y: 100.0 });
    harness.move_to(Point { x: 80.0, y: 10.0 });
    for _ in 0..5 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point { x: 80.0, y: 10.0 });

    assert!(!following.get(), "the drag up let go of the end");
    assert!(offset.get() < end, "and scrolled up from it");
}

#[test]
fn a_drag_past_nested_views_scrolls_the_inner_one_until_its_end() {
    let inner = RwSignal::new(0.0f32);
    let outer = RwSignal::new(0.0f32);
    let (bound_inner, bound_outer) = (inner.clone(), outer.clone());
    let mut harness = Harness::new(200.0, 300.0, 1.0, move || {
        column().on_press(|| {}).child(
            scroll(
                column()
                    .child(
                        scroll(
                            column().children((0..4).map(|_| row(50.0, Color::rgb(90, 90, 90)))),
                        )
                        .offset(bound_inner.clone())
                        .height(px(100.0)),
                    )
                    .children((0..10).map(|_| row(50.0, Color::rgb(60, 60, 60)))),
            )
            .offset(bound_outer.clone())
            .height(px(150.0)),
        )
    });
    harness.frame();
    harness.settle();

    harness.button_down(Point { x: 50.0, y: 50.0 });
    harness.move_to(Point { x: 50.0, y: 200.0 });
    harness.advance(std::time::Duration::from_millis(16));
    assert!(inner.get() > 0.0, "the inner view scrolls first");
    assert_eq!(outer.get(), 0.0, "while the outer one waits");

    for _ in 0..40 {
        harness.move_to(Point { x: 50.0, y: 200.0 });
        harness.advance(std::time::Duration::from_millis(16));
    }
    assert_eq!(inner.get(), 100.0, "the inner view reached its end");
    assert!(outer.get() > 0.0, "and the outer one took over");
    harness.button_up(Point { x: 50.0, y: 200.0 });
}

/// A view 100 pixels tall over one block `content` pixels tall, settled, with
/// the signal that holds its offset.
fn view_over(content: f32) -> (Harness, RwSignal<f32>) {
    let offset = RwSignal::new(0.0f32);
    let read = offset.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(row(content, Color::rgb(90, 90, 90)))
                .offset(read.clone())
                .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    (harness, offset)
}

/// The middle of the thumb, as it is drawn now.
fn thumb_middle(harness: &mut Harness) -> Point {
    let thumb = thumb(harness).expect("the thumb shows");
    Point {
        x: (thumb.x0 + thumb.x1) / 2.0,
        y: (thumb.y0 + thumb.y1) / 2.0,
    }
}

#[test]
fn dragging_the_thumb_scrolls_by_the_content_share_of_the_drag() {
    // 183 pixels of content in 100: the thumb is 55 long and travels 45, so
    // each pixel it moves scrolls 83 / 45 pixels.
    let (mut harness, offset) = view_over(183.0);
    let start = thumb_middle(&mut harness);
    harness.button_down(start);
    harness.frame();
    harness.move_to(Point {
        x: start.x,
        y: start.y + 9.0,
    });
    harness.frame();
    harness.button_up(Point {
        x: start.x,
        y: start.y + 9.0,
    });
    harness.settle();
    let expected = 9.0 / 45.0 * 83.0;
    assert!(
        (offset.get() - expected).abs() < 0.01,
        "the drag scrolled to {}, not {expected}",
        offset.get()
    );
    let moved = thumb_middle(&mut harness);
    assert!(
        (moved.y - (start.y + 9.0)).abs() <= 1.0,
        "the thumb followed the pointer"
    );
}

#[test]
fn dragging_the_thumb_past_the_track_holds_at_the_end() {
    let (mut harness, offset) = view_over(183.0);
    let start = thumb_middle(&mut harness);
    harness.button_down(start);
    harness.frame();
    harness.move_to(Point {
        x: start.x,
        y: start.y + 500.0,
    });
    harness.frame();
    assert_eq!(
        offset.get(),
        83.0,
        "the drag stops at the end of the content"
    );
    harness.move_to(Point {
        x: start.x,
        y: start.y - 500.0,
    });
    harness.frame();
    harness.button_up(Point {
        x: start.x,
        y: start.y - 500.0,
    });
    harness.settle();
    assert_eq!(offset.get(), 0.0, "and at the top on the way back");
}

#[test]
fn a_press_on_the_track_pages_toward_it() {
    // 400 pixels of content in 100: a page is the 100 the view shows.
    let (mut harness, offset) = view_over(400.0);
    let below = Point { x: 116.0, y: 90.0 };
    harness.click(below);
    harness.settle();
    assert_eq!(offset.get(), 100.0, "a press below the thumb pages down");
    harness.click(below);
    harness.settle();
    assert_eq!(offset.get(), 200.0);
    harness.click(Point { x: 116.0, y: 2.0 });
    harness.settle();
    assert_eq!(offset.get(), 100.0, "a press above the thumb pages up");
    let on_thumb = thumb_middle(&mut harness);
    harness.click(on_thumb);
    harness.settle();
    assert_eq!(
        offset.get(),
        100.0,
        "a press on the thumb itself pages nothing"
    );
}

/// Drags the thumb from `from` down by `down` logical pixels, one frame per
/// move, and releases it.
fn drag_thumb(harness: &mut Harness, from: Point, down: &[f32]) {
    harness.button_down(from);
    harness.frame();
    for &by in down {
        harness.move_to(Point {
            x: from.x,
            y: from.y + by,
        });
        harness.frame();
    }
    let last = down.last().copied().unwrap_or(0.0);
    harness.button_up(Point {
        x: from.x,
        y: from.y + last,
    });
    harness.settle();
}

#[test]
fn grabbing_the_thumb_moves_nothing_until_the_pointer_does() {
    // A long content puts the offset between the thumb's rounded pixels, so
    // a grab measured from the drawn thumb would snap the view.
    let (mut harness, offset) = view_over(10_000.0);
    wheel(&mut harness, 64.0);
    harness.settle();
    assert_eq!(offset.get(), 64.0);
    let start = thumb_middle(&mut harness);
    harness.button_down(start);
    harness.frame();
    harness.move_to(Point {
        x: start.x - 1.0,
        y: start.y,
    });
    harness.frame();
    assert!(
        (offset.get() - 64.0).abs() < 0.01,
        "a sideways move scrolled to {}",
        offset.get()
    );
}

#[test]
fn a_press_beside_the_thumb_grabs_it_rather_than_paging() {
    let (mut harness, offset) = view_over(183.0);
    let middle = thumb_middle(&mut harness);
    let beside = Point {
        x: middle.x - 3.0,
        y: middle.y,
    };
    drag_thumb(&mut harness, beside, &[9.0]);
    let expected = 9.0 / 45.0 * 83.0;
    assert!(
        (offset.get() - expected).abs() < 0.01,
        "the press beside the thumb dragged it to {}, not {expected}",
        offset.get()
    );
}

#[test]
fn a_thumb_drag_down_to_the_end_engages_following_without_turning_back() {
    let offset = RwSignal::new(0.0f32);
    let following = RwSignal::new(false);
    let (read, follow) = (offset.clone(), following.clone());
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(row(183.0, Color::rgb(90, 90, 90)))
                .offset(read.clone())
                .follow_end(follow.clone())
                .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    let start = thumb_middle(&mut harness);
    harness.button_down(start);
    harness.frame();
    let mut last = 0.0;
    for by in [40.0, 42.0, 43.0, 44.0, 45.0, 46.0] {
        harness.move_to(Point {
            x: start.x,
            y: start.y + by,
        });
        harness.frame();
        let now = offset.get();
        assert!(now >= last, "the view turned back from {last} to {now}");
        last = now;
    }
    assert_eq!(last, 83.0);
    assert!(following.get(), "reaching the end engaged following");
}

#[test]
fn a_press_on_the_track_held_past_the_view_scrolls_nothing_more() {
    let (mut harness, offset) = view_over(400.0);
    let below = Point { x: 116.0, y: 90.0 };
    harness.button_down(below);
    harness.frame();
    assert_eq!(offset.get(), 100.0, "the press paged once");
    harness.move_to(Point { x: 116.0, y: 150.0 });
    for _ in 0..30 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    assert_eq!(
        offset.get(),
        100.0,
        "holding it past the view's edge scrolls no more"
    );
}

#[test]
fn dragging_an_inner_thumb_leaves_the_outer_view_alone() {
    let (inner, outer) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (read_inner, read_outer) = (inner.clone(), outer.clone());
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(
                        scroll(row(300.0, Color::rgb(90, 90, 90)))
                            .offset(read_inner.clone())
                            .width(px(80.0))
                            .height(px(100.0)),
                    )
                    .child(row(300.0, Color::rgb(30, 30, 30))),
            )
            .offset(read_outer.clone())
            .height(px(150.0)),
        )
    });
    harness.frame();
    harness.settle();
    let inner_thumb = nodes(&mut harness)
        .into_iter()
        .filter(|node| node.name == "Panel" && node.rect.width() == 4.0 && node.rect.x1 <= 80.0)
        .map(|node| node.rect)
        .next()
        .expect("the inner thumb shows");
    let start = Point {
        x: (inner_thumb.x0 + inner_thumb.x1) / 2.0,
        y: (inner_thumb.y0 + inner_thumb.y1) / 2.0,
    };
    drag_thumb(&mut harness, start, &[30.0, 400.0]);
    assert_eq!(inner.get(), 200.0, "the inner view reached its end");
    assert_eq!(outer.get(), 0.0, "the outer view stayed put");
}

#[test]
fn a_held_thumb_scrolls_nothing_while_the_view_has_no_height() {
    let (inner, outer) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (read_inner, read_outer) = (inner.clone(), outer.clone());
    let height = RwSignal::new(100.0f32);
    let shown = height.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(
                        scroll(row(300.0, Color::rgb(90, 90, 90)))
                            .offset(read_inner.clone())
                            .width(px(80.0))
                            .height(move || px(shown.get())),
                    )
                    .child(row(300.0, Color::rgb(30, 30, 30))),
            )
            .offset(read_outer.clone())
            .height(px(150.0)),
        )
    });
    harness.frame();
    harness.settle();
    let mut bars = nodes(&mut harness).into_iter();
    let bar = bars.find(|node| node.rect.width() == 4.0 && node.rect.x1 <= 80.0);
    let bar = bar.expect("the inner thumb shows").rect;
    let at = |y: f32| Point { x: bar.x0 + 2.0, y };
    harness.button_down(at(bar.y0 + 5.0));
    height.set(0.0);
    harness.settle();
    harness.move_to(at(190.0));
    harness.advance(Duration::from_millis(160));
    harness.settle();
    assert_eq!((inner.get(), outer.get()), (0.0, 0.0));

    height.set(100.0);
    harness.settle();
    harness.move_to(at(bar.y0 + 15.0));
    harness.settle();
    assert!(inner.get() > 0.0, "the thumb follows the pointer again");
    assert_eq!(outer.get(), 0.0);
    harness.button_up(at(bar.y0 + 15.0));

    let before = inner.get();
    harness.button_down(Point { x: 20.0, y: 50.0 });
    harness.move_to(Point { x: 20.0, y: 140.0 });
    harness.advance(Duration::from_millis(160));
    assert!(inner.get() > before, "a drag of the content still scrolls");
}

#[test]
fn dragging_the_thumb_keeps_the_focus_on_the_field() {
    TextSystem::bundled_only().install();
    let offset = RwSignal::new(0.0f32);
    let read = offset.clone();
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel()
            .column()
            .child(text_input(RwSignal::new(String::new())).width(px(100.0)))
            .child(
                scroll(row(183.0, Color::rgb(90, 90, 90)))
                    .offset(read.clone())
                    .height(px(100.0)),
            )
    });
    harness.frame();
    harness.settle();
    harness.click(Point { x: 20.0, y: 8.0 });
    harness.frame();
    let field = harness
        .app()
        .focused()
        .expect("the click focused the field");
    let start = thumb_middle_anywhere(&mut harness);
    drag_thumb(&mut harness, start, &[9.0]);
    assert!(offset.get() > 0.0, "the drag scrolled");
    assert_eq!(
        harness.app().focused(),
        Some(field),
        "the field kept the focus"
    );
}

/// The middle of the first thumb drawn, at any depth.
fn thumb_middle_anywhere(harness: &mut Harness) -> Point {
    let thumb = nodes(harness)
        .into_iter()
        .find(|node| node.name == "Panel" && node.rect.width() == 4.0)
        .map(|node| node.rect)
        .expect("a thumb shows");
    Point {
        x: (thumb.x0 + thumb.x1) / 2.0,
        y: (thumb.y0 + thumb.y1) / 2.0,
    }
}

#[test]
fn content_that_grows_under_a_thumb_drag_keeps_the_view_following() {
    let height = RwSignal::new(1000.0f32);
    let offset = RwSignal::new(450.0f32);
    let following = RwSignal::new(false);
    let (read_height, read, follow) = (height.clone(), offset.clone(), following.clone());
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        let read_height = read_height.clone();
        panel().column().child(
            scroll(
                panel()
                    .height(move || px(read_height.get()))
                    .background(Color::rgb(90, 90, 90)),
            )
            .offset(read.clone())
            .follow_end(follow.clone())
            .height(px(100.0)),
        )
    });
    harness.frame();
    harness.settle();
    // The thumb is 24 long and travels 76, and starts halfway, so 38 down
    // brings it exactly to the end.
    let start = thumb_middle(&mut harness);
    harness.button_down(start);
    harness.frame();
    let end = Point {
        x: start.x,
        y: start.y + 38.0,
    };
    harness.move_to(end);
    harness.settle();
    assert_eq!(offset.get(), 900.0);
    assert!(following.get(), "the drag reached the end and follows it");

    height.set(2000.0);
    harness.settle();
    assert_eq!(offset.get(), 1900.0, "the grown content stays in view");
    harness.move_to(Point {
        x: end.x,
        y: end.y + 1.0,
    });
    harness.settle();
    assert_eq!(offset.get(), 1900.0, "a move further down keeps the end");
    assert!(following.get(), "and keeps following it");
}

#[test]
fn a_measured_reveal_in_a_flowing_sibling_survives_writeback() {
    use smudge_core::element::RevealOrder;

    let offset = RwSignal::new(0.0);
    let request = RwSignal::new(None);
    let hidden = RwSignal::new(false);
    let (down, read, hide) = (offset.clone(), request.clone(), hidden.clone());
    let mut harness = Harness::new(180.0, 100.0, 1.0, move || {
        scroll(panel().height(px(100.0)).shrink(0.0))
            .offset(down)
            .child(
                panel()
                    .height(px(100.0))
                    .shrink(0.0)
                    .hidden(move || hide.get())
                    .reveal_measured(move || {
                        Some((read.get()?, |_: &Panel, _| {
                            Some(Rect::new(0.0, 70.0, 10.0, 80.0))
                        }))
                    }),
            )
    });
    let marker_bottom = |harness: &mut Harness| {
        nodes(harness)
            .iter()
            .find(|node| {
                node.depth == 1
                    && node.name == "Panel"
                    && node.rect.size() == Size::new(180.0, 100.0)
            })
            .unwrap()
            .rect
            .y0
            + 80.0
    };
    harness.frame();
    harness.settle();
    assert_eq!(marker_bottom(&mut harness), 180.0);
    for _ in 0..2 {
        request.set(Some(RevealOrder::now()));
        harness.frame();
        assert_eq!((offset.get(), marker_bottom(&mut harness)), (80.0, 100.0));
        harness.settle();
        assert_eq!((offset.get(), marker_bottom(&mut harness)), (80.0, 100.0));
    }
    harness.app().set_viewport(Size::new(180.0, 200.0), 1.0);
    harness.settle();
    assert_eq!((offset.get(), marker_bottom(&mut harness)), (0.0, 180.0));
    harness.app().set_viewport(Size::new(180.0, 100.0), 1.0);
    harness.settle();
    request.set(Some(RevealOrder::now()));
    harness.settle();
    assert_eq!(offset.get(), 80.0);
    harness.app().set_viewport(Size::new(180.0, 150.0), 1.0);
    harness.settle();
    assert_eq!((offset.get(), marker_bottom(&mut harness)), (50.0, 130.0));
    hidden.set(true);
    harness.settle();
    assert_eq!(offset.get(), 0.0, "hiding the sibling removes the overflow");
}

#[test]
fn removing_an_autofocused_flowing_sibling_clamps_its_first_frame_offset() {
    use smudge_core::element::show;

    let mounted = RwSignal::new(true);
    let offset = RwSignal::new(0.0);
    let (shown, down) = (mounted.clone(), offset.clone());
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(panel().height(px(100.0)).shrink(0.0))
            .offset(down)
            .child(
                show(
                    move || shown.get(),
                    || panel().height(px(40.0)).focusable().autofocus(),
                )
                .shrink(0.0),
            )
    });
    harness.frame();
    assert_eq!(offset.get(), 40.0);
    mounted.set(false);
    harness.frame();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn a_sibling_reveal_survives_a_shrinking_wrapper_and_scrolls_back() {
    use smudge_core::element::RevealOrder;

    for (old, new, sibling, bottom) in [(200.0, 100.0, 100.0, 80.0), (500.0, 200.0, 300.0, 20.0)] {
        let wrapper = RwSignal::new(old);
        let request = RwSignal::new(None);
        let offset = RwSignal::new(0.0);
        let (height, show, down) = (wrapper.clone(), request.clone(), offset.clone());
        let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
            let read = show.clone();
            scroll(panel().height(move || px(height.get())).shrink(0.0))
                .offset(down)
                .child(
                    panel()
                        .height(px(sibling))
                        .shrink(0.0)
                        .hidden(move || show.get().is_none())
                        .reveal_measured(move || {
                            Some((read.get()?, move |_: &Panel, _| {
                                Some(Rect::new(0.0, bottom - 10.0, 10.0, bottom))
                            }))
                        }),
                )
        });
        harness.settle();
        wrapper.set(new);
        request.set(Some(RevealOrder::now()));
        let revealed = new + bottom - 100.0;
        harness.frame();
        assert_eq!(offset.get(), revealed);
        harness.settle();
        assert_eq!(offset.get(), revealed);
        harness.move_to(Point { x: 50.0, y: 50.0 });
        wheel(&mut harness, -10.0);
        harness.settle();
        assert_eq!(offset.get(), revealed - 10.0);
        offset.set(f32::MAX);
        harness.settle();
        assert_eq!(offset.get(), new + sibling - 100.0);
    }
}

#[test]
fn ordinary_scrolling_reaches_a_flowing_sibling_and_clamps_when_it_hides() {
    let hidden = RwSignal::new(false);
    let offset = RwSignal::new(0.0);
    let (hide, down) = (hidden.clone(), offset.clone());
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(panel().height(px(100.0)).shrink(0.0))
            .offset(down)
            .child(
                panel()
                    .height(px(200.0))
                    .shrink(0.0)
                    .hidden(move || hide.get()),
            )
            .child(panel().absolute().height(px(500.0)))
    });
    harness.settle();
    harness.click(Point { x: 98.0, y: 90.0 });
    harness.settle();
    assert_eq!(offset.get(), 100.0);
    offset.set(f32::MAX);
    harness.settle();
    assert_eq!(offset.get(), 200.0);
    harness.move_to(Point { x: 50.0, y: 50.0 });
    wheel(&mut harness, -10.0);
    assert!(!harness.frame().layout_ran);
    assert_eq!(harness.settle(), 0);
    assert_eq!(offset.get(), 190.0);
    hidden.set(true);
    harness.settle();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn ordinary_offset_during_layout_uses_the_previously_painted_range_on_growth() {
    let height = RwSignal::new(200.0);
    let offset = RwSignal::new(0.0);
    let (read, down) = (height.clone(), offset.clone());
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let write = down.clone();
        scroll(
            panel()
                .height(move || px(read.get()))
                .shrink(0.0)
                .on_layout(move |rect| {
                    if rect.height() == 400.0 {
                        write.set(250.0);
                    }
                }),
        )
        .offset(down)
    });
    harness.settle();
    height.set(400.0);
    harness.settle();
    assert_eq!(offset.get(), 100.0);
    offset.set(250.0);
    harness.settle();
    assert_eq!(offset.get(), 250.0);
}

#[test]
fn a_shrink_preserves_an_offset_written_during_paint_until_the_next_frame() {
    for written in [175.0, 250.0] {
        let offset = RwSignal::new(250.0);
        let (write, down) = (offset.clone(), offset.clone());
        let mut harness = Harness::new(180.0, 100.0, 1.0, move || {
            smudge_widgets::canvas(move |painter| {
                if painter.size().height == 300.0 {
                    write.set(written);
                    write.set(written);
                }
            })
            .column()
            .child(scroll(panel().height(px(400.0))).grow(1.0).offset(down))
        });
        harness.settle();
        assert_eq!(offset.get(), 250.0);
        harness.app().set_viewport(Size::new(180.0, 300.0), 1.0);
        harness.frame();
        assert_eq!(offset.get(), written);
        harness.frame();
        assert_eq!(offset.get(), 100.0);
    }
}

#[test]
fn a_direct_follow_pin_preserves_the_offset_signal_and_accepts_writes_between_layouts() {
    let offset = RwSignal::new(0.0);
    let pin = RwSignal::new(true);
    let (down, follow) = (offset.clone(), pin.clone());
    let mut view = Harness::new(100.0, 120.0, 1.0, move || {
        scroll(panel().height(px(400.0)).shrink(0.0))
            .follow(follow)
            .offset(down)
    });
    let check = |view: &mut Harness, bottom, signal| {
        view.frame();
        for settled in [false, true] {
            if settled {
                view.settle();
            }
            let content = nodes(view)
                .into_iter()
                .find(|node| node.name == "Panel" && node.rect.height() == 400.0)
                .unwrap();
            assert_eq!((content.rect.y1, offset.get()), (bottom, signal));
        }
    };
    check(&mut view, 120.0, 0.0);
    view.app().set_viewport(Size::new(100.0, 100.0), 1.0);
    check(&mut view, 100.0, 0.0);
    offset.set(75.0);
    check(&mut view, 325.0, 75.0);
    view.app().set_viewport(Size::new(100.0, 120.0), 1.0);
    check(&mut view, 120.0, 75.0);
    offset.set(75.0);
    check(&mut view, 325.0, 75.0);
    pin.set(false);
    check(&mut view, 325.0, 75.0);
    offset.set(100.0);
    check(&mut view, 300.0, 100.0);
}

#[test]
fn a_nested_scroll_range_is_independent_of_the_parent_translation() {
    let offset = RwSignal::new(60.06173);
    let down = offset.clone();
    let outer = RwSignal::new(31.06196);
    let parent = outer.clone();
    let mut view = Harness::new(100.0, 86.0, 1.0, move || {
        let rows = (0..5).fold(column(), |col, _| {
            col.child(panel().height(px(30.0)).shrink(0.0))
        });
        scroll(
            rows.child(
                scroll((0..3).fold(column(), |col, _| {
                    col.child(panel().height(px(20.0)).shrink(0.0))
                }))
                .offset(down)
                .height(px(40.0))
                .shrink(0.0),
            ),
        )
        .offset(parent)
    });
    view.settle();
    outer.set(104.0);
    view.settle();
    assert_eq!(outer.get(), 104.0);
    assert_eq!(offset.get(), 20.0);
}

/// Drags one finger up the view at `rate` reports a second for a tenth of a
/// second at a thousand logical pixels a second, lifts it, and returns the
/// offsets it scrolled to at each tenth of a second after that.
fn flung_offsets(rate: u32, frames: u32) -> Vec<f32> {
    let mut harness = long_view();
    let at = |step: u32| Point {
        x: 60.0,
        y: 180.0 - 100.0 * step as f32 / (rate / 10) as f32,
    };
    harness.touch_down(1, at(0));
    for step in 1..=rate / 10 {
        harness.advance(Duration::from_secs(1) / rate);
        harness.touch_move(1, at(step));
    }
    harness.touch_up(1, at(rate / 10));
    let mut offsets = vec![scrolled(&mut harness)];
    for _ in 0..10 {
        for _ in 0..frames / 10 {
            harness.advance(Duration::from_secs(1) / frames);
        }
        offsets.push(scrolled(&mut harness));
    }
    offsets
}

/// A view 200 logical pixels tall over one row of 5000.
fn long_view() -> Harness {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel()
            .column()
            .child(scroll(column().child(row(5000.0, Color::BLACK))).height(px(200.0)))
    });
    harness.settle();
    harness
}

/// How far the content of [`long_view`] is scrolled.
fn scrolled(harness: &mut Harness) -> f32 {
    harness.frame();
    nodes(harness)
        .iter()
        .find(|node| node.rect.height() == 5000.0)
        .map_or(0.0, |node| -node.rect.y0)
}

#[test]
fn a_finger_drags_the_content_past_the_slop_and_flings_it() {
    let offsets = flung_offsets(60, 60);
    assert!((offsets[0] - 92.0).abs() < 0.1, "was {offsets:?}");
    let first = offsets[1] - offsets[0];
    assert!(first > 60.0, "the content keeps moving, by {first}");
    assert!(
        offsets.windows(2).all(|pair| pair[1] >= pair[0]),
        "it never turns back: {offsets:?}"
    );
    let steps: Vec<f32> = offsets.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(
        steps.windows(2).all(|pair| pair[1] <= pair[0] + 0.1),
        "it slows down all the way: {steps:?}"
    );
    assert_eq!(offsets[9], offsets[10], "it comes to rest");
}

#[test]
fn a_fling_takes_the_same_path_at_every_rate() {
    let slow = flung_offsets(60, 60);
    for (rate, frames) in [(120, 120), (120, 60), (60, 120), (240, 30)] {
        let other = flung_offsets(rate, frames);
        assert!(
            slow.iter().zip(&other).all(|(a, b)| (a - b).abs() < 0.5),
            "{rate} reports and {frames} frames a second went {other:?} instead of {slow:?}"
        );
    }
}

#[test]
fn a_finger_that_stops_before_it_lifts_leaves_the_content_in_place() {
    let mut harness = long_view();
    harness.touch_down(1, Point { x: 60.0, y: 180.0 });
    for step in 1..=5 {
        harness.advance(Duration::from_millis(10));
        harness.touch_move(
            1,
            Point {
                x: 60.0,
                y: 180.0 - 20.0 * step as f32,
            },
        );
    }
    harness.advance(Duration::from_millis(80));
    harness.touch_up(1, Point { x: 60.0, y: 80.0 });
    assert!(!harness.app().is_animating());
    assert_eq!(scrolled(&mut harness), 92.0);
}

#[test]
fn a_finger_that_lands_on_a_fling_stops_it_and_presses_nothing() {
    let presses = Rc::new(Cell::new(0));
    let count = Rc::clone(&presses);
    let mut harness = Harness::new(120.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(row(5000.0, Color::BLACK).on_press(move || count.set(count.get() + 1))),
            )
            .height(px(200.0)),
        )
    });
    harness.settle();
    let at = |y| Point { x: 60.0, y };
    harness.touch_down(1, at(180.0));
    for step in 1..=5 {
        harness.advance(Duration::from_millis(10));
        harness.touch_move(1, at(180.0 - 20.0 * step as f32));
    }
    harness.touch_up(1, at(80.0));
    harness.advance(Duration::from_millis(100));
    assert!(harness.app().is_animating());

    harness.touch_down(1, at(100.0));
    let caught = scrolled(&mut harness);
    assert!(!harness.app().is_animating());
    harness.advance(Duration::from_millis(20));
    harness.touch_up(1, at(100.0));
    harness.advance(Duration::from_millis(200));
    assert_eq!(scrolled(&mut harness), caught);
    assert_eq!(presses.get(), 0);

    harness.touch_down(1, at(100.0));
    harness.touch_up(1, at(100.0));
    assert_eq!(presses.get(), 1, "a tap on content at rest presses");
}

#[test]
fn a_fling_halts_at_the_end_of_the_content() {
    let mut harness = tall_view();
    harness.touch_down(1, Point { x: 60.0, y: 90.0 });
    for step in 1..=5 {
        harness.advance(Duration::from_millis(5));
        harness.touch_move(
            1,
            Point {
                x: 60.0,
                y: 90.0 - 10.0 * step as f32,
            },
        );
    }
    harness.touch_up(1, Point { x: 60.0, y: 40.0 });
    for _ in 0..120 {
        harness.advance(Duration::from_millis(16));
    }
    assert!(!harness.app().is_animating());
    assert_eq!(content_rows(&mut harness)[0].y0, -83.0);
}

#[test]
fn a_finger_scrolls_each_nested_view_along_its_own_axis() {
    let mut harness = Harness::new(120.0, 200.0, 1.0, || {
        panel().column().child(
            scroll(
                column().children([
                    scroll(panel().width(px(500.0)).height(px(80.0)))
                        .axis(ScrollAxis::Horizontal)
                        .into_any(),
                    row(900.0, Color::BLACK).into_any(),
                ]),
            )
            .height(px(200.0)),
        )
    });
    harness.settle();
    let place = |harness: &mut Harness| {
        harness.frame();
        nodes(harness)
            .iter()
            .find(|node| node.rect.width() == 500.0)
            .map(|node| (node.rect.x0, node.rect.y0))
    };
    harness.touch_down(1, Point { x: 100.0, y: 40.0 });
    harness.touch_move(1, Point { x: 72.0, y: 38.0 });
    harness.touch_move(1, Point { x: 70.0, y: 10.0 });
    harness.touch_cancel(1);
    assert_eq!(place(&mut harness), Some((-22.0, 0.0)));

    harness.touch_down(1, Point { x: 100.0, y: 60.0 });
    harness.touch_move(1, Point { x: 98.0, y: 32.0 });
    harness.touch_cancel(1);
    assert_eq!(place(&mut harness), Some((-22.0, -20.0)));
}

#[test]
fn a_pen_drags_the_thumb_and_a_finger_scrolls_under_it() {
    for (pointer, moved) in [
        (Pointer::pen(PointerId(1)), 9.0 / 45.0 * 83.0),
        (Pointer::touch(PointerId(1)), 0.0),
    ] {
        let (mut harness, offset) = view_over(183.0);
        let start = thumb_middle(&mut harness);
        let button = PointerButton::Primary;
        harness.event(InputEvent::PointerDown {
            position: start,
            button,
            pointer,
        });
        for down in [5.0, 9.0] {
            let position = Point {
                y: start.y + down,
                ..start
            };
            harness.event(InputEvent::PointerMoved { position, pointer });
            harness.frame();
        }
        let shown = offset.get();
        assert!((shown - moved).abs() < 0.01, "{pointer:?} went to {shown}");
    }

    let (mut harness, offset) = view_over(183.0);
    let start = thumb_middle(&mut harness);
    harness.touch_down(1, start);
    harness.touch_move(
        1,
        Point {
            y: start.y - 18.0,
            ..start
        },
    );
    assert_eq!(offset.get(), 10.0);
}

#[test]
fn a_view_sent_to_its_top_during_a_fling_shows_it() {
    let (mut harness, offset) = view_over(4000.0);
    harness.touch_down(1, Point { x: 50.0, y: 95.0 });
    for step in 1..=8_u8 {
        harness.advance(Duration::from_millis(10));
        harness.touch_move(
            1,
            Point {
                x: 50.0,
                y: 95.0 - f32::from(step) * 10.0,
            },
        );
    }
    harness.touch_up(1, Point { x: 50.0, y: 15.0 });
    harness.advance(Duration::from_millis(16));
    let flung = offset.get();
    harness.advance(Duration::from_millis(16));
    assert!(offset.get() > flung, "the view is in motion");
    offset.set(0.0);
    harness.advance(Duration::from_millis(16));
    assert_eq!(offset.get(), 0.0);
    harness.advance(Duration::from_millis(16));
    assert_eq!(offset.get(), 0.0);
}
