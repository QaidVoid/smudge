//! Checkboxes, switches, sliders and number fields, by pointer and by
//! keyboard.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::geometry::Point;
use smudge_core::input::{Handled, InputEvent, Key, Modifiers};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::{Checked, Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::widget::panel;
use smudge_core::window::Cursor;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{checkbox, column, number_field, slider, switch};

/// Returns the first projected node with `role`.
fn with_role(harness: &mut Harness, role: Role) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role)
        .unwrap_or_else(|| panic!("the window shows a {role:?}"))
}

/// Returns the middle of `node`.
fn middle(node: &SemanticsNode) -> Point {
    Point {
        x: (node.bounds.x0 + node.bounds.x1) / 2.0,
        y: (node.bounds.y0 + node.bounds.y1) / 2.0,
    }
}

/// A window of 300 by 200 showing `build`'s element at its top left.
fn window<E: smudge_core::element::IntoElement + 'static>(
    build: impl Fn() -> E + 'static,
) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().align_items(Align::Start).child(build())
    });
    harness.frame();
    harness
}

#[test]
fn a_checkbox_and_a_switch_toggle_by_press_and_by_space() {
    for role in [Role::CheckBox, Role::Switch] {
        let on = RwSignal::new(false);
        let bound = on.clone();
        let mut harness = window(move || {
            if role == Role::CheckBox {
                checkbox("Grid", bound.clone())
            } else {
                switch("Grid", bound.clone())
            }
        });
        let node = with_role(&mut harness, role);
        assert_eq!(node.label.as_deref(), Some("Grid"));
        assert_eq!(node.checked, Some(Checked::False));

        harness.click(middle(&node));
        harness.frame();
        assert!(on.get(), "{role:?} toggles on a press");
        assert_eq!(with_role(&mut harness, role).checked, Some(Checked::True));

        harness.press_key(Key::Space);
        harness.frame();
        assert!(!on.get(), "{role:?} toggles on Space");
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_slider_follows_the_pointer_in_steps_and_the_keys() {
    let value = RwSignal::new(0.5);
    let bound = value.clone();
    let mut harness = window(move || slider(bound.clone(), 0.0..=1.0, 0.1).width(px(204.0)));
    let node = with_role(&mut harness, Role::Slider);
    assert_eq!(node.range.map(|range| range.value), Some(0.5));

    // The track starts after the focus ring and half the thumb, 10 pixels
    // in, and runs 180 pixels.
    let y = middle(&node).y;
    harness.click(Point {
        x: 10.0 + 0.24 * 180.0,
        y,
    });
    harness.frame();
    assert_eq!(value.get(), 0.2, "on the nearest step");

    harness.button_down(Point { x: 20.0, y });
    harness.move_to(Point { x: 500.0, y });
    harness.button_up(Point { x: 500.0, y });
    harness.frame();
    assert_eq!(value.get(), 1.0, "a drag past the end stops there");

    for (key, expected) in [
        (Key::ArrowLeft, 0.9),
        (Key::ArrowDown, 0.8),
        (Key::ArrowUp, 0.9),
        (Key::Home, 0.0),
        (Key::PageUp, 1.0),
        (Key::End, 1.0),
    ] {
        harness.press_key(key.clone());
        assert_eq!(value.get(), expected, "after {key:?}");
    }
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Slider)
            .range
            .map(|range| range.value),
        Some(1.0)
    );
    harness.assert_matches_full_repaint();
}

/// The modifiers of the platform's command key.
fn command() -> Modifiers {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let meta = Modifiers {
        meta: true,
        ..Modifiers::default()
    };
    if control.command() { control } else { meta }
}

/// Replaces the text of the focused field with `text`.
fn retype(harness: &mut Harness, text: &str) {
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.type_text(text);
}

#[test]
fn a_number_field_reads_typed_text_on_enter_and_when_the_focus_leaves() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        smudge_widgets::column()
            .width(px(120.0))
            .child(number_field("Width", bound.clone(), 1.0..=100.0, 1.0))
            .child(checkbox("Other", RwSignal::new(false)))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    assert_eq!(field.value.as_deref(), Some("12"));
    harness.click(middle(&field));

    retype(&mut harness, "40");
    assert_eq!(value.get(), 12.0, "typing alone commits nothing");
    harness.press_key(Key::Enter);
    assert_eq!(value.get(), 40.0);

    retype(&mut harness, "500");
    harness.press_key(Key::Tab);
    harness.frame();
    assert_eq!(value.get(), 100.0, "leaving the field clamps what it read");
    assert_eq!(
        with_role(&mut harness, Role::SpinButton).value.as_deref(),
        Some("100")
    );

    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    retype(&mut harness, "abc");
    harness.press_key(Key::Enter);
    harness.frame();
    assert_eq!(value.get(), 100.0);
    assert_eq!(
        with_role(&mut harness, Role::SpinButton).value.as_deref(),
        Some("100"),
        "text that is no number goes back to the number"
    );
}

