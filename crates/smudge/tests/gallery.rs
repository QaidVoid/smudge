//! Pixel snapshots of every gallery section in both themes, and proofs
//! that a theme switch, a direction switch and the bound signal mutations
//! repaint exactly what a full repaint and a fresh mount paint.
//!
//! The sections come from the example's shared view through `#[path]`, so
//! a snapshot guards the same view the example runs. The section mounts
//! press Tab once, so the focused specimen the example would reach holds
//! the real keyboard focus in its snapshot.

#![cfg(feature = "grid")]

#[path = "../examples/gallery/view.rs"]
mod view;

use smudge_core::theme::ColorScheme;
use std::time::Duration;

use insta::assert_binary_snapshot;
use smudge::core::clipboard::{Clipboard, MemoryClipboard};
use smudge::core::element::TOOLTIP_DELAY;
use smudge::core::input::{InputEvent, Key, PointerButton};
use smudge::core::semantics::{Checked, Role, SemanticsNode};
use smudge::prelude::*;
use smudge::widgets::{Toast, ToastKind};
use smudge_test::Harness;
use view::Gallery;

/// The width every standard section renders at.
const SECTION_WIDTH: f32 = 560.0;

/// Shows a section before its lazy rows have mounted.
fn first_frame(
    state: &Gallery,
    theme: ColorScheme,
    width: f32,
    height: f32,
    content: impl Fn(&Gallery) -> Element<Panel>,
) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(width, height, 1.0, move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(ColorToken::SURFACE)
            .child(content(state))
    });
    harness.app().set_color_scheme(Some(theme));
    harness.frame();
    harness
}

/// Shows `content` under `theme` on a fresh harness, presses Tab once so
/// a section's first control holds the real keyboard focus, and settles
/// with two more frames, which lazy rows need to mount.
fn mount(
    state: &Gallery,
    theme: ColorScheme,
    width: f32,
    height: f32,
    content: impl Fn(&Gallery) -> Element<Panel>,
) -> Harness {
    let mut harness = first_frame(state, theme, width, height, content);
    harness.press_key(Key::Tab);
    harness.frame();
    harness.frame();
    harness
}

/// Renders one section of `state` under `theme` and returns its PNG.
fn section_png(
    state: &Gallery,
    theme: ColorScheme,
    height: f32,
    content: impl Fn(&Gallery) -> Element<Panel>,
) -> Vec<u8> {
    mount(state, theme, SECTION_WIDTH, height, content).png()
}

/// Mounts one specimen alone on a surface whose clear color matches the
/// theme, so the center of its ink is the thing a proof presses.
fn specimen_harness(
    state: &Gallery,
    theme: ColorScheme,
    width: f32,
    height: f32,
    content: impl Fn(&Gallery) -> Element<Panel>,
) -> Harness {
    TextSystem::bundled_only().install();
    let clear = if theme == ColorScheme::Dark {
        Color::rgb(30, 30, 30)
    } else {
        Color::rgb(255, 255, 255)
    };
    let mut harness = Harness::with_clear_color(width, height, 1.0, clear, move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(ColorToken::SURFACE)
            .child(column().padding(px(16.0)).child(content(state)))
    });
    harness.app().set_color_scheme(Some(theme));
    harness.frame();
    harness
}

/// The premultiplied surface color a theme paints behind everything.
fn surface_color(theme: ColorScheme) -> [u8; 4] {
    if theme == ColorScheme::Dark {
        [30, 30, 30, 255]
    } else {
        [255, 255, 255, 255]
    }
}

/// Asserts that ink covers pixels outside `anchor`, which an open popup
/// or a shown tooltip leaves over the themed surface.
fn assert_overlay_outside(harness: &Harness, anchor: Rect, theme: ColorScheme) {
    let surface = surface_color(theme);
    let mut outside = 0;
    for y in 0..800_u32 {
        for x in 0..800_u32 {
            let Some(pixel) = harness.pixel(x, y) else {
                continue;
            };
            if pixel == surface {
                continue;
            }
            let inside = (x as f32) >= anchor.x0
                && (x as f32) < anchor.x1
                && (y as f32) >= anchor.y0
                && (y as f32) < anchor.y1;
            if !inside {
                outside += 1;
            }
        }
    }
    assert!(
        outside > 20,
        "an overlay paints outside the anchor, found {outside} pixels"
    );
}

/// Presses the center of the harness's ink, which opens the specimen's
/// popup through a real press, and returns the pressed anchor's bounds.
fn press_center(harness: &mut Harness) -> Rect {
    let bounds = harness.ink_bounds().expect("the specimen paints ink");
    harness.click(Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    });
    harness.frame();
    bounds
}

