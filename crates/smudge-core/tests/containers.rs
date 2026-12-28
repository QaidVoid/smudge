//! Rules that ask for the size of the window or of a container.

use smudge_core::element::{ContainerAxis, Element, IntoElement, Placement, show};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn harness<E: IntoElement>(
    width: f32,
    scale: f32,
    css: &str,
    build: impl Fn() -> E + 'static,
) -> Harness {
    let mut harness = Harness::new(width, 100.0, scale, build);
    let sheet = Stylesheet::parse("app.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness
}

fn resize(harness: &mut Harness, width: f32, scale: f32) {
    let size = Size {
        width,
        height: 100.0,
    };
    harness.app().set_viewport(size, scale);
}

/// A named box that a rule can match by its class.
fn tile(name: &'static str) -> Element<Panel> {
    panel().class(name).role(Role::Group).accessible_label(name)
}

fn bounds(harness: &mut Harness, name: &str) -> Rect {
    let nodes = harness.app().semantics_nodes();
    let node = nodes
        .iter()
        .find(|node| node.label.as_deref() == Some(name));
    node.unwrap_or_else(|| panic!("{name} shows")).bounds
}

fn color(harness: &Harness, x: u32, y: u32) -> [u8; 4] {
    harness.pixel(x, y).expect("inside the surface")
}

const WINDOW: &str = ".a { background: red; } .b, .c { background: red; }
    @media (min-width: 100px) { .a { background: blue; } }";

fn window_scene() -> Element<Panel> {
    let tile = |name| tile(name).width(px(20.0)).height(px(20.0));
    panel().row().children([tile("a"), tile("b"), tile("c")])
}

#[test]
fn a_window_across_a_breakpoint_repaints_only_what_depends_on_it() {
    let mut harness = harness(80.0, 1.0, WINDOW, window_scene);
    assert_eq!(color(&harness, 5, 5), RED);
    resize(&mut harness, 90.0, 1.0);
    let same = harness.frame().nodes_painted;
    resize(&mut harness, 100.0, 1.0);
    let crossed = harness.frame().nodes_painted;
    assert_eq!(color(&harness, 5, 5), BLUE);
    assert_eq!(color(&harness, 25, 5), RED);
    assert_eq!(crossed, same + 1);
    assert!(!harness.woken());
    resize(&mut harness, 99.0, 1.0);
    harness.frame();
    assert_eq!(color(&harness, 5, 5), RED);
}

#[test]
fn sizes_next_to_a_breakpoint_match_the_same_in_both_directions() {
    let css = ".a { width: 10px; height: 10px; }
        @media (min-width: 100px) { .a { width: 30px; } }
        @container side (max-width: 50px) { .b { height: 40px; } }";
    let scene = || {
        panel()
            .row()
            .child(tile("a"))
            .child(
                panel()
                    .container("side", ContainerAxis::Inline)
                    .grow(1.0)
                    .child(tile("b").height(px(10.0)).background(Color::rgb(255, 0, 0))),
            )
            .child(panel().width(px(20.0)))
    };
    let css = css.replace("40px", "40px !important");
    for scale in [1.0, 1.25] {
        let mut resized = harness(300.0, scale, &css, scene);
        let up = [79.0, 79.75, 80.0, 80.25, 99.75, 100.0, 100.25, 120.0];
        for width in up.into_iter().chain(up.into_iter().rev()) {
            resize(&mut resized, width, scale);
            resized.frame();
            let mut fresh = harness(width, scale, &css, scene);
            let wide = if width >= 100.0 { 30.0 } else { 10.0 };
            let a = bounds(&mut resized, "a");
            assert!((a.width() - wide).abs() < 1.0, "{width} at {scale}: {a:?}");
            let tall = width - wide - 20.0 <= 50.0;
            let b = bounds(&mut resized, "b");
            assert_eq!(b.height() > 30.0, tall, "{width} at {scale}: {b:?}");
            for name in ["a", "b"] {
                assert_eq!(bounds(&mut resized, name), bounds(&mut fresh, name));
            }
            assert_eq!(resized.png(), fresh.png(), "{width} at {scale}");
        }
    }
}

#[test]
fn a_child_that_changes_its_width_at_a_size_does_not_change_that_size() {
    let css = ".child { width: 120px; } .side { min-width: 100px; }
        @container side (min-width: 100px) { .child { width: 80px; } }";
    let scene = || {
        panel().row().align_items(Align::Start).child(
            tile("side")
                .container("side", ContainerAxis::Inline)
                .child(tile("child").height(px(10.0))),
        )
    };
    let mut harness = harness(300.0, 1.0, css, scene);
    for _ in 0..10 {
        assert_eq!(bounds(&mut harness, "side").width(), 100.0);
        assert_eq!(bounds(&mut harness, "side").height(), 10.0);
        assert_eq!(bounds(&mut harness, "child").width(), 80.0);
        assert!(!harness.woken());
        let report = harness.frame();
        assert!(!report.layout_ran && report.nodes_painted == 0);
    }
}

#[test]
fn a_container_ignores_its_content_only_on_its_own_axes() {
    let size = |axis| {
        let mut harness = harness(300.0, 1.0, "", move || {
            panel().row().align_items(Align::Start).child(
                tile("side")
                    .container("side", axis)
                    .padding(px(5.0))
                    .child(panel().width(px(60.0)).height(px(40.0))),
            )
        });
        let bounds = bounds(&mut harness, "side");
        (bounds.width(), bounds.height())
    };
    assert_eq!(size(ContainerAxis::Inline), (10.0, 50.0));
    assert_eq!(size(ContainerAxis::Block), (70.0, 10.0));
    assert_eq!(size(ContainerAxis::Both), (10.0, 10.0));
}

#[test]
fn a_query_asks_for_the_content_box_of_the_nearest_container_of_its_name() {
    let css = ".x { width: 100%; background: red; }
        @container side (min-width: 50px) { .x { background: blue; } }";
    let cell = |width: f32, padding: f32| {
        panel()
            .container("side", ContainerAxis::Inline)
            .width(px(width))
            .shrink(0.0)
            .padding(px(padding))
            .child(
                panel()
                    .container("other", ContainerAxis::Inline)
                    .grow(1.0)
                    .child(panel().class("x").height(px(10.0))),
            )
    };
    let harness = harness(300.0, 1.0, css, move || {
        panel()
            .row()
            .container("side", ContainerAxis::Inline)
            .child(cell(50.0, 0.0))
            .child(cell(50.0, 2.0))
    });
    assert_eq!(color(&harness, 25, 5), BLUE);
    assert_eq!(color(&harness, 75, 5), RED);
}

#[test]
fn a_query_that_resizes_an_inner_container_settles_in_one_frame() {
    let css = ".inner { width: 80px; } .x { width: 100%; background: red; }
        @container outer (min-width: 200px) { .inner { width: 160px; } }
        @container inner (min-width: 100px) { .x { background: blue; } }";
    let scene = || {
        panel().row().child(
            panel()
                .container("outer", ContainerAxis::Inline)
                .grow(1.0)
                .row()
                .child(
                    panel()
                        .class("inner")
                        .container("inner", ContainerAxis::Both)
                        .child(panel().class("x").height(px(10.0))),
                ),
        )
    };
    let mut harness = harness(150.0, 1.0, css, scene);
    assert_eq!(color(&harness, 5, 5), RED);
    resize(&mut harness, 250.0, 1.0);
    harness.frame();
    assert_eq!(color(&harness, 155, 5), BLUE);
    assert!(!harness.woken());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_height_query_follows_the_height_that_a_container_has() {
    let css = ".x { width: 100%; background: red; }
        @container main (max-height: 60px) { .x { background: blue; } }";
    let (bar, height) = (RwSignal::new(20.0), 10.0);
    let shown = bar.clone();
    let mut harness = harness(100.0, 1.0, css, move || {
        let bar = shown.clone();
        panel()
            .column()
            .child(panel().height(move || px(bar.get())).shrink(0.0))
            .child(
                panel()
                    .container("main", ContainerAxis::Block)
                    .grow(1.0)
                    .child(panel().class("x").height(px(height))),
            )
    });
    assert_eq!(color(&harness, 5, 25), RED);
    bar.set(40.0);
    harness.frame();
    assert_eq!(color(&harness, 5, 45), BLUE);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_rule_at_a_size_does_not_animate_when_its_node_mounts() {
    let css = ".x { width: 100%; background: red; transition: spring(100 20 1); }
        @container side (min-width: 50px) { .x { background: blue; } }";
    let shown = RwSignal::new(false);
    let shows = shown.clone();
    let mut harness = harness(100.0, 1.0, css, move || {
        panel()
            .container("side", ContainerAxis::Inline)
            .column()
            .child(show(
                {
                    let shows = shows.clone();
                    move || shows.get()
                },
                || panel().class("x").height(px(10.0)),
            ))
    });
    shown.set(true);
    harness.frame();
    assert_eq!(color(&harness, 5, 5), BLUE);
}

#[test]
fn a_container_in_a_popup_is_asked_for_too() {
    let css = ".x { width: 100%; background: red; }
        @container list (min-width: 50px) { .x { background: blue; } }";
    let harness = harness(100.0, 1.0, css, || {
        panel().child(panel().height(px(10.0)).overlay(
            RwSignal::new(true),
            Placement::Below,
            || {
                panel()
                    .container("list", ContainerAxis::Inline)
                    .width(px(60.0))
                    .child(panel().class("x").height(px(10.0)))
            },
        ))
    });
    assert_eq!(color(&harness, 5, 15), BLUE);
}

#[test]
fn a_press_and_the_pointer_find_what_a_query_moved() {
    let css = ".x { margin-left: 0px; }
        @container side (min-width: 100px) { .x { margin-left: 60px; } }";
    let pressed = RwSignal::new(0);
    let count = pressed.clone();
    let mut harness = harness(80.0, 1.0, css, move || {
        let count = count.clone();
        panel().container("side", ContainerAxis::Inline).child(
            panel()
                .class("x")
                .width(px(20.0))
                .height(px(20.0))
                .on_press(move || count.update(|count| *count += 1)),
        )
    });
    harness.click(Point { x: 10.0, y: 10.0 });
    resize(&mut harness, 120.0, 1.0);
    harness.frame();
    harness.click(Point { x: 10.0, y: 10.0 });
    assert_eq!(pressed.get(), 1);
    harness.click(Point { x: 70.0, y: 10.0 });
    assert_eq!(pressed.get(), 2);
}

#[test]
fn a_container_in_a_box_of_a_fixed_size_follows_what_changes_beside_it() {
    let css = ".x { width: 100%; background: red; }
        @container side (min-width: 50px) { .x { background: blue; } }";
    let bar = RwSignal::new(20.0);
    let shown = bar.clone();
    let mut harness = harness(200.0, 1.0, css, move || {
        let bar = shown.clone();
        panel().child(
            panel()
                .row()
                .width(px(100.0))
                .height(px(40.0))
                .shrink(0.0)
                .child(panel().width(move || px(bar.get())).shrink(0.0))
                .child(
                    panel()
                        .container("side", ContainerAxis::Inline)
                        .grow(1.0)
                        .child(panel().class("x").height(px(10.0))),
                ),
        )
    });
    assert_eq!(color(&harness, 95, 5), BLUE);
    for (width, expected) in [(60.0, RED), (40.0, BLUE)] {
        bar.set(width);
        harness.frame();
        assert_eq!(color(&harness, 95, 5), expected);
        harness.assert_matches_full_repaint();
    }
}