#[test]
fn tab_stops_once_at_a_number_field() {
    let mut harness = window(|| {
        column()
            .child(checkbox("Before", RwSignal::new(false)))
            .child(number_field("Width", RwSignal::new(12.0), 1.0..=100.0, 1.0))
            .child(checkbox("After", RwSignal::new(false)))
    });
    let mut stops = Vec::new();
    for _ in 0..3 {
        harness.press_key(Key::Tab);
        harness.settle();
        let nodes = harness.app().semantics_nodes();
        let focused = nodes.into_iter().find(|node| node.focused);
        stops.push(focused.and_then(|node| node.label));
    }
    let names = ["Before", "Width", "After"].map(|name| Some(String::from(name)));
    assert_eq!(stops, names);
}

#[test]
fn enter_in_a_number_field_goes_on_to_the_form_with_the_number_read() {
    let value = RwSignal::new(12.0);
    let submitted = RwSignal::new(None);
    let seen = submitted.clone();
    let mut harness = window(move || {
        let (bound, value, submit) = (value.clone(), value.clone(), seen.clone());
        panel()
            .on_unhandled_key(move |event| {
                if event.key != Key::Enter {
                    return Handled::No;
                }
                submit.set(Some(value.get()));
                Handled::Yes
            })
            .child(number_field("Width", bound, 1.0..=100.0, 1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    harness.click(middle(&field));
    retype(&mut harness, "40");
    harness.press_key(Key::Enter);
    assert_eq!(submitted.get(), Some(40.0));
}

#[test]
fn a_number_field_steps_with_the_arrows_the_wheel_and_its_buttons() {
    let value = RwSignal::new(5.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=10.0, 0.5))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    assert_eq!(field.value.as_deref(), Some("5.0"));

    harness.move_to(middle(&field));
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(
        value.get(),
        5.0,
        "the wheel leaves a field without focus alone"
    );

    harness.click(middle(&field));
    harness.press_key(Key::ArrowUp);
    harness.press_key(Key::ArrowUp);
    assert_eq!(value.get(), 6.0);
    harness.press_key(Key::PageDown);
    assert_eq!(value.get(), 1.0);
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(value.get(), 1.5, "the wheel steps a focused field");

    // The buttons sit in the 18 pixel column at the right of the field's
    // 120 pixel box, which wraps the text 5 pixels above and below, the up
    // button in the top half.
    let (top, bottom) = (field.bounds.y0 - 5.0, field.bounds.y1 + 5.0);
    harness.click(Point {
        x: 110.0,
        y: top + (bottom - top) / 4.0,
    });
    assert_eq!(value.get(), 2.0, "the up button steps");
    harness.click(Point {
        x: 110.0,
        y: bottom - (bottom - top) / 4.0,
    });
    assert_eq!(value.get(), 1.5, "the down button steps");

    value.set(9.0);
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::SpinButton).value.as_deref(),
        Some("9.0"),
        "an outside write shows in the text"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_number_field_keeps_what_is_typed_across_frames_and_leaves_an_unedited_value_alone() {
    let value = RwSignal::new(0.25);
    let bound = value.clone();
    let mut harness = window(move || {
        smudge_widgets::column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=10.0, 0.1))
            .child(checkbox("Other", RwSignal::new(false)))
    });
    harness.settle();
    let field = with_role(&mut harness, Role::SpinButton);
    assert_eq!(
        field.label.as_deref(),
        Some("Size"),
        "its name reaches a screen reader"
    );
    assert_eq!(field.value.as_deref(), Some("0.2"));

    harness.click(middle(&field));
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(
        value.get(),
        0.25,
        "passing through without an edit changes nothing"
    );

    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    retype(&mut harness, "");
    for typed in ["4", "4.", "4.5"] {
        harness.type_text(&typed[typed.len() - 1..]);
        harness.frame();
        assert_eq!(
            with_role(&mut harness, Role::SpinButton).value.as_deref(),
            Some(typed),
            "the text holds what was typed"
        );
    }
    harness.press_key(Key::Enter);
    assert_eq!(value.get(), 4.5);
}

#[test]
fn a_slider_keeps_to_its_steps_and_range_whatever_it_is_given() {
    let value = RwSignal::new(5.0);
    let bound = value.clone();
    let mut harness = window(move || slider(bound.clone(), 0.0..=11.0, -3.0).width(px(204.0)));
    harness.press_key(Key::Tab);
    harness.press_key(Key::End);
    assert_eq!(
        value.get(),
        11.0,
        "End reaches the end whatever the step divides"
    );
    harness.press_key(Key::ArrowLeft);
    assert_eq!(value.get(), 6.0, "a negative step steps down on Left");

    let open = RwSignal::new(f64::NAN);
    let bound = open.clone();
    let mut harness = window(move || {
        slider(bound.clone(), f64::NEG_INFINITY..=f64::INFINITY, 0.5).width(px(204.0))
    });
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowUp);
    assert_eq!(open.get(), 0.5, "an unbounded range steps from zero");
    harness.press_key(Key::End);
    assert_eq!(open.get(), 0.5, "and has no end to go to");
    harness.frame();

    let broken = RwSignal::new(3.0);
    let bound = broken.clone();
    let mut harness = window(move || slider(bound.clone(), f64::NAN..=4.0, 1.0).width(px(204.0)));
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowUp);
    assert_eq!(broken.get(), 4.0, "a NaN start bounds nothing");
    harness.frame();
}