/// Shows the toasts the overlays section displays in its snapshot.
fn seed_toasts(state: &Gallery) {
    state
        .toasts
        .show_toast(Toast::new("Changes saved").kind(ToastKind::Success));
    state
        .toasts
        .show_toast(Toast::new("Renamed to report.md").action("Undo", || {}));
}

#[test]
fn the_text_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 636.0, view::text_section)
    );
}

#[test]
fn the_text_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 636.0, view::text_section)
    );
}

#[test]
fn the_buttons_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 180.0, view::buttons_section)
    );
}

#[test]
fn the_buttons_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 180.0, view::buttons_section)
    );
}

#[test]
fn the_toggles_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 440.0, view::toggles_section)
    );
}

#[test]
fn the_toggles_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 440.0, view::toggles_section)
    );
}

#[test]
fn the_values_section_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        390.0,
        view::values_section,
    );
    ride_the_clock(&mut harness);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn the_values_section_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Dark,
        SECTION_WIDTH,
        390.0,
        view::values_section,
    );
    ride_the_clock(&mut harness);
    assert_binary_snapshot!(".png", harness.png());
}

/// Moves the frozen virtual clock a fixed step, so the indeterminate
/// progress and the spinner paint mid-sweep at a deterministic spot.
fn ride_the_clock(harness: &mut Harness) {
    harness.advance(Duration::from_millis(400));
    harness.frame();
}

#[test]
fn the_choosers_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 320.0, view::choosers_section)
    );
}

#[test]
fn the_choosers_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 320.0, view::choosers_section)
    );
}

#[test]
fn the_overlays_section_in_the_light_theme() {
    let state = Gallery::new();
    seed_toasts(&state);
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 541.0, view::overlays_section)
    );
}

#[test]
fn the_overlays_section_in_the_dark_theme() {
    let state = Gallery::new();
    seed_toasts(&state);
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 541.0, view::overlays_section)
    );
}

/// Finds the focused control containing the named gallery label.
fn focused_control(harness: &mut Harness, name: &str) -> SemanticsNode {
    let nodes = harness.app().semantics_nodes();
    let owner = nodes
        .iter()
        .find(|node| node.value.as_deref().map(str::trim) == Some(name))
        .and_then(|node| node.parent);
    nodes
        .into_iter()
        .find(|node| node.focused && Some(node.id) == owner)
        .unwrap_or_else(|| panic!("Tab should focus {name}"))
}

/// The tree rows mount on the second frame. Tab can then reach the selected row.
fn lists_png(theme: ColorScheme) -> Vec<u8> {
    let state = Gallery::new();
    let mut harness = first_frame(&state, theme, SECTION_WIDTH, 961.0, view::lists_section);
    harness.frame();
    harness.press_key(Key::Tab);
    let focused_row = |h: &mut Harness| {
        let item = focused_control(h, "assets");
        assert_eq!(item.role, Role::TreeItem);
        assert_eq!(item.selected, Some(true));
        item.id
    };
    let row = focused_row(&mut harness);
    harness.frame();
    assert_eq!(focused_row(&mut harness), row);
    harness.png()
}

#[test]
fn the_lists_section_in_the_light_theme() {
    assert_binary_snapshot!(".png", lists_png(ColorScheme::Light));
}

#[test]
fn the_lists_section_in_the_dark_theme() {
    assert_binary_snapshot!(".png", lists_png(ColorScheme::Dark));
}

#[test]
fn tab_before_the_tree_rows_mount_draws_the_details_focus_ring() {
    for (theme, ring) in [
        (ColorScheme::Light, [0, 120, 215, 255]),
        (ColorScheme::Dark, [77, 163, 255, 255]),
    ] {
        let state = Gallery::new();
        let mut harness = mount(&state, theme, SECTION_WIDTH, 961.0, view::lists_section);
        let header = focused_control(&mut harness, "Details");
        assert_eq!(header.role, Role::Button);
        assert_eq!(header.expanded, Some(true));
        let x = ((header.bounds.x0 + header.bounds.x1) / 2.0) as u32;
        let y = header.bounds.y0 as u32;
        assert_eq!(harness.pixel(x, y), Some(ring));
        assert_eq!(harness.pixel(x, y + 1), Some(ring));
        assert_eq!(harness.pixel(x, y + 2), Some(surface_color(theme)));
        harness.app().clear_focus();
        harness.frame();
        assert_eq!(harness.pixel(x, y), Some(surface_color(theme)));
    }
}

#[test]
fn the_layout_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 595.0, view::layout_section)
    );
}

#[test]
fn the_layout_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 595.0, view::layout_section)
    );
}

