//! Whole-frame behavior of the color picker, driven through the headless
//! harness.
//!
//! Every test installs a bundled-only text system first, because the
//! picker's hex field measures its text, so the layout never depends on the
//! fonts installed on the machine running the tests.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::geometry::{Color, PixelRect, Point, Rect, Size};
use smudge_core::input::{Handled, Key, Modifiers};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::text::TextScale;
use smudge_core::theme::ColorScheme;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{ScrollExt, color_panel, color_picker, scroll};

/// The color every window starts from: an orange that lets nothing
/// through, a twelfth of the way around the wheel from red, with its marker
/// off every edge of the square.
const ORANGE: Color = Color::rgb(230, 150, 60);

/// The center of `rect`.
fn center(rect: Rect) -> Point {
    Point {
        x: (rect.x0 + rect.x1) / 2.0,
        y: (rect.y0 + rect.y1) / 2.0,
    }
}

/// The projected node named `label`, failing the test when there is not
/// exactly one.
fn named(harness: &mut Harness, label: &str) -> SemanticsNode {
    let mut found: Vec<_> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.label.as_deref() == Some(label))
        .collect();
    assert_eq!(found.len(), 1, "exactly one node is named {label:?}");
    found.remove(0)
}

/// Whether the picker is open, which the hue slider being there says.
fn is_open(harness: &mut Harness) -> bool {
    harness
        .app()
        .semantics_nodes()
        .iter()
        .any(|node| node.label.as_deref() == Some("Hue"))
}

/// Presses the swatch to open the picker, and checks that it did.
fn open_picker(harness: &mut Harness) {
    let swatch = named(harness, "Brush color");
    harness.click(center(swatch.bounds));
    harness.settle();
    assert!(is_open(harness), "the press opens the picker");
}

/// A window of 260 by 400 whose root panel shows one picker bound to
/// `color` at its top left, in `theme`.
fn picker_window(color: RwSignal<Color>, scheme: ColorScheme) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(260.0, 400.0, 1.0, move || {
        panel()
            .padding(px(8.0))
            .align_items(Align::Start)
            .child(color_picker(color.clone()).accessible_label("Brush color"))
    });
    harness.app().set_color_scheme(Some(scheme));
    harness.settle();
    harness
}

/// A window in the light theme that starts from [`ORANGE`].
fn light_window() -> (Harness, RwSignal<Color>) {
    let color = RwSignal::new(ORANGE);
    let picker = color.clone();
    (picker_window(picker, ColorScheme::Light), color)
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

/// Selects all of the hex field's text.
fn select_all(harness: &mut Harness) {
    harness.press_key_with(Key::Character(String::from("a")), command());
}

/// Replaces the hex field's text with `text`.
fn retype(harness: &mut Harness, text: &str) {
    select_all(harness);
    harness.type_text(text);
    harness.frame();
}

/// The color a pixel of `color` takes, as the harness reads it.
fn rgba(color: Color) -> Option<[u8; 4]> {
    Some([color.r, color.g, color.b, color.a])
}

/// Whether `rect` covers the whole square, whose image is 200 by 200.
fn covers_the_square(rect: &PixelRect) -> bool {
    rect.width >= 200 && rect.height >= 200
}

#[test]
fn the_swatch_is_a_color_well_that_names_its_color_in_hex() {
    let (mut harness, color) = light_window();
    let swatch = named(&mut harness, "Brush color");
    assert_eq!(swatch.role, Role::ColorWell);
    assert_eq!(swatch.value.as_deref(), Some("#e6963c"));
    assert_eq!(swatch.expanded, Some(false));
    assert!(swatch.focusable);

    color.set(Color::rgba(1, 2, 3, 4));
    harness.frame();
    assert_eq!(
        named(&mut harness, "Brush color").value.as_deref(),
        Some("#01020304"),
        "a color that lets something through names its alpha"
    );
}

#[test]
fn a_press_on_the_swatch_opens_the_picker_and_the_swatch_shows_it_is_open() {
    let (mut harness, _color) = light_window();
    assert!(!is_open(&mut harness));
    open_picker(&mut harness);
    let swatch = named(&mut harness, "Brush color");
    assert_eq!(swatch.expanded, Some(true));
    for (label, role) in [
        ("Saturation and brightness", Role::Slider),
        ("Hue", Role::Slider),
        ("Alpha", Role::Slider),
        ("Hex color", Role::TextInput),
    ] {
        let node = named(&mut harness, label);
        assert_eq!(node.role, role, "{label}");
    }
    assert_eq!(
        named(&mut harness, "Hex color").value.as_deref(),
        Some("#e6963c")
    );
}

#[test]
fn a_press_on_the_swatch_again_or_outside_closes_the_picker() {
    let (mut harness, _color) = light_window();
    open_picker(&mut harness);
    let swatch = named(&mut harness, "Brush color");
    harness.click(center(swatch.bounds));
    harness.settle();
    assert!(
        !is_open(&mut harness),
        "a second press on the swatch closes it"
    );
    assert_eq!(named(&mut harness, "Brush color").expanded, Some(false));

    open_picker(&mut harness);
    assert!(
        named(&mut harness, "Saturation and brightness").focused,
        "the square holds the focus while the picker is open"
    );
    harness.click(Point { x: 250.0, y: 390.0 });
    harness.settle();
    assert!(!is_open(&mut harness), "a press outside closes it");
    assert!(
        named(&mut harness, "Brush color").focused,
        "and the focus returns to the swatch"
    );
}

#[test]
fn enter_and_space_open_the_picker_and_escape_closes_it_with_the_focus_back() {
    let (mut harness, _color) = light_window();
    harness.press_key(Key::Tab);
    harness.frame();
    assert!(named(&mut harness, "Brush color").focused);

    harness.press_key(Key::Enter);
    harness.frame();
    assert!(is_open(&mut harness), "Enter opens the picker");
    assert!(
        named(&mut harness, "Saturation and brightness").focused,
        "the square takes the focus when the picker opens"
    );
    harness.press_key(Key::Escape);
    harness.frame();
    assert!(!is_open(&mut harness), "Escape closes it");
    assert!(
        named(&mut harness, "Brush color").focused,
        "the focus returns to the swatch"
    );

    harness.press_key(Key::Space);
    harness.frame();
    assert!(is_open(&mut harness), "Space opens it again");
}

#[test]
fn keys_inside_the_picker_never_reach_the_swatch() {
    let (mut harness, _color) = light_window();
    open_picker(&mut harness);
    harness.press_key(Key::Space);
    harness.press_key(Key::Enter);
    harness.frame();
    assert!(
        is_open(&mut harness),
        "Space and Enter on the square stay in it"
    );

    let field = named(&mut harness, "Hex color");
    harness.click(center(field.bounds));
    harness.frame();
    harness.press_key(Key::Enter);
    harness.press_key(Key::Space);
    harness.frame();
    assert!(
        is_open(&mut harness),
        "Space and Enter in the hex field stay in it"
    );
}

#[test]
fn tab_walks_the_square_the_sliders_and_the_hex_field_and_wraps() {
    let (mut harness, _color) = light_window();
    open_picker(&mut harness);
    for label in [
        "Saturation and brightness",
        "Hue",
        "Alpha",
        "Hex color",
        "Saturation and brightness",
    ] {
        assert!(
            named(&mut harness, label).focused,
            "{label} holds the focus"
        );
        harness.press_key(Key::Tab);
        harness.frame();
    }
    assert!(
        named(&mut harness, "Hue").focused,
        "Tab went round inside the picker"
    );
}

#[test]
fn a_press_and_a_drag_on_the_square_write_the_color_at_that_place() {
    let (mut harness, color) = light_window();
    open_picker(&mut harness);
    let square = named(&mut harness, "Saturation and brightness");
    let at = |right: f32, down: f32| Point {
        x: square.bounds.x0 + right,
        y: square.bounds.y0 + down,
    };
    harness.click(at(2.0, 2.0));
    harness.frame();
    let corner = color.get();
    assert!(
        corner.r >= 250 && corner.g >= 250 && corner.b >= 250,
        "the top left is white: {corner:?}"
    );

    harness.button_down(at(100.0, 100.0));
    harness.move_to(at(400.0, -100.0));
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(255, 135, 0),
        "the top right is the pure hue, and a drag past the square stops at its edge"
    );
    harness.move_to(at(400.0, 400.0));
    harness.frame();
    assert_eq!(color.get(), Color::rgb(0, 0, 0), "the bottom is black");
    harness.move_to(at(-100.0, -100.0));
    harness.button_up(at(-100.0, -100.0));
    harness.frame();
    assert_eq!(color.get(), Color::WHITE, "the top left is white");
    assert!(
        is_open(&mut harness),
        "the drag stayed inside, so nothing closed"
    );
}

