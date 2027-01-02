//! Borders whose sides have colors of their own.

use std::time::Duration;

use smudge_core::geometry::Color;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;

const RED: [u8; 4] = [255, 0, 0, 255];
const LIME: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("sides.css", css);
    assert_eq!(sheet.diagnostics(), [], "{css}");
    sheet
}

fn boxed(css: &str) -> Harness {
    let mut harness = Harness::new(60.0, 60.0, 1.0, || {
        panel().child(panel().width(px(40.0)).height(px(40.0)).style_name("tile"))
    });
    harness.app().add_stylesheet(sheet(css));
    harness.frame();
    harness
}

/// The colors in the middle of the top, right, bottom and left side.
fn sides(harness: &Harness) -> [[u8; 4]; 4] {
    [(20, 1), (38, 20), (20, 38), (1, 20)]
        .map(|(x, y)| harness.pixel(x, y).expect("inside of the surface"))
}

#[test]
fn each_side_takes_the_last_color_that_names_it() {
    for (css, expected) in [
        (
            "border-width: 3px; border-color: red lime blue black;",
            [RED, LIME, BLUE, BLACK],
        ),
        (
            "border-width: 3px; border-color: red blue;",
            [RED, BLUE, RED, BLUE],
        ),
        (
            "border: 3px solid red; border-bottom-color: blue;",
            [RED, RED, BLUE, RED],
        ),
        (
            "border-bottom: 3px solid blue;",
            [WHITE, WHITE, BLUE, WHITE],
        ),
        ("border-left-color: blue; border: 3px solid red;", [RED; 4]),
        (
            "border: 3px solid red; border-top: none;",
            [WHITE, RED, RED, RED],
        ),
        (
            "border: 3px solid red; border-right-color: transparent;",
            [RED, WHITE, RED, RED],
        ),
        (
            "color: blue; border: 3px solid red; border-left-color: currentColor;",
            [RED, RED, RED, BLUE],
        ),
        (
            "--own: blue; border: 3px solid red; border-top-color: var(--own);",
            [BLUE, RED, RED, RED],
        ),
        (
            "border: 3px solid red; border-inline-start-color: blue;",
            [RED, RED, RED, BLUE],
        ),
    ] {
        let harness = boxed(&format!("tile {{ {css} }}"));
        assert_eq!(sides(&harness), expected, "{css}");
    }
}

#[test]
fn a_side_in_reading_order_follows_the_writing_direction() {
    let mut harness = boxed("tile { border: 3px solid red; border-inline-start-color: blue; }");
    let direction = WritingDirection::RightToLeft;
    harness.app().set_writing_direction(direction);
    harness.frame();
    let ends = [21, 58].map(|x| harness.pixel(x, 20).expect("inside of the surface"));
    assert_eq!(ends, [RED, BLUE], "the tile stands at the right now");
}

#[test]
fn a_color_set_in_code_is_that_of_every_side() {
    let mut harness = Harness::new(60.0, 60.0, 1.0, || {
        let tile = panel().width(px(40.0)).height(px(40.0)).style_name("tile");
        panel().child(tile.border_color(Color::rgb(0, 0, 255)))
    });
    let css = "tile { border-width: 3px; border-left-color: red; }";
    harness.app().add_stylesheet(sheet(css));
    harness.frame();
    assert_eq!(sides(&harness), [BLUE; 4]);
}

#[test]
fn two_colors_meet_in_the_middle_of_a_round_corner_without_a_gap() {
    let harness =
        boxed("tile { border: 6px solid black; border-left-color: blue; border-radius: 16px; }");
    for step in 0..40 {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / 40.0;
        let at = |angle: f32| (16.0 - 13.0 * angle.cos(), 16.0 - 13.0 * angle.sin());
        let (x, y) = at(angle);
        let [red, green, _, alpha] = harness.pixel(x as u32, y as u32).expect("inside");
        assert_eq!((red, green, alpha), (0, 0, 255), "{x} {y}");
    }
    assert_eq!(harness.pixel(4, 12), Some(BLUE));
    assert_eq!(harness.pixel(12, 4), Some(BLACK));
}

#[test]
fn a_side_moves_from_the_color_of_the_border_and_back() {
    let on = RwSignal::new(false);
    let active = on.clone();
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        let active = active.clone();
        let tile = panel().width(px(40.0)).height(px(40.0)).style_name("tile");
        panel().child(tile.class_if("on", move || active.get()))
    });
    harness.app().add_stylesheet(sheet(
        "tile { border: 3px solid red; transition: spring(smooth); }
         tile.on { border-bottom-color: blue; }",
    ));
    harness.frame();
    assert_eq!(sides(&harness), [RED; 4]);
    for (next, end) in [(true, BLUE), (false, RED)] {
        on.set(next);
        harness.frame();
        harness.advance(Duration::from_millis(60));
        let [top, right, bottom, left] = sides(&harness);
        assert_eq!([top, right, left], [RED; 3]);
        assert!(bottom[0] > 0 && bottom[2] > 0, "on the way: {bottom:?}");
        for _ in 0..200 {
            harness.advance(Duration::from_millis(16));
        }
        assert_eq!(sides(&harness), [RED, RED, end, RED]);
        assert!(!harness.app().is_animating());
    }
}
