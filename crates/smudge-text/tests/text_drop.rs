//! Text that another program drops on a field.

use smudge_core::dropped_text::DroppedText;
use smudge_core::element::Element;
use smudge_core::geometry::Point;
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextInput, TextInputExt, TextSystem, text_area, text_input};

/// Returns the point in row `row` of the form, at `x`.
fn at(x: f32, row: usize) -> Point {
    let y = [10.0, 40.0, 70.0, 100.0][row];
    Point { x, y }
}

/// Shows a field with "one two", a hidden password, a disabled field and an area with
/// "area" below each other, each 30 high, and returns their values.
fn form() -> (Harness, [RwSignal<String>; 4]) {
    TextSystem::bundled_only().install();
    let values = ["one two", "", "off", "area"].map(|text| RwSignal::new(String::from(text)));
    let fields = values.clone();
    let mut harness = Harness::new(240.0, 120.0, 1.0, move || {
        let [first, secret, off, area] = fields.clone();
        let sized = |field: Element<TextInput>| field.width(px(200.0)).height(px(30.0));
        panel()
            .column()
            .child(sized(text_input(first)))
            .child(sized(text_input(secret).password(true)))
            .child(sized(text_input(off).disabled(true)))
            .child(text_area(area).width(px(200.0)).height(px(30.0)))
    });
    harness.frame();
    (harness, values)
}

/// Presses the keys that undo the last step.
fn undo(harness: &mut Harness) {
    let command = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character("z".into()), command);
}

#[test]
fn a_dropped_text_goes_where_the_pointer_is_in_one_step() {
    let (mut harness, [value, ..]) = form();
    harness.drop_text(DroppedText::new("new\nline "), at(0.0, 0));
    harness.frame();
    assert_eq!(value.get(), "new line one two");

    let link = DroppedText::from_uri_list("https://example.org").expect("it is a link");
    harness.drop_text(link, at(199.0, 0));
    harness.frame();
    assert_eq!(value.get(), "new line one twohttps://example.org");

    undo(&mut harness);
    harness.frame();
    assert_eq!(value.get(), "new line one two", "the field has the focus");
    undo(&mut harness);
    harness.frame();
    assert_eq!(value.get(), "one two");
}

#[test]
fn a_drop_reaches_a_password_and_an_area_but_no_disabled_field() {
    let (mut harness, [_, secret, off, area]) = form();
    for row in 1..4 {
        harness.drop_text(DroppedText::new("x"), at(199.0, row));
        harness.frame();
    }
    assert_eq!(secret.get(), "x");
    assert_eq!(off.get(), "off");
    assert_eq!(area.get(), "areax");
}
