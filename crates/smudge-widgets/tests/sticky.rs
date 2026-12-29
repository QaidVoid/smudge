//! Whole-frame behavior of headers that stay at an edge of their scroll view.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Edge, Edges, Overflow, WritingDirection, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_widgets::{ScrollAxis, ScrollExt, column, row, scroll};

const HEADER: Color = Color::rgb(10, 20, 200);
const HEAD: f32 = 20.0;
const ROW: f32 = 30.0;
const ROWS: usize = 5;
const SECTION: f32 = HEAD + ROW * ROWS as f32;
const VIEW: f32 = 100.0;

type Log = Rc<RefCell<Vec<String>>>;

fn part(name: String, height: f32, color: Color, log: &Log) -> Element<Panel> {
    let (log, pressed) = (Rc::clone(log), name.clone());
    panel()
        .height(px(height))
        .shrink(0.0)
        .background(color)
        .role(Role::Button)
        .accessible_label(name)
        .on_press(move || log.borrow_mut().push(pressed.clone()))
        .activate_on_keys()
}

fn section(at: usize, edge: Edge, log: &Log) -> Element<Panel> {
    let header = part(format!("header {at}"), HEAD, HEADER, log).sticky(edge);
    let rows = (0..ROWS).map(|row| {
        let color = Color::rgb(200, (at * 60) as u8, (row * 40) as u8);
        part(format!("row {at}.{row}"), ROW, color, log)
    });
    let section = column().shrink(0.0);
    match edge {
        Edge::Bottom => section.children(rows).child(header),
        _ => section.child(header).children(rows),
    }
}

/// Four sections in a view of [`VIEW`] pixels, with its offset.
fn sections(edge: Edge) -> (Harness, RwSignal<f32>, Log) {
    let (offset, log) = (RwSignal::new(0.0), Log::default());
    let (bound, held) = (offset.clone(), Rc::clone(&log));
    let mut harness = Harness::new(120.0, VIEW, 1.0, move || {
        scroll(column().children((0..4).map(|at| section(at, edge, &held))))
            .height(px(VIEW))
            .width(px(120.0))
            .offset(bound)
    });
    harness.settle();
    (harness, offset, log)
}

fn found(harness: &mut Harness, name: &str) -> SemanticsNode {
    let nodes = harness.app().semantics_nodes();
    let node = nodes
        .into_iter()
        .find(|node| node.label.as_deref() == Some(name));
    node.expect("the node is in the tree")
}

/// The rows of pixels that show the color of the headers.
fn painted(harness: &Harness) -> Vec<u32> {
    let blue = |y: &u32| harness.pixel(5, *y) == Some([10, 20, 200, 255]);
    (0..VIEW as u32).filter(blue).collect()
}

/// Where the top of header `at` belongs at `offset`.
fn top(at: usize, offset: f32) -> f32 {
    let start = at as f32 * SECTION - offset;
    start.max(0.0).min((start + SECTION - HEAD).max(start))
}

#[test]
fn a_header_stays_at_the_top_until_its_section_pushes_it_out() {
    let (mut harness, offset, log) = sections(Edge::Top);
    for step in 0..110 {
        let to = step as f32 * 5.0;
        offset.set(to);
        let report = harness.frame();
        assert!(!report.layout_ran);
        assert_eq!(report.nodes_painted, 0, "at {to}");
        harness.assert_matches_full_repaint();
        let mut shown = Vec::new();
        for at in 0..4 {
            let at_top = top(at, to);
            let bounds = found(&mut harness, &format!("header {at}")).bounds;
            assert_eq!((bounds.y0, bounds.y1), (at_top, at_top + HEAD), "at {to}");
            let seen = (0..VIEW as u32).filter(|y| {
                let y = *y as f32;
                y >= bounds.y0 && y < bounds.y1
            });
            shown.extend(seen);
            let middle = at_top + HEAD / 2.0;
            if (0.0..VIEW).contains(&middle) {
                harness.click(Point { x: 5.0, y: middle });
                assert_eq!(log.take(), [format!("header {at}")], "at {to}");
            }
        }
        shown.sort_unstable();
        assert_eq!(painted(&harness), shown, "at {to}");
    }
}

#[test]
fn a_scroll_past_headers_paints_no_node() {
    let (mut harness, offset, _) = sections(Edge::Top);
    for to in [3.0, 40.0, 41.0, 160.0, 175.0, 300.0, 0.0] {
        offset.set(to);
        let report = harness.frame();
        assert_eq!(report.nodes_painted, 0, "at {to}");
        assert!(!report.layout_ran);
    }
}

