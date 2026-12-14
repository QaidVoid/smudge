//! Appearance across state changes in controls that contain text.

use smudge_core::element::Placement;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{
    ButtonExt, ContextMenuExt, FieldExt, ToastKind, Toasts, button, column, field, menu_check_item,
    tabs, toast_host,
};

fn style(harness: &mut Harness, css: &str) {
    let sheet = Stylesheet::parse("app.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
}

fn word(harness: &mut Harness, text: &str) -> Rect {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(text))
        .unwrap_or_else(|| panic!("missing label: {text}"))
        .bounds
}

fn assert_ink(harness: &mut Harness, text: &str, color: Color) {
    let bounds = word(harness, text);
    assert_color(harness, text, bounds, color);
}

fn assert_color(harness: &Harness, text: &str, bounds: Rect, color: Color) {
    let ink = Some([color.r, color.g, color.b, color.a]);
    assert!(
        (bounds.y0 as u32..bounds.y1 as u32)
            .any(|y| { (bounds.x0 as u32..bounds.x1 as u32).any(|x| harness.pixel(x, y) == ink) }),
        "{text} should contain {color:?} at {bounds:?}"
    );
}

#[test]
fn a_primary_buttons_menu_keeps_its_own_text_and_check_ink() {
    TextSystem::bundled_only().install();
    let mut h = Harness::new(300.0, 160.0, 1.0, || {
        button("Save")
            .primary()
            .context_menu(|| vec![menu_check_item("Wrap", RwSignal::new(true))])
    });
    h.frame();
    let position = Point { x: 80.0, y: 30.0 };
    h.event(InputEvent::PointerDown {
        position,
        button: PointerButton::Secondary,
    });
    h.event(InputEvent::PointerUp {
        position,
        button: PointerButton::Secondary,
    });
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
    ] {
        h.app().set_color_scheme(Some(scheme));
        h.settle();
        assert_ink(&mut h, "Save", theme.color(ColorToken::ACCENT_TEXT));
        let ink = theme.color(ColorToken::TEXT);
        assert_ink(&mut h, "Wrap", ink);
        let item = h
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::MenuItemCheckBox)
            .expect("the checked menu item opened")
            .bounds;
        let check = Rect {
            x1: word(&mut h, "Wrap").x0,
            ..item
        };
        assert_color(&h, "check mark", check, ink);
        h.assert_matches_full_repaint();
    }
}

#[test]
fn the_primary_caption_does_not_tint_a_label_only_popup() {
    TextSystem::bundled_only().install();
    let inherited = Color::rgb(96, 32, 16);
    let mut h = Harness::new(300.0, 160.0, 1.0, move || {
        column().text_color(inherited).child(button("Plain")).child(
            button("Save")
                .child(label("Queue").class("caption"))
                .primary()
                .child(label("Note"))
                .overlay(RwSignal::new(true), Placement::Below, || label("Popup")),
        )
    });
    h.settle();
    let accent = Theme::light().color(ColorToken::ACCENT_TEXT);
    assert_ink(&mut h, "Save", accent);
    assert_ink(&mut h, "Queue", accent);
    assert_ink(&mut h, "Note", inherited);
    assert_ink(&mut h, "Plain", inherited);
    assert_ink(&mut h, "Popup", inherited);
    style(&mut h, "button.primary > label.caption { color: #0496be; }");
    let custom = Color::rgb(4, 150, 190);
    assert_ink(&mut h, "Save", custom);
    assert_ink(&mut h, "Queue", custom);
    assert_ink(&mut h, "Note", inherited);
    assert_ink(&mut h, "Popup", inherited);
    h.assert_matches_full_repaint();
}