#[test]
fn the_charts_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 630.0, view::charts_section)
    );
}

#[test]
fn the_charts_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 630.0, view::charts_section)
    );
}

#[test]
fn the_effects_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 440.0, view::effects_section)
    );
}

#[test]
fn the_effects_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 440.0, view::effects_section)
    );
}

#[cfg(feature = "terminal")]
#[test]
fn the_terminal_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 170.0, view::terminal_section)
    );
}

#[cfg(feature = "terminal")]
#[test]
fn the_terminal_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 170.0, view::terminal_section)
    );
}

#[test]
fn the_images_section_in_the_light_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Light, 185.0, view::images_section)
    );
}

#[test]
fn the_images_section_in_the_dark_theme() {
    let state = Gallery::new();
    assert_binary_snapshot!(
        ".png",
        section_png(&state, ColorScheme::Dark, 185.0, view::images_section)
    );
}

#[test]
fn the_text_section_in_the_right_to_left_light_theme() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        636.0,
        view::text_section,
    );
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn the_text_section_in_the_right_to_left_dark_theme() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Dark,
        SECTION_WIDTH,
        636.0,
        view::text_section,
    );
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn the_menu_of_the_card_copies_and_pastes_the_name() {
    let state = Gallery::new();
    let mut harness = first_frame(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        541.0,
        view::overlays_section,
    );
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    let mut choose = |entry: &str| {
        let nodes = harness.app().semantics_nodes();
        let card = nodes
            .iter()
            .find(|node| node.value.as_deref().map(str::trim) == Some("Right click this card"))
            .expect("the card is there");
        let at = Point {
            x: card.bounds.x0 + 4.0,
            y: card.bounds.y0 + 4.0,
        };
        harness.event(InputEvent::pointer_down(at, PointerButton::Secondary));
        harness.event(InputEvent::pointer_up(at, PointerButton::Secondary));
        harness.settle();
        harness.press(entry).expect("the menu has it");
        harness.settle();
    };
    choose("role:menu-item[Copy the name]");
    assert_eq!(clipboard.get(), Some(state.name.get()));
    clipboard.set(String::from("Grace"));
    choose("role:menu-item[Paste as the name]");
    assert_eq!(state.name.get(), "Grace");
}

#[test]
fn an_open_menu_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        320.0,
        205.0,
        view::menu_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_menu_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness =
        specimen_harness(&state, ColorScheme::Dark, 320.0, 205.0, view::menu_specimen);
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_dropdown_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        320.0,
        165.0,
        view::dropdown_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_dropdown_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Dark,
        320.0,
        165.0,
        view::dropdown_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_filtered_combobox_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        320.0,
        200.0,
        view::combobox_specimen,
    );
    let anchor = press_center(&mut harness);
    harness.type_text("os");
    harness.settle();
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_filtered_combobox_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Dark,
        320.0,
        200.0,
        view::combobox_specimen,
    );
    let anchor = press_center(&mut harness);
    harness.type_text("os");
    harness.settle();
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_calendar_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        320.0,
        340.0,
        view::date_specimen,
    );
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_calendar_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness =
        specimen_harness(&state, ColorScheme::Dark, 320.0, 340.0, view::date_specimen);
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_command_palette_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        600.0,
        440.0,
        view::palette_specimen,
    );
    let anchor = press_center(&mut harness);
    harness.settle();
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_command_palette_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Dark,
        600.0,
        440.0,
        view::palette_specimen,
    );
    let anchor = press_center(&mut harness);
    harness.settle();
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_color_picker_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        340.0,
        420.0,
        view::color_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_color_picker_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Dark,
        340.0,
        420.0,
        view::color_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_shown_tooltip_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        420.0,
        105.0,
        view::tooltip_specimen,
    );
    let anchor = show_tooltip(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_shown_tooltip_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Dark,
        420.0,
        105.0,
        view::tooltip_specimen,
    );
    let anchor = show_tooltip(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

/// Rests the pointer on the specimen long enough for its tooltip to open,
/// and returns the hovered anchor's bounds.
fn show_tooltip(harness: &mut Harness) -> Rect {
    let bounds = harness.ink_bounds().expect("the specimen paints ink");
    harness.move_to(Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    });
    harness.frame();
    harness.advance(TOOLTIP_DELAY + Duration::from_millis(120));
    harness.frame();
    bounds
}

#[test]
fn an_open_dialog_in_the_light_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Light,
        480.0,
        280.0,
        view::dialog_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Light);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_open_dialog_in_the_dark_theme() {
    let state = Gallery::new();
    let mut harness = specimen_harness(
        &state,
        ColorScheme::Dark,
        480.0,
        280.0,
        view::dialog_specimen,
    );
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    assert_binary_snapshot!(".png", harness.png());
}

