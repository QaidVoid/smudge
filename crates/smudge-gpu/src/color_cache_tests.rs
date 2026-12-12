use std::sync::Arc;

use smudge_core::geometry::{Color, Rect};
use smudge_core::paint::{FontBlob, GlyphRun, PositionedGlyph};
use vello::Scene;
use vello::kurbo::Affine;

use super::ColorCache;

#[test]
fn a_cached_palette_glyph_replays_without_repainting_when_the_text_color_changes() {
    let mut cache = ColorCache::default();
    let mut run = GlyphRun {
        font: FontBlob {
            id: 1,
            data: Arc::new(smudge_test::COLR_FONT),
            index: 0,
        },
        size: 18.0,
        color: Color::BLACK,
        glyphs: vec![PositionedGlyph {
            id: 1,
            x: 0.0,
            y: 0.0,
        }],
        embolden: 0.0,
        skew: 0.0,
        coords: vec![],
        ink_bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
    };
    let mut first = Scene::new();
    assert!(cache.draw(&mut first, &run, &run.glyphs[0], 18.0, Affine::IDENTITY));
    run.color = Color::rgb(128, 0, 0);
    let mut next = Scene::new();
    assert!(cache.draw(&mut next, &run, &run.glyphs[0], 18.0, Affine::IDENTITY));
    assert_eq!(
        cache.paints, 1,
        "only the cold glyph traverses its paint graph"
    );
    assert_eq!(first.encoding().draw_data, next.encoding().draw_data);
}

#[test]
fn an_old_failed_strike_is_evicted_without_counting_on_pixel_bytes() {
    let mut cache = ColorCache::default();
    let key = |i| ((1, 0), 1, skrifa::bitmap::BitmapFormat::Cbdt, i);
    for i in 0..=2 * super::ENTRIES {
        cache.remember_strike(key(i), None);
    }
    assert!(!cache.previous.strikes.contains_key(&key(0)));
    assert!(cache.previous.strikes.contains_key(&key(super::ENTRIES)));
    assert!(cache.current.strikes.contains_key(&key(2 * super::ENTRIES)));
    assert_eq!(cache.current.weight + cache.previous.weight, 0);
}
