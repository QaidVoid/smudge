//! Layout, input and painted colors under application stylesheets.

use std::time::Duration;

use smudge_core::element::{IntoElement, Placement};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Align, Position, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{
    checkbox, column, number_field, progress, radio_group, range_slider, slider, spinner, stack,
    switch,
};

fn scene<E: IntoElement + 'static>(build: impl Fn() -> E + 'static) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(204.0, 100.0, 1.0, move || {
        column()
            .background(Color::rgb(0, 0, 0))
            .align_items(Align::Start)
            .child(build())
    });
    harness.frame();
    harness
}

fn apply(harness: &mut Harness, css: &str) {
    let sheet = Stylesheet::parse("controls.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
}

#[test]
fn composited_stack_layers_keep_absolute_bounds_and_paint_order() {
    let mut harness = scene(|| {
        let layer = |name, color| {
            panel()
                .role(Role::Group)
                .accessible_label(name)
                .background(color)
        };
        stack()
            .size(Size::new(72.0, 42.0))
            .child(layer("first", Color::rgb(200, 0, 0)))
            .style_children(|style, patch| {
                if style.layout.position == Position::Absolute {
                    patch.corner_radius(6.0)
                } else {
                    patch
                }
            })
            .child(layer("late", Color::rgb(0, 0, 160)))
            .children([
                layer("batch left", Color::rgb(100, 0, 160)),
                layer("batch right", Color::rgb(0, 190, 0)),
            ])
    });

    let nodes = harness.app().semantics_nodes();
    for label in ["first", "late", "batch left", "batch right"] {
        let layer = nodes
            .iter()
            .find(|node| node.label.as_deref() == Some(label))
            .expect("each added layer mounts");
        assert_eq!(layer.bounds, Rect::new(0.0, 0.0, 72.0, 42.0), "{label}");
    }
    assert_eq!(harness.pixel(36, 21), Some([0, 190, 0, 255]));
    assert_eq!(harness.pixel(0, 0), Some([0, 0, 0, 255]));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_slider_tracks_the_content_box_when_only_its_border_moves() {
    let value = RwSignal::new(0.0);
    let bound = value.clone();
    let mut harness = scene(move || slider(bound.clone(), 0.0..=100.0, 1.0).width(px(204.0)));

    apply(&mut harness, "slider { border-width: 2px 8px 2px 12px; }");
    harness.button_down(Point { x: 62.0, y: 10.0 });
    assert_eq!(value.get(), 25.0, "a quarter of the track from 20 to 188");
    let to = Point { x: 146.0, y: 10.0 };
    harness.move_to(to);
    harness.button_up(to);
    assert_eq!(value.get(), 75.0);

    apply(&mut harness, "slider { border-width: 2px 16px 2px 4px; }");
    harness.click(Point { x: 54.0, y: 10.0 });
    harness.frame();
    assert_eq!(value.get(), 25.0, "the track now runs from 12 to 180");

    apply(
        &mut harness,
        "slider { padding-left: 20px; } slider-thumb { background: lime; }",
    );
    assert_eq!(
        harness.pixel(69, 10),
        Some([0, 255, 0, 255]),
        "the thumb moved with the start of the track"
    );
    harness.click(Point { x: 106.0, y: 10.0 });
    harness.frame();
    assert_eq!(value.get(), 50.0);
    assert_eq!(harness.pixel(106, 10), Some([0, 255, 0, 255]));
    harness.assert_matches_full_repaint();
}

#[test]
fn appending_a_child_keeps_the_slider_track_and_pointer_aligned() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let value = RwSignal::new(50.0);
        let bound = value.clone();
        let mut harness = Harness::new(204.0, 20.0, 1.0, move || {
            slider(bound.clone(), 0.0..=100.0, 1.0).child(
                panel()
                    .width(px(32.0))
                    .height(px(2.0))
                    .shrink(0.0)
                    .background(Color::rgb(255, 0, 255)),
            )
        });
        harness.app().set_writing_direction(direction);
        let rtl = direction == WritingDirection::RightToLeft;
        let check = |harness: &mut Harness, left: u32, right: u32| {
            let mut ink = (left..right).filter(|&x| harness.pixel(x, 10) == Some([0, 255, 0, 255]));
            let first = ink.next().expect("the thumb is visible");
            let last = ink.next_back().expect("the thumb spans several pixels");
            let center = (first + last + 1) as f32 * 0.5;
            let at = Point { x: center, y: 10.0 };
            assert_eq!(harness.settle(), 0);
            harness.button_down(at);
            assert_eq!(value.get(), 50.0, "pressing the thumb must not move it");
            assert_eq!(center, (left + right) as f32 * 0.5);
            assert_eq!(
                harness.pixel(if rtl { right - 1 } else { left }, 3),
                Some([255, 0, 255, 255]),
                "the added child starts at the content edge"
            );
            let to = Point {
                x: (left + 8 + (right - left - 16) / 4) as f32,
                y: 10.0,
            };
            harness.move_to(to);
            harness.button_up(to);
            harness.frame();
            assert_eq!(value.get(), if rtl { 75.0 } else { 25.0 });
            assert_eq!(harness.pixel(to.x as u32, 10), Some([0, 255, 0, 255]));
            harness.click(at);
            harness.frame();
            assert_eq!(value.get(), 50.0);
            harness.assert_matches_full_repaint();
        };
        apply(&mut harness, "slider-thumb { background: lime; }");
        check(&mut harness, 2, 202);
        apply(
            &mut harness,
            "slider { border-width: 2px 8px 2px 12px; padding: 0 4px 0 20px; }",
        );
        check(&mut harness, 32, 192);
        harness.app().set_viewport(Size::new(244.0, 20.0), 1.0);
        harness.frame();
        check(&mut harness, 32, 232);
    }
}