/// The page the damage proofs run over, wide enough for every section.
const PAGE_WIDTH: f32 = 900.0;
const PAGE_HEIGHT: f32 = 4200.0;

/// Mounts the whole gallery page under one theme and lets its lazy rows
/// and views settle.
fn page_mount(state: &Gallery, theme: ColorScheme) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(PAGE_WIDTH, PAGE_HEIGHT, 1.0, || {
        view::gallery_page(state, None)
    });
    harness.app().set_color_scheme(Some(theme));
    harness.frame();
    harness.frame();
    harness
}

#[test]
fn switching_the_theme_repaints_exactly_what_a_fresh_mount_paints() {
    let state = Gallery::new();
    TextSystem::bundled_only().install();
    let dark = state.dark.clone();
    let mut harness = Harness::new(PAGE_WIDTH, PAGE_HEIGHT, 1.0, || {
        view::gallery_page(&state, None)
    });
    harness.app().bind_color_scheme(move || {
        Some(if dark.get() {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        })
    });
    harness.frame();

    state.dark.set(true);
    let report = harness.frame();
    assert!(!report.full, "a theme switch repaints through damage");
    assert!(
        !report.damage.is_empty(),
        "a theme switch damages something"
    );
    harness.assert_matches_full_repaint();
    harness.assert_matches(&page_mount(&state, ColorScheme::Dark));

    state.dark.set(false);
    let back = harness.frame();
    assert!(!back.full, "a theme switch back repaints through damage");
    assert!(
        !back.damage.is_empty(),
        "a theme switch back damages something"
    );
    harness.assert_matches_full_repaint();
    harness.assert_matches(&page_mount(&state, ColorScheme::Light));
}

#[test]
fn switching_the_direction_repaints_exactly_what_a_fresh_mount_paints() {
    let state = Gallery::new();
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(PAGE_WIDTH, PAGE_HEIGHT, 1.0, || {
        view::gallery_page(&state, None)
    });
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.frame();
    harness.frame();

    state.rtl.set(true);
    let report = harness.frame();
    assert!(!report.full, "a direction switch repaints through damage");
    assert!(
        !report.damage.is_empty(),
        "a direction switch damages something"
    );
    harness.assert_matches_full_repaint();

    harness.assert_matches(&page_mount(&state, ColorScheme::Light));
}

#[test]
fn clicking_a_gallery_toggle_leaves_the_other_toggles_unchanged() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        440.0,
        view::toggles_section,
    );
    let toggles: Vec<_> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| matches!(node.role, Role::CheckBox | Role::Switch))
        .collect();
    for name in ["Wi-Fi", "Bluetooth", "Daily digest", "Weekly digest"] {
        let target = toggles
            .iter()
            .find(|node| node.label.as_deref() == Some(name))
            .expect("the toggle is present");
        harness.click(Point {
            x: (target.bounds.x0 + target.bounds.x1) / 2.0,
            y: (target.bounds.y0 + target.bounds.y1) / 2.0,
        });
        harness.frame();
        for toggle in &toggles {
            let node = harness
                .app()
                .semantics_node(toggle.id)
                .expect("the toggle remains mounted");
            let expected = if toggle.id == target.id {
                Some(Checked::from(toggle.checked == Some(Checked::False)))
            } else {
                toggle.checked
            };
            assert_eq!(
                node.checked, expected,
                "after clicking {name}: {:?}",
                node.label
            );
        }
        harness.click(Point {
            x: (target.bounds.x0 + target.bounds.x1) / 2.0,
            y: (target.bounds.y0 + target.bounds.y1) / 2.0,
        });
        harness.frame();
    }
}

#[test]
fn bound_mutations_repaint_exactly_what_a_full_repaint_paints() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        440.0,
        view::toggles_section,
    );
    let rest = harness.png();

    state.daily.set(false);
    harness.frame();
    harness.assert_matches_full_repaint();
    let unchecked = harness.png();
    assert_ne!(unchecked, rest, "an unchecked box changes pixels");

    state.plan.set(view::Plan::Free);
    harness.frame();
    harness.assert_matches_full_repaint();
    let picked = harness.png();
    assert_ne!(picked, unchecked, "a picked radio changes pixels");

    state.locked.set(false);
    harness.frame();
    harness.assert_matches_full_repaint();
    let unlocked = harness.png();
    assert_ne!(unlocked, picked, "a lock flip changes pixels");

    state.daily.set(true);
    state.plan.set(view::Plan::Team);
    state.locked.set(true);
    harness.frame();
    harness.assert_matches_full_repaint();
    assert_eq!(harness.png(), rest, "the round trip returns to rest");
}

