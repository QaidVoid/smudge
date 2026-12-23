//! Headless layout, accessibility and paint checks for form fields.

use smudge_core::theme::ColorScheme;
use std::cell::Cell;
use std::rc::Rc;

use smudge_core::geometry::{Rect, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::theme::ColorToken;
use smudge_test::Harness;
use smudge_text::{TextInputExt, TextSystem, label, text_input};
use smudge_widgets::{FieldExt, column, field, row};

fn input(harness: &mut Harness) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::TextInput)
        .expect("the input projects")
}

fn field_labels(harness: &mut Harness) -> Vec<String> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::Label)
        .filter_map(|node| node.value)
        .collect()
}

fn rects(harness: &mut Harness) -> Vec<Rect> {
    let mut rects = Vec::new();
    harness.app().visit_nodes(|_, _, rect| rects.push(rect));
    rects
}

#[test]
fn the_name_of_a_field_goes_before_its_placeholder() {
    TextSystem::bundled_only().install();
    let hint = || text_input(RwSignal::new(String::new())).placeholder("name@example.com");
    let mut harness = Harness::new(200.0, 110.0, 1.0, move || field("Email", hint()));
    harness.frame();
    let named = input(&mut harness);
    assert_eq!(named.label.as_deref(), Some("Email"));
    assert_eq!(named.placeholder.as_deref(), Some("name@example.com"));

    let address = || text_input(RwSignal::new(String::from("example.com"))).role(Role::Link);
    for hint in ["", "Enter an address"] {
        let build = move || field("Website", address().placeholder(hint));
        let mut harness = Harness::new(200.0, 110.0, 1.0, build);
        harness.frame();
        let nodes = harness.app().semantics_nodes();
        let link = nodes.iter().find(|node| node.role == Role::Link);
        let link = link.expect("the field is there");
        assert_eq!(link.label.as_deref(), Some("Website"));
    }

    let alone = Harness::new(200.0, 110.0, 1.0, hint);
    let nameless = Harness::new(200.0, 110.0, 1.0, move || field("", hint()));
    for mut harness in [alone, nameless] {
        harness.frame();
        let unnamed = input(&mut harness);
        assert_eq!(unnamed.label.as_deref(), Some("name@example.com"));
        assert_eq!(unnamed.placeholder, None);
    }
}

#[test]
fn one_reason_drives_the_error_and_clears_it_again() {
    TextSystem::bundled_only().install();
    let error = RwSignal::new(String::new());
    let read = error.clone();
    let reads = Rc::new(Cell::new(0));
    let count = Rc::clone(&reads);
    let mut harness = Harness::new(200.0, 110.0, 1.25, move || {
        field(
            "Email",
            text_input(RwSignal::new(String::new()))
                .border(1.0)
                .border_color(ColorToken::BORDER),
        )
        .error(move || {
            count.set(count.get() + 1);
            read.get()
        })
    });
    harness.frame();
    let before = harness.png();
    let initial = input(&mut harness);
    assert_eq!(initial.label.as_deref(), Some("Email"));
    assert!(!initial.invalid);
    assert_eq!(initial.description, None);
    assert_eq!(field_labels(&mut harness), ["Email", ""]);
    assert_eq!(reads.get(), 1);

    error.set("Missing @".to_owned());
    let report = harness.frame();
    let invalid = input(&mut harness);
    assert!(invalid.invalid);
    assert_eq!(invalid.description.as_deref(), Some("Missing @"));
    assert_eq!(field_labels(&mut harness), ["Email", "Missing @"]);
    assert_ne!(harness.png(), before);
    assert_eq!(reads.get(), 2);
    assert!(!report.full);
    harness.assert_matches_full_repaint();

    error.set(String::new());
    let report = harness.frame();
    let valid = input(&mut harness);
    assert!(!valid.invalid);
    assert_eq!(valid.description, None);
    assert_eq!(field_labels(&mut harness), ["Email", ""]);
    assert_eq!(harness.png(), before);
    assert_eq!(reads.get(), 3);
    assert!(!report.full);
    harness.assert_matches_full_repaint();
}

#[test]
fn clearing_an_error_restores_the_latest_hint() {
    TextSystem::bundled_only().install();
    let reason = RwSignal::new(String::new());
    let guidance = RwSignal::new("Use a work address".to_owned());
    let error = reason.clone();
    let hint = guidance.clone();
    let mut harness = Harness::new(200.0, 110.0, 1.0, move || {
        field("Email", text_input(RwSignal::new(String::new())))
            .error(move || error.get())
            .hint(move || hint.get())
    });
    for (error, hint, expected) in [
        ("", "Use a work address", "Use a work address"),
        ("Missing @", "Use a work address", "Missing @"),
        ("Missing @", "Any address is fine", "Missing @"),
        ("", "Any address is fine", "Any address is fine"),
    ] {
        reason.set(error.to_owned());
        guidance.set(hint.to_owned());
        harness.frame();
        let control = input(&mut harness);
        assert_eq!(control.invalid, !error.is_empty());
        assert_eq!(control.description.as_deref(), Some(expected));
        assert_eq!(field_labels(&mut harness), ["Email", expected]);
    }
}