#[test]
fn a_footer_stays_at_the_bottom_while_its_section_is_in_view() {
    let (mut harness, offset, log) = sections(Edge::Bottom);
    for (to, y) in [(0.0, 80.0), (60.0, 80.0), (75.0, 75.0), (100.0, 50.0)] {
        offset.set(to);
        harness.frame();
        harness.assert_matches_full_repaint();
        let bounds = found(&mut harness, "header 0").bounds;
        assert_eq!(bounds.y0, y, "at {to}");
        harness.click(Point { x: 5.0, y: y + 1.0 });
        assert_eq!(log.take(), ["header 0"]);
    }
}

#[test]
fn a_column_header_stays_at_the_reading_start_of_a_view_that_scrolls_sideways() {
    for (direction, start, scrolled) in [
        (WritingDirection::LeftToRight, 0.0, 0.0),
        (WritingDirection::RightToLeft, 80.0, 80.0),
    ] {
        let offset = RwSignal::new(0.0);
        let bound = offset.clone();
        let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
            let name = panel()
                .width(px(20.0))
                .shrink(0.0)
                .background(HEADER)
                .role(Role::Button)
                .accessible_label("name")
                .sticky(Edge::Start);
            let rest = panel().width(px(300.0)).shrink(0.0);
            scroll(row().height(px(40.0)).shrink(0.0).child(name).child(rest))
                .axis(ScrollAxis::Horizontal)
                .horizontal_offset(bound)
                .width(px(100.0))
                .writing_direction(direction)
        });
        harness.settle();
        assert_eq!(found(&mut harness, "name").bounds.x0, start);
        offset.set(130.0);
        harness.frame();
        assert_eq!(found(&mut harness, "name").bounds.x0, scrolled);
        harness.assert_matches_full_repaint();
    }
}

/// A header before an opaque row that lies over part of it, in a box that
/// scrolls or not.
fn overlapping(overflow: Overflow, offset: f32) -> (Harness, Log) {
    let log = Log::default();
    let held = Rc::clone(&log);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let row = part("row".to_owned(), 200.0, Color::rgb(200, 0, 0), &held);
        let header = part("header".to_owned(), HEAD, HEADER, &held).sticky(Edge::Top);
        panel()
            .column()
            .width(px(100.0))
            .height(px(60.0))
            .overflow(overflow)
            .scroll_offset(move || Point { x: 0.0, y: offset })
            .child(header)
            .child(row.margin_edges(Edges {
                top: -8.0,
                ..Edges::all(0.0)
            }))
    });
    harness.settle();
    (harness, log)
}

#[test]
fn a_header_covers_a_later_row_only_in_a_scroll_view() {
    for (overflow, offset, header_wins) in [
        (Overflow::Scroll, 0.0, true),
        (Overflow::Scroll, 50.0, true),
        (Overflow::Visible, 0.0, false),
        (Overflow::Clip, 0.0, false),
    ] {
        let (mut harness, log) = overlapping(overflow, offset);
        for name in ["header", "row"] {
            harness.press_key(Key::Tab);
            let focused = harness.app().focused();
            assert_eq!(focused, Some(found(&mut harness, name).id), "{overflow:?}");
        }
        let place = Point { x: 50.0, y: 16.0 };
        let wins = harness.pixel(50, 16) == Some([10, 20, 200, 255]);
        assert_eq!(wins, header_wins, "{overflow:?}");
        harness.click(place);
        assert_eq!(log.take(), [if wins { "header" } else { "row" }]);
        let nodes = harness.app().semantics_nodes();
        let names: Vec<_> = nodes.iter().filter_map(|node| node.label.clone()).collect();
        assert_eq!(names, ["header", "row"]);
    }
}

