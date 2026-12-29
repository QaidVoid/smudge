//! Sizes of widgets that ordinary rules of an app or a desktop theme change,
//! and the pointer, the finger and the keyboard that follow them.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, Direction, WritingDirection, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::text::TextScale;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::dock::{DockLayout, DockNode, DockPanel, dock};
use smudge_widgets::{
    Column, ScrollAxis, ScrollExt, SplitExt, collapsible, color_picker, column, range_slider,
    scroll, slider, split, table,
};

const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("sizes.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

/// Opens a black window whose first frame has the rules of `css`.
fn window<E: IntoElement + 'static>(
    [width, height]: [f32; 2],
    css: &str,
    build: impl Fn() -> E + 'static,
) -> Harness {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(width, height, 1.0, move || {
        panel()
            .column()
            .background(Color::BLACK)
            .align_items(Align::Stretch)
            .child(build())
    });
    window.app().add_stylesheet(sheet(css));
    window.frame();
    window
}

/// The first and the last pixel of `color` along a row, as `[start, end)`.
fn across(window: &Harness, y: u32, color: [u8; 4]) -> [u32; 2] {
    span((0..window_size(window)[0]).filter(|&x| window.pixel(x, y) == Some(color)))
}

/// The first and the last pixel of `color` down a column, as `[start, end)`.
fn down(window: &Harness, x: u32, color: [u8; 4]) -> [u32; 2] {
    span((0..window_size(window)[1]).filter(|&y| window.pixel(x, y) == Some(color)))
}

fn window_size(window: &Harness) -> [u32; 2] {
    let edge = |inside: &dyn Fn(u32) -> bool| (0..).find(|&n| !inside(n)).expect("an edge");
    [
        edge(&|x| window.pixel(x, 0).is_some()),
        edge(&|y| window.pixel(0, y).is_some()),
    ]
}

fn span(mut pixels: impl DoubleEndedIterator<Item = u32>) -> [u32; 2] {
    let first = pixels.next().expect("the color shows");
    [first, pixels.next_back().unwrap_or(first) + 1]
}

fn drag(window: &mut Harness, from: Point, to: Point) {
    window.button_down(from);
    window.move_to(to);
    window.button_up(to);
    window.settle();
    window.assert_matches_full_repaint();
}

#[test]
fn stacked_targets_are_high_enough_for_a_finger_and_keep_their_own_presses() {
    let values = [RwSignal::new(0.0), RwSignal::new(0.0)];
    let open = [RwSignal::new(false), RwSignal::new(false)];
    let (bound, folds) = (values.clone(), open.clone());
    let mut view = window([200.0, 120.0], "", move || {
        column()
            .child(slider(bound[0].clone(), 0.0..=100.0, 1.0))
            .child(slider(bound[1].clone(), 0.0..=100.0, 1.0))
            .child(collapsible(folds[0].clone(), label("One"), panel))
            .child(collapsible(folds[1].clone(), label("Two"), panel))
    });
    for (at_y, moved) in [(1.0, 0), (23.0, 0), (25.0, 1), (47.0, 1)] {
        view.click(at(100.0, at_y));
        let read = values.each_ref().map(|value| value.get() > 0.0);
        assert_eq!(read, [moved == 0, moved == 1], "a press at {at_y}");
        values[moved].set(0.0);
        view.frame();
    }
    for (at_y, folded) in [(49.0, 0), (71.0, 0), (73.0, 1), (95.0, 1)] {
        view.click(at(100.0, at_y));
        let read = open.each_ref().map(Get::get);
        assert_eq!(read, [folded == 0, folded == 1], "a press at {at_y}");
        open[folded].set(false);
        view.frame();
    }
}

/// A slider without a ring, with a green thumb over a blue track.
const SLIDER: &str = "slider, range-slider { border-width: 0; height: 40px; }
    slider-thumb { border-width: 0; border-radius: 0; background: #00ff00; }
    slider-track { background: #0000ff; border-radius: 0; }
    slider-fill { background: transparent; }";

#[test]
fn a_slider_follows_the_size_of_its_thumb_and_its_track() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let value = RwSignal::new(50.0);
        let bound = value.clone();
        let rules = "slider-thumb { width: 40px; height: 30px; } slider-track { height: 10px; }";
        let mut view = window([240.0, 60.0], &format!("{SLIDER} {rules}"), move || {
            slider(bound.clone(), 0.0..=100.0, 1.0).writing_direction(direction)
        });
        assert_eq!(across(&view, 20, GREEN), [100, 140]);
        assert_eq!(down(&view, 120, GREEN), [5, 35], "centered");
        assert_eq!(across(&view, 20, BLUE), [20, 220], "under half a thumb");
        assert_eq!(down(&view, 60, BLUE), [15, 25], "on the same middle line");

        drag(&mut view, at(120.0, 20.0), at(70.0, 20.0));
        let expected = match direction {
            WritingDirection::LeftToRight => 25.0,
            WritingDirection::RightToLeft => 75.0,
        };
        assert_eq!(value.get(), expected, "a quarter of 200 pixels");
        assert_eq!(across(&view, 20, GREEN), [50, 90], "under the pointer");
    }
}