fn low_center(harness: &mut Harness) -> f32 {
    let thumb = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Slider && node.label.as_deref() == Some("minimum"))
        .expect("the low thumb");
    (thumb.bounds.x0 + thumb.bounds.x1) * 0.5
}

#[test]
fn a_range_slider_tracks_the_grabbed_thumb_across_asymmetric_borders_and_padding() {
    for (direction, start, quarter, padded) in [
        (WritingDirection::LeftToRight, 10.0, 62.0, 69.0),
        (WritingDirection::RightToLeft, 194.0, 146.0, 143.0),
    ] {
        let low = RwSignal::new(0.0);
        let high = RwSignal::new(100.0);
        let (minimum, maximum) = (low.clone(), high.clone());
        let mut harness = scene(move || {
            column()
                .width(px(204.0))
                .child(range_slider(minimum.clone(), maximum.clone(), 0.0..=100.0).step(1.0))
        });
        harness.app().set_writing_direction(direction);
        harness.frame();
        assert_eq!(low_center(&mut harness), start);
        apply(
            &mut harness,
            "range-slider { border-width: 2px 8px 2px 12px; }",
        );
        harness.click(Point {
            x: quarter,
            y: 10.0,
        });
        harness.frame();
        assert_eq!((low.get(), high.get()), (25.0, 100.0));
        assert_eq!(low_center(&mut harness), quarter);

        apply(&mut harness, "range-slider { padding: 0 8px 0 12px; }");
        assert_eq!(low_center(&mut harness), padded);
        harness.button_down(Point {
            x: padded + 3.0,
            y: 10.0,
        });
        let to = Point { x: 109.0, y: 10.0 };
        harness.move_to(to);
        harness.button_up(to);
        harness.frame();
        assert_eq!((low.get(), high.get()), (50.0, 100.0));
        assert_eq!(low_center(&mut harness), 106.0);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_checkbox_hits_the_wider_ring_but_not_the_space_beyond_it() {
    let checked = RwSignal::new(false);
    let bound = checked.clone();
    let mut harness = scene(move || checkbox("Grid", bound.clone()));
    let edge = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::CheckBox)
            .expect("the checkbox")
            .bounds
            .x1
    };
    let old = edge(&mut harness);
    apply(&mut harness, "checkbox { border-width: 2px 14px; }");
    let right = edge(&mut harness);
    assert_eq!(right, old + 24.0);
    harness.click(Point {
        x: right - 1.0,
        y: 11.0,
    });
    harness.frame();
    assert!(checked.get());
    harness.click(Point {
        x: right + 1.0,
        y: 11.0,
    });
    harness.frame();
    assert!(checked.get());
    harness.assert_matches_full_repaint();
}