#[test]
fn a_screen_reader_steps_a_slider_and_a_number_field() {
    let (level, width) = (RwSignal::new(0.5), RwSignal::new(10.0));
    let (bound_level, bound_width) = (level.clone(), width.clone());
    let mut harness = window(move || {
        smudge_widgets::column()
            .child(slider(bound_level.clone(), 0.0..=1.0, 0.1).width(px(204.0)))
            .child(
                smudge_widgets::column()
                    .width(px(120.0))
                    .child(number_field("Width", bound_width.clone(), 0.0..=20.0, 2.0)),
            )
    });
    let slider_id = with_role(&mut harness, Role::Slider).id;
    let field_id = with_role(&mut harness, Role::SpinButton).id;

    assert!(harness.app().step_value(slider_id, true));
    assert_eq!(level.get(), 0.6);
    assert!(harness.app().step_value(field_id, false));
    assert_eq!(width.get(), 8.0);
}

#[test]
fn the_wheel_steps_a_number_field_once_per_line_it_turns() {
    let value = RwSignal::new(5.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=10.0, 1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    harness.click(middle(&field));
    for _ in 0..4 {
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: -10.0 },
        });
    }
    assert_eq!(value.get(), 6.0, "four small turns make one line");
}

#[test]
fn a_drag_changes_the_number_by_its_speed_times_the_distance() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 40.0, y });
    assert_eq!(value.get(), 22.0, "ten pixels at a speed of one make ten");
    harness.move_to(Point { x: 35.0, y });
    assert_eq!(value.get(), 17.0, "the number follows the pointer back");
    harness.button_up(Point { x: 35.0, y });
    assert_eq!(value.get(), 17.0, "the release left the number");
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::SpinButton)
            .range
            .map(|range| range.value),
        Some(17.0),
        "a screen reader hears the dragged number"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_lands_on_steps_and_stops_at_the_range() {
    let value = RwSignal::new(40.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 5.0).drag_speed(0.5))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 43.0, y });
    assert_eq!(value.get(), 45.0, "six and a half of drag lands on a step");

    harness.move_to(Point { x: 500.0, y });
    assert_eq!(value.get(), 100.0, "a drag past the end stops there");

    harness.move_to(Point { x: 2.0, y });
    assert_eq!(
        value.get(),
        25.0,
        "a drag back to the press's start reads the number again"
    );
    harness.button_up(Point { x: 2.0, y });
}

#[test]
fn shift_slows_a_drag_tenfold() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    harness.event(InputEvent::ModifiersChanged(Modifiers {
        shift: true,
        ..Modifiers::default()
    }));
    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 40.0, y });
    assert_eq!(value.get(), 13.0, "ten slowed pixels make one");

    harness.event(InputEvent::ModifiersChanged(Modifiers::default()));
    harness.move_to(Point { x: 50.0, y });
    assert_eq!(
        value.get(),
        23.0,
        "letting Shift go takes the full speed up from where it is"
    );
    harness.button_up(Point { x: 50.0, y });
}