#[test]
fn each_thumb_of_a_range_slider_keeps_its_own_size() {
    let (low, high) = (RwSignal::new(0.0), RwSignal::new(100.0));
    let bound = (low.clone(), high.clone());
    let rules = "slider-thumb.low { width: 40px; height: 40px; }
        slider-thumb.high { width: 10px; height: 10px; background: #ff0000; }";
    let mut view = window([240.0, 60.0], &format!("{SLIDER} {rules}"), move || {
        range_slider(bound.0.clone(), bound.1.clone(), 0.0..=100.0).step(1.0)
    });
    let red = [255, 0, 0, 255];
    assert_eq!(across(&view, 20, GREEN), [0, 40]);
    assert_eq!(across(&view, 20, red), [215, 225], "its middle at 220");

    drag(&mut view, at(35.0, 20.0), at(135.0, 20.0));
    assert_eq!((low.get(), high.get()), (50.0, 100.0), "100 of 200 pixels");
    assert_eq!(across(&view, 20, GREEN), [100, 140]);
    drag(&mut view, at(224.0, 20.0), at(174.0, 20.0));
    assert_eq!((low.get(), high.get()), (50.0, 75.0));
    assert_eq!(across(&view, 20, red), [165, 175]);
}

#[test]
fn a_slider_works_with_no_thumb_and_with_a_huge_one() {
    for (rules, quarter) in [
        ("slider-thumb { width: 0; height: 0; }", 50.0),
        ("slider-thumb { width: 5000px; height: 5000px; }", 75.0),
    ] {
        let value = RwSignal::new(100.0);
        let bound = value.clone();
        let mut view = window([200.0, 60.0], &format!("{SLIDER} {rules}"), move || {
            slider(bound.clone(), 0.0..=100.0, 1.0)
        });
        view.click(at(quarter, 20.0));
        view.settle();
        assert_eq!(value.get(), 25.0, "{rules}");
        view.click(at(199.0, 20.0));
        assert_eq!(value.get(), 100.0, "{rules}");
        view.assert_matches_full_repaint();
    }
}

#[test]
fn a_desktop_theme_grows_the_thumb_for_a_finger() {
    let value = RwSignal::new(0.0);
    let bound = value.clone();
    let mut view = window([240.0, 60.0], SLIDER, move || {
        column().child(slider(bound.clone(), 0.0..=100.0, 1.0).width(px(240.0)))
    });
    let theme = sheet("slider-thumb { min-width: 40px; min-height: 40px; }");
    view.app().set_desktop_stylesheets(vec![theme]);
    view.frame();
    assert_eq!(across(&view, 20, GREEN), [0, 40]);
    view.touch_down(1, at(20.0, 20.0));
    view.touch_move(1, at(120.0, 20.0));
    view.touch_up(1, at(120.0, 20.0));
    view.settle();
    assert_eq!(value.get(), 50.0);
    assert_eq!(across(&view, 20, GREEN), [100, 140]);
}

/// A split of white panes with a green divider without edges.
fn halves(direction: Direction, css: &str, ratio: &RwSignal<f32>) -> Harness {
    let bound = ratio.clone();
    let base = "split { height: 200px; }
        split-divider { background: #00ff00; border-width: 0; }
        split-divider:focus-visible { background: #00ff00; }";
    window([200.0, 200.0], &format!("{base} {css}"), move || {
        let pane = || panel().background(Color::WHITE);
        split(direction, pane(), pane())
            .ratio(bound.clone())
            .min_first(20.0)
            .min_second(20.0)
    })
}

/// Where the divider paints along the axis of the split.
fn divider(view: &Harness, direction: Direction) -> [u32; 2] {
    divider_color(view, direction, GREEN)
}

fn along(direction: Direction, distance: f32) -> Point {
    match direction {
        Direction::Row => at(distance, 50.0),
        Direction::Column => at(50.0, distance),
    }
}

#[test]
fn a_split_follows_the_thickness_of_its_divider() {
    for (direction, rules) in [
        (Direction::Row, "split-divider.row { width: 20px; }"),
        (Direction::Column, "split-divider.column { height: 20px; }"),
        (Direction::Row, "split-divider { flex-basis: 20px; }"),
        (Direction::Column, "split-divider { flex-basis: 20px; }"),
    ] {
        let ratio = RwSignal::new(0.5);
        let mut view = halves(direction, rules, &ratio);
        assert_eq!(divider(&view, direction), [100, 120], "{rules}");
        drag(&mut view, along(direction, 115.0), along(direction, 75.0));
        assert_eq!(divider(&view, direction), [60, 80], "{rules}");
        drag(&mut view, along(direction, 75.0), along(direction, 199.0));
        assert_eq!(divider(&view, direction), [160, 180], "the second minimum");
        assert_eq!(ratio.get(), 0.8);
        view.press_key(Key::Tab);
        view.press_key(Key::Home);
        view.settle();
        assert_eq!(divider(&view, direction), [20, 40]);
        view.press_key(Key::End);
        view.settle();
        assert_eq!(divider(&view, direction), [160, 180]);
    }
}

#[test]
fn a_thick_divider_follows_the_pointer_in_a_right_to_left_split() {
    let ratio = RwSignal::new(0.5);
    let mut view = halves(
        Direction::Row,
        "split-divider { width: 20px; } split { border: 5px solid white; }",
        &ratio,
    );
    view.app()
        .set_writing_direction(WritingDirection::RightToLeft);
    view.settle();
    assert_eq!(across(&view, 50, GREEN), [80, 100]);
    drag(&mut view, at(85.0, 50.0), at(105.0, 50.0));
    assert_eq!(across(&view, 50, GREEN), [100, 120]);
}

const THIN: &str = "split-divider { flex-basis: 1px; }
    split-divider.hover { background: #0000ff; }";

#[test]
fn a_thin_divider_keeps_a_grab_area_over_the_panes() {
    for direction in [Direction::Row, Direction::Column] {
        let ratio = RwSignal::new(0.5);
        let mut view = halves(direction, THIN, &ratio);
        assert_eq!(divider(&view, direction), [100, 101], "a line");
        for beside in [98.0, 103.9] {
            drag(
                &mut view,
                along(direction, beside),
                along(direction, beside),
            );
            view.move_to(at(5.0, 5.0));
            view.advance(Duration::from_secs(1));
            drag(
                &mut view,
                along(direction, beside),
                along(direction, beside - 40.0),
            );
            assert_eq!(ratio.get(), 0.3, "{direction:?} from {beside}");
            let from = divider_color(&view, direction, BLUE);
            assert_eq!(from, [60, 61], "still held under the pointer");
            view.press_key(Key::Home);
            view.settle();
            assert_eq!(ratio.get(), 0.1, "the press gave it the focus");
            ratio.set(0.5);
            view.advance(Duration::from_secs(1));
            view.settle();
        }
        view.button_down(along(direction, 110.0));
        view.move_to(along(direction, 60.0));
        view.button_up(along(direction, 60.0));
        view.settle();
        assert_eq!(ratio.get(), 0.5, "the panes keep the rest");
        view.click(along(direction, 98.0));
        view.press_key(Key::Home);
        assert_eq!(ratio.get(), 0.1);
    }
}

fn divider_color(view: &Harness, direction: Direction, color: [u8; 4]) -> [u32; 2] {
    match direction {
        Direction::Row => across(view, 50, color),
        Direction::Column => down(view, 50, color),
    }
}

#[test]
fn a_finger_grabs_a_thin_divider_from_further_away() {
    let ratio = RwSignal::new(0.5);
    let mut view = halves(Direction::Row, THIN, &ratio);
    view.click(at(5.0, 5.0));
    view.settle();
    view.touch_down(1, at(90.0, 50.0));
    view.touch_move(1, at(50.0, 50.0));
    view.touch_up(1, at(50.0, 50.0));
    view.settle();
    assert_eq!(ratio.get(), 0.3, "the first touch after a mouse");
}

#[test]
fn a_mouse_reaches_the_panes_under_the_area_for_a_finger() {
    use smudge_core::window::Cursor;

    for finger_first in [false, true] {
        let (presses, hovered) = (RwSignal::new(0), RwSignal::new(false));
        let at_offset = RwSignal::new(0.0);
        let bound = (presses.clone(), hovered.clone(), at_offset.clone());
        let mut view = window([200.0, 200.0], THIN, move || {
            let (presses, hovered, at_offset) = bound.clone();
            let content = panel()
                .height(px(900.0))
                .shrink(0.0)
                .cursor(Cursor::Pointer)
                .on_hover(move |over| hovered.set(over))
                .on_press(move || presses.update(|n| *n += 1));
            split(Direction::Row, panel(), scroll(content).offset(at_offset)).height(px(200.0))
        });
        if finger_first {
            view.touch_down(1, at(5.0, 5.0));
            view.touch_up(1, at(5.0, 5.0));
            view.settle();
        }
        view.move_to(at(108.0, 50.0));
        view.settle();
        assert!(hovered.get());
        assert_eq!(view.app().cursor(), Cursor::Pointer);
        view.click(at(108.0, 50.0));
        view.event(InputEvent::Wheel {
            delta: at(0.0, 40.0),
        });
        view.settle();
        assert_eq!((presses.get(), at_offset.get()), (1, 40.0));
        view.move_to(at(102.0, 50.0));
        view.settle();
        assert!(!hovered.get());
        assert_eq!(view.app().cursor(), Cursor::ColumnResize);
    }
}

#[test]
fn a_divider_of_no_size_and_a_huge_one_keep_the_split_working() {
    for direction in [Direction::Row, Direction::Column] {
        let ratio = RwSignal::new(0.5);
        let mut view = halves(direction, "split-divider { flex-basis: 0; }", &ratio);
        drag(&mut view, along(direction, 98.0), along(direction, 58.0));
        assert_eq!(ratio.get(), 0.3);

        let mut view = halves(direction, "split-divider { flex-basis: 5000px; }", &ratio);
        drag(&mut view, along(direction, 150.0), along(direction, 90.0));
        view.press_key(Key::Tab);
        view.press_key(Key::End);
        view.settle();
        assert_eq!(ratio.get(), 0.1, "the first minimum is all that is left");
    }
}

/// A view of 200 by 200 pixels with a blue scrollbar and a green thumb over
/// white content of 800 by 800 pixels.
fn scroller(axis: ScrollAxis, css: &str, offsets: &[RwSignal<f32>; 2]) -> Harness {
    let base = "scrollbar { background: #0000ff; }
        scrollbar-thumb, scrollbar-thumb:hover, scrollbar-thumb:active {
            background: #00ff00; border-radius: 0;
        }";
    let [x, y] = offsets.clone();
    window([200.0, 200.0], &format!("{base} {css}"), move || {
        let content = panel()
            .size(Size::new(800.0, 800.0))
            .shrink(0.0)
            .background(Color::WHITE);
        scroll(content)
            .axis(axis)
            .horizontal_offset(x.clone())
            .offset(y.clone())
            .height(px(200.0))
    })
}

fn offsets() -> [RwSignal<f32>; 2] {
    [RwSignal::new(0.0), RwSignal::new(0.0)]
}

#[test]
fn a_scrollbar_follows_its_thickness_and_its_padding() {
    for rules in [
        "scroll-view { --scrollbar-width: 20px; } scrollbar.vertical { padding: 10px 4px; }",
        "scrollbar.vertical { width: 20px; padding: 10px 4px; }",
    ] {
        let at_offset = offsets();
        let mut view = scroller(ScrollAxis::Vertical, rules, &at_offset);
        view.settle();
        assert_eq!(across(&view, 100, BLUE), [180, 200], "{rules}");
        assert_eq!(across(&view, 20, GREEN), [184, 196], "{rules}");
        assert_eq!(down(&view, 190, GREEN), [10, 55], "a quarter of 180");

        drag(&mut view, at(181.0, 12.0), at(181.0, 79.5));
        assert_eq!(at_offset[1].get(), 300.0, "half of 135 is half of 600");
        assert_eq!(down(&view, 190, GREEN)[1], 123);
        view.click(at(190.0, 5.0));
        view.settle();
        assert_eq!(at_offset[1].get(), 100.0, "a page up, 200 pixels");
        view.click(at(190.0, 199.0));
        view.click(at(190.0, 199.0));
        view.click(at(190.0, 199.0));
        view.settle();
        assert_eq!(down(&view, 190, GREEN), [145, 190], "the end of the way");
        view.assert_matches_full_repaint();
    }
}

#[test]
fn two_scrollbars_keep_clear_of_each_other_at_their_own_thickness() {
    let at_offset = offsets();
    let rules = "scrollbar.vertical { width: 40px; padding: 0; }
        scrollbar.horizontal { height: 20px; padding: 0; }";
    let mut view = scroller(ScrollAxis::Both, rules, &at_offset);
    view.settle();
    assert_eq!(down(&view, 180, GREEN), [0, 45], "a quarter of 180");
    assert_eq!(down(&view, 180, BLUE)[1], 180, "above the other bar");
    assert_eq!(across(&view, 190, GREEN), [0, 40], "a quarter of 160");
    assert_eq!(across(&view, 190, BLUE)[1], 160, "beside the other bar");

    drag(&mut view, at(10.0, 190.0), at(70.0, 190.0));
    drag(&mut view, at(180.0, 10.0), at(180.0, 145.0));
    assert_eq!([at_offset[0].get(), at_offset[1].get()], [300.0, 600.0]);
    assert_eq!(across(&view, 190, GREEN), [60, 100]);
    assert_eq!(down(&view, 180, GREEN), [135, 180]);
}

#[test]
fn a_scrollbar_on_the_left_follows_its_width_and_the_sideways_one_reverses() {
    let at_offset = offsets();
    let rules = "scrollbar.vertical { width: 40px; } scrollbar.horizontal { height: 20px; }";
    let mut view = scroller(ScrollAxis::Both, rules, &at_offset);
    view.app()
        .set_writing_direction(WritingDirection::RightToLeft);
    view.settle();
    assert_eq!(across(&view, 100, BLUE), [0, 40]);
    assert_eq!(across(&view, 190, GREEN), [160, 200]);
    drag(&mut view, at(190.0, 190.0), at(130.0, 190.0));
    assert_eq!(at_offset[0].get(), 300.0);
}

#[test]
fn a_thumb_follows_its_minimum_length() {
    for (least, thumb, to) in [(80, [0, 80], 60.0), (5000, [0, 200], 12.5)] {
        let at_offset = offsets();
        let rules = format!("scrollbar.vertical > scrollbar-thumb {{ min-height: {least}px; }}");
        let mut view = scroller(ScrollAxis::Vertical, &rules, &at_offset);
        view.settle();
        assert_eq!(down(&view, 196, GREEN), thumb);
        drag(&mut view, at(196.0, 10.0), at(196.0, 10.0 + to));
        assert_eq!(at_offset[1].get(), 300.0, "half the way");
        view.click(at(196.0, 1.0));
        view.settle();
        assert_eq!(at_offset[1].get(), 100.0, "a page up before the thumb");
    }
}

#[test]
fn a_view_scrolls_without_a_scrollbar_and_under_a_huge_one() {
    let at_offset = offsets();
    let rules = "scroll-view { --scrollbar-width: 0px; } scrollbar { padding: 0; }";
    let mut view = scroller(ScrollAxis::Vertical, rules, &at_offset);
    view.move_to(at(100.0, 100.0));
    view.event(InputEvent::Wheel {
        delta: at(0.0, 50.0),
    });
    view.settle();
    assert_eq!(at_offset[1].get(), 50.0);
    assert_eq!(view.pixel(199, 100), Some([255, 255, 255, 255]));

    let theme = sheet(":root { --scrollbar-width: 5000px; }");
    let mut view = scroller(ScrollAxis::Both, "", &offsets());
    view.app().set_desktop_stylesheets(vec![theme]);
    view.settle();
    assert_eq!(
        view.pixel(50, 50),
        Some([255, 255, 255, 255]),
        "half the view stays with the content"
    );
    assert_eq!(across(&view, 50, BLUE)[0], 100);
}

#[test]
fn a_scrollbar_without_rules_is_as_wide_as_the_public_width_says() {
    let mut view = scroller(ScrollAxis::Vertical, "", &offsets());
    view.settle();
    let edge = 200 - smudge_widgets::SCROLLBAR_WIDTH as u32;
    assert_eq!(across(&view, 100, BLUE), [edge, 200]);
}

/// What a pointer changes in a table.
struct TableState {
    widths: RwSignal<Vec<f32>>,
    selection: RwSignal<HashSet<u32>>,
}

/// A table of 300 by 200 pixels with two columns of 100 pixels, a blue header
/// and green rows of 28 pixels.
fn grid(css: &str, direction: WritingDirection) -> (Harness, TableState) {
    let base = "table-header { background: #0000ff; } table-row, table-row:selected { background: #00ff00; }";
    let state = Rc::new(std::cell::RefCell::new(None));
    let kept = Rc::clone(&state);
    let rows: Rc<[u32]> = (0..50).collect();
    let mut view = window([300.0, 200.0], &format!("{base} {css}"), move || {
        let rows = Rc::clone(&rows);
        let column = || Column::new("", 100.0, 20.0, Align::Start, false);
        let view = table(
            [column(), column()],
            move || Rc::clone(&rows),
            |row| *row,
            |_, _| panel(),
        )
        .height(px(200.0));
        *kept.borrow_mut() = Some(TableState {
            widths: view.widths(),
            selection: view.selection(),
        });
        panel().writing_direction(direction).column().child(view)
    });
    view.settle();
    let state = state.borrow_mut().take().expect("the table was built");
    (view, state)
}

#[test]
fn a_table_starts_its_rows_below_a_header_of_any_height() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let along = |x: f32| match direction {
            WritingDirection::LeftToRight => x,
            WritingDirection::RightToLeft => 300.0 - x,
        };
        let (mut view, state) = grid("table-header { height: 50px; }", direction);
        let probe = along(50.0) as u32;
        assert_eq!(down(&view, probe, BLUE), [0, 50]);
        assert_eq!(down(&view, probe, GREEN), [50, 200]);
        view.click(at(along(50.0), 51.0));
        view.settle();
        assert_eq!(state.selection.get(), HashSet::from([0]));
        view.click(at(along(50.0), 79.0));
        view.settle();
        assert_eq!(state.selection.get(), HashSet::from([1]));

        drag(&mut view, at(along(97.0), 48.0), at(along(137.0), 48.0));
        assert_eq!(state.widths.get()[0], 140.0, "grabbed low in the header");
    }
}

#[test]
fn a_header_grows_with_the_text_also_when_a_desktop_theme_sizes_it() {
    let twice = TextScale::sampled(TextScale::SAMPLED.map(|size| size * 2.0));
    for (app, desktop, height) in [
        ("", "", 28),
        ("table-header { height: 40px; }", "", 40),
        ("", "table-header { min-height: 44px; }", 44),
    ] {
        let (mut view, _) = grid(app, WritingDirection::LeftToRight);
        view.app().set_desktop_stylesheets(vec![sheet(desktop)]);
        view.settle();
        assert_eq!(down(&view, 50, BLUE), [0, height]);
        view.app().set_text_scale(twice);
        view.settle();
        assert_eq!(down(&view, 50, BLUE), [0, height * 2]);
        view.app().set_text_scale(TextScale::default());
        view.settle();
        assert_eq!(down(&view, 50, BLUE), [0, height]);
    }
}

#[test]
fn a_table_works_without_a_header_and_under_a_huge_one() {
    let (mut view, state) = grid("table-header { height: 0; }", WritingDirection::LeftToRight);
    assert_eq!(down(&view, 50, GREEN), [0, 200]);
    view.click(at(50.0, 29.0));
    view.settle();
    assert_eq!(state.selection.get(), HashSet::from([1]));

    let (mut view, state) = grid(
        "table-header { height: 9000px; }",
        WritingDirection::LeftToRight,
    );
    assert_eq!(down(&view, 50, BLUE), [0, 200]);
    drag(&mut view, at(97.0, 100.0), at(117.0, 100.0));
    assert_eq!(state.widths.get()[0], 120.0);
}

#[test]
fn the_borders_of_a_table_leave_the_handles_at_the_columns() {
    let rules = "table-header { border: 0 solid #ff0000; border-bottom-width: 4px; }
        table-row { border: 0 solid #ffffff; border-bottom-width: 3px; }
        table-header-cell, table-cell { border: 20px solid #ff00ff; border-width: 0 20px 0 30px; }
        table-resize-handle { background: #ffff00; }";
    let magenta = [255, 0, 255, 255];
    let yellow = [255, 255, 0, 255];
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let rtl = direction == WritingDirection::RightToLeft;
        let along = |x: f32| if rtl { 300.0 - x } else { x };
        let (mut view, state) = grid(rules, direction);
        assert_eq!(down(&view, along(50.0) as u32, [255, 0, 0, 255]), [24, 28]);
        for bottom in [56, 84] {
            assert_eq!(
                view.pixel(along(50.0) as u32, bottom - 3),
                Some([255, 255, 255, 255])
            );
            assert_eq!(view.pixel(along(50.0) as u32, bottom - 4), Some(GREEN));
        }
        let edges = if rtl { [100, 300] } else { [0, 200] };
        assert_eq!(across(&view, 40, magenta), edges, "the cells");
        let handles = (0..300).filter(|&x| view.pixel(x, 10) == Some(yellow));
        let expected = if rtl {
            (100..106).chain(200..206)
        } else {
            (94..100).chain(194..200)
        };
        assert!(handles.eq(expected), "six pixels at the end of each column");

        drag(&mut view, at(along(97.0), 10.0), at(along(137.0), 10.0));
        assert_eq!(state.widths.get()[0], 140.0);
        let x = if rtl { 160 } else { 134 };
        assert_eq!(view.pixel(x, 10), Some(yellow), "the handle came along");
        assert_ne!(view.pixel(if rtl { 159 } else { 133 }, 10), Some(yellow));
    }
}

/// A dock of 300 by 200 pixels with the panels `One` and `Two`, blue strips
/// and white content. `floating` floats `One` at a rectangle.
fn docked(css: &str, floating: Option<Rect>) -> (Harness, RwSignal<DockLayout>) {
    let base = "dock-strip { background: #0000ff; border-width: 0; }
        dock-tab, dock-tab:hover { background: transparent; border-width: 0; }
        dock-floating { background: #00ff00; border: 2px solid #ff0000; border-radius: 0; }";
    let mut layout = DockLayout::new(DockNode::Group {
        panels: vec!["One".into(), "Two".into()],
        active: "Two".into(),
    })
    .expect("a layout");
    if let Some(rect) = floating {
        layout.float("One", rect).expect("the panel floats");
    }
    let model = RwSignal::new(layout);
    let shown = model.clone();
    let mut view = window([300.0, 200.0], &format!("{base} {css}"), move || {
        let content = |key: &str| {
            DockPanel::new(key.to_owned(), || {
                panel()
                    .background(Color::WHITE)
                    .width(pct(100.0))
                    .height(pct(100.0))
            })
        };
        dock(shown.clone(), content)
            .width(px(300.0))
            .height(px(200.0))
    });
    view.settle();
    (view, model)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn a_dock_follows_the_height_of_its_strip() {
    let twice = TextScale::sampled(TextScale::SAMPLED.map(|size| size * 2.0));
    for (rules, height) in [
        ("", 36),
        ("dock-strip { height: 50px; }", 50),
        ("dock-strip { height: 20px; }", 20),
    ] {
        let (mut view, model) = docked(rules, None);
        assert_eq!(down(&view, 290, BLUE), [0, height]);
        assert_eq!(down(&view, 290, WHITE), [height, 200]);
        view.click(at(20.0, height as f32 - 2.0));
        view.settle();
        let active = model.read(|layout| match layout.root() {
            Some(DockNode::Group { active, .. }) => active.clone(),
            _ => String::new(),
        });
        assert_eq!(active, "One", "the tab is as high as the strip");
        view.app().set_text_scale(twice);
        view.settle();
        assert_eq!(down(&view, 290, BLUE), [0, height * 2]);
    }
    let (view, _) = docked("dock-strip { height: 0; }", None);
    assert_eq!(down(&view, 290, WHITE), [0, 200]);
}

fn floating(model: &RwSignal<DockLayout>) -> Rect {
    model.read(|layout| layout.floating()[0].rect())
}

#[test]
fn a_floating_panel_resizes_by_the_whole_of_its_padding() {
    let base = Rect::new(50.0, 20.0, 230.0, 160.0);
    let rules = "dock-floating { padding: 12px 24px 16px 20px; }";
    for (from, to, expected) in [
        (
            at(70.0, 90.0),
            at(60.0, 95.0),
            Rect::new(40.0, 20.0, 230.0, 160.0),
        ),
        (
            at(206.0, 90.0),
            at(216.0, 95.0),
            Rect::new(50.0, 20.0, 240.0, 160.0),
        ),
        (
            at(140.0, 32.0),
            at(145.0, 27.0),
            Rect::new(50.0, 15.0, 230.0, 160.0),
        ),
        (
            at(140.0, 143.0),
            at(145.0, 153.0),
            Rect::new(50.0, 20.0, 230.0, 170.0),
        ),
        (
            at(206.0, 143.0),
            at(216.0, 153.0),
            Rect::new(50.0, 20.0, 240.0, 170.0),
        ),
        (
            at(70.0, 32.0),
            at(60.0, 27.0),
            Rect::new(40.0, 15.0, 230.0, 160.0),
        ),
    ] {
        let (mut view, model) = docked(rules, Some(base));
        assert_eq!(across(&view, 100, GREEN), [52, 228], "inside the border");
        assert_eq!(view.pixel(71, 100), Some(GREEN));
        assert_eq!(view.pixel(72, 100), Some(WHITE), "20 pixels of padding");
        assert_eq!(view.pixel(203, 100), Some(WHITE));
        assert_eq!(view.pixel(204, 100), Some(GREEN), "24 pixels of padding");
        drag(&mut view, from, to);
        assert_eq!(floating(&model), expected, "from {from:?}");
    }
}

#[test]
fn a_floating_panel_without_padding_still_resizes_at_its_edges() {
    let base = Rect::new(50.0, 20.0, 230.0, 160.0);
    let (mut view, model) = docked("dock-floating { padding: 0; }", Some(base));
    assert_eq!(
        across(&view, 100, WHITE)[0],
        0,
        "the docked panel around it"
    );
    assert_eq!(view.pixel(52, 100), Some(WHITE), "up to the border");
    drag(&mut view, at(56.0, 100.0), at(46.0, 100.0));
    assert_eq!(floating(&model), Rect::new(40.0, 20.0, 230.0, 160.0));
    drag(&mut view, at(60.0, 100.0), at(80.0, 100.0));
    assert_eq!(floating(&model).x0, 40.0, "past the five pixels");
}

/// The number of cases each property test runs when `PROPTEST_CASES` is unset.
const DEFAULT_CASES: u32 = 64;

/// A failure is written to `tests/proptest-regressions/`, which is kept under
/// version control.
fn config() -> ProptestConfig {
    ProptestConfig {
        cases: DEFAULT_CASES,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/proptest-regressions/sizes.txt"
        )))),
        ..ProptestConfig::default()
    }
}

/// Opens a window at `scale` whose content starts `place` from its corner and
/// asks for a frame that nothing follows, before and after `change`.
fn settles<E: IntoElement + 'static>(
    scale: f32,
    place: f32,
    css: &str,
    build: impl Fn() -> E + 'static,
    change: impl FnOnce(),
) {
    TextSystem::bundled_only().install();
    let mut view = Harness::new(300.0, 240.0, scale, move || {
        panel()
            .column()
            .align_items(Align::Stretch)
            .padding(px(place))
            .child(build())
    });
    view.app().add_stylesheet(sheet(css));
    view.settle();
    assert!(!view.woken(), "still drawing: {css}");
    change();
    view.settle();
    assert!(!view.woken(), "still drawing after the change: {css}");
}

fn scales() -> impl Strategy<Value = f32> {
    prop::sample::select(vec![1.0_f32, 1.25, 1.5, 2.0])
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn sliders_settle_at_any_size(
        scale in scales(),
        place in 0.0_f32..4.0,
        thumbs in [0.0_f32..60.0, 0.0_f32..60.0],
        percent in 0.0_f32..150.0,
        track in 0.0_f32..30.0,
        values in [0.0_f64..100.0, 0.0_f64..100.0],
    ) {
        for thumb in [
            format!(".low, slider-thumb {{ width: {}px; }} .high {{ width: {}px; }}", thumbs[0], thumbs[1]),
            format!("slider-thumb {{ width: {percent}%; height: {percent}%; }}"),
        ] {
            let css = format!("{thumb} slider-track {{ height: {track}px; }}");
            let value = RwSignal::new(values[0]);
            let shown = value.clone();
            settles(scale, place, &css, move || {
                column()
                    .child(slider(shown.clone(), 0.0..=100.0, 0.1))
                    .child(range_slider(
                        shown.clone(),
                        RwSignal::new(100.0),
                        0.0..=100.0,
                    ))
                    .child(color_picker(RwSignal::new(Color::rgb(20, 90, 200))))
            }, || value.set(values[1]));
        }
    }

    #[test]
    fn splits_and_scrollbars_settle_at_any_size(
        scale in scales(),
        place in 0.0_f32..4.0,
        size in 0.0_f32..40.0,
        padding in 0.0_f32..12.0,
        least in 0.0_f32..150.0,
        ratios in [0.0_f32..1.0, 0.0_f32..1.0],
        length in 100.0_f32..900.0,
    ) {
        let css = format!(
            "split-divider {{ flex-basis: {size}px; }}
            scroll-view {{ --scrollbar-width: {size}px; }}
            scrollbar {{ padding: {padding}px; }}
            scrollbar-thumb {{ min-width: {least}px; min-height: {least}px; }}"
        );
        for direction in [Direction::Row, Direction::Column] {
            let ratio = RwSignal::new(ratios[0]);
            let shown = ratio.clone();
            settles(scale, place, &css, move || {
                let content = panel().size(Size::new(length, length)).shrink(0.0);
                split(direction, scroll(content).axis(ScrollAxis::Both), panel())
                    .ratio(shown.clone())
                    .height(px(200.0))
            }, || ratio.set(ratios[1]));
        }
    }

    #[test]
    fn tables_and_docks_settle_at_any_size(
        scale in scales(),
        place in 0.0_f32..4.0,
        height in 0.0_f32..60.0,
        border in 0.0_f32..12.0,
        padding in 0.0_f32..30.0,
        widths in [10.0_f32..150.0, 10.0_f32..150.0],
    ) {
        let css = format!(
            "table-header, dock-strip {{ height: {height}px; }}
            table-header-cell, table-cell, dock-floating {{ border-width: {border}px; }}
            dock-floating {{ padding: {padding}px; }}"
        );
        let resized = Rc::new(std::cell::RefCell::new(None));
        let kept = Rc::clone(&resized);
        settles(scale, place, &css, move || {
            let rows: Rc<[u32]> = (0..9).collect();
            let view = table(
                [Column::new("One", widths[0], 10.0, Align::Start, true)],
                move || Rc::clone(&rows),
                |row| *row,
                |_, _| panel(),
            );
            *kept.borrow_mut() = Some(view.widths());
            view.height(px(200.0))
        }, || {
            let widths_now = resized.borrow().clone().expect("the table was built");
            widths_now.set(vec![widths[1]]);
        });

        let mut layout = DockLayout::new(DockNode::Group {
            panels: vec!["One".into(), "Two".into()],
            active: "Two".into(),
        })
        .expect("a layout");
        let rect = Rect::new(20.0 + place, 30.0, 200.0 + widths[0], 190.0);
        layout.float("One", rect).expect("the panel floats");
        let model = RwSignal::new(layout);
        let shown = model.clone();
        settles(scale, place, &css, move || {
            dock(shown.clone(), |key| DockPanel::new(key.to_owned(), panel)).height(px(200.0))
        }, || {
            let rect = Rect::new(20.0, 30.0 + place, 200.0 + widths[1], 190.0);
            model.update(|layout| layout.move_floating("One", rect).expect("it floats"));
        });
    }
}

#[test]
fn a_thumb_of_a_fractional_width_settles_in_the_middle() {
    settles(
        1.0,
        0.0,
        "slider { width: 200px; border-width: 0; padding: 0; } slider-thumb { width: 1.2em; }",
        || slider(RwSignal::new(50.0), 0.0..=100.0, 1.0),
        || {},
    );
}