#[test]
fn the_arrows_move_the_marker_and_page_keys_move_it_further() {
    let (mut harness, color) = light_window();
    open_picker(&mut harness);
    assert_eq!(
        named(&mut harness, "Saturation and brightness")
            .value
            .as_deref(),
        Some("Saturation 74%, brightness 90%"),
        "the square names both of its shares"
    );
    harness.press_key(Key::ArrowUp);
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(232, 151, 61),
        "Up brightens by a hundredth"
    );
    assert_eq!(
        named(&mut harness, "Saturation and brightness")
            .value
            .as_deref(),
        Some("Saturation 74%, brightness 91%"),
        "and the value follows"
    );
    harness.press_key(Key::ArrowDown);
    harness.frame();
    assert_eq!(color.get(), ORANGE, "Down darkens by a hundredth");
    harness.press_key(Key::ArrowLeft);
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(230, 151, 62),
        "Left drains the saturation"
    );
    assert_eq!(
        named(&mut harness, "Saturation and brightness")
            .value
            .as_deref(),
        Some("Saturation 73%, brightness 90%"),
        "and the value names the other axis"
    );
    harness.press_key(Key::ArrowRight);
    harness.frame();
    assert_eq!(color.get(), ORANGE, "Right fills it");
    harness.press_key(Key::PageUp);
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(255, 166, 66),
        "Page Up brightens by a tenth"
    );
    harness.press_key(Key::PageUp);
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(255, 166, 66),
        "the marker stops at the top"
    );
    assert_eq!(
        named(&mut harness, "Hex color").value.as_deref(),
        Some("#ffa642"),
        "the field follows the marker"
    );

    harness.press_key(Key::PageDown);
    harness.frame();
    assert_eq!(color.get(), ORANGE, "Page Down darkens by a tenth");
    for _ in 0..10 {
        harness.press_key(Key::PageDown);
        harness.frame();
    }
    assert_eq!(
        color.get(),
        Color::rgb(0, 0, 0),
        "and the marker stops at the bottom"
    );
    assert_eq!(
        named(&mut harness, "Saturation and brightness")
            .value
            .as_deref(),
        Some("Saturation 74%, brightness 0%")
    );
}