#[test]
fn a_press_that_stays_still_places_the_caret() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Width", bound.clone(), 1.0..=1000.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    // A press two pixels into the text that only jiggles three is a click.
    let press_x = field.bounds.x0 + 2.0;
    harness.button_down(Point { x: press_x, y });
    harness.move_to(Point {
        x: press_x + 3.0,
        y,
    });
    harness.button_up(Point {
        x: press_x + 3.0,
        y,
    });
    harness.frame();

    harness.type_text("9");
    harness.press_key(Key::Enter);
    assert_eq!(
        value.get(),
        912.0,
        "the click placed the caret at the start of the text"
    );
}

#[test]
fn a_field_without_a_usable_drag_speed_does_not_drag() {
    for speed in [None, Some(0.0), Some(f32::INFINITY), Some(f32::NAN)] {
        let value = RwSignal::new(12.0);
        let bound = value.clone();
        let mut harness = window(move || {
            column().width(px(120.0)).child({
                let field = number_field("Width", bound.clone(), 1.0..=1000.0, 1.0);
                match speed {
                    Some(speed) => field.drag_speed(speed),
                    None => field,
                }
            })
        });
        let field = with_role(&mut harness, Role::SpinButton);
        let press_x = field.bounds.x0 + 2.0;
        let y = middle(&field).y;

        harness.button_down(Point { x: press_x, y });
        harness.move_to(Point {
            x: press_x + 30.0,
            y,
        });
        harness.button_up(Point {
            x: press_x + 30.0,
            y,
        });
        assert_eq!(
            value.get(),
            12.0,
            "a field with {speed:?} for a speed moves nothing"
        );
        let selected = with_role(&mut harness, Role::SpinButton).text_selection;
        assert!(
            selected.is_some_and(|selection| selection.anchor != selection.focus),
            "a field with {speed:?} for a speed lets the drag select its text"
        );
    }
}

#[test]
fn a_negative_drag_speed_drags_at_its_size() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(-1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 40.0, y });
    harness.button_up(Point { x: 40.0, y });
    assert_eq!(value.get(), 22.0, "a negative speed counts as its size");
}

#[test]
fn a_draggable_field_shows_the_column_resize_cursor_over_its_text() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    harness.move_to(middle(&field));
    assert_eq!(
        harness.app().cursor(),
        Cursor::ColumnResize,
        "the field shows the column resize cursor while it can be dragged"
    );

    let plain = RwSignal::new(12.0);
    let bound = plain.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    harness.move_to(middle(&field));
    assert_eq!(
        harness.app().cursor(),
        Cursor::Text,
        "a field that cannot drag shows the text cursor"
    );
}

#[test]
fn the_wheel_leaves_a_number_alone_while_a_drag_holds_it() {
    let value = RwSignal::new(5.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=10.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let (x, y) = (middle(&field).x, middle(&field).y);

    harness.click(middle(&field));
    harness.button_down(Point { x, y });
    harness.move_to(Point { x, y: y + 10.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(value.get(), 5.0, "the wheel leaves the number a drag holds");

    harness.button_up(Point { x, y: y + 10.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(value.get(), 6.0, "the wheel steps again once the drag ends");
}

#[test]
fn keys_do_not_edit_while_a_drag_holds_the_number() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 1.0..=1000.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let (x, y) = (middle(&field).x, middle(&field).y);

    harness.click(middle(&field));
    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 40.0, y });
    harness.frame();
    assert_eq!(value.get(), 22.0, "the drag holds the number");

    harness.type_text("9");
    harness.frame();
    assert_eq!(
        value.get(),
        22.0,
        "keys edit nothing while a drag holds the number"
    );
    assert_eq!(
        with_role(&mut harness, Role::SpinButton).value.as_deref(),
        Some("22"),
        "the text shows the number the drag holds"
    );

    harness.button_up(Point { x, y });
    assert_eq!(value.get(), 22.0, "the release left the number");
}

#[test]
fn a_window_that_loses_the_focus_ends_a_number_drag() {
    let value = RwSignal::new(5.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=10.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let (x, y) = (middle(&field).x, middle(&field).y);

    harness.click(middle(&field));
    harness.button_down(Point { x, y });
    harness.move_to(Point { x, y: y + 10.0 });
    harness.event(InputEvent::WindowFocus(false));
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(
        value.get(),
        6.0,
        "the drag the focus loss ended keeps no hold on the number"
    );
}

#[test]
fn a_drag_that_writes_the_number_ends_the_selection_it_found() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    harness.click(middle(&field));
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.frame();
    let selected = with_role(&mut harness, Role::SpinButton)
        .text_selection
        .expect("the field reports its selection");
    assert_ne!(selected.anchor, selected.focus, "the text is all selected");

    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 40.0, y });
    harness.button_up(Point { x: 40.0, y });
    harness.frame();

    assert_eq!(value.get(), 22.0, "the drag wrote the number");
    let left = with_role(&mut harness, Role::SpinButton)
        .text_selection
        .expect("the field still reports its selection");
    assert_eq!(
        left.anchor, left.focus,
        "the drag left a caret, not a selection"
    );
    assert_eq!(
        left.focus.byte, 2,
        "the caret sits at the end of the shown number"
    );
}

