use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::paint::GlyphRun;
use smudge_text::{TextLayout, TextStyle, TextSystem};

use super::{GlyphKey, Glyphs};
use crate::glyph_cache::MAX_INSTANCES;

fn runs(text: &str, family: Option<&'static str>, color: Color) -> Vec<GlyphRun> {
    let mut style = TextStyle::default();
    if let Some(family) = family {
        style.family = smudge_text::FontFamily::named(family);
    }
    TextLayout::new(text, &style, None).glyph_runs_at(Point { x: 3.0, y: 5.0 }, color)
}

fn keys(glyphs: &mut Glyphs, run: &GlyphRun) -> Vec<GlyphKey> {
    let mut keys = Vec::new();
    glyphs.place(run, 2.0, Point::default(), |key, _, _| keys.push(key));
    keys
}

#[test]
fn a_key_never_names_the_glyph_of_another_instance() {
    TextSystem::bundled_only().install();
    let mut glyphs = Glyphs::new();
    let run = runs("a", None, Color::BLACK).remove(0);
    let mut seen = std::collections::HashSet::new();
    for step in 1..=2 * MAX_INSTANCES as i16 + 5 {
        let mut run = run.clone();
        run.coords = vec![step];
        for key in keys(&mut glyphs, &run) {
            assert!(seen.insert(key), "instance {step} has the key of another");
        }
    }
    let default = keys(&mut glyphs, &run);
    assert_eq!(default, keys(&mut Glyphs::new(), &run));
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
        let run = runs(text, family, color).remove(0);
        let key = keys(&mut glyphs, &run)[0];
        let mask = glyphs.mask(key, &run).expect("a mask");
        assert!(mask.color, "{text} is a color glyph");
        let (tinted, first) = (mask.tinted, mask.pixels.to_vec());
        let again = glyphs
            .mask(key.tinted(color), &run)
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
    let run = runs("a", None, Color::BLACK).remove(0);
    let mut glyphs = Glyphs::new();
    assert_eq!(keys(&mut glyphs, &run).len(), 1);
    let invisible = GlyphRun {
        color: Color::rgba(0, 0, 0, 0),
        ..run.clone()
    };
    assert_eq!(keys(&mut glyphs, &invisible), []);
    let huge = GlyphRun {
        size: 5000.0,
        ink_bounds: Rect::new(0.0, 0.0, 9000.0, 9000.0),
        ..run
    };
    assert_eq!(keys(&mut glyphs, &huge), []);
}
