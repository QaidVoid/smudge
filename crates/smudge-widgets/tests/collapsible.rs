//! Collapsible sections: toggling by press and by key, the content mounted
//! only while open, and what a screen reader hears.

use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::collapsible;

/// Returns the first projected node with `role`.
fn with_role(harness: &mut Harness, role: Role) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role)
        .unwrap_or_else(|| panic!("the window shows a {role:?}"))
}

/// Returns the projected node that shows `text` as its value.
fn showing(harness: &mut Harness, text: &str) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(text))
        .unwrap_or_else(|| panic!("the window shows {text:?}"))
}

/// Whether any projected node shows `text` as its value.
fn shows(harness: &mut Harness, text: &str) -> bool {
    harness
        .app()
        .semantics_nodes()
        .iter()
        .any(|node| node.value.as_deref() == Some(text))
}

/// Returns the role of the node that holds the focus.
fn focused_role(harness: &mut Harness) -> Option<Role> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.focused)
        .map(|node| node.role)
}

/// Returns the middle of `node`.
fn middle(node: &SemanticsNode) -> Point {
    Point {
        x: (node.bounds.x0 + node.bounds.x1) / 2.0,
        y: (node.bounds.y0 + node.bounds.y1) / 2.0,
    }
}

/// A window of 300 by 220 with one collapsible section that starts as
/// `open` says, framed once.
fn window(open: bool) -> Harness {
    TextSystem::bundled_only().install();
    let open = RwSignal::new(open);
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || {
        panel().align_items(Align::Start).child(collapsible(
            open,
            label("Advanced").padding(px(4.0)),
            || label("Expert settings live here"),
        ))
    });
    harness.frame();
    harness
}

#[test]
fn the_disclosure_triangle_tracks_its_own_computed_color() {
    let mut harness = window(false);
    for (css, color) in [
        ("#233444", Color::rgb(35, 52, 68)),
        ("#fa510e", Color::rgb(250, 81, 14)),
    ] {
        let sheet = Stylesheet::parse("triangle.css", &format!("* {{ color: {css} !important; }}"));
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        harness.app().add_stylesheet(sheet);
        assert!(!harness.frame().layout_ran);
        let mut triangle = None;
        harness.app().visit_nodes(|_, name, rect| {
            if name.ends_with("::Mark") {
                triangle = Some(rect);
            }
        });
        let bounds = triangle.expect("the disclosure triangle is visible");
        let x = ((bounds.x0 + bounds.x1) / 2.0) as u32;
        let y = ((bounds.y0 + bounds.y1) / 2.0) as u32;
        assert_eq!(harness.pixel(x, y), Some([color.r, color.g, color.b, 255]));
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_press_on_the_header_toggles_it() {
    let mut harness = window(false);
    assert_eq!(
        with_role(&mut harness, Role::Button).expanded,
        Some(false),
        "a closed section reads as not expanded"
    );
    assert!(
        harness
            .app()
            .semantics_nodes()
            .iter()
            .all(|node| node.value.as_deref() != Some("Expert settings live here")),
        "the content of a closed section is not mounted"
    );

    let header = with_role(&mut harness, Role::Button);
    harness.click(middle(&header));
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Button).expanded,
        Some(true),
        "a press opens the section"
    );
    showing(&mut harness, "Expert settings live here");

    let header = with_role(&mut harness, Role::Button);
    harness.click(middle(&header));
    harness.frame();
    assert_eq!(with_role(&mut harness, Role::Button).expanded, Some(false));
    assert!(
        harness
            .app()
            .semantics_nodes()
            .iter()
            .all(|node| node.value.as_deref() != Some("Expert settings live here")),
        "a second press closes the section again"
    );
}

#[test]
fn enter_and_space_toggle_the_focused_header() {
    let mut harness = window(false);
    harness.press_key(Key::Tab);
    assert_eq!(
        focused_role(&mut harness),
        Some(Role::Button),
        "the header is a Tab stop"
    );

    harness.press_key(Key::Enter);
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Button).expanded,
        Some(true),
        "Enter opens"
    );
    showing(&mut harness, "Expert settings live here");

    harness.press_key(Key::Space);
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Button).expanded,
        Some(false),
        "Space closes"
    );
}

#[test]
fn right_opens_and_left_closes() {
    let mut harness = window(false);
    harness.press_key(Key::Tab);

    harness.press_key(Key::ArrowRight);
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Button).expanded,
        Some(true),
        "Right opens a closed section"
    );
    showing(&mut harness, "Expert settings live here");

    harness.press_key(Key::ArrowLeft);
    harness.frame();
    assert_eq!(
        with_role(&mut harness, Role::Button).expanded,
        Some(false),
        "Left closes an open section"
    );
}

#[test]
fn a_section_that_starts_open_shows_its_content_until_it_closes() {
    let mut harness = window(true);
    showing(&mut harness, "Expert settings live here");
    assert_eq!(with_role(&mut harness, Role::Button).expanded, Some(true));

    harness.press_key(Key::Tab);
    harness.press_key(Key::Enter);
    harness.frame();
    assert!(
        !shows(&mut harness, "Expert settings live here"),
        "Enter on an open section closes it and unmounts the content"
    );
}

