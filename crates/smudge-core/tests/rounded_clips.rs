//! Behavior tests for nodes that clip their children to rounded corners.
//!
//! A clipping node with a corner radius cuts its children to its rounded
//! padding box: they do not paint over its corners, a press in a cut-off
//! corner does not reach them, and a damaged repaint stays equal to a full
//! one.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::paint::DisplayItem;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

/// The color of the card behind its child.
const CARD: Color = Color::rgb(240, 240, 240);

/// The color of the card's border.
const BORDER: Color = Color::rgb(20, 20, 20);

/// A card at (10, 10) of 80 by 60 with a border of 2 and corners of 16 that
/// clips a child filling the inside of its border.
fn card(radius: RwSignal<f32>, child: Element<Panel>) -> Element<Panel> {
    panel().padding(px(10.0)).child(
        panel()
            .width(px(80.0))
            .height(px(60.0))
            .border(2.0)
            .border_color(BORDER)
            .background(CARD)
            .corner_radius(move || radius.get().into())
            .clip(true)
            .child(child.width(px(76.0)).height(px(56.0))),
    )
}

/// The clip items of the display list a further frame draws from.
fn clips(harness: &mut Harness) -> Vec<DisplayItem> {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter(|item| {
            matches!(
                item,
                DisplayItem::PushClip(_) | DisplayItem::PushRoundedClip { .. }
            )
        })
        .cloned()
        .collect()
}

#[test]
fn a_rounded_clip_shrinks_each_radius_by_the_border() {
    let radius = RwSignal::new(16.0);
    let mut harness = Harness::new(120.0, 90.0, 1.0, move || {
        card(radius, panel().background(Color::rgb(200, 0, 0)))
    });
    harness.frame();
    assert_eq!(
        clips(&mut harness),
        [DisplayItem::PushRoundedClip {
            rect: Rect::new(12.0, 12.0, 88.0, 68.0),
            radii: Corners::all(14.0),
        }],
        "the children are clipped to the padding box with the inner radii"
    );
}

#[test]
fn a_corner_the_border_swallows_clips_square() {
    let mut harness = Harness::new(120.0, 90.0, 1.0, || {
        panel().padding(px(10.0)).child(
            panel()
                .width(px(80.0))
                .height(px(60.0))
                .border_edges(Edges {
                    top: 2.0,
                    right: 6.0,
                    bottom: 2.0,
                    left: 2.0,
                })
                .corner_radii(Corners {
                    top_left: 0.0,
                    top_right: 5.0,
                    bottom_right: 10.0,
                    bottom_left: 1.5,
                })
                .clip(true)
                .child(panel()),
        )
    });
    harness.frame();
    assert_eq!(
        clips(&mut harness),
        [DisplayItem::PushRoundedClip {
            rect: Rect::new(12.0, 12.0, 84.0, 68.0),
            radii: Corners {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: 4.0,
                bottom_left: 0.0,
            },
        }],
        "each radius loses the wider side beside it and stops at zero"
    );
}

#[test]
fn a_square_clipping_node_keeps_a_rectangular_clip() {
    for radius in [0.0, 2.0] {
        let radius = RwSignal::new(radius);
        let mut harness = Harness::new(120.0, 90.0, 1.0, move || card(radius, panel()));
        harness.frame();
        assert_eq!(
            clips(&mut harness),
            [DisplayItem::PushClip(Rect::new(12.0, 12.0, 88.0, 68.0))],
            "a corner no wider than the border leaves a square clip"
        );
    }
}

#[test]
fn a_press_in_a_clipped_off_corner_misses_the_child() {
    let presses = Rc::new(Cell::new(0));
    let radius = RwSignal::new(16.0);
    let mut harness = Harness::new(120.0, 90.0, 1.0, {
        let presses = Rc::clone(&presses);
        let radius = radius.clone();
        move || {
            card(
                radius,
                panel().on_press(move || presses.set(presses.get() + 1)),
            )
        }
    });
    harness.frame();

    harness.click(Point { x: 13.0, y: 13.0 });
    harness.frame();
    assert_eq!(presses.get(), 0, "the corner is outside the rounded clip");

    harness.click(Point { x: 86.0, y: 66.0 });
    harness.frame();
    assert_eq!(presses.get(), 0, "the bottom right corner is cut off too");

    harness.click(Point { x: 20.0, y: 20.0 });
    harness.frame();
    assert_eq!(
        presses.get(),
        1,
        "a point inside the curve reaches the child"
    );

    radius.set(0.0);
    harness.frame();
    harness.click(Point { x: 13.0, y: 13.0 });
    harness.frame();
    assert_eq!(presses.get(), 2, "a square clip lets the corner through");
}

