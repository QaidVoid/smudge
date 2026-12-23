//! What the system covers of the window, and how the app stays clear of it.

use std::time::Duration;

use smudge_core::app::App;
use smudge_core::element::{Element, Layer, Placement};
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, Edges, Justify, Length, Overflow, pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const BARS: Edges<f32> = Edges {
    top: 10.0,
    right: 4.0,
    bottom: 20.0,
    left: 2.0,
};

/// The rectangle of the only node that is `height` tall.
fn tall(app: &mut App, height: f32) -> Rect {
    let mut found = Vec::new();
    app.visit_nodes(|_, _, rect| {
        if rect.height() == height {
            found.push(rect);
        }
    });
    assert_eq!(found.len(), 1, "{found:?}");
    found[0]
}

/// A form that scrolls, whose field of 30 pixels lies 150 pixels down.
fn form(offset: RwSignal<f32>) -> Element<Panel> {
    let write = offset.clone();
    panel()
        .column()
        .grow(1.0)
        .min_height(px(0.0))
        .overflow(Overflow::Scroll)
        .scroll_offset(move || Point {
            x: 0.0,
            y: offset.get(),
        })
        .on_reveal(move |to| write.set(to.y))
        .child(panel().height(px(150.0)).shrink(0.0))
        .child(panel().height(px(30.0)).shrink(0.0).focusable())
        .child(panel().height(px(400.0)).shrink(0.0))
}

#[test]
fn the_root_keeps_its_children_clear_of_the_bars_and_the_keyboard() {
    let mut harness = Harness::new(100.0, 200.0, 1.0, || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .column()
            .safe_area_padding()
            .padding(px(3.0))
            .child(panel().grow(1.0))
    });
    let child = |harness: &mut Harness| {
        harness.frame();
        let mut last = Rect::default();
        harness.app().visit_nodes(|_, _, rect| last = rect);
        last
    };
    assert_eq!(child(&mut harness), Rect::new(3.0, 3.0, 97.0, 197.0));
    harness.app().set_insets(BARS, 0.0);
    assert_eq!(child(&mut harness), Rect::new(5.0, 13.0, 93.0, 177.0));
    harness.app().set_insets(BARS, 70.0);
    assert_eq!(child(&mut harness), Rect::new(5.0, 13.0, 93.0, 107.0));
    harness
        .app()
        .set_insets(Edges::all(f32::NAN), f32::NEG_INFINITY);
    assert_eq!(child(&mut harness), Rect::new(3.0, 3.0, 97.0, 197.0));
}

#[test]
fn a_focused_field_stays_above_a_keyboard_that_moves() {
    for padded in [true, false] {
        let offset = RwSignal::new(0.0);
        let shown = offset.clone();
        let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
            let root = panel().width(pct(100.0)).height(pct(100.0)).column();
            let root = if padded {
                root.safe_area_padding()
            } else {
                root
            };
            root.child(form(shown))
        });
        let bars = Edges {
            bottom: 5.0,
            ..Edges::all(0.0)
        };
        harness.app().set_insets(bars, 0.0);
        harness.press_key(Key::Tab);
        harness.frame();
        assert_eq!(offset.get(), 0.0, "the field is in view");
        for (keyboard, scrolled) in [(10.0, 0.0), (20.0, 5.0), (60.0, 45.0), (95.0, 80.0)] {
            harness.app().set_insets(bars, keyboard);
            assert!(harness.app().needs_frame());
            harness.frame();
            let field = tall(harness.app(), 30.0);
            assert_eq!(offset.get(), scrolled, "{keyboard}, padded {padded}");
            assert_eq!(field.y1, 180.0 - scrolled, "{keyboard}, padded {padded}");
        }
    }
}

#[test]
fn a_keyboard_that_moves_leaves_the_scrolling_to_the_finger() {
    let offset = RwSignal::new(0.0);
    let shown = offset.clone();
    let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
        let (read, write) = (shown.clone(), shown.clone());
        let room = move || Rect::new(0.0, -read.get(), 0.0, 400.0 - read.get());
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .column()
            .safe_area_padding()
            .child(form(shown).on_pan(room, move |step| write.update(|at| *at += step.y)))
    });
    harness.press_key(Key::Tab);
    harness.frame();
    let at = |y: f32| Point { x: 50.0, y };
    harness.touch_down(1, at(20.0));
    offset.set(100.0);
    harness.touch_move(1, at(40.0));
    harness.frame();
    let started = offset.get();
    assert!(started < 100.0, "the finger scrolls back");
    for (step, keyboard) in [40.0, 80.0, 120.0].into_iter().enumerate() {
        harness.app().set_insets(Edges::all(0.0), keyboard);
        harness.advance(Duration::from_millis(16));
        let moved = 20.0 * (step + 1) as f32;
        harness.touch_move(1, at(40.0 + moved));
        harness.frame();
        assert_eq!(offset.get(), started - moved, "{keyboard}");
    }
    harness.touch_up(1, at(100.0));
    let lifted = offset.get();
    harness.app().set_insets(Edges::all(0.0), 130.0);
    harness.advance(Duration::from_millis(16));
    harness.frame();
    assert!(offset.get() < lifted, "the list flies on");
}

