use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::paint::{GlyphRun, Shift};
use smudge_text::{TextLayout, TextStyle, TextSystem};

use super::{GlyphKey, Glyphs};
use crate::glyph_cache::MAX_INSTANCES;

fn runs(text: &str, family: Option<&'static str>) -> Vec<GlyphRun> {
    let mut style = TextStyle::default();
    if let Some(family) = family {
        style.family = smudge_text::FontFamily::named(family);
    }
    TextLayout::new(text, &style, None).paint_runs()
}

const AT: Point = Point { x: 3.0, y: 5.0 };

fn keys(glyphs: &mut Glyphs, run: &GlyphRun, color: Color) -> Vec<GlyphKey> {
    let mut keys = Vec::new();
    glyphs.place(run, AT, color, 2.0, Shift::default(), |key, _, _| {
        keys.push(key);
    });
    keys
}

#[test]
fn a_key_never_names_the_glyph_of_another_instance() {
    TextSystem::bundled_only().install();
    let mut glyphs = Glyphs::new();
    let run = runs("a", None).remove(0);
    let mut seen = std::collections::HashSet::new();
    for step in 1..=2 * MAX_INSTANCES as i16 + 5 {
        let mut run = run.clone();
        run.coords = vec![step];
        for key in keys(&mut glyphs, &run, Color::BLACK) {
            assert!(seen.insert(key), "instance {step} has the key of another");
        }
    }
    let default = keys(&mut glyphs, &run, Color::BLACK);
    assert_eq!(default, keys(&mut Glyphs::new(), &run, Color::BLACK));
}

#[test]
fn only_a_glyph_that_holds_the_text_color_is_keyed_by_it() {
    let mut system = TextSystem::bundled_only();
    system
        .register_font(smudge_test::COLR_FONT)
        .expect("the test font registers");
    system.install();
    let mut glyphs = Glyphs::new();
    let family = Some(smudge_test::COLR_FAMILY);
    let red = Color::rgb(200, 0, 0);
    let mut pixels = |text, color| {
        let run = runs(text, family).remove(0);
        let key = keys(&mut glyphs, &run, color)[0];
        let mask = glyphs.mask(key, &run, color).expect("a mask");
        assert!(mask.color, "{text} is a color glyph");
        let (tinted, first) = (mask.tinted, mask.pixels.to_vec());
        let again = glyphs
            .mask(key.tinted(color), &run, color)
            .map(|mask| mask.pixels.to_vec());
        (tinted, first, again)
    };
    let (face, star) = ("\u{1F600}", "\u{2B50}");
    let (tinted, first, _) = pixels(face, red);
    assert!(!tinted);
    assert_eq!(first, pixels(face, Color::BLACK).1);
    let (tinted, first, again) = pixels(star, red);
    assert!(tinted);
    assert_eq!(again, Some(first.clone()));
    assert_ne!(first, pixels(star, Color::BLACK).1);
}

#[test]
fn a_run_that_cannot_be_drawn_has_no_glyphs() {
    TextSystem::bundled_only().install();
    let run = runs("a", None).remove(0);
    let mut glyphs = Glyphs::new();
    assert_eq!(keys(&mut glyphs, &run, Color::BLACK).len(), 1);
    let invisible = Color::rgba(0, 0, 0, 0);
    assert_eq!(keys(&mut glyphs, &run, invisible), []);
    let huge = GlyphRun {
        size: 5000.0,
        ink_bounds: Rect::new(0.0, 0.0, 9000.0, 9000.0),
        ..run
    };
    assert_eq!(keys(&mut glyphs, &huge, Color::BLACK), []);
}

/// At a scale of 1.25 a scroll of 19.2 is 24 whole pixels, so a baseline at 30
/// lies on 13.5 of them, however much of the 30 is the place of a row.
#[test]
fn a_glyph_lies_on_the_same_pixel_whatever_part_of_it_is_a_place() {
    TextSystem::bundled_only().install();
    let mut glyphs = Glyphs::new();
    let run = runs("ag", None).remove(0);
    let mut at = |place: f32, scroll: f32, scale: f32| {
        let mut run = run.clone();
        for glyph in &mut run.glyphs {
            glyph.y = 30.0 - place;
        }
        let shift = Shift {
            place: Point { x: 0.0, y: place },
            offset: Point { x: 0.0, y: -scroll },
        };
        let mut found = Vec::new();
        let across = Point { x: 3.0, y: 0.0 };
        glyphs.place(&run, across, Color::BLACK, scale, shift, |key, x, y| {
            found.push((key, x, y));
        });
        found
    };
    assert!(at(0.0, 19.2, 1.25).iter().all(|(_, _, y)| *y == 14));
    for scale in [1.0, 1.1, 1.25, 1.3, 1.5, 2.0, 2.625] {
        for pixels in 0..60 {
            let scroll = pixels as f32 / scale;
            let flat = at(0.0, scroll, scale);
            assert_eq!(flat.len(), 2);
            assert_eq!(at(20.0, scroll, scale), flat, "{pixels} pixels at {scale}");
        }
    }
}
