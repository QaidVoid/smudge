//! Sizes of widgets that ordinary rules of an app or a desktop theme change,
//! and the pointer, the finger and the keyboard that follow them.

use std::time::Duration;

use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, Direction, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{SplitExt, column, range_slider, slider, split};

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
    view.touch_down(1, at(5.0, 5.0));
    view.touch_up(1, at(5.0, 5.0));
    view.settle();
    view.touch_down(2, at(90.0, 50.0));
    view.touch_move(2, at(50.0, 50.0));
    view.touch_up(2, at(50.0, 50.0));
    view.settle();
    assert_eq!(ratio.get(), 0.3);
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