#[test]
fn folding_a_section_relays_out_and_matches_a_full_repaint() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        961.0,
        view::lists_section,
    );
    let unfolded = harness.png();

    state.details_open.set(false);
    let report = harness.frame();
    assert!(report.layout_ran, "a fold relays out");
    assert!(!report.damage.is_empty(), "a fold damages something");
    harness.assert_matches_full_repaint();
    assert_ne!(harness.png(), unfolded, "a fold changes pixels");
}

#[test]
fn the_values_section_paints_the_same_pixels_on_two_mounts() {
    let first = Gallery::new();
    let one = mount(
        &first,
        ColorScheme::Light,
        SECTION_WIDTH,
        390.0,
        view::values_section,
    );
    let second = Gallery::new();
    let two = mount(
        &second,
        ColorScheme::Light,
        SECTION_WIDTH,
        390.0,
        view::values_section,
    );
    assert_eq!(one.png(), two.png(), "two mounts paint the same pixels");
}

#[test]
fn the_spinner_rides_the_harness_clock() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        390.0,
        view::values_section,
    );
    let before = harness.png();
    harness.advance(Duration::from_millis(500));
    assert_ne!(
        harness.png(),
        before,
        "half a second of clock moves the spinner"
    );
}

#[test]
fn the_text_sections_first_tab_stops_at_its_link_then_the_name_field() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        636.0,
        view::text_section,
    );
    let (owner, index) = harness
        .app()
        .focused_stop()
        .expect("the first Tab focuses the inline link");
    let paragraph = harness.app().semantics_node(owner).unwrap();
    assert_eq!(
        paragraph
            .value
            .as_deref()
            .and_then(|text| text.get(paragraph.links[index].clone())),
        Some("link")
    );

    harness.press_key(Key::Tab);
    harness.frame();
    assert_eq!(harness.app().focused_stop(), None);
    let focused = harness.app().focused().unwrap();
    let field = harness.app().semantics_node(focused).unwrap();
    assert_eq!(field.role, Role::TextInput);
    assert_eq!(field.value.as_deref(), Some("Ada Lovelace"));
}

#[test]
fn the_asymmetric_values_in_the_right_to_left_light_theme() {
    let state = Gallery::new();
    let mut harness = mount(
        &state,
        ColorScheme::Light,
        SECTION_WIDTH,
        390.0,
        view::values_section,
    );
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    harness.assert_matches_full_repaint();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_start_aligned_menu_in_the_right_to_left_dark_theme() {
    let state = Gallery::new();
    let mut harness =
        specimen_harness(&state, ColorScheme::Dark, 320.0, 205.0, view::menu_specimen);
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    let anchor = press_center(&mut harness);
    assert_overlay_outside(&harness, anchor, ColorScheme::Dark);
    harness.assert_matches_full_repaint();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn asking_for_the_wanted_size_leaves_every_section_as_it_is() {
    type Section = fn(&Gallery) -> Element<Panel>;
    let sections: [(f32, Section); 11] = [
        (636.0, view::text_section),
        (180.0, view::buttons_section),
        (440.0, view::toggles_section),
        (600.0, view::values_section),
        (320.0, view::choosers_section),
        (541.0, view::overlays_section),
        (961.0, view::lists_section),
        (595.0, view::layout_section),
        (630.0, view::charts_section),
        (440.0, view::effects_section),
        (185.0, view::images_section),
    ];
    for (height, section) in sections {
        let [untouched, asked] = [false, true].map(|asks| {
            let ask = |harness: &mut Harness| {
                for width in [2000.0, 90.0].into_iter().filter(|_| asks) {
                    harness.app().wanted_size(Size::new(width, 4000.0));
                }
            };
            let theme = ColorScheme::Light;
            let mut harness = mount(&Gallery::new(), theme, SECTION_WIDTH, height, section);
            ask(&mut harness);
            harness.app().set_color_scheme(Some(ColorScheme::Dark));
            harness.frame();
            ask(&mut harness);
            harness
                .app()
                .set_viewport(Size::new(SECTION_WIDTH - 90.0, height), 1.0);
            ask(&mut harness);
            harness.frame();
            ask(&mut harness);
            harness.move_to(Point { x: 40.0, y: 60.0 });
            harness.press_key(Key::Tab);
            harness.frame();
            harness
        });
        asked.assert_matches(&untouched);
        asked.assert_matches_full_repaint();
        assert_eq!(asked.layout_dump(), untouched.layout_dump());
    }
}