#[test]
fn a_primary_buttons_hover_border_survives_its_pressed_background() {
    TextSystem::bundled_only().install();
    let mut h = Harness::new(200.0, 80.0, 1.0, || {
        button("Save")
            .primary()
            .hover(|p| p.border_color(Color::BLACK))
    });
    h.frame();
    assert_ink(
        &mut h,
        "Save",
        Theme::light().color(ColorToken::ACCENT_TEXT),
    );
    style(
        &mut h,
        "button.primary:active { background-color: #123456; }",
    );
    let position = Point { x: 40.0, y: 28.0 };
    h.move_to(position);
    h.frame();
    let hover = Theme::light().color(ColorToken::ACCENT_HOVER);
    assert_eq!(h.pixel(30, 5), Some([hover.r, hover.g, hover.b, 255]));
    h.event(InputEvent::PointerDown {
        position,
        button: PointerButton::Primary,
    });
    let frame = h.frame();
    assert!(!frame.layout_ran);
    assert_eq!(h.pixel(30, 5), Some([0x12, 0x34, 0x56, 255]));
    assert_eq!(h.pixel(30, 1), Some([0, 0, 0, 255]));
    h.assert_matches_full_repaint();
}

#[test]
fn the_selected_tabs_label_changes_color_without_a_rebuild() {
    TextSystem::bundled_only().install();
    let selected = RwSignal::new(0);
    let current = selected.clone();
    let mut h = Harness::new(300.0, 120.0, 1.0, move || {
        tabs(current).tab("Moon", panel).tab("Mars", panel)
    });
    h.frame();
    let theme = Theme::light();
    assert_ink(&mut h, "Moon", theme.color(ColorToken::TEXT));
    assert_ink(&mut h, "Mars", theme.color(ColorToken::TEXT_MUTED));
    style(&mut h, "tab:selected label { color: #0496be; }");
    let bright = Color::rgb(4, 150, 190);
    assert_ink(&mut h, "Moon", bright);
    selected.set(1);
    h.frame();
    assert_ink(&mut h, "Mars", bright);
    assert_ink(&mut h, "Moon", theme.color(ColorToken::TEXT_MUTED));
    h.assert_matches_full_repaint();
}

#[test]
fn an_outer_error_does_not_turn_an_inner_hint_red() {
    TextSystem::bundled_only().install();
    let reason = RwSignal::new(String::new());
    let read = reason.clone();
    let mut h = Harness::new(300.0, 220.0, 1.0, move || {
        let inner = field("Inner", label("Value"))
            .hint("Optional")
            .invalid(false);
        field("Outer", inner)
            .hint("Required")
            .error(move || read.get())
    });
    h.frame();
    let theme = Theme::light();
    let muted = theme.color(ColorToken::TEXT_MUTED);
    assert_ink(&mut h, "Required", muted);
    reason.set("Missing".to_owned());
    h.frame();
    assert_ink(&mut h, "Missing", theme.color(ColorToken::ERROR));
    assert_ink(&mut h, "Optional", muted);
    reason.set(String::new());
    h.frame();
    assert_ink(&mut h, "Required", muted);
    h.assert_matches_full_repaint();
}

#[test]
fn the_sheet_can_distinguish_all_four_toast_kinds_on_screen_together() {
    TextSystem::bundled_only().install();
    let toasts = Toasts::new();
    let host = toasts.clone();
    let mut h = Harness::new(400.0, 300.0, 1.0, move || toast_host(&host));
    let cards = [
        (ToastKind::Success, "Saved", 1),
        (ToastKind::Info, "Ready", 2),
        (ToastKind::Warning, "Low", 3),
        (ToastKind::Error, "Failed", 4),
    ];
    for (kind, message, _) in cards {
        toasts.show_kind(kind, message);
    }
    h.settle();
    style(
        &mut h,
        "toast.success { background-color: #012030; }
                   toast.info { background-color: #022030; }
                   toast.warning { background-color: #032030; }
                   toast.error { background-color: #042030; }",
    );
    for (_, message, red) in cards {
        let bounds = word(&mut h, message);
        assert_eq!(
            h.pixel(bounds.x0 as u32 - 6, bounds.y0 as u32),
            Some([red, 32, 48, 255]),
            "{message}"
        );
    }
    h.assert_matches_full_repaint();
}
