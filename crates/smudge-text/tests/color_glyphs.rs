//! Color emoji in text widgets, drawn by the CPU renderer through the
//! harness.

use insta::assert_binary_snapshot;
use smudge_core::element::IntoElement;
use smudge_core::geometry::Color;
use smudge_core::reactive::RwSignal;
use smudge_core::style::px;
use smudge_test::Harness;
use smudge_text::{FontFamily, TextStyle, TextSystem, label, provide_text_style, text_area};

/// A grinning face and a heart, both color glyphs in both test fonts.
const EMOJI: &str = "\u{1F600}\u{2764}";

/// A star, a COLRv0 glyph in the COLR test font whose first layer uses the
/// text color.
const STAR: &str = "\u{2B50}";

/// Mounts `build` at scale one with only the bundled fonts and the given
/// test font, which every text in the tree uses at 24 pixels.
fn surface<E: IntoElement>(
    font: &'static [u8],
    family: &'static str,
    width: f32,
    height: f32,
    build: impl FnOnce() -> E,
) -> Harness {
    let mut system = TextSystem::bundled_only();
    system.register_font(font).expect("the test font registers");
    system.install();
    let mut harness = Harness::new(width, height, 1.0, move || {
        provide_text_style(TextStyle {
            family: FontFamily::named(family),
            size: 24.0,
            ..TextStyle::default()
        });
        build()
    });
    harness.frame();
    harness
}

/// Counts the pixels that are clearly colored, with one channel at least 80
/// above another, which neither black text nor its gray anti-aliasing
/// reaches.
fn colored_pixels(harness: &Harness, width: u32, height: u32) -> usize {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter_map(|(x, y)| harness.pixel(x, y))
        .filter(|&[r, g, b, _]| r.max(g).max(b) - r.min(g).min(b) >= 80)
        .count()
}

fn label_scene(font: &'static [u8], family: &'static str) -> Harness {
    surface(font, family, 80.0, 40.0, || label(EMOJI).padding(px(4.0)))
}

fn text_area_scene(font: &'static [u8], family: &'static str) -> Harness {
    let value = RwSignal::new(EMOJI.to_owned());
    surface(font, family, 96.0, 48.0, move || {
        text_area(value).width(px(96.0)).height(px(48.0))
    })
}

#[test]
fn a_colrv1_emoji_draws_in_color_in_a_label() {
    let harness = label_scene(smudge_test::COLR_FONT, smudge_test::COLR_FAMILY);
    assert!(colored_pixels(&harness, 80, 40) > 200);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_cbdt_emoji_draws_in_color_in_a_label() {
    let harness = label_scene(smudge_test::CBDT_FONT, smudge_test::CBDT_FAMILY);
    assert!(colored_pixels(&harness, 80, 40) > 200);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_colrv1_emoji_draws_in_color_in_a_text_area() {
    let harness = text_area_scene(smudge_test::COLR_FONT, smudge_test::COLR_FAMILY);
    assert!(colored_pixels(&harness, 96, 48) > 200);
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_cbdt_emoji_draws_in_color_in_a_text_area() {
    let harness = text_area_scene(smudge_test::CBDT_FONT, smudge_test::CBDT_FAMILY);
    assert!(colored_pixels(&harness, 96, 48) > 200);
    assert_binary_snapshot!(".png", harness.png());
}

/// Draws the star in `color` and returns how many pixels come out exactly
/// that color, and how many are the yellow or orange of its palette layers,
/// which the text color never blends into.
fn star_in(color: Color) -> (usize, usize) {
    let harness = surface(
        smudge_test::COLR_FONT,
        smudge_test::COLR_FAMILY,
        40.0,
        40.0,
        move || label(STAR).text_color(color).padding(px(4.0)),
    );
    let pixels: Vec<[u8; 4]> = (0..40)
        .flat_map(|y| (0..40).map(move |x| (x, y)))
        .filter_map(|(x, y)| harness.pixel(x, y))
        .collect();
    let exact = pixels
        .iter()
        .filter(|&&[r, g, b, _]| [r, g, b] == [color.r, color.g, color.b])
        .count();
    let palette = pixels
        .iter()
        .filter(|&&[r, g, b, _]| r > 180 && f32::from(g) > 0.6 * f32::from(r) && b < 100)
        .count();
    (exact, palette)
}

#[test]
fn a_colr_glyph_that_uses_the_foreground_follows_the_text_color() {
    let red = Color::rgb(220, 20, 60);
    let blue = Color::rgb(30, 60, 200);
    let (red_exact, red_palette) = star_in(red);
    let (blue_exact, blue_palette) = star_in(blue);
    assert!(
        red_exact > 50,
        "the foreground layer draws in red: {red_exact}"
    );
    assert!(
        blue_exact > 50,
        "the foreground layer draws in blue: {blue_exact}"
    );
    assert!(
        red_palette > 4 && blue_palette > 4,
        "the palette layers draw beside the foreground one: {red_palette}, {blue_palette}"
    );
}

/// A square filled with a COLRv1 sweep gradient that runs from red at 0
/// degrees to blue at 270 degrees around its center, counter-clockwise in
/// the font's y-up space, and stays blue past 270 degrees.
const SWEEP: &str = "\u{E000}";

#[test]
fn a_sweep_gradient_turns_counter_clockwise_from_the_right() {
    let mut system = TextSystem::bundled_only();
    system
        .register_font(smudge_test::COLR_FONT)
        .expect("the test font registers");
    system.install();
    let mut harness = Harness::new(96.0, 96.0, 1.0, || {
        provide_text_style(TextStyle {
            family: FontFamily::named(smudge_test::COLR_FAMILY),
            size: 64.0,
            ..TextStyle::default()
        });
        label(SWEEP).padding(px(8.0))
    });
    harness.frame();
    let painted: Vec<(u32, u32)> = (0..96)
        .flat_map(|y| (0..96).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            harness
                .pixel(x, y)
                .is_some_and(|[r, g, b, _]| u16::from(r.max(b)) > u16::from(g) + 80)
        })
        .collect();
    assert!(
        painted.len() > 1500,
        "the square is painted: {}",
        painted.len()
    );
    let (min_x, max_x) = painted
        .iter()
        .fold((u32::MAX, 0), |(lo, hi), &(x, _)| (lo.min(x), hi.max(x)));
    let (min_y, max_y) = painted
        .iter()
        .fold((u32::MAX, 0), |(lo, hi), &(_, y)| (lo.min(y), hi.max(y)));
    let (cx, cy) = ((min_x + max_x) / 2, (min_y + max_y) / 2);
    let reach = (max_x - min_x) / 3;
    let at = |dx: i32, dy: i32| {
        let [r, _, b, _] = harness
            .pixel(cx.wrapping_add_signed(dx), cy.wrapping_add_signed(dy))
            .expect("inside the surface");
        (i32::from(r), i32::from(b))
    };
    let reach = reach as i32;
    let (r, b) = at(reach, -2);
    assert!(
        r > b + 150,
        "just above the right axis is near the red start: {r} {b}"
    );
    let (r, b) = at(reach, 2);
    assert!(
        b > r + 150,
        "just below the right axis is past the blue end: {r} {b}"
    );
    let (r, b) = at(0, -reach);
    assert!(
        r > b,
        "straight up, a third of the way, is still more red: {r} {b}"
    );
    let (r, b) = at(-reach, 0);
    assert!(
        b > r,
        "straight left, two thirds of the way, is more blue: {r} {b}"
    );
    let (r, b) = at(0, reach);
    assert!(b > r + 150, "straight down, at the end, is blue: {r} {b}");
    assert_binary_snapshot!(".png", harness.png());
}
