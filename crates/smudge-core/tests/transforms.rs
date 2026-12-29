//! Nodes that are rotated, scaled, skewed and moved, through the public API:
//! what they paint and damage, where the pointer finds them, and what screen
//! readers and scrolling nodes learn about them.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::animation::Spring;
use smudge_core::element::{Element, Placement};
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, PixelRect, Point, Rect};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Length, Overflow, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::transform::Transform;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const INK: Color = Color::rgb(20, 60, 200);

fn at(left: f32, top: f32) -> Edges<Length> {
    Edges {
        left: Length::px(left),
        top: Length::px(top),
        right: Length::Auto,
        bottom: Length::Auto,
    }
}

/// A box in the ink color at `left`, `top` of its parent.
fn inked(left: f32, top: f32, width: f32, height: f32) -> Element<Panel> {
    panel()
        .absolute()
        .inset(at(left, top))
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

fn area(damage: &[PixelRect]) -> PixelRect {
    let whole = damage.iter().copied().reduce(PixelRect::union);
    whole.unwrap_or_default()
}

#[test]
fn a_node_that_turns_repaints_where_it_was_and_where_it_is_without_a_layout() {
    let turn = RwSignal::new(Transform::new());
    let read = turn.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(inked(60.0, 90.0, 80.0, 20.0).transform(move || read.get()))
    });
    harness.frame();
    assert!(is_ink(&harness, 65, 100) && is_empty(&harness, 100, 65));

    turn.set(Transform::new().rotate(90.0));
    let report = harness.frame();
    assert!(!report.layout_ran && !report.full);
    assert!(is_empty(&harness, 65, 100) && is_ink(&harness, 100, 65));
    let reach = area(&report.damage);
    assert!(
        reach.x >= 58
            && reach.y >= 58
            && reach.x + reach.width <= 142
            && reach.y + reach.height <= 142,
        "{reach:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn what_a_turning_node_holds_leaves_nothing_behind() {
    let turn = RwSignal::new(Transform::new());
    let read = turn.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let read = read.clone();
        let far = inked(60.0, 50.0, 30.0, 20.0).transform(Transform::new().skew(20.0, 0.0));
        panel().child(
            panel()
                .absolute()
                .inset(at(60.0, 60.0))
                .width(px(40.0))
                .height(px(40.0))
                .transform(move || read.get())
                .child(inked(-40.0, -30.0, 20.0, 20.0))
                .child(far),
        )
    });
    harness.frame();
    assert!(is_ink(&harness, 30, 40));
    for degrees in [35.0, 170.0, 0.0] {
        turn.set(Transform::new().rotate(degrees));
        harness.frame();
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn what_a_clip_cuts_off_a_turned_node_takes_no_pointer() {
    let entered = Rc::new(Cell::new(0));
    let count = Rc::clone(&entered);
    let color = RwSignal::new(INK);
    let read = color.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let (count, read) = (Rc::clone(&count), read.clone());
        panel().child(
            panel()
                .absolute()
                .inset(at(50.0, 50.0))
                .width(px(60.0))
                .height(px(60.0))
                .clip(true)
                .child(
                    inked(10.0, 10.0, 40.0, 40.0)
                        .background(move || read.get().into())
                        .transform(Transform::new().scale(3.0))
                        .on_hover(move |over| count.set(count.get() + i32::from(over))),
                ),
        )
    });
    harness.frame();
    assert!(is_empty(&harness, 40, 80));
    harness.move_to(Point { x: 40.5, y: 80.5 });
    harness.frame();
    color.set(Color::BLACK);
    harness.frame();
    assert_eq!(entered.get(), 0);
    harness.move_to(Point { x: 55.5, y: 80.5 });
    assert_eq!(entered.get(), 1);
}