#[test]
fn explicit_control_bindings_keep_updating_even_when_empty_or_false() {
    TextSystem::bundled_only().install();
    let name = RwSignal::new("Contact address".to_owned());
    let description = RwSignal::new(String::new());
    let invalid = RwSignal::new(false);
    let bound = (name.clone(), description.clone(), invalid.clone());
    let mut harness = Harness::new(200.0, 110.0, 1.0, move || {
        let (name, description, invalid) = bound;
        field(
            "Email",
            text_input(RwSignal::new(String::new()))
                .accessible_label(move || name.get())
                .accessible_description(move || description.get())
                .invalid(move || invalid.get()),
        )
        .error("Missing @")
    });
    harness.frame();
    let control = input(&mut harness);
    assert_eq!(control.label.as_deref(), Some("Contact address"));
    assert_eq!(control.description, None);
    assert!(!control.invalid);
    assert_eq!(field_labels(&mut harness), ["Email", "Missing @"]);

    name.set("Billing address".to_owned());
    description.set("Use your billing email".to_owned());
    invalid.set(true);
    harness.frame();
    let control = input(&mut harness);
    assert_eq!(control.label.as_deref(), Some("Billing address"));
    assert_eq!(
        control.description.as_deref(),
        Some("Use your billing email")
    );
    assert!(control.invalid);
    assert_eq!(field_labels(&mut harness), ["Email", "Missing @"]);
}

#[test]
fn even_a_long_message_does_not_resize_the_field_or_move_its_neighbors() {
    TextSystem::bundled_only().install();
    let reason = RwSignal::new(String::new());
    let read = reason.clone();
    let mut harness = Harness::new(340.0, 200.0, 1.0, move || {
        column()
            .font_size(19.0)
            .align_items(Align::Start)
            .child(
                row()
                    .child(
                        field(
                            "Email",
                            text_input(RwSignal::new(String::new())).width(px(150.0)),
                        )
                        .error(move || read.get()),
                    )
                    .child(label("Beside")),
            )
            .child(label("Below"))
    });
    harness.frame();
    let before = rects(&mut harness);
    for error in [
        "Missing @",
        "This is a long error that would otherwise stretch beyond the field\nand go on to another line",
        "",
    ] {
        reason.set(error.to_owned());
        let report = harness.frame();
        assert!(report.layout_ran, "the changed message needs reshaping");
        assert_eq!(rects(&mut harness), before);
        assert_eq!(
            input(&mut harness).description.as_deref(),
            (!error.is_empty()).then_some(error)
        );
        assert!(
            !harness.frame().layout_ran,
            "the message schedules no further layout"
        );
    }
}

#[test]
fn a_start_aligned_field_still_paints_its_hint() {
    TextSystem::bundled_only().install();
    let hint = RwSignal::new(String::new());
    let read = hint.clone();
    let mut harness = Harness::new(200.0, 110.0, 1.0, move || {
        field(
            "Email",
            text_input(RwSignal::new(String::new())).width(px(150.0)),
        )
        .align_items(Align::Start)
        .hint(move || read.get())
    });
    harness.frame();
    let empty = harness.png();

    hint.set("Use a work address".to_owned());
    harness.frame();
    assert_ne!(
        harness.png(),
        empty,
        "the hint must paint under the control"
    );
}

fn examples(scheme: ColorScheme) -> Vec<u8> {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(260.0, 206.0, 1.0, || {
        column()
            .background(ColorToken::SURFACE)
            .padding(px(16.0))
            .gap(Size {
                width: 0.0,
                height: 14.0,
            })
            .child(
                field(
                    "Email",
                    text_input(RwSignal::new("ada@example.com".to_owned()))
                        .padding(px(6.0))
                        .border(1.0)
                        .border_color(ColorToken::BORDER),
                )
                .hint("Use a work address"),
            )
            .child(
                field(
                    "Postal code",
                    text_input(RwSignal::new("abcd".to_owned()))
                        .padding(px(6.0))
                        .border(1.0)
                        .border_color(ColorToken::BORDER),
                )
                .error("Enter digits only"),
            )
    });
    harness.app().set_color_scheme(Some(scheme));
    harness.settle();
    harness.png()
}

#[test]
fn a_hint_and_an_error_in_the_dark_theme() {
    insta::assert_binary_snapshot!(".png", examples(ColorScheme::Dark));
}

#[test]
fn a_hint_and_an_error_in_the_light_theme() {
    insta::assert_binary_snapshot!(".png", examples(ColorScheme::Light));
}

#[test]
fn the_empty_message_reserves_a_rounded_line_when_inherited_metrics_change() {
    TextSystem::bundled_only().install();
    let height = RwSignal::new(1.25);
    let read = height.clone();
    let mut harness = Harness::new(300.0, 240.0, 1.0, move || {
        column()
            .font_size(17.0)
            .line_height(move || read.get())
            .child(field(
                "Name",
                smudge_core::widget::panel()
                    .height(px(40.0))
                    .role(Role::Button),
            ))
            .child(label("After"))
    });
    for factor in [1.25, 1.6] {
        height.set(factor);
        harness.frame();
        harness.settle();
        let nodes = harness.app().semantics_nodes();
        let control = nodes
            .iter()
            .find(|node| node.role == Role::Button)
            .expect("the control shows");
        let after = nodes
            .iter()
            .find(|node| node.value.as_deref() == Some("After"))
            .expect("the next label shows");
        assert_eq!(
            after.bounds.y0 - control.bounds.y1,
            4.0 + (17.0 * factor).ceil()
        );
    }
}
