//! Nodes that are blurred and change their colors, through the public API: what
//! they show and damage, and how style sheets and transitions set them.

use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::Element;
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, PixelRect, Point};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::transform::Transform;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const INK: Color = Color::rgb(200, 100, 50);

/// The gray that has the brightness of the ink.
const GRAY: [u8; 4] = [118, 118, 118, 255];

/// A box in the ink color at `left`, `top` of its parent.
fn inked(left: f32, top: f32, width: f32, height: f32) -> Element<Panel> {
    panel()
        .absolute()
        .inset(Edges {
            left: Length::px(left),
            top: Length::px(top),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .width(px(width))
        .height(px(height))
        .background(INK)
}

fn is_ink(harness: &Harness, x: u32, y: u32) -> bool {
    harness.pixel(x, y) == Some([INK.r, INK.g, INK.b, 255])
}

fn is_empty(harness: &Harness, x: u32, y: u32) -> bool {
    harness.pixel(x, y) == Some([255; 4])
}

fn whole(damage: &[PixelRect]) -> PixelRect {
    let whole = damage.iter().copied().reduce(PixelRect::union);
    whole.unwrap_or_default()
}

#[test]
fn a_blur_spreads_over_the_edge_and_repaints_only_what_it_reaches() {
    let radius = RwSignal::new(0.0);
    let read = radius.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(inked(80.0, 80.0, 40.0, 40.0).filter(move || Filter::new().blur(read.get())))
    });
    harness.frame();
    assert!(is_ink(&harness, 80, 100) && is_empty(&harness, 79, 100));

    radius.set(4.0);
    let report = harness.frame();
    assert!(!report.layout_ran && !report.full);
    assert!(!is_ink(&harness, 80, 100) && !is_empty(&harness, 76, 100));
    assert!(is_ink(&harness, 100, 100) && is_empty(&harness, 60, 100));
    let damage = whole(&report.damage);
    assert!(
        damage.x >= 50 && damage.x + damage.width <= 150,
        "{damage:?}"
    );
    harness.assert_matches_full_repaint();

    radius.set(0.0);
    harness.frame();
    assert!(is_ink(&harness, 80, 100) && is_empty(&harness, 79, 100));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_filter_changes_the_colors_of_everything_in_the_node() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(inked(0.0, 0.0, 40.0, 40.0)).child(
            panel()
                .filter(Filter::new().grayscale(1.0))
                .child(inked(100.0, 100.0, 40.0, 40.0)),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(120, 120), Some(GRAY));
    assert!(is_ink(&harness, 20, 20) && is_empty(&harness, 160, 160));
}

#[test]
fn a_child_that_leaves_a_blurred_node_takes_its_blur_along() {
    let left = RwSignal::new(20.0);
    let read = left.clone();
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        let read = read.clone();
        panel().child(panel().filter(Filter::new().blur(5.0)).child(
            inked(0.0, 40.0, 20.0, 20.0).inset(move || Edges {
                left: Length::px(read.get()),
                top: Length::px(40.0),
                right: Length::Auto,
                bottom: Length::Auto,
            }),
        ))
    });
    harness.frame();
    assert!(!is_empty(&harness, 14, 50));
    left.set(150.0);
    let report = harness.frame();
    assert!(!report.full);
    assert!(is_empty(&harness, 14, 50) && !is_empty(&harness, 144, 50));
    harness.assert_matches_full_repaint();
}

#[test]
fn what_lies_outside_of_the_window_blurs_into_it() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel().child(
            panel()
                .filter(Filter::new().blur(6.0))
                .child(inked(-60.0, 0.0, 58.0, 100.0)),
        )
    });
    harness.frame();
    assert!(!is_empty(&harness, 0, 50) && is_empty(&harness, 40, 50));
}

#[test]
fn a_clip_around_a_blurred_node_cuts_its_blur() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        let blurred = inked(0.0, 0.0, 50.0, 50.0).filter(Filter::new().blur(6.0));
        panel().child(
            panel()
                .width(px(50.0))
                .height(px(50.0))
                .clip(true)
                .child(blurred),
        )
    });
    harness.frame();
    assert!(!is_ink(&harness, 48, 20) && !is_empty(&harness, 48, 20));
    assert!(is_empty(&harness, 50, 20));
}