#[test]
fn the_number_divider_sits_just_outside_the_stepper_hit_area_in_both_directions() {
    let value = RwSignal::new(1.0);
    let bound = value.clone();
    let mut harness = scene(move || {
        column()
            .width(px(120.0))
            .child(number_field("Width", bound.clone(), 0.0..=10.0, 1.0))
    });
    apply(&mut harness, "number-divider { background: red; }");
    for (direction, divider, stepper) in [
        (WritingDirection::LeftToRight, 101, 102),
        (
            WritingDirection::RightToLeft,
            204 - 120 + 18,
            204 - 120 + 17,
        ),
    ] {
        harness.app().set_writing_direction(direction);
        harness.frame();
        assert_eq!(harness.pixel(divider, 6), Some([255, 0, 0, 255]));
        let before = value.get();
        harness.click(Point {
            x: divider as f32 + 0.5,
            y: 6.0,
        });
        assert_eq!(value.get(), before);
        harness.click(Point {
            x: stepper as f32 + 0.5,
            y: 6.0,
        });
        assert_eq!(value.get(), before + 1.0);
        harness.frame();
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_progress_bar_updates_its_class_and_pulses_the_chosen_alpha() {
    let share = RwSignal::new(Some(0.5));
    let source = share.clone();
    let mut harness = scene(move || {
        let read = source.clone();
        progress(move || read.get()).width(px(160.0))
    });
    harness.app().set_reduced_motion(true);
    apply(
        &mut harness,
        "progress { color: lime; background: black; } progress.indeterminate { color: #ff000080; }",
    );
    assert_eq!(harness.pixel(4, 2), Some([0, 255, 0, 255]));
    share.set(None);
    harness.frame();
    assert_eq!(harness.pixel(4, 2), Some([128, 0, 0, 255]));
    harness.advance(Duration::from_millis(650));
    assert_eq!(harness.pixel(4, 2), Some([45, 0, 0, 255]));
    share.set(Some(0.75));
    harness.frame();
    assert_eq!(harness.pixel(4, 2), Some([0, 255, 0, 255]));
    harness.assert_matches_full_repaint();
}

#[test]
fn the_spinner_pulses_the_chosen_alpha() {
    let mut harness = scene(spinner);
    harness.app().set_reduced_motion(true);
    apply(&mut harness, "spinner { color: #ff000080; }");
    let brightest = |h: &Harness| {
        (0..24)
            .flat_map(|y| (0..24).filter_map(move |x| h.pixel(x, y).map(|pixel| pixel[0])))
            .max()
    };
    assert_eq!(brightest(&harness), Some(128));
    harness.advance(Duration::from_millis(650));
    assert_eq!(brightest(&harness), Some(45));
    harness.assert_matches_full_repaint();
}

fn indicator(harness: &mut Harness, role: Role, checked: bool) -> Vec<[u8; 4]> {
    let node = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role && node.label.as_deref() == Some("Inner"))
        .expect("the inner control");
    assert_eq!(node.checked, Some(checked.into()));
    let x = node.bounds.x0 as u32 + 4;
    let y = ((node.bounds.y0 + node.bounds.y1) * 0.5) as u32 - 8;
    let width = if role == Role::Switch { 32 } else { 16 };
    let mut pixels = Vec::new();
    for row in y..y + 16 {
        for column in x..x + width {
            pixels.push(
                harness
                    .pixel(column, row)
                    .expect("the indicator is visible"),
            );
        }
    }
    pixels
}

fn checked_owner(role: Role, overlay: bool) {
    let owner = RwSignal::new(false);
    let inner = RwSignal::new(false);
    let (host, item) = (owner.clone(), inner.clone());
    let mut harness = scene(move || {
        let toggle = move |name, state| {
            if role == Role::Switch {
                switch(name, state)
            } else {
                checkbox(name, state)
            }
        };
        let control = toggle("Host", host.clone());
        let child = item.clone();
        if overlay {
            control.overlay(RwSignal::new(true), Placement::Below, move || {
                toggle("Inner", child.clone())
            })
        } else {
            control.child(toggle("Inner", child))
        }
    });
    apply(&mut harness, ":root { --accent-text: magenta; }");
    let off = indicator(&mut harness, role, false);
    owner.set(true);
    harness.frame();
    assert!(
        indicator(&mut harness, role, false) == off,
        "only the host is checked"
    );
    inner.set(true);
    harness.frame();
    let on = indicator(&mut harness, role, true);
    assert!(on != off, "the inner control now shows its own check");
    owner.set(false);
    harness.frame();
    assert!(
        indicator(&mut harness, role, true) == on,
        "only the inner control is checked"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_checked_checkbox_does_not_check_its_child() {
    checked_owner(Role::CheckBox, false);
}

#[test]
fn a_checked_checkbox_does_not_check_its_popup() {
    checked_owner(Role::CheckBox, true);
}

#[test]
fn a_checked_switch_does_not_turn_on_its_child() {
    checked_owner(Role::Switch, false);
}

#[test]
fn a_checked_switch_does_not_turn_on_its_popup() {
    checked_owner(Role::Switch, true);
}

#[test]
fn a_checked_radio_host_does_not_select_a_nested_groups_option() {
    let owner = RwSignal::new(false);
    let outer = owner.clone();
    let inner = RwSignal::new(0);
    let choice = inner.clone();
    let mut harness = scene(move || {
        let host = outer.clone();
        column()
            .style_name("radio")
            .role(Role::RadioButton)
            .accessible_checked(move || host.get().into())
            .child(
                radio_group(choice.clone())
                    .option(0, "Other")
                    .option(1, "Inner"),
            )
    });
    apply(&mut harness, ":root { --accent-text: magenta; }");
    let off = indicator(&mut harness, Role::RadioButton, false);
    owner.set(true);
    harness.frame();
    assert!(
        indicator(&mut harness, Role::RadioButton, false) == off,
        "the inner group still selects Other"
    );
    inner.set(1);
    harness.frame();
    assert!(indicator(&mut harness, Role::RadioButton, true) != off);
    harness.assert_matches_full_repaint();
}