#[test]
fn the_sliders_write_the_hue_and_the_alpha() {
    let (mut harness, color) = light_window();
    open_picker(&mut harness);
    let hue = named(&mut harness, "Hue");
    assert_eq!(
        hue.range.map(|range| range.value),
        Some(31.764_705_882_352_942)
    );
    // A slider's track starts one ring and one thumb radius in, and runs
    // 184 pixels here.
    let along = |node: &SemanticsNode, share: f64| Point {
        x: node.bounds.x0 + 10.0 + share as f32 * 184.0,
        y: center(node.bounds).y,
    };
    harness.click(along(&hue, 120.0 / 360.0));
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(60, 230, 60),
        "a press on the hue track turns the hue, and nothing else"
    );
    assert_eq!(
        named(&mut harness, "Hue").range.map(|range| range.value),
        Some(120.0)
    );

    harness.press_key(Key::ArrowRight);
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgb(60, 230, 63),
        "Right turns the hue one degree"
    );
    harness.press_key(Key::End);
    harness.frame();
    assert_eq!(
        named(&mut harness, "Hue").range.map(|range| range.value),
        Some(360.0),
        "the hue slider spans a whole turn"
    );
    assert_eq!(
        color.get(),
        Color::rgb(230, 60, 60),
        "a whole turn is red again, with the white the orange keeps"
    );

    let alpha = named(&mut harness, "Alpha");
    assert_eq!(alpha.range.map(|range| range.value), Some(1.0));
    harness.click(along(&alpha, 0.25));
    harness.frame();
    let quarter = color.get();
    assert_eq!(
        (quarter.r, quarter.g, quarter.b),
        (230, 60, 60),
        "the alpha slider leaves the color alone"
    );
    assert_eq!(quarter.a, 64, "a quarter of the way is a quarter opaque");
    assert_eq!(
        named(&mut harness, "Alpha").range.map(|range| range.value),
        Some(0.25)
    );
    assert_eq!(
        named(&mut harness, "Hex color").value.as_deref(),
        Some("#e63c3c40"),
        "the hex names the alpha once it lets something through"
    );
    harness.press_key(Key::Home);
    harness.frame();
    assert_eq!(
        color.get(),
        Color::rgba(230, 60, 60, 0),
        "Home is transparent"
    );
    harness.press_key(Key::End);
    harness.frame();
    assert_eq!(color.get(), Color::rgb(230, 60, 60), "End is opaque");
}

#[test]
fn the_hex_field_writes_the_color_it_reads() {
    let (mut harness, color) = light_window();
    open_picker(&mut harness);
    let field = named(&mut harness, "Hex color");
    harness.click(center(field.bounds));
    harness.frame();

    retype(&mut harness, "#00ff80");
    assert_eq!(color.get(), Color::rgb(0, 255, 128));
    assert_eq!(
        named(&mut harness, "Hue").range.map(|range| range.value),
        Some(150.117_647_058_823_54),
        "the hue slider follows"
    );

    retype(&mut harness, "#10203040");
    assert_eq!(color.get(), Color::rgba(16, 32, 48, 64));
    assert_eq!(
        named(&mut harness, "Alpha").range.map(|range| range.value),
        Some(64.0 / 255.0),
        "the alpha slider follows"
    );

    retype(&mut harness, "ff00ff");
    assert_eq!(color.get(), Color::rgb(255, 0, 255), "the # is optional");

    let hue = named(&mut harness, "Hue");
    harness.click(center(hue.bounds));
    harness.frame();
    assert!(
        named(&mut harness, "Hex color")
            .value
            .as_deref()
            .is_some_and(|text| text.starts_with('#') && text.len() == 7),
        "the slider wrote the color, and the field shows it"
    );
}

#[test]
fn a_hex_that_is_no_color_shows_the_invalid_state_and_leaves_the_color() {
    let (mut harness, color) = light_window();
    open_picker(&mut harness);
    let field = named(&mut harness, "Hex color");
    let border = (field.bounds.x0 as u32, center(field.bounds).y as u32);
    assert_eq!(
        harness.pixel(border.0, border.1),
        rgba(Theme::light().color(ColorToken::BORDER))
    );
    harness.click(center(field.bounds));
    harness.frame();

    retype(&mut harness, "#zz0000");
    assert_eq!(color.get(), ORANGE, "text that is no color writes nothing");
    assert!(named(&mut harness, "Hex color").invalid);
    assert_eq!(
        harness.pixel(border.0, border.1),
        rgba(Theme::light().color(ColorToken::ERROR)),
        "the border shows the invalid state"
    );

    retype(&mut harness, "#ff00");
    assert!(
        named(&mut harness, "Hex color").invalid,
        "a color needs six or eight digits"
    );
    assert_eq!(color.get(), ORANGE);

    retype(&mut harness, "#00ff00");
    assert!(!named(&mut harness, "Hex color").invalid, "a color ends it");
    assert_eq!(color.get(), Color::rgb(0, 255, 0));

    select_all(&mut harness);
    harness.press_key(Key::Backspace);
    harness.frame();
    assert_eq!(
        named(&mut harness, "Hex color").value.as_deref(),
        Some(""),
        "the field is empty"
    );
    assert!(
        named(&mut harness, "Hex color").invalid,
        "no text is no color either"
    );
    assert_eq!(color.get(), Color::rgb(0, 255, 0), "and writes nothing");
}

#[test]
fn a_write_from_outside_moves_every_part_of_the_picker() {
    let (mut harness, color) = light_window();
    open_picker(&mut harness);
    color.set(Color::rgb(0, 0, 255));
    harness.frame();
    assert_eq!(
        named(&mut harness, "Hue").range.map(|range| range.value),
        Some(240.0)
    );
    assert_eq!(
        named(&mut harness, "Alpha").range.map(|range| range.value),
        Some(1.0)
    );
    assert_eq!(
        named(&mut harness, "Hex color").value.as_deref(),
        Some("#0000ff")
    );
    let square = named(&mut harness, "Saturation and brightness");
    // Clear of the marker, which sits in the pure corner of this color.
    let tint = harness.pixel(square.bounds.x1 as u32 - 20, square.bounds.y0 as u32 + 2);
    assert!(
        tint.is_some_and(|[r, g, b, _]| r <= 40 && g <= 40 && b >= 250),
        "the square is blue now: {tint:?}"
    );
    assert_eq!(
        harness.pixel(24, 24),
        rgba(Color::rgb(0, 0, 255)),
        "and so is the swatch"
    );

    // Pure blue is already the square's saturated corner, so step down.
    harness.press_key(Key::ArrowDown);
    harness.frame();
    assert_ne!(
        color.get(),
        Color::rgb(0, 0, 255),
        "the picker still writes after following"
    );
}