#[test]
fn a_box_that_begins_to_scroll_lifts_its_header() {
    let overflow = RwSignal::new(Overflow::Clip);
    let read = overflow.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let log = Log::default();
        let row = part("row".to_owned(), 200.0, Color::rgb(200, 0, 0), &log);
        let header = part("header".to_owned(), HEAD, HEADER, &log).sticky(Edge::Top);
        panel()
            .column()
            .width(px(100.0))
            .height(px(60.0))
            .overflow(move || read.get())
            .child(header)
            .child(row.margin_edges(Edges {
                top: -8.0,
                ..Edges::all(0.0)
            }))
    });
    harness.settle();
    for next in [Overflow::Scroll, Overflow::Clip, Overflow::Scroll] {
        overflow.set(next);
        harness.frame();
        let lifted = harness.pixel(50, 16) == Some([10, 20, 200, 255]);
        assert_eq!(lifted, next == Overflow::Scroll);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_focused_row_comes_into_view_below_the_header_of_its_section() {
    let (mut harness, offset, _) = sections(Edge::Top);
    for _ in 0..16 {
        harness.press_key(Key::Tab);
    }
    harness.settle();
    assert!(offset.get() > SECTION);
    for _ in 0..15 {
        harness.press_key_with(
            Key::Tab,
            smudge_core::input::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        harness.settle();
        let focused = harness.app().focused().expect("a row has the focus");
        let nodes = harness.app().semantics_nodes();
        let node = nodes.iter().find(|node| node.id == focused);
        let node = node.expect("the focused node shows").clone();
        let name = node.label.expect("every stop has a name");
        assert!(node.bounds.y0 >= 0.0 && node.bounds.y1 <= VIEW, "{name}");
        if let Some(at) = name.strip_prefix("row ") {
            let header = found(&mut harness, &format!("header {}", &at[..1]));
            assert!(node.bounds.y0 >= header.bounds.y1, "{name} is under it");
        }
    }
}

#[test]
fn a_header_in_a_nested_view_stays_within_the_inner_one() {
    let (outer, inner) = (RwSignal::new(0.0), RwSignal::new(0.0));
    let (outside, inside) = (outer.clone(), inner.clone());
    let mut harness = Harness::new(120.0, VIEW, 1.0, move || {
        let log = Log::default();
        let view = scroll(column().children((0..3).map(|at| section(at, Edge::Top, &log))))
            .height(px(60.0))
            .shrink(0.0)
            .offset(inside);
        let above = panel().height(px(50.0)).shrink(0.0);
        let below = panel().height(px(300.0)).shrink(0.0);
        scroll(column().child(above).child(view).child(below))
            .height(px(VIEW))
            .width(px(120.0))
            .offset(outside)
    });
    harness.settle();
    inner.set(40.0);
    harness.frame();
    assert_eq!(found(&mut harness, "header 0").bounds.y0, 50.0);
    assert_eq!(painted(&harness), (50..70).collect::<Vec<_>>());
    harness.assert_matches_full_repaint();
    outer.set(60.0);
    harness.frame();
    assert_eq!(found(&mut harness, "header 0").bounds.y0, -10.0);
    assert_eq!(painted(&harness), (0..10).collect::<Vec<_>>());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_header_in_a_section_that_grows_stays_in_place() {
    let (offset, rows) = (RwSignal::new(140.0), RwSignal::new(ROW));
    let (bound, height) = (offset.clone(), rows.clone());
    let mut harness = Harness::new(120.0, VIEW, 1.0, move || {
        let log = Log::default();
        let filler = panel()
            .height(move || px(height.get() * ROWS as f32))
            .shrink(0.0);
        let header = part("header".to_owned(), HEAD, HEADER, &log).sticky(Edge::Top);
        let first = column().shrink(0.0).child(header).child(filler);
        scroll(column().child(first).child(section(1, Edge::Top, &log)))
            .height(px(VIEW))
            .offset(bound)
    });
    harness.settle();
    for height in [ROW, 26.0, 60.0, ROW] {
        rows.set(height);
        harness.settle();
        let end = height * ROWS as f32 + HEAD - 140.0;
        let bounds: Rect = found(&mut harness, "header").bounds;
        assert_eq!(bounds.y0, (end - HEAD).min(0.0));
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn what_hangs_out_of_a_stuck_header_shows_after_its_section_has_left() {
    let offset = RwSignal::new(0.0);
    let bound = offset.clone();
    let mut harness = Harness::new(120.0, VIEW, 1.0, move || {
        let flag = panel()
            .width(px(120.0))
            .height(px(60.0))
            .shrink(0.0)
            .background(HEADER);
        let header = panel().height(px(HEAD)).shrink(0.0).child(flag);
        let short = column()
            .height(px(70.0))
            .shrink(0.0)
            .child(header.sticky(Edge::Top));
        let rest = panel().height(px(400.0)).shrink(0.0);
        scroll(column().child(short).child(rest))
            .height(px(VIEW))
            .width(px(120.0))
            .offset(bound)
    });
    harness.settle();
    for (to, rows) in [(0.0, 0..60), (30.0, 0..60), (85.0, 0..25), (30.0, 0..60)] {
        offset.set(to);
        harness.frame();
        assert_eq!(painted(&harness), rows.collect::<Vec<_>>(), "at {to}");
        harness.assert_matches_full_repaint();
    }
}