#[test]
fn nothing_around_a_scaled_node_moves() {
    let turn = RwSignal::new(Transform::new());
    let read = turn.clone();
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        panel()
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .transform(move || read.get()),
            )
            .child(panel().width(px(20.0)).height(px(40.0)))
    });
    harness.frame();
    let beside = |harness: &Harness| {
        let dump = harness.layout_dump();
        dump.lines().last().map(str::to_owned)
    };
    let before = beside(&harness);
    turn.set(Transform::new().scale(3.0));
    assert!(!harness.frame().layout_ran);
    assert_eq!(beside(&harness), before);
}

#[test]
fn a_scale_of_zero_draws_nothing_and_takes_no_press() {
    for flat in [
        Transform::new().scale(0.0),
        Transform::new().scale_xy(0.0, 1.0),
        Transform::new().skew(45.0, 45.0),
    ] {
        let presses = Rc::new(Cell::new(0));
        let count = Rc::clone(&presses);
        let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
            let count = Rc::clone(&count);
            panel().child(
                inked(20.0, 20.0, 60.0, 60.0)
                    .transform(flat)
                    .child(inked(0.0, 0.0, 60.0, 60.0).transform(Transform::new().scale(5.0)))
                    .on_press(move || count.set(count.get() + 1)),
            )
        });
        harness.frame();
        harness.click(Point { x: 50.0, y: 50.0 });
        harness.frame();
        assert_eq!(presses.get(), 0);
        assert!((0..100).all(|at| is_empty(&harness, at, 50) && is_empty(&harness, 50, at)));
    }
}

/// Requires the pixels of `view` from a list that leaves out what no clip shows
/// to equal those from a list with everything.
fn assert_nothing_is_missing(view: impl Fn() -> Element<Panel> + Clone + 'static) {
    for scale in [1.0, 1.25, 2.0] {
        let mut part = Harness::new(120.0, 120.0, scale, view.clone());
        part.frame();
        let mut whole = Harness::new(120.0, 120.0, scale, view.clone());
        whole.app().mark_pieces();
        whole.frame();
        part.assert_matches(&whole);
    }
}

#[test]
fn what_shares_a_pixel_with_the_edge_of_a_narrowed_clip_is_drawn() {
    assert_nothing_is_missing(|| {
        let beside = inked(110.0, 0.0, 40.0, 100.0);
        let clip = inked(10.3, 10.0, 100.0, 100.0).clip(true).child(beside);
        panel().child(clip.transform(Transform::new().scale_xy(0.02, 1.0)))
    });
}

#[test]
fn a_blur_in_a_narrowed_clip_reaches_as_far_as_on_the_screen() {
    assert_nothing_is_missing(|| {
        let beside = inked(150.0, 20.0, 60.0, 40.0).filter(Filter::new().blur(8.0));
        let clip = inked(10.0, 10.0, 100.0, 100.0).background(Color::WHITE);
        let clip = clip.clip(true).child(beside);
        panel().child(clip.transform(Transform::new().scale_xy(0.1, 1.0)))
    });
}

#[test]
fn a_popup_hangs_on_where_its_node_is_drawn() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .absolute()
                .inset(at(20.0, 20.0))
                .width(px(40.0))
                .height(px(20.0))
                .transform(Transform::new().translate(60.0, 50.0).scale(2.0))
                .overlay(RwSignal::new(true), Placement::Below, || {
                    panel().width(px(30.0)).height(px(30.0)).background(INK)
                }),
        )
    });
    harness.settle();
    assert!(is_ink(&harness, 65, 105) && is_ink(&harness, 85, 125));
    assert!(is_empty(&harness, 65, 95) && is_empty(&harness, 98, 125));
}