#[test]
fn a_drag_that_moves_the_number_nothing_leaves_the_selection_alone() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;

    harness.click(middle(&field));
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.frame();
    let selected = with_role(&mut harness, Role::SpinButton).text_selection;
    assert!(
        selected.is_some_and(|range| range.anchor != range.focus),
        "the text is all selected"
    );

    // A drag that climbs instead of crossing moves no number, so no write
    // of the number comes to cover what the press would have done.
    harness.button_down(middle(&field));
    harness.move_to(Point {
        x: middle(&field).x,
        y: y + 10.0,
    });
    harness.button_up(Point {
        x: middle(&field).x,
        y: y + 10.0,
    });
    harness.frame();

    assert_eq!(value.get(), 12.0, "the drag moved no number");
    assert_eq!(
        with_role(&mut harness, Role::SpinButton).text_selection,
        selected,
        "the drag left the selection it found"
    );
}

#[test]
fn a_drag_that_took_the_press_keeps_the_next_click_from_selecting_a_word() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Width", bound.clone(), 1.0..=1000.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;
    let press_x = field.bounds.x0 + 2.0;

    harness.click(Point { x: press_x, y });
    harness.button_down(Point { x: press_x, y });
    harness.move_to(Point {
        x: press_x,
        y: y + 10.0,
    });
    harness.button_up(Point {
        x: press_x,
        y: y + 10.0,
    });
    harness.frame();

    harness.click(Point { x: press_x, y });
    harness.type_text("9");
    harness.press_key(Key::Enter);
    assert_eq!(
        value.get(),
        912.0,
        "the drag made the next click place the caret, not select a word"
    );
}

#[test]
fn rtl_slider_keys_move_the_thumb_toward_the_pressed_arrow() {
    use smudge_core::geometry::Rect;
    use smudge_core::style::WritingDirection::RightToLeft;

    let value = RwSignal::new(0.5);
    let bound = value.clone();
    let mut harness = window(move || {
        slider(bound.clone(), 0.0..=1.0, 0.1)
            .width(px(204.0))
            .writing_direction(RightToLeft)
    });
    let thumb_left = |harness: &mut Harness| {
        let mut thumb = None;
        harness.app().visit_nodes(|_, _, rect: Rect| {
            if rect.width() == 16.0 && rect.height() == 16.0 {
                thumb = Some(rect.x0);
            }
        });
        thumb.expect("the slider has a thumb")
    };
    harness.press_key(Key::Tab);
    let before = thumb_left(&mut harness);
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(value.get(), 0.4);
    assert!(thumb_left(&mut harness) > before);

    let node = with_role(&mut harness, Role::Slider);
    harness.click(Point {
        x: node.bounds.x0 + 14.0,
        y: middle(&node).y,
    });
    harness.settle();
    assert_eq!(value.get(), 1.0);
    assert!(thumb_left(&mut harness) < before);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_slider_takes_steps_smaller_than_a_billionth() {
    let value = RwSignal::new(0.0);
    let bound = value.clone();
    let mut harness = window(move || slider(bound.clone(), 0.0..=1e-8, 1e-10).width(px(204.0)));
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowUp);
    assert_eq!(value.get(), 1e-10);
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Slider)
            .range
            .map(|range| range.value),
        Some(1e-10)
    );
    harness.press_key(Key::ArrowDown);
    assert_eq!(value.get(), 0.0);
}

#[test]
fn a_press_at_a_tiny_minimum_stays_inside_the_range() {
    let value = RwSignal::new(0.5);
    let bound = value.clone();
    let mut harness = window(move || slider(bound.clone(), 1e-10..=1.0, 0.1).width(px(204.0)));
    let y = middle(&with_role(&mut harness, Role::Slider)).y;
    harness.click(Point { x: 10.0, y });
    assert_eq!(value.get(), 1e-10);
}

