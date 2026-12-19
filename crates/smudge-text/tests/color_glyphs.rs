//! Color emoji in text widgets, drawn by the CPU renderer through the
//! harness.

use insta::assert_binary_snapshot;
use smudge_core::element::Element;
use smudge_core::geometry::Color;
use smudge_core::reactive::RwSignal;
use smudge_core::style::FontFamily;
use smudge_core::style::px;
use smudge_test::Harness;
use smudge_text::{TextSystem, label, text_area};

/// A grinning face and a heart, both color glyphs in both test fonts.
const EMOJI: &str = "\u{1F600}\u{2764}";

/// A star, a COLRv0 glyph in the COLR test font whose first layer uses the
/// text color.
const STAR: &str = "\u{2B50}";

/// Mounts `build` at scale one with only the bundled fonts and the given
/// test font, which every text in the tree uses at 24 pixels.
fn surface<W: smudge_core::widget::Widget + 'static>(
    font: &'static [u8],
    family: &'static str,
    width: f32,
    height: f32,
    build: impl FnOnce() -> Element<W>,
) -> Harness {
    let mut system = TextSystem::bundled_only();
    system.register_font(font).expect("the test font registers");
    system.install();
    let mut harness = Harness::new(width, height, 1.0, move || {
        build()
            .font_family(FontFamily::named(family))
            .font_size(24.0)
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
        label(SWEEP)
            .font_family(FontFamily::named(smudge_test::COLR_FAMILY))
            .font_size(64.0)
            .padding(px(8.0))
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

#[test]
fn short_reveal_follows_the_pixels_of_a_layered_color_glyph() {
    use smudge_core::element::RevealOrder;
    use smudge_text::{RichText, Span, rich_text};
    use std::cell::Cell;
    use std::rc::Rc;

    let mut system = TextSystem::bundled_only();
    system
        .register_font(smudge_test::COLR_ALPHA_OVERLAP_FONT)
        .unwrap();
    system.install();
    let measured = Rc::new(Cell::new(None));
    let found = measured.clone();
    let mut harness = Harness::new(160.0, 160.0, 1.0, move || {
        rich_text(Rc::from([Span::new("❤", Default::default())]))
            .font_family(FontFamily::named(smudge_test::COLR_FAMILY))
            .font_size(100.0)
            .reveal_measured(move || {
                let found = found.clone();
                Some((RevealOrder::now(), move |text: &RichText, _| {
                    found.set(RichText::text_run_bounds(|| Some(0))(text, 1.0));
                    None
                }))
            })
    });
    harness.frame();
    let pixels = harness.ink_bounds().unwrap();
    let bounds = measured.get().unwrap();
    assert!(
        (bounds.y0 - pixels.y0).abs() < 0.5 && (bounds.y1 - pixels.y1).abs() < 0.5,
        "measured {bounds:?}, rendered {pixels:?}"
    );
}

#[test]
fn measured_reveal_keeps_the_selected_strike_or_outline_in_view() {
    let mut system = TextSystem::bundled_only();
    system
        .register_font(smudge_test::MONO_STRIKES_FONT)
        .unwrap();
    system.install();
    for (size, scale, height) in [
        (16.0, 1.0, 12.0),
        (16.0, 1.25, 20.0),
        (16.004, 1.0, 18.0),
        (8.0, 2.0, 6.0),
        (10.0, 2.0, 11.0),
    ] {
        check_measured_reveal(size, scale, height);
    }
}

#[test]
fn grayscale_strikes_leave_the_fallback_outline_in_view() {
    for (width, color_type, crc) in [(48u32, 0, 0x01d1_618du32), (24, 4, 0xd239_b5fe)] {
        let original = smudge_test::MONO_STRIKES_FONT;
        let sbix = smudge_test::table(original, b"sbix").unwrap();
        let start = sbix.as_ptr() as usize - original.as_ptr() as usize;
        let mut font = original.to_vec();
        let sbix = &mut font[start..start + sbix.len()];
        let offsets = 12 + 4;
        sbix.copy_within(offsets + 5 * 4..offsets + 6 * 4, offsets + 4 * 4);
        let png = sbix.windows(4).position(|tag| tag == b"png ").unwrap() + 4;
        sbix[png - 6..png - 4].copy_from_slice(&12i16.to_be_bytes());
        sbix[png + 16..png + 20].copy_from_slice(&width.to_be_bytes());
        sbix[png + 25] = color_type;
        sbix[png + 29..png + 33].copy_from_slice(&crc.to_be_bytes());

        let mut system = TextSystem::bundled_only();
        system.register_font(font).unwrap();
        system.install();
        check_measured_reveal(20.0, 1.0, 22.0);
    }
}

fn check_measured_reveal(size: f32, scale: f32, height: f32) {
    use smudge_core::element::RevealOrder;
    use smudge_core::style::Overflow;
    use smudge_core::widget::panel;
    use smudge_text::{RichText, Span, rich_text};
    use std::rc::Rc;

    let scene = |height: f32, reveal: bool| {
        let mut view = Harness::new(64.0, height, scale, move || {
            panel()
                .column()
                .height(px(height))
                .overflow(Overflow::Scroll)
                .on_reveal(|offset| assert!(offset.y > 0.0))
                .child(panel().height(px(40.0)).shrink(0.0))
                .child(
                    rich_text(Rc::from([Span::new(STAR, Default::default())]))
                        .font_family(FontFamily::named("Smudge Monochrome Test"))
                        .font_size(size)
                        .shrink(0.0)
                        .reveal_measured(move || {
                            reveal.then(|| {
                                (RevealOrder::now(), RichText::text_run_bounds(|| Some(0)))
                            })
                        }),
                )
                .child(panel().height(px(40.0)).shrink(0.0))
        });
        view.frame();
        view
    };
    let full = scene(128.0, false);
    let ink = full
        .ink_bounds()
        .expect("the full viewport shows the glyph");
    if size * scale == 16.0 {
        assert_eq!(ink.height(), 12.0, "native strike at {scale}");
    } else {
        assert!(ink.height() > 15.0, "the outline draws: {ink:?}");
    }
    let short = scene(height, true);
    let visible = short
        .ink_bounds()
        .expect("the reveal brings the glyph into view");
    assert_eq!(
        visible.height(),
        ink.height(),
        "scale {scale}: {visible:?} versus {ink:?}"
    );
    for y in 0..ink.height() as u32 {
        for x in 0..(64.0 * scale) as u32 {
            assert_eq!(
                short.pixel(x, visible.y0 as u32 + y),
                full.pixel(x, ink.y0 as u32 + y),
                "scale {scale}, pixel ({x}, {y})"
            );
        }
    }
}

#[test]
fn short_reveal_shows_the_colrv1_fill_inside_a_loose_clip() {
    let original = smudge_test::COLR_FONT;
    let colr = smudge_test::table(original, b"COLR").unwrap();
    let start = colr.as_ptr() as usize - original.as_ptr() as usize;
    let mut font = original.to_vec();
    let colr = &mut font[start..start + colr.len()];
    let list = u32::from_be_bytes(colr[22..26].try_into().unwrap()) as usize;
    let record = list + 5 + 2 * 7;
    colr[record..record + 4].copy_from_slice(&[0, 19, 0, 19]);
    let offset = &colr[record + 4..record + 7];
    let clip = list + u32::from_be_bytes([0, offset[0], offset[1], offset[2]]) as usize;
    colr[clip + 7..clip + 9].copy_from_slice(&2600i16.to_be_bytes());

    check_sweep_reveal(font, 1.0, 44.0, 32.0);
}

#[test]
fn short_reveal_shows_the_unclipped_colrv1_fill_at_fractional_scale() {
    check_sweep_reveal(smudge_test::COLR_FONT.to_vec(), 1.25, 32.0, 40.0);
}

fn check_sweep_reveal(font: Vec<u8>, scale: f32, short_height: f32, expected_rows: f32) {
    use smudge_core::clipboard::MemoryClipboard;
    use smudge_core::element::RevealOrder;
    use smudge_core::style::Overflow;
    use smudge_core::widget::panel;
    use smudge_text::{RichText, Span, rich_text};
    use std::rc::Rc;

    let mut system = TextSystem::bundled_only();
    system
        .register_font(font)
        .expect("the sweep test font registers");
    system.install();
    for height in [200.0, short_height] {
        let mut view = Harness::new(240.0, height, scale, || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(|_| {})
                .child(panel().height(px(250.0)).shrink(0.0))
                .child(
                    rich_text(Rc::from([Span::new(SWEEP, Default::default())]))
                        .font_family(FontFamily::named(smudge_test::COLR_FAMILY))
                        .font_size(40.0)
                        .shrink(0.0)
                        .reveal_measured(|| {
                            Some((RevealOrder::now(), RichText::text_run_bounds(|| Some(0))))
                        }),
                )
                .child(panel().height(px(200.0)).shrink(0.0))
        });
        view.app()
            .set_clipboard(Box::new(MemoryClipboard::default()));
        let rows = |view: &Harness| view.ink_bounds().map_or(0.0, |ink| ink.height());
        view.frame();
        assert_eq!(rows(&view), expected_rows, "first frame at height {height}");
        view.settle();
        assert_eq!(rows(&view), expected_rows, "settled at height {height}");
    }
}

#[test]
fn short_reveal_shows_the_clipped_tip_of_a_colrv1_triangle() {
    check_sweep_reveal(clipped_sweep_font(900, true), 1.0, 15.0, 8.0);
}

#[test]
fn short_reveal_shows_the_clipped_side_of_a_colrv1_curve() {
    check_sweep_reveal(clipped_sweep_font(500, false), 1.0, 22.0, 20.0);
}

/// Replaces the square with three points. Making its middle vertex a
/// control point turns the diagonal and bottom edge into a quadratic arc.
fn clipped_sweep_font(left: i16, middle_on_curve: bool) -> Vec<u8> {
    let original = smudge_test::COLR_FONT;
    let table_offset = |tag| {
        smudge_test::table(original, tag)
            .expect("the sweep font has the requested table")
            .as_ptr() as usize
            - original.as_ptr() as usize
    };
    let mut font = original.to_vec();
    let colr = table_offset(b"COLR");
    let list = colr
        + u32::from_be_bytes(
            font[colr + 22..colr + 26]
                .try_into()
                .expect("a ClipList offset is four bytes"),
        ) as usize;
    let record = list + 5 + 2 * 7;
    font[record..record + 4].copy_from_slice(&[0, 19, 0, 19]);
    let clip = list
        + u32::from_be_bytes([0, font[record + 4], font[record + 5], font[record + 6]]) as usize;
    let write_words = |bytes: &mut [u8], words: &[i16]| {
        for (pair, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(words) {
            *pair = value.to_be_bytes();
        }
    };
    write_words(&mut font[clip + 1..clip + 9], &[left, 0, 1102, 1000]);
    let loca = table_offset(b"loca") + 19 * 2;
    let start =
        table_offset(b"glyf") + 2 * u16::from_be_bytes([font[loca], font[loca + 1]]) as usize;
    let glyph = &mut font[start..start + 26];
    glyph.fill(0);
    write_words(&mut glyph[..14], &[1, 102, 0, 1102, 1000, 2, 0]);
    glyph[14..18].copy_from_slice(&[0x33, 0x20 | u8::from(middle_on_curve), 0x01, 102]);
    write_words(&mut glyph[18..24], &[1000, -1000, 1000]);
    font
}