#[test]
fn a_popup_follows_a_node_that_moves_in_the_same_frame() {
    let away = RwSignal::new(0.0);
    let read = away.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let read = read.clone();
        panel().child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .transform(move || Transform::new().translate(read.get(), 0.0))
                .overlay(RwSignal::new(true), Placement::Below, || {
                    panel().width(px(30.0)).height(px(30.0)).background(INK)
                }),
        )
    });
    harness.settle();
    away.set(80.0);
    harness.frame();
    assert!(is_ink(&harness, 85, 25) && is_empty(&harness, 25, 25));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_screen_reader_gets_the_rectangle_around_the_turned_node() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .absolute()
                .inset(at(50.0, 50.0))
                .width(px(100.0))
                .height(px(100.0))
                .transform(Transform::new().scale(0.5))
                .child(
                    panel()
                        .width(px(100.0))
                        .height(px(20.0))
                        .role(Role::Button)
                        .transform(Transform::new().rotate(90.0)),
                ),
        )
    });
    harness.frame();
    let nodes = harness.app().semantics_nodes();
    let button = nodes.iter().find(|node| node.role == Role::Button);
    let bounds = button.expect("the button").bounds;
    let expected = Rect::new(95.0, 55.0, 105.0, 105.0);
    let apart = [
        bounds.x0 - expected.x0,
        bounds.y0 - (80.0 - 25.0),
        bounds.x1 - expected.x1,
        bounds.y1 - (80.0 + 25.0),
    ];
    assert!(apart.iter().all(|by| by.abs() < 0.01), "{bounds:?}");
}

#[test]
fn a_transition_turns_without_a_layout_and_ends_at_its_target() {
    let turned = RwSignal::new(false);
    let read = turned.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            inked(60.0, 90.0, 80.0, 20.0)
                .transition(Spring::SMOOTH)
                .transform(move || Transform::new().rotate(if read.get() { 90.0 } else { 0.0 })),
        )
    });
    harness.frame();
    turned.set(true);
    let mut between = false;
    for _ in 0..200 {
        let report = harness.advance(Duration::from_millis(16));
        assert!(!report.layout_ran && !report.full);
        harness.assert_matches_full_repaint();
        between |= !is_ink(&harness, 65, 100) && !is_ink(&harness, 100, 65);
    }
    assert!(between, "it shows the way");
    assert!(is_ink(&harness, 100, 65) && is_empty(&harness, 65, 100));
    assert!(!harness.app().needs_frame(), "it comes to rest");
}

#[test]
fn reduced_motion_shows_the_turned_node_at_once() {
    let turned = RwSignal::new(false);
    let read = turned.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            inked(60.0, 90.0, 80.0, 20.0)
                .transition(Spring::SMOOTH)
                .transform(move || Transform::new().rotate(if read.get() { 90.0 } else { 0.0 })),
        )
    });
    harness.app().set_reduced_motion(true);
    harness.frame();
    turned.set(true);
    harness.frame();
    assert!(is_ink(&harness, 100, 65) && is_empty(&harness, 65, 100));
    assert!(!harness.app().needs_frame());
}

#[test]
fn a_stylesheet_turns_a_node_around_its_origin() {
    let css = "sign { transform: translate(10px, 0) rotate(90deg); transform-origin: top left; }
        sign:hover { transform: none; }";
    let sheet = Stylesheet::parse("signs.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(inked(100.0, 50.0, 60.0, 20.0).style_name("sign"))
    });
    harness.app().add_stylesheet(sheet);
    harness.frame();
    assert!(is_ink(&harness, 100, 100) && is_empty(&harness, 140, 60));
    harness.move_to(Point { x: 100.0, y: 100.0 });
    harness.frame();
    assert!(is_empty(&harness, 90, 100) && is_ink(&harness, 140, 60));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_stylesheet_says_what_is_wrong_with_a_transform() {
    for wrong in [
        "rotate(90)",
        "rotate(1deg) rotate(2deg)",
        "scale(2) rotate(1deg)",
        "translate(10%, 0)",
        "matrix(1, 0, 0, 1, 0, 0)",
        "none rotate(1deg)",
        "",
    ] {
        let sheet = Stylesheet::parse("wrong.css", &format!("a {{ transform: {wrong}; }}"));
        assert_eq!(sheet.diagnostics().len(), 1, "{wrong}");
    }
}