#[test]
fn a_number_field_takes_steps_smaller_than_a_billionth() {
    let value = RwSignal::new(0.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=1e-8, 1e-10))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    harness.click(middle(&field));
    harness.press_key(Key::ArrowUp);
    harness.press_key(Key::ArrowUp);
    harness.press_key(Key::ArrowUp);
    harness.frame();
    assert_eq!(value.get(), 3e-10);
    assert_eq!(
        with_role(&mut harness, Role::SpinButton).value.as_deref(),
        Some("0.0000000003")
    );
    harness.press_key(Key::Enter);
    assert_eq!(value.get(), 3e-10);
}

/// Returns the values a flush finds written to `value` from here on, and
/// the effect that collects them.
fn watch(value: &RwSignal<f64>) -> (Rc<RefCell<Vec<f64>>>, RenderEffect) {
    let writes = Rc::new(RefCell::new(Vec::new()));
    let (seen, watched) = (Rc::clone(&writes), value.clone());
    let effect = RenderEffect::new(move || seen.borrow_mut().push(watched.get()));
    writes.borrow_mut().clear();
    (writes, effect)
}

/// Checks that the text, the projected number and `value` all read `number`.
fn assert_reads(harness: &mut Harness, value: &RwSignal<f64>, text: &str, number: f64) {
    harness.frame();
    let field = with_role(harness, Role::SpinButton);
    assert_eq!(value.get(), number, "the model");
    assert_eq!(field.value.as_deref(), Some(text), "the text");
    assert_eq!(field.range.map(|range| range.value), Some(number));
}

#[test]
fn a_number_field_shows_the_decimals_its_range_starts_with() {
    let value = RwSignal::new(0.25);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.25..=3.25, 1.0))
    });
    assert_reads(&mut harness, &value, "0.25", 0.25);
    let field = with_role(&mut harness, Role::SpinButton);
    harness.click(middle(&field));
    harness.press_key(Key::ArrowUp);
    assert_reads(&mut harness, &value, "1.25", 1.25);
    harness.press_key(Key::ArrowUp);
    harness.press_key(Key::ArrowUp);
    assert_reads(&mut harness, &value, "3.25", 3.25);
    harness.click(Point {
        x: 110.0,
        y: field.bounds.y1,
    });
    assert_reads(&mut harness, &value, "2.25", 2.25);
    retype(&mut harness, "1.4");
    harness.press_key(Key::Enter);
    assert_reads(&mut harness, &value, "1.25", 1.25);
    value.set(0.25);
    assert_reads(&mut harness, &value, "0.25", 0.25);

    let value = RwSignal::new(0.5);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), -1.5..=1.5, -1.0))
    });
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowDown);
    harness.press_key(Key::ArrowDown);
    assert_reads(&mut harness, &value, "-1.5", -1.5);
}

#[test]
fn a_number_field_drops_start_decimals_too_small_for_its_step() {
    for (start, step, first, second) in [
        (f64::MIN_POSITIVE, 1.0, "0", "1"),
        (f64::EPSILON, 0.1, "0.0", "0.1"),
        (1e-10, 0.1, "0.0000000001", "0.1000000001"),
    ] {
        let value = RwSignal::new(start);
        let bound = value.clone();
        let mut harness = window(move || {
            column().width(px(120.0)).child(number_field(
                "Size",
                bound.clone(),
                start..=100.0,
                step,
            ))
        });
        let field = with_role(&mut harness, Role::SpinButton);
        assert_eq!(field.value.as_deref(), Some(first));
        harness.click(middle(&field));
        harness.press_key(Key::ArrowUp);
        harness.frame();
        let field = with_role(&mut harness, Role::SpinButton);
        assert_eq!(field.value.as_deref(), Some(second));
        harness.press_key(Key::ArrowDown);
        assert_eq!(value.get(), start);
    }
}