#[test]
fn a_keyboard_that_goes_away_leaves_the_scroll_position() {
    let offset = RwSignal::new(0.0);
    let shown = offset.clone();
    let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .column()
            .safe_area_padding()
            .child(form(shown))
    });
    harness.press_key(Key::Tab);
    harness.app().set_insets(Edges::all(0.0), 100.0);
    harness.frame();
    offset.set(300.0);
    harness.app().set_insets(Edges::all(0.0), 50.0);
    harness.frame();
    assert_eq!(offset.get(), 300.0);
}

#[test]
fn overlays_stay_clear_of_the_bars_and_the_keyboard() {
    const POPUP: Color = Color::rgb(200, 30, 30);
    let place = |placement, inset: Edges<Length>| {
        let open = RwSignal::new(true);
        let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
            panel().child(
                panel()
                    .absolute()
                    .inset(inset)
                    .width(px(20.0))
                    .height(px(11.0))
                    .overlay_in(Layer::Popup, open, placement, || {
                        panel().width(px(40.0)).height(px(30.0)).background(POPUP)
                    }),
            )
        });
        harness.app().set_insets(BARS, 0.0);
        harness.frame();
        let before = tall(harness.app(), 30.0).origin();
        harness.app().set_insets(BARS, 80.0);
        harness.frame();
        let after = tall(harness.app(), 30.0).origin();
        ([before.x, before.y], [after.x, after.y])
    };
    let at = |left: f32, top: f32| Edges {
        left: px(left),
        top: px(top),
        right: Length::Auto,
        bottom: Length::Auto,
    };
    assert_eq!(
        place(Placement::Below, at(0.0, 80.0)),
        ([2.0, 91.0], [2.0, 50.0]),
        "it flips once the keyboard takes the room below"
    );
    assert_eq!(
        place(Placement::BottomRight, at(0.0, 0.0)),
        ([56.0, 150.0], [56.0, 70.0])
    );
    assert_eq!(
        place(Placement::Window(Point { x: 30.0, y: 40.0 }), at(0.0, 0.0)),
        ([30.0, 40.0], [30.0, 40.0])
    );
}

#[test]
fn a_covering_overlay_fills_the_window_and_its_content_can_stay_clear() {
    let open = RwSignal::new(true);
    let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
        panel().child(
            panel().overlay_in(Layer::Dialog, open, Placement::Cover, || {
                panel()
                    .align_items(Align::Center)
                    .justify_content(Justify::Center)
                    .safe_area_padding()
                    .child(panel().width(px(40.0)).height(px(30.0)))
            }),
        )
    });
    harness.app().set_insets(Edges::all(0.0), 80.0);
    harness.frame();
    assert_eq!(tall(harness.app(), 30.0), Rect::new(30.0, 45.0, 70.0, 75.0));
}

#[test]
fn a_share_of_the_width_as_padding_counts_from_the_box_around_it() {
    let width = RwSignal::new(200.0);
    let read = width.clone();
    let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
        panel().child(
            panel().column().width(move || px(read.get())).child(
                panel()
                    .column()
                    .padding(pct(10.0))
                    .safe_area_padding()
                    .child(panel().height(px(30.0))),
            ),
        )
    });
    harness.frame();
    assert_eq!(
        tall(harness.app(), 30.0),
        Rect::new(20.0, 20.0, 180.0, 50.0)
    );
    harness.app().set_insets(BARS, 0.0);
    harness.frame();
    assert_eq!(
        tall(harness.app(), 30.0),
        Rect::new(22.0, 30.0, 176.0, 60.0)
    );
    width.set(100.0);
    harness.frame();
    assert_eq!(tall(harness.app(), 30.0), Rect::new(12.0, 20.0, 86.0, 50.0));
    harness.app().set_insets(Edges::all(0.0), 0.0);
    harness.frame();
    assert_eq!(tall(harness.app(), 30.0), Rect::new(10.0, 10.0, 90.0, 40.0));
}

#[test]
fn a_growing_keyboard_leaves_a_field_the_person_scrolled_away() {
    for padded in [true, false] {
        let offset = RwSignal::new(0.0);
        let shown = offset.clone();
        let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
            let root = panel().width(pct(100.0)).height(pct(100.0)).column();
            let root = if padded {
                root.safe_area_padding()
            } else {
                root
            };
            root.child(form(shown))
        });
        harness.press_key(Key::Tab);
        let mut grow = |keyboard: f32, from: f32| {
            offset.set(from);
            harness.frame();
            harness.app().set_insets(Edges::all(0.0), keyboard);
            harness.frame();
            offset.get()
        };
        assert_eq!(grow(60.0, 0.0), 40.0, "the keyboard brings the field up");
        assert_eq!(grow(80.0, 300.0), 300.0, "the field was out of sight");
        assert_eq!(grow(85.0, 0.0), 0.0, "the field was behind the keyboard");
        assert_eq!(grow(90.0, 40.0), 70.0, "a part of it was in sight");
        grow(0.0, 300.0);
        assert_eq!(grow(60.0, 300.0), 150.0, "a new keyboard shows its field");
    }
}