#[test]
fn a_transition_moves_a_filter_without_a_layout_and_ends_at_its_target() {
    let soft = RwSignal::new(false);
    let read = soft.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let read = read.clone();
        panel().child(
            inked(60.0, 60.0, 80.0, 80.0)
                .transition(Spring::SMOOTH)
                .filter(move || match read.get() {
                    true => Filter::new().blur(9.0).grayscale(1.0),
                    false => Filter::new(),
                }),
        )
    });
    harness.frame();
    soft.set(true);
    let mut between = false;
    for _ in 0..200 {
        let report = harness.advance(Duration::from_millis(16));
        assert!(!report.layout_ran && !report.full);
        harness.assert_matches_full_repaint();
        between |= !is_ink(&harness, 100, 100) && harness.pixel(100, 100) != Some(GRAY);
    }
    assert!(between, "it shows the way");
    assert_eq!(harness.pixel(100, 100), Some(GRAY));
    assert!(!harness.app().needs_frame(), "it comes to rest");
}

#[test]
fn reduced_motion_shows_the_filter_at_once() {
    let gray = RwSignal::new(false);
    let read = gray.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let read = read.clone();
        panel().child(
            inked(60.0, 60.0, 80.0, 80.0)
                .transition(Spring::SMOOTH)
                .filter(move || Filter::new().grayscale(f32::from(u8::from(read.get())))),
        )
    });
    harness.app().set_reduced_motion(true);
    harness.frame();
    gray.set(true);
    harness.frame();
    assert_eq!(harness.pixel(100, 100), Some(GRAY));
    assert!(!harness.app().needs_frame());
}

#[test]
fn a_stylesheet_filters_a_node_until_the_pointer_is_over_it() {
    let css = "photo { filter: grayscale(100%) brightness(1.0); }
        photo:hover { filter: none; }";
    let sheet = Stylesheet::parse("photos.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(inked(60.0, 60.0, 80.0, 80.0).style_name("photo"))
    });
    harness.app().add_stylesheet(sheet);
    harness.frame();
    assert_eq!(harness.pixel(100, 100), Some(GRAY));
    harness.move_to(Point { x: 100.0, y: 100.0 });
    harness.frame();
    assert!(is_ink(&harness, 100, 100));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_percentage_and_a_number_say_the_same() {
    let shown = |value: &str| {
        let sheet = Stylesheet::parse("same.css", &format!("photo {{ filter: {value}; }}"));
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        let mut harness = Harness::new(80.0, 80.0, 1.0, || {
            panel().child(inked(0.0, 0.0, 80.0, 80.0).style_name("photo"))
        });
        harness.app().add_stylesheet(sheet);
        harness.frame();
        harness.pixel(40, 40)
    };
    assert_eq!(shown("brightness(120%)"), shown("brightness(1.2)"));
    assert_eq!(shown("brightness(50%)"), Some([100, 50, 25, 255]));
    assert_eq!(shown("blur(3px)"), Some([INK.r, INK.g, INK.b, 255]));
}

#[test]
fn a_stylesheet_says_what_is_wrong_with_a_filter() {
    for wrong in [
        "blur(4)",
        "blur(-1px)",
        "blur(10%)",
        "brightness(-1)",
        "brightness()",
        "sepia(1)",
        "none blur(1px)",
        "4px",
        "",
    ] {
        let sheet = Stylesheet::parse("wrong.css", &format!("a {{ filter: {wrong}; }}"));
        assert_eq!(sheet.diagnostics().len(), 1, "{wrong}");
    }
}

#[test]
fn a_filter_turns_with_its_node() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            inked(60.0, 90.0, 80.0, 20.0)
                .transform(Transform::new().rotate(90.0))
                .filter(Filter::new().grayscale(1.0)),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(100, 65), Some(GRAY));
    assert!(is_empty(&harness, 65, 100));
}