#[test]
fn enter_and_blur_write_nothing_without_a_valid_edit() {
    let value = RwSignal::new(0.25);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=10.0, 0.1))
            .child(checkbox("Other", RwSignal::new(false)))
    });
    let (writes, _effect) = watch(&value);
    let back = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let field = with_role(&mut harness, Role::SpinButton);
    harness.click(middle(&field));
    for edit in [None, Some("abc"), Some("-")] {
        for leave in [Key::Enter, Key::Tab] {
            if let Some(text) = edit {
                retype(&mut harness, text);
                harness.frame();
            }
            harness.press_key(leave.clone());
            assert_reads(&mut harness, &value, "0.2", 0.25);
            harness.press_key(Key::Enter);
            assert_reads(&mut harness, &value, "0.2", 0.25);
            if leave == Key::Tab {
                harness.press_key_with(Key::Tab, back);
            }
        }
    }
    assert!(writes.borrow().is_empty(), "wrote {:?}", writes.borrow());

    retype(&mut harness, "0.37");
    harness.press_key(Key::Enter);
    assert_reads(&mut harness, &value, "0.4", 0.4);
    harness.press_key(Key::Enter);
    harness.frame();
    assert_eq!(*writes.borrow(), [0.4]);
}

#[test]
fn an_outside_write_survives_a_commit_before_the_next_frame() {
    let value = RwSignal::new(5.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=20.0, 1.0))
    });
    harness.press_key(Key::Tab);
    value.set(9.0);
    harness.press_key(Key::Enter);
    assert_eq!(value.get(), 9.0);
    value.set(12.0);
    harness.press_key(Key::ArrowUp);
    assert_reads(&mut harness, &value, "13", 13.0);
}

#[test]
fn outward_keys_hold_an_end_the_steps_do_not_reach() {
    use smudge_core::input::Handled;
    use smudge_core::style::WritingDirection::{LeftToRight, RightToLeft};

    for (direction, more, less) in [
        (LeftToRight, Key::ArrowRight, Key::ArrowLeft),
        (RightToLeft, Key::ArrowLeft, Key::ArrowRight),
    ] {
        for (step, below) in [(3.0, 6.0), (-3.0, 6.0), (1.0, 10.0)] {
            let value = RwSignal::new(5.0);
            let bound = value.clone();
            let escaped = Rc::new(RefCell::new(Vec::new()));
            let heard = Rc::clone(&escaped);
            let mut harness = window(move || {
                let heard = Rc::clone(&heard);
                panel()
                    .on_key(move |event| {
                        if event.pressed {
                            heard.borrow_mut().push(event.key.clone());
                        }
                        Handled::No
                    })
                    .child(
                        slider(bound.clone(), 0.0..=11.0, step)
                            .width(px(204.0))
                            .writing_direction(direction),
                    )
            });
            let node = with_role(&mut harness, Role::Slider);
            let id = node.id;
            harness.click(middle(&node));
            harness.press_key(Key::End);
            harness.frame();
            let (writes, _effect) = watch(&value);
            for key in [Key::ArrowUp, Key::PageUp, more.clone()] {
                harness.press_key(key.clone());
                assert_eq!(value.get(), 11.0, "{key:?} by {step} in {direction:?}");
            }
            assert!(harness.app().step_value(id, true));
            harness.frame();
            assert!(writes.borrow().is_empty(), "wrote {:?}", writes.borrow());
            harness.press_key(less.clone());
            assert_eq!(value.get(), below);

            harness.press_key(Key::Home);
            harness.frame();
            writes.borrow_mut().clear();
            for key in [Key::ArrowDown, Key::PageDown, less.clone()] {
                harness.press_key(key.clone());
                assert_eq!(value.get(), 0.0, "{key:?} by {step} in {direction:?}");
            }
            assert!(harness.app().step_value(id, false));
            harness.frame();
            assert!(writes.borrow().is_empty(), "wrote {:?}", writes.borrow());
            assert!(
                escaped.borrow().is_empty(),
                "the slider keeps its keys: {:?}",
                escaped.borrow()
            );
        }
    }
}

#[test]
fn a_step_up_never_lowers_a_number_past_the_last_step() {
    for start in [10.5, 11.0] {
        let (level, size) = (RwSignal::new(start), RwSignal::new(start));
        let (bound_level, bound_size) = (level.clone(), size.clone());
        let mut harness = window(move || {
            column()
                .width(px(204.0))
                .child(slider(bound_level.clone(), 0.0..=11.0, 3.0))
                .child(number_field("Size", bound_size.clone(), 0.0..=11.0, 3.0))
        });
        for (role, value) in [(Role::Slider, &level), (Role::SpinButton, &size)] {
            let id = with_role(&mut harness, role).id;
            assert!(harness.app().step_value(id, true));
            assert_eq!(value.get(), start, "{role:?} up from {start}");
            assert!(harness.app().step_value(id, false));
            assert_eq!(value.get(), 6.0, "{role:?} down from {start}");
        }
    }
}