#[test]
fn a_rounded_card_shows_its_own_corners_over_a_full_bleed_child() {
    for scale in [1.0, 1.25] {
        let color = RwSignal::new(Color::rgb(200, 0, 0));
        let radius = RwSignal::new(16.0);
        let mut harness = Harness::new(120.0, 90.0, scale, {
            let color = color.clone();
            move || card(radius, panel().background(move || color.get().into()))
        });
        harness.frame();
        let at = |x: f32, y: f32| ((x * scale) as u32, (y * scale) as u32);
        let (x, y) = at(15.5, 15.5);
        assert_eq!(
            harness.pixel(x, y),
            Some([BORDER.r, BORDER.g, BORDER.b, 255]),
            "the card's corner shows its own border"
        );
        let (x, y) = at(50.0, 40.0);
        assert_eq!(harness.pixel(x, y), Some([200, 0, 0, 255]));

        color.set(Color::rgb(0, 0, 200));
        harness.frame();
        harness.assert_matches_full_repaint();
        let (x, y) = at(15.5, 15.5);
        assert_eq!(
            harness.pixel(x, y),
            Some([BORDER.r, BORDER.g, BORDER.b, 255])
        );
    }
}

#[test]
fn changing_the_radius_of_a_clip_repaints_the_child_under_it() {
    let radius = RwSignal::new(16.0);
    let shown = radius.clone();
    let mut harness = Harness::new(120.0, 90.0, 1.0, move || {
        let radius = shown;
        panel().padding(px(10.0)).child(
            panel()
                .width(px(80.0))
                .height(px(60.0))
                .corner_radius(move || radius.get().into())
                .clip(true)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(60.0))
                        .background(Color::rgb(200, 0, 0)),
                ),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(10, 10), Some([255; 4]));
    radius.set(0.0);
    harness.frame();
    harness.assert_matches_full_repaint();
    assert_eq!(harness.pixel(10, 10), Some([200, 0, 0, 255]));
}

#[test]
fn nested_rounded_clips_and_a_scrolled_rounded_view_match_a_full_repaint() {
    let offset = RwSignal::new(Point::default());
    let inner = RwSignal::new(Color::rgb(0, 160, 0));
    let (scrolled, shown) = (offset.clone(), inner.clone());
    let mut harness = Harness::new(160.0, 120.0, 1.5, move || {
        let (offset, inner) = (scrolled, shown);
        panel().padding(px(6.0)).child(
            panel()
                .width(px(140.0))
                .height(px(100.0))
                .background(CARD)
                .corner_radius(20.0)
                .clip(true)
                .padding(px(4.0))
                .child(
                    panel()
                        .width(px(132.0))
                        .height(px(92.0))
                        .corner_radius(12.0)
                        .clip(true)
                        .scroll_offset(move || offset.get())
                        .child(
                            panel()
                                .width(px(132.0))
                                .height(px(60.0))
                                .background(Color::rgb(30, 60, 200)),
                        )
                        .child(
                            panel()
                                .width(px(132.0))
                                .height(px(120.0))
                                .background(move || inner.get().into()),
                        ),
                ),
        )
    });
    harness.frame();
    let corner = |harness: &Harness| harness.pixel(18, 18);
    assert_eq!(corner(&harness), Some([CARD.r, CARD.g, CARD.b, 255]));
    for step in 1..=6 {
        offset.set(Point {
            x: 0.0,
            y: step as f32 * 7.3,
        });
        harness.frame();
        harness.assert_matches_full_repaint();
        assert_eq!(
            corner(&harness),
            Some([CARD.r, CARD.g, CARD.b, 255]),
            "scrolled content stays inside the inner corners"
        );
    }
    inner.set(Color::rgb(160, 0, 160));
    harness.frame();
    harness.assert_matches_full_repaint();
}