/// A window of 300 by 160 with a closed and an open section, themed.
fn sections_window(scheme: ColorScheme) -> Harness {
    TextSystem::bundled_only().install();
    let closed = RwSignal::new(false);
    let open = RwSignal::new(true);
    let mut harness = Harness::new(300.0, 160.0, 1.0, move || {
        panel()
            .column()
            .padding(px(12.0))
            .gap(Size {
                width: 0.0,
                height: 12.0,
            })
            .align_items(Align::Start)
            .child(collapsible(
                closed,
                label("Advanced").padding(px(4.0)),
                || label("Expert settings live here"),
            ))
            .child(collapsible(open, label("Display").padding(px(4.0)), || {
                label("Scale the interface")
            }))
    });
    harness.app().set_color_scheme(Some(scheme));
    harness.settle();
    harness.frame();
    harness
}

#[test]
fn a_closed_and_an_open_section_in_the_light_theme() {
    insta::assert_binary_snapshot!(".png", sections_window(ColorScheme::Light).png());
}

#[test]
fn a_closed_and_an_open_section_in_the_dark_theme() {
    insta::assert_binary_snapshot!(".png", sections_window(ColorScheme::Dark).png());
}

#[test]
fn rtl_left_opens_and_right_closes_the_section() {
    let mut harness = window(false);
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(with_role(&mut harness, Role::Button).expanded, Some(true));
    showing(&mut harness, "Expert settings live here");
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(with_role(&mut harness, Role::Button).expanded, Some(false));
    assert!(!shows(&mut harness, "Expert settings live here"));
}

#[test]
fn keyboard_focus_paints_the_header_ring_without_moving_its_contents() {
    let mut harness = sections_window(ColorScheme::Light);
    let header = with_role(&mut harness, Role::Button).bounds;
    let text = showing(&mut harness, "Advanced").bounds;
    let x = ((header.x0 + header.x1) / 2.0) as u32;
    let y = header.y0 as u32;
    let ring = [0, 120, 215, 255];
    assert_ne!(harness.pixel(x, y), Some(ring));

    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(with_role(&mut harness, Role::Button).bounds, header);
    assert_eq!(showing(&mut harness, "Advanced").bounds, text);
    assert_eq!(harness.pixel(x, y), Some(ring));
    assert_eq!(harness.pixel(x, y + 1), Some(ring));
    assert_ne!(harness.pixel(x, y + 2), Some(ring));
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn scoped_content_keeps_its_slot_through_exit_and_reopen() {
    TextSystem::bundled_only().install();
    let open = RwSignal::new(false);
    let expanded = open.clone();
    let mut harness = Harness::new(180.0, 120.0, 1.0, move || {
        panel()
            .column()
            .child(
                collapsible(expanded, label("Details"), || {
                    panel()
                        .class("body")
                        .height(px(24.0))
                        .width(px(100.0))
                        .role(Role::Group)
                        .exit(Spring::SMOOTH)
                })
                .class("settings"),
            )
            .child(label("After"))
    });
    let sheet = Stylesheet::parse(
        "section.css",
        "collapsible.settings collapsible-content .body { background: #204060; }
         collapsible.settings collapsible-header:expanded { background: #608020; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
    let header = with_role(&mut harness, Role::Button).bounds;
    let y = header.y1 as u32;
    let after = showing(&mut harness, "After").bounds;
    assert_eq!(after.y0, header.y1);
    assert_ne!(harness.pixel(90, 4), Some([96, 128, 32, 255]));

    open.set(true);
    harness.settle();
    let body = with_role(&mut harness, Role::Group);
    assert_eq!(body.bounds.y0, header.y1);
    assert_eq!(showing(&mut harness, "After").bounds.y0, body.bounds.y1);
    assert_eq!(harness.pixel(90, 4), Some([96, 128, 32, 255]));
    assert_eq!(harness.pixel(20, y + 5), Some([32, 64, 96, 255]));

    open.set(false);
    harness.frame();
    let frame = Duration::from_millis(16);
    harness.advance(frame);
    harness.advance(frame);
    assert_ne!(harness.pixel(90, 4), Some([96, 128, 32, 255]));
    let fading = harness.pixel(20, y + 5).expect("the body is on screen");
    assert!((33..255).contains(&fading[0]), "the body fades: {fading:?}");
    assert_eq!(showing(&mut harness, "After").bounds.y0, body.bounds.y1);
    harness.assert_matches_full_repaint();

    open.set(true);
    harness.frame();
    assert_eq!(with_role(&mut harness, Role::Group).id, body.id);
    for _ in 0..90 {
        harness.advance(frame);
    }
    assert_eq!(harness.pixel(20, y + 5), Some([32, 64, 96, 255]));

    open.set(false);
    for _ in 0..90 {
        harness.advance(frame);
    }
    assert_eq!(showing(&mut harness, "After").bounds, after);
    harness.assert_matches_full_repaint();
}