#[test]
fn the_square_fills_again_only_when_the_hue_changes() {
    let (mut harness, _color) = light_window();
    open_picker(&mut harness);
    harness.press_key(Key::ArrowUp);
    harness.frame();

    harness.press_key(Key::ArrowUp);
    let report = harness.frame();
    assert!(
        !report.damage.iter().any(covers_the_square),
        "a marker move leaves the square alone: {:?}",
        report.damage
    );

    // Two tabs reach the alpha slider, which steps down from its top.
    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    harness.settle();
    harness.press_key(Key::ArrowLeft);
    let report = harness.frame();
    assert!(
        !report.damage.is_empty(),
        "the alpha move repainted something"
    );
    assert!(
        !report.damage.iter().any(covers_the_square),
        "an alpha move leaves the square alone: {:?}",
        report.damage
    );

    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    harness.press_key(Key::ArrowRight);
    let report = harness.frame();
    assert_eq!(
        report
            .damage
            .iter()
            .filter(|rect| covers_the_square(rect))
            .count(),
        1,
        "a hue move fills the square once: {:?}",
        report.damage
    );
}

#[test]
fn a_marker_move_repaints_within_the_picker_and_the_swatch() {
    let (mut harness, _color) = light_window();
    open_picker(&mut harness);
    harness.press_key(Key::ArrowUp);
    harness.frame();
    let budget = 234.0 * 330.0;

    harness.press_key(Key::ArrowUp);
    let report = harness.frame();
    let pixels = harness.app().stats().damage_pixels as f32;
    assert!(
        pixels <= budget,
        "{pixels} damage pixels stayed within the picker's {budget}"
    );
    // The picker sits at 10, 42 and the swatch at 8, 8.
    for rect in &report.damage {
        let (left, top) = (rect.x as f32, rect.y as f32);
        let (right, bottom) = (left + rect.width as f32, top + rect.height as f32);
        assert!(
            left >= 7.0 && right <= 241.0 && top >= 7.0 && bottom <= 371.0,
            "damage stayed on the picker and the swatch: {rect:?}"
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn the_open_picker_in_the_light_theme() {
    let color = RwSignal::new(Color::rgba(230, 150, 60, 128));
    let picker = color.clone();
    let mut harness = picker_window(picker, ColorScheme::Light);
    open_picker(&mut harness);
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn the_open_picker_in_the_dark_theme() {
    let color = RwSignal::new(Color::rgba(230, 150, 60, 128));
    let picker = color.clone();
    let mut harness = picker_window(picker, ColorScheme::Dark);
    open_picker(&mut harness);
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn the_color_pickers_gradient_axes_stay_physical_in_rtl() {
    let (mut harness, _) = light_window();
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.settle();
    open_picker(&mut harness);
    for (name, fraction, expected, stepped) in [
        ("Hue", 1.0 / 3.0, 120.0, 121.0),
        ("Alpha", 0.25, 0.25, 0.26),
    ] {
        let node = named(&mut harness, name);
        harness.click(Point {
            x: node.bounds.x0 + 10.0 + fraction * 184.0,
            y: center(node.bounds).y,
        });
        harness.settle();
        assert_eq!(
            named(&mut harness, name).range.map(|value| value.value),
            Some(expected)
        );
        harness.press_key(Key::ArrowRight);
        harness.settle();
        assert_eq!(
            named(&mut harness, name).range.map(|value| value.value),
            Some(stepped)
        );
    }
}

#[test]
fn an_app_can_theme_the_swatch_popup_and_each_picker_part() {
    let (mut harness, _) = light_window();
    let sheet = Stylesheet::parse(
        "picker.css",
        "
        color-picker { border-color: #901122; }
        color-swatch { border-color: #902233; }
        color-popup { background: #903344; }
        color-square { background: #904455; border-color: #905566; }
        color-gradient { border-radius: 36px; }
        color-marker { background: #906677; }
        slider.hue { border-color: #907788; }
        slider.alpha { border-color: #908899; }
        text-input.hex { border-color: #9099aa; }
        color-popup slider-track { border: 1px solid #90aabb; }
    ",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
    let swatch = named(&mut harness, "Brush color").bounds;
    let y = center(swatch).y as u32;
    assert_eq!(
        harness.pixel(swatch.x0 as u32, y),
        Some([0x90, 0x11, 0x22, 255])
    );
    assert_eq!(
        harness.pixel(swatch.x0 as u32 + 2, y),
        Some([0x90, 0x22, 0x33, 255])
    );
    open_picker(&mut harness);
    let square = named(&mut harness, "Saturation and brightness").bounds;
    harness.click(center(square));
    harness.settle();
    let x = square.x0 as u32;
    let y = center(square).y as u32;
    assert_eq!(harness.pixel(x - 5, y), Some([0x90, 0x33, 0x44, 255]));
    assert_eq!(
        harness.pixel(x + 4, square.y0 as u32 + 4),
        Some([0x90, 0x44, 0x55, 255])
    );
    assert_eq!(harness.pixel(x, y), Some([0x90, 0x55, 0x66, 255]));
    assert_eq!(
        harness.pixel(center(square).x as u32, y),
        Some([0x90, 0x66, 0x77, 255])
    );
    for (part, color) in [
        ("Hue", [0x90, 0x77, 0x88, 255]),
        ("Alpha", [0x90, 0x88, 0x99, 255]),
        ("Hex color", [0x90, 0x99, 0xaa, 255]),
    ] {
        let bounds = named(&mut harness, part).bounds;
        assert_eq!(
            harness.pixel(bounds.x0 as u32, center(bounds).y as u32),
            Some(color),
            "{part}"
        );
        if part != "Hex color" {
            assert_eq!(
                harness.pixel(center(bounds).x as u32, center(bounds).y as u32 - 2),
                Some([0x90, 0xaa, 0xbb, 255]),
                "{part} track"
            );
        }
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn picking_and_dragging_follow_the_gradient_when_the_sheet_moves_its_edges() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let color = RwSignal::new(Color::rgb(255, 0, 0));
        let mut harness = picker_window(color.clone(), ColorScheme::Light);
        harness.app().set_writing_direction(direction);
        harness.settle();
        open_picker(&mut harness);
        let sheet = Stylesheet::parse(
            "square.css",
            "
            color-square {
                width: 192px;
                height: 168px;
                border-width: 8px 18px 10px 12px;
                padding: 3px 6px 7px 4px;
            }
            color-marker { background: #00ff33; }
        ",
        );
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        harness.app().add_stylesheet(sheet);
        harness.frame();
        let square = named(&mut harness, "Saturation and brightness").bounds;
        assert_eq!((square.width(), square.height()), (192.0, 168.0));
        let at = |across: f32, down: f32| Point {
            x: square.x0 + 16.0 + 152.0 * across,
            y: square.y0 + 11.0 + 140.0 * down,
        };
        for (point, expected, value) in [
            (
                at(0.25, 0.60),
                Color::rgb(102, 77, 77),
                "Saturation 25%, brightness 40%",
            ),
            (
                at(0.75, 0.25),
                Color::rgb(191, 48, 48),
                "Saturation 75%, brightness 75%",
            ),
        ] {
            let x = point.x as u32;
            let y = point.y as u32;
            let [r, g, b, _] = harness.pixel(x, y).expect("a visible gradient");
            assert!(
                r.abs_diff(expected.r) <= 3
                    && g.abs_diff(expected.g) <= 3
                    && b.abs_diff(expected.b) <= 3,
                "{direction:?} at {point:?}: {r}, {g}, {b}"
            );
            if point == at(0.25, 0.60) {
                harness.button_down(point);
            } else {
                harness.move_to(point);
            }
            harness.frame();
            assert_eq!(color.get(), expected, "{direction:?} at {point:?}");
            assert_eq!(
                named(&mut harness, "Saturation and brightness")
                    .value
                    .as_deref(),
                Some(value)
            );
            assert_eq!(
                harness.pixel(x, y),
                Some([0, 255, 51, 255]),
                "the marker follows the pointer"
            );
            harness.assert_matches_full_repaint();
        }
        harness.move_to(at(3.0, -1.0));
        harness.frame();
        assert_eq!(color.get(), Color::rgb(255, 0, 0), "clamp to the top right");
        harness.button_up(at(3.0, -1.0));
        harness.settle();
    }
}

#[test]
fn an_inset_gradient_keeps_the_marker_and_captured_pointer_on_the_painted_color() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        TextSystem::bundled_only().install();
        let color = RwSignal::new(Color::rgb(255, 0, 0));
        let brush = color.clone();
        let offset = RwSignal::new(40.0);
        let mut harness = Harness::new(400.0, 480.0, 1.0, move || {
            panel().padding(px(12.0)).child(
                scroll(
                    panel()
                        .height(px(700.0))
                        .padding(px(60.0))
                        .align_items(Align::Start)
                        .child(color_picker(brush).accessible_label("Brush color")),
                )
                .offset(offset)
                .height(px(420.0)),
            )
        });
        harness.app().set_writing_direction(direction);
        harness.app().set_color_scheme(Some(ColorScheme::Light));
        let apply = |harness: &mut Harness, css: &str| {
            let sheet = Stylesheet::parse("gradient.css", css);
            assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
            harness.app().add_stylesheet(sheet);
        };
        apply(
            &mut harness,
            "
            color-gradient { border-left-width: 40px; }
            color-marker { background: #00ff33; }
        ",
        );
        harness.settle();
        let swatch = named(&mut harness, "Brush color").bounds;
        assert_eq!(swatch.y0, 32.0, "the host scrolled by 40 pixels");
        harness.click(center(swatch));
        harness.frame();
        let square = named(&mut harness, "Saturation and brightness").bounds;
        let point = |x: f32, y: f32| Point {
            x: square.x0 + 2.0 + x,
            y: square.y0 + 2.0 + y,
        };
        let start = point(80.0, 120.0);
        let pixel = |harness: &Harness, at: Point| harness.pixel(at.x as u32, at.y as u32);
        let [r, g, b, _] = pixel(&harness, start).expect("the gradient has painted");
        assert!(
            r.abs_diff(102) <= 3 && g.abs_diff(77) <= 3 && b.abs_diff(77) <= 3,
            "{direction:?}: {r}, {g}, {b}"
        );
        harness.button_down(start);
        harness.frame();
        assert_eq!(
            named(&mut harness, "Saturation and brightness")
                .value
                .as_deref(),
            Some("Saturation 25%, brightness 40%")
        );
        assert_eq!(color.get(), Color::rgb(102, 77, 77));
        assert_eq!(pixel(&harness, start), Some([0, 255, 51, 255]));
        apply(
            &mut harness,
            "color-gradient { padding: 4px 12px 36px 4px; }",
        );
        harness.frame();
        assert_eq!(
            named(&mut harness, "Saturation and brightness").bounds,
            square
        );
        assert_eq!(pixel(&harness, point(80.0, 100.0)), Some([0, 255, 51, 255]));
        assert_ne!(pixel(&harness, start), Some([0, 255, 51, 255]));
        let drag = point(152.0, 44.0);
        harness.move_to(drag);
        harness.frame();
        assert_eq!(color.get(), Color::rgb(191, 48, 48));
        assert_eq!(pixel(&harness, drag), Some([0, 255, 51, 255]));
        harness.assert_matches_full_repaint();
        let beyond = point(-30.0, -40.0);
        harness.move_to(beyond);
        harness.button_up(beyond);
        harness.frame();
        assert_eq!(color.get(), Color::WHITE);
        apply(
            &mut harness,
            "color-gradient { border-left-width: 200px; padding: 0; }",
        );
        harness.frame();
        harness.click(center(square));
        harness.frame();
        assert_eq!(
            color.get(),
            Color::WHITE,
            "an empty gradient cannot pick a color"
        );
        assert!(!harness.frame().layout_ran);
    }
}

#[test]
fn marker_constraints_keep_the_contrast_rings_centered_on_the_picked_color() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let color = RwSignal::new(Color::rgb(255, 0, 0));
        let mut harness = picker_window(color.clone(), ColorScheme::Light);
        harness.app().set_writing_direction(direction);
        harness.app().add_stylesheet(Stylesheet::parse(
            "marker.css",
            "color-marker { background: #00ff33; }",
        ));
        harness.settle();
        open_picker(&mut harness);
        let square = named(&mut harness, "Saturation and brightness").bounds;
        let at = Point {
            x: square.x0 + 52.0,
            y: square.y0 + 122.0,
        };
        harness.button_down(center(square));
        harness.move_to(at);
        harness.button_up(at);
        harness.settle();
        assert_eq!(color.get(), Color::rgb(102, 77, 77));
        let x = at.x as u32;
        let y = at.y as u32;
        assert_eq!(harness.pixel(x, y), Some([0, 255, 51, 255]));
        for rule in [
            "color-marker { min-width: 34px; min-height: 34px; }",
            "color-marker { min-width: 0; min-height: 0; max-width: 8px; max-height: 8px; }",
            "color-marker { padding: 0 5px 0 0; max-width: none; max-height: none; }",
        ] {
            let sheet = Stylesheet::parse("constraints.css", rule);
            assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
            harness.app().add_stylesheet(sheet);
            harness.frame();
            for horizontal in [true, false] {
                let sample = |d: i32| {
                    if horizontal {
                        harness.pixel(x.checked_add_signed(d).expect("in the square"), y)
                    } else {
                        harness.pixel(x, y.checked_add_signed(d).expect("in the square"))
                    }
                };
                let center = (-30..=30)
                    .filter(|d| sample(*d) == Some([0, 255, 51, 255]))
                    .collect::<Vec<_>>();
                assert_eq!(center, [-3, -2, -1, 0, 1, 2], "{rule}");
                for d in [-7, 6] {
                    assert!(sample(d).is_some_and(|[r, g, b, _]| r.max(g).max(b) < 10));
                }
                for d in [-5, 4] {
                    assert_eq!(sample(d), rgba(Color::WHITE));
                }
            }
            harness.assert_matches_full_repaint();
        }
    }
}

#[test]
fn hue_selections_follow_the_inner_track_paint() {
    check_gradient("Hue", 48.0, 120.0, 96.0, 240.0);
}

#[test]
fn alpha_selections_follow_the_inner_track_paint() {
    check_gradient("Alpha", 36.0, 0.25, 108.0, 0.75);
}

/// On a red swatch the alpha gradient's red minus green gives its opacity
/// on either gray checker. The hue gradient goes through green and blue.
fn check_gradient(name: &str, start: f32, first: f64, end: f32, last: f64) {
    let apply = |harness: &mut Harness, css: &str| {
        let sheet = Stylesheet::parse("tracks.css", css);
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        harness.app().add_stylesheet(sheet);
    };
    let paint = |harness: &Harness, at: Point, expected: f64| {
        let rgb = harness.pixel(at.x as u32, at.y as u32).expect("track");
        let [r, g, b, _] = rgb;
        let matches = if name == "Alpha" {
            r.saturating_sub(g)
                .abs_diff((expected * 255.0).round() as u8)
                <= 3
                && b == g
        } else if expected == 120.0 {
            r <= 10 && g >= 250 && b <= 10
        } else {
            r <= 10 && g <= 10 && b >= 250
        };
        assert!(
            matches,
            "{name} at {at:?} paints {rgb:?}, expected {expected}"
        );
    };
    let selected = |harness: &mut Harness, at: Point, expected| {
        assert_eq!(named(harness, name).range.map(|r| r.value), Some(expected));
        let thumb = Some([1, 2, 3, 255]);
        let x = at.x as u32;
        let y = at.y as u32;
        assert_eq!(harness.pixel(x - 8, y), thumb);
        assert_eq!(harness.pixel(x + 7, y), thumb);
        assert_eq!(harness.pixel(x, y - 8), thumb);
        assert_eq!(harness.pixel(x, y + 7), thumb);
    };
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let color = RwSignal::new(Color::rgb(255, 0, 0));
        let mut harness = picker_window(color, ColorScheme::Light);
        harness.app().set_writing_direction(direction);
        apply(
            &mut harness,
            "
            color-popup slider-track { padding-left: 40px; }
            color-popup slider-thumb { border-width: 0; background: #010203; border-radius: 0; }
        ",
        );
        harness.settle();
        let swatch = named(&mut harness, "Brush color").bounds;
        harness.click(center(swatch));
        harness.frame();
        let bounds = named(&mut harness, name).bounds;
        let point = |x, y| Point {
            x: bounds.x0 + x,
            y: bounds.y0 + y,
        };
        let down = point(50.0 + start, 12.0);
        paint(&harness, down, first);
        harness.button_down(down);
        harness.frame();
        selected(&mut harness, down, first);
        apply(
            &mut harness,
            "
            color-popup slider { border-width: 2px 4px 2px 6px; padding: 0 2px 0 4px; }
            color-popup slider-track {
                height: 8px;
                margin: 0 6px 0 2px;
                border-width: 1px 4px 1px 2px;
                border-color: #aabbcc;
                padding: 1px 4px 1px 10px;
            }
        ",
        );
        harness.frame();
        selected(&mut harness, point(32.0 + start, 12.0), first);
        let drag = point(32.0 + end, 12.0);
        paint(&harness, drag, last);
        harness.move_to(drag);
        harness.frame();
        selected(&mut harness, drag, last);
        harness.assert_matches_full_repaint();
        let beyond = point(-30.0, 12.0);
        harness.move_to(beyond);
        harness.button_up(beyond);
        harness.frame();
        selected(&mut harness, point(32.0, 12.0), 0.0);
        harness.press_key(Key::End);
        harness.frame();
        let max = if name == "Hue" { 360.0 } else { 1.0 };
        selected(&mut harness, point(176.0, 12.0), max);
        for collapse in [
            "color-popup slider-track { padding-left: 300px; }",
            "color-popup slider-track { padding: 0; border-width: 0; width: 0; }",
        ] {
            apply(&mut harness, collapse);
            harness.frame();
            harness.click(center(bounds));
            harness.frame();
            assert_eq!(named(&mut harness, name).range.map(|r| r.value), Some(max));
        }
        apply(
            &mut harness,
            "color-popup slider-track { width: 120px; margin: 0; }",
        );
        harness.frame();
        let left = if direction == WritingDirection::LeftToRight {
            18.0
        } else {
            70.0
        };
        let again = point(left + start, 12.0);
        harness.click(again);
        harness.frame();
        selected(&mut harness, again, if name == "Hue" { 144.0 } else { 0.3 });
        assert!(!harness.frame().layout_ran);
    }
}

/// Returns the colors a flush finds written to `color` from here on, and
/// the effect that collects them.
fn watch(color: &RwSignal<Color>) -> (Rc<RefCell<Vec<Color>>>, RenderEffect) {
    let writes = Rc::new(RefCell::new(Vec::new()));
    let (seen, watched) = (Rc::clone(&writes), color.clone());
    let effect = RenderEffect::new(move || seen.borrow_mut().push(watched.get()));
    writes.borrow_mut().clear();
    (writes, effect)
}

/// A window showing a picker built with `built`, whose signal the app sets
/// to each of `later` between building the picker and mounting it.
fn late_window(
    built: Color,
    later: &'static [Color],
) -> (
    Harness,
    RwSignal<Color>,
    Rc<RefCell<Vec<Color>>>,
    RenderEffect,
) {
    TextSystem::bundled_only().install();
    let color = RwSignal::new(built);
    let (bound, observed) = (color.clone(), Rc::new(RefCell::new(None)));
    let slot = Rc::clone(&observed);
    let harness = Harness::new(260.0, 400.0, 1.0, move || {
        let picker = color_picker(bound.clone()).accessible_label("Brush color");
        for next in later {
            bound.set(*next);
        }
        *slot.borrow_mut() = Some(watch(&bound));
        panel()
            .padding(px(8.0))
            .align_items(Align::Start)
            .child(picker)
    });
    let (writes, effect) = observed.borrow_mut().take().expect("the window was built");
    (harness, color, writes, effect)
}

/// Checks that the swatch and every part of the open picker read `color`.
fn assert_parts(harness: &mut Harness, color: Color, hex: &str, hue: f64, shares: &str) {
    let value = |harness: &mut Harness, label: &str| named(harness, label).value;
    let number = |harness: &mut Harness, label: &str| {
        named(harness, label)
            .range
            .expect("a slider has a range")
            .value
    };
    assert_eq!(value(harness, "Brush color").as_deref(), Some(hex));
    assert_eq!(value(harness, "Hex color").as_deref(), Some(hex));
    assert_eq!(number(harness, "Hue"), hue);
    assert_eq!(number(harness, "Alpha"), f64::from(color.a) / 255.0);
    assert_eq!(
        value(harness, "Saturation and brightness").as_deref(),
        Some(shares)
    );
}

#[test]
fn a_color_set_before_the_picker_mounts_is_the_one_it_shows() {
    const RED: Color = Color::rgb(255, 0, 0);
    const BLUE: Color = Color::rgb(0, 0, 255);
    const CLEAR_GREEN: Color = Color::rgba(0, 255, 0, 51);
    const GRAY: Color = Color::rgb(51, 51, 51);

    let full = "Saturation 100%, brightness 100%";
    let cases: [(&'static [Color], &str, f64, &str); 3] = [
        (&[BLUE], "#0000ff", 240.0, full),
        (&[BLUE, CLEAR_GREEN], "#00ff0033", 120.0, full),
        (
            &[CLEAR_GREEN, GRAY],
            "#333333",
            0.0,
            "Saturation 0%, brightness 20%",
        ),
    ];
    for (later, hex, hue, shares) in cases {
        let last = *later.last().expect("a later color");
        let (mut harness, color, writes, _effect) = late_window(RED, later);
        harness.frame();
        assert_eq!(color.get(), last);
        let swatch = center(named(&mut harness, "Brush color").bounds);
        if last.is_opaque() {
            assert_eq!(
                harness.pixel(swatch.x as u32, swatch.y as u32),
                rgba(last),
                "the first frame paints the live color"
            );
        }
        harness.settle();
        open_picker(&mut harness);
        assert_parts(&mut harness, last, hex, hue, shares);
        assert!(writes.borrow().is_empty(), "wrote {:?}", writes.borrow());
    }
}

#[test]
fn a_late_color_an_outside_write_and_an_edit_each_settle_once() {
    let (mut harness, color, writes, _effect) =
        late_window(Color::rgb(255, 0, 0), const { &[Color::rgb(0, 0, 255)] });
    harness.settle();
    open_picker(&mut harness);
    writes.borrow_mut().clear();

    let outside = Color::rgba(200, 100, 50, 128);
    color.set(outside);
    harness.settle();
    assert_parts(
        &mut harness,
        outside,
        "#c8643280",
        20.0,
        "Saturation 75%, brightness 78%",
    );
    assert_eq!(*writes.borrow(), [outside]);

    let field = named(&mut harness, "Hex color");
    harness.click(center(field.bounds));
    select_all(&mut harness);
    harness.type_text("#808080");
    harness.settle();
    let gray = Color::rgb(128, 128, 128);
    assert_eq!(color.get(), gray);
    assert_eq!(*writes.borrow(), [outside, gray]);

    retype(&mut harness, "nothing");
    harness.settle();
    assert_eq!(color.get(), gray, "text that is no color writes nothing");
    harness.press_key(Key::Escape);
    harness.settle();
    assert!(!is_open(&mut harness));
    open_picker(&mut harness);
    assert_eq!(color.get(), gray);
    assert_eq!(*writes.borrow(), [outside, gray]);
}

#[test]
fn the_hex_field_grows_with_the_text_the_person_wants() {
    let (mut harness, _) = light_window();
    open_picker(&mut harness);
    for (times, height) in [(2.0, 56.0), (0.5, 28.0), (1.0, 28.0)] {
        let scale = TextScale::sampled(TextScale::SAMPLED.map(|size| times * size));
        harness.app().set_text_scale(scale);
        harness.settle();
        let field = named(&mut harness, "Hex color").bounds;
        assert_eq!(field.height(), height, "{times}");
    }
}

#[test]
fn a_panel_shows_the_controls_in_place_and_leaves_enter_to_what_is_around() {
    TextSystem::bundled_only().install();
    let color = RwSignal::new(ORANGE);
    let entered = RwSignal::new(0);
    let (bound, enter) = (color.clone(), entered.clone());
    let mut harness = Harness::new(260.0, 400.0, 1.0, move || {
        panel()
            .align_items(Align::Start)
            .autofocus_first()
            .on_unhandled_key(move |event| {
                if event.key == Key::Enter {
                    enter.update(|count| *count += 1);
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(color_panel(bound).accessible_label("Accent"))
    });
    harness.settle();
    assert_eq!(named(&mut harness, "Accent").role, Role::Group);

    harness.press_key(Key::PageDown);
    harness.settle();
    let darker = color.get();
    assert!(darker.r < ORANGE.r, "the square has the focus: {darker:?}");

    for _ in 0..3 {
        harness.press_key(Key::Tab);
    }
    retype(&mut harness, "#0a141e");
    assert_eq!(color.get(), Color::rgb(10, 20, 30));
    harness.press_key(Key::Enter);
    assert_eq!(entered.get(), 1);

    color.set(Color::rgb(0, 0, 255));
    harness.settle();
    let hue = named(&mut harness, "Hue").range.expect("a slider");
    assert_eq!(hue.value, 240.0, "a write from outside moves it");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_typed_color_is_there_for_enter_and_for_the_next_control_without_a_frame() {
    TextSystem::bundled_only().install();
    let color = RwSignal::new(ORANGE);
    let read = RwSignal::new(Vec::new());
    let (bound, enter, seen) = (color.clone(), color.clone(), read.clone());
    let mut harness = Harness::new(260.0, 400.0, 1.0, move || {
        let left = enter.clone();
        let noted = seen.clone();
        panel()
            .align_items(Align::Start)
            .autofocus_first()
            .on_unhandled_key(move |event| {
                if event.key == Key::Enter {
                    seen.update(|seen| seen.push(enter.get()));
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(color_panel(bound).accessible_label("Accent"))
            .child(
                panel()
                    .size(Size::new(40.0, 20.0))
                    .role(Role::Button)
                    .accessible_label("OK")
                    .focusable()
                    .on_press(move || noted.update(|seen| seen.push(left.get()))),
            )
    });
    harness.settle();
    for _ in 0..3 {
        harness.press_key(Key::Tab);
    }
    harness.settle();

    select_all(&mut harness);
    harness.type_text("#0a141e");
    harness.press_key(Key::Enter);
    let first = Color::rgb(10, 20, 30);
    assert_eq!(read.get(), [first], "Enter reads it");

    select_all(&mut harness);
    harness.type_text("#1e140a");
    let ok = center(named(&mut harness, "OK").bounds);
    harness.click(ok);
    let second = Color::rgb(30, 20, 10);
    assert_eq!(read.get(), [first, second], "leaving the field writes it");

    let hex = center(named(&mut harness, "Hex color").bounds);
    harness.click(hex);
    harness.settle();
    color.set(ORANGE);
    harness.press_key(Key::Enter);
    harness.settle();
    assert_eq!(color.get(), ORANGE, "text that is not new writes nothing");
    assert_eq!(
        named(&mut harness, "Hex color").value.as_deref(),
        Some("#e6963c")
    );
}