#[test]
fn the_focus_scrolls_a_turned_node_into_view() {
    let offset = RwSignal::new(0.0);
    let read = offset.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let write = read.clone();
        let read = read.clone();
        Element::new(Panel)
            .column()
            .height(px(100.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: 0.0,
                y: read.get(),
            })
            .on_reveal(move |to| write.set(to.y))
            .child(panel().height(px(300.0)).shrink(0.0))
            .child(
                panel()
                    .width(px(80.0))
                    .height(px(20.0))
                    .shrink(0.0)
                    .focusable()
                    .transform(Transform::new().rotate(90.0)),
            )
            .child(panel().height(px(100.0)).shrink(0.0))
    });
    harness.frame();
    harness.press_key(Key::Tab);
    harness.settle();
    assert!((offset.get() - 250.0).abs() < 1.0, "{}", offset.get());
}

#[test]
fn a_scrolled_list_with_a_turned_row_shows_what_a_full_repaint_shows() {
    let offset = RwSignal::new(0.0);
    let read = offset.clone();
    let mut harness = Harness::new(120.0, 100.0, 1.0, move || {
        let read = read.clone();
        let rows = (0..12).map(|row| {
            let bar = panel()
                .width(px(100.0))
                .height(px(24.0))
                .shrink(0.0)
                .background(Color::rgb(row * 20, 90, 200 - row * 10));
            match row {
                4 => bar.transform(Transform::new().rotate(20.0)),
                7 => bar.transform(Transform::new().scale(1.5)),
                _ => bar,
            }
        });
        Element::new(Panel)
            .column()
            .height(px(100.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: 0.0,
                y: read.get(),
            })
            .children(rows.collect::<Vec<_>>())
    });
    harness.frame();
    for step in 1..60 {
        offset.set((step * 7 % 190) as f32);
        harness.frame();
        harness.assert_matches_full_repaint();
    }
}

#[derive(Clone, Debug)]
struct Shape {
    place: (f32, f32),
    size: (f32, f32),
    transform: Transform,
    origin: (f32, f32),
}

fn shape(reach: f32) -> impl Strategy<Value = Shape> {
    let parts = (
        (-20.0f32..20.0, -20.0f32..20.0),
        -180.0f32..180.0,
        (-40.0f32..40.0, -40.0f32..40.0),
        (0.4f32..1.8, 0.4f32..1.8),
        (0.0f32..=100.0, 0.0f32..=100.0),
    );
    let place = (0.0..reach, 0.0..reach);
    (place, (20.0f32..90.0, 20.0f32..90.0), parts).prop_map(
        |(place, size, ((x, y), degrees, (across, down), (wide, high), origin))| Shape {
            place,
            size,
            transform: Transform::new()
                .translate(x, y)
                .rotate(degrees)
                .skew(across, down)
                .scale_xy(wide, high),
            origin,
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// The pointer finds a node in every pixel that it fills, and in none that
    /// it leaves empty, also behind a clip that is turned too.
    #[test]
    fn a_press_reaches_a_turned_node_where_it_shows(
        outer in shape(80.0),
        inner in shape(30.0),
        clips in any::<bool>(),
    ) {
        let presses = Rc::new(Cell::new(0));
        let count = Rc::clone(&presses);
        let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
            let count = Rc::clone(&count);
            let (outer, inner) = (outer.clone(), inner.clone());
            panel().child(
                panel()
                    .absolute()
                    .inset(at(outer.place.0, outer.place.1))
                    .width(px(outer.size.0))
                    .height(px(outer.size.1))
                    .clip(clips)
                    .transform(outer.transform)
                    .transform_origin(outer.origin)
                    .child(
                        inked(inner.place.0, inner.place.1, inner.size.0, inner.size.1)
                            .transform(inner.transform)
                            .transform_origin(inner.origin)
                            .on_press(move || count.set(count.get() + 1)),
                    ),
            )
        });
        harness.frame();
        for y in (0..200).step_by(13) {
            for x in (0..200).step_by(13) {
                let shows = is_ink(&harness, x, y);
                if !shows && !is_empty(&harness, x, y) {
                    continue;
                }
                presses.set(0);
                harness.click(Point { x: x as f32 + 0.5, y: y as f32 + 0.5 });
                prop_assert_eq!(presses.get() == 1, shows, "at {}, {}", x, y);
            }
        }
    }
}