#[test]
fn step_keys_leave_a_number_alone_while_a_drag_holds_it() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;
    let step_keys = [Key::ArrowUp, Key::ArrowDown, Key::PageUp, Key::PageDown];

    for cancel in [false, true] {
        value.set(12.0);
        harness.click(middle(&field));
        harness.settle();
        harness.button_down(Point { x: 30.0, y });
        harness.move_to(Point { x: 40.0, y });
        harness.frame();
        assert_eq!(value.get(), 22.0);
        let (writes, _effect) = watch(&value);
        for key in &step_keys {
            harness.press_key(key.clone());
            assert_eq!(value.get(), 22.0, "{key:?} during the drag");
            harness.frame();
        }
        assert!(harness.app().step_value(field.id, true));
        harness.type_text("9");
        harness.frame();
        assert!(writes.borrow().is_empty(), "wrote {:?}", writes.borrow());
        harness.move_to(Point { x: 39.0, y });
        assert_eq!(value.get(), 21.0, "the drag goes on from where it began");

        if cancel {
            harness.event(InputEvent::WindowFocus(false));
            harness.event(InputEvent::WindowFocus(true));
        } else {
            harness.button_up(Point { x: 39.0, y });
        }
        harness.press_key(Key::ArrowUp);
        assert_eq!(value.get(), 22.0, "Up after the drag, cancelled: {cancel}");
        harness.press_key(Key::PageDown);
        assert_eq!(value.get(), 12.0);
        harness.button_up(Point { x: 39.0, y });
        harness.settle();
    }
}

#[test]
fn an_edit_left_pending_is_not_committed_while_a_drag_holds_the_number() {
    for leave in [Key::Enter, Key::Tab] {
        let value = RwSignal::new(12.0);
        let bound = value.clone();
        let mut harness = window(move || {
            column()
                .width(px(120.0))
                .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
                .child(checkbox("Other", RwSignal::new(false)))
        });
        let field = with_role(&mut harness, Role::SpinButton);
        let at = middle(&field);
        harness.click(at);
        retype(&mut harness, "40");
        harness.settle();
        let (writes, _effect) = watch(&value);

        harness.button_down(at);
        let below = Point {
            x: at.x,
            y: at.y + 10.0,
        };
        harness.move_to(below);
        harness.press_key(leave.clone());
        assert_eq!(value.get(), 12.0, "{leave:?} during the drag");
        harness.button_up(below);
        harness.settle();
        assert!(writes.borrow().is_empty(), "wrote {:?}", writes.borrow());

        let field = with_role(&mut harness, Role::SpinButton);
        if leave == Key::Enter {
            assert_eq!(field.value.as_deref(), Some("40"), "the edit is kept");
            harness.press_key(Key::Enter);
            assert_eq!(value.get(), 40.0, "Enter after the drag commits it");
        } else {
            assert!(!field.focused);
            assert_eq!(field.value.as_deref(), Some("12"), "the edit is dropped");
        }
    }
}

#[test]
fn a_press_too_short_to_drag_leaves_the_field_to_the_keyboard() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let field = with_role(&mut harness, Role::SpinButton);
    let y = middle(&field).y;
    harness.button_down(Point { x: 30.0, y });
    harness.move_to(Point { x: 33.0, y });
    harness.button_up(Point { x: 33.0, y });
    harness.frame();
    harness.press_key(Key::ArrowUp);
    assert_eq!(value.get(), 13.0);
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(value.get(), 14.0);
    harness.frame();
    retype(&mut harness, "40");
    harness.press_key(Key::Enter);
    assert_eq!(value.get(), 40.0);
}

#[test]
fn a_field_lets_go_of_a_finger_that_was_taken_away() {
    let value = RwSignal::new(12.0);
    let bound = value.clone();
    let mut harness = window(move || {
        column()
            .width(px(120.0))
            .child(number_field("Size", bound.clone(), 0.0..=100.0, 1.0).drag_speed(1.0))
    });
    let y = middle(&with_role(&mut harness, Role::SpinButton)).y;
    harness.touch_down(1, Point { x: 30.0, y });
    harness.touch_cancel(1);
    harness.frame();
    let field = with_role(&mut harness, Role::SpinButton);
    assert!(harness.app().request_focus(field.id));
    harness.frame();
    harness.move_to(Point { x: 30.0, y });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -200.0 },
    });
    assert!(value.get() > 12.0, "the wheel steps the field again");
}
