use std::sync::Arc;

use smudge_core::geometry::{Color, Rect};
use smudge_core::paint::{FontBlob, GlyphRun, PositionedGlyph};
use vello::Scene;
use vello::kurbo::Affine;

use super::ColorCache;

#[test]
fn a_cached_palette_glyph_replays_without_repainting_when_the_text_color_changes() {
    let mut cache = ColorCache::default();
    let run = GlyphRun {
        font: FontBlob {
            id: 1,
            data: Arc::new(smudge_test::COLR_FONT),
            index: 0,
        },
        size: 18.0,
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
    assert!(cache.draw(
        &mut first,
        &run,
        Color::BLACK,
        &run.glyphs[0],
        18.0,
        Affine::IDENTITY
    ));
    let mut next = Scene::new();
    assert!(cache.draw(
        &mut next,
        &run,
        Color::rgb(128, 0, 0),
        &run.glyphs[0],
        18.0,
        Affine::IDENTITY
    ));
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

fn run() -> GlyphRun {
    GlyphRun {
        font: FontBlob {
            id: 7,
            data: Arc::new(smudge_test::COLR_FONT),
            index: 0,
        },
        size: 18.0,
        glyphs: vec![],
        embolden: 0.0,
        skew: 0.0,
        coords: vec![],
        ink_bounds: Rect::default(),
    }
}

fn glyph(id: u32) -> PositionedGlyph {
    PositionedGlyph { id, x: 0.0, y: 0.0 }
}

#[test]
fn replaying_full_previous_generations_keeps_negative_entries_bounded() {
    let mut cache = ColorCache::default();
    let run = run();
    let mut scene = Scene::new();
    let len = super::ENTRIES as u32;
    for generation in 0..4 {
        let start = 10_000 + generation * len;
        for id in start..start + len {
            assert!(!cache.draw(
                &mut scene,
                &run,
                Color::BLACK,
                &glyph(id),
                18.0,
                Affine::IDENTITY
            ));
        }
        if generation > 0 {
            let cold = cache.paints;
            for id in start - len..start {
                assert!(!cache.draw(
                    &mut scene,
                    &run,
                    Color::BLACK,
                    &glyph(id),
                    18.0,
                    Affine::IDENTITY
                ));
            }
            assert_eq!(cache.paints, cold, "old negative entries are still hits");
        }
        assert!(cache.current.entries.len() <= super::ENTRIES);
        assert!(cache.previous.entries.len() <= super::ENTRIES);
    }
    assert!(scene.encoding().draw_data.is_empty());
}

fn image(bytes: usize) -> vello::peniko::ImageData {
    use vello::peniko::{Blob, ImageAlphaType, ImageData, ImageFormat};
    ImageData {
        data: Blob::new(Arc::new(vec![0u8; bytes])),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: 1024,
        height: (bytes / 4096) as u32,
    }
}

#[test]
fn a_previous_scene_replays_without_overfilling_the_byte_budget() {
    let mut cache = ColorCache::default();
    let run = run();
    let physical = 18.0f32;
    let key = |id| {
        (
            (run.font.id, run.font.index),
            0,
            id,
            physical.to_bits(),
            18,
            true,
            None,
        )
    };
    let image = image(super::LIMIT / 2);
    for (id, at) in [(1, &mut cache.previous), (2, &mut cache.current)] {
        let mut scene = Scene::new();
        scene.draw_image(&image, Affine::IDENTITY);
        at.weight = super::scene_weight(&scene);
        at.entries.insert(
            key(id),
            Some(super::GlyphScene {
                scene,
                ink: None,
                coverage: false,
            }),
        );
    }
    let mut out = Scene::new();
    assert!(cache.draw(
        &mut out,
        &run,
        Color::BLACK,
        &glyph(1),
        physical,
        Affine::IDENTITY
    ));
    assert!(!out.encoding().draw_tags.is_empty());
    assert_eq!(cache.paints, 0);
    assert!(cache.current.weight <= super::LIMIT);
    assert!(cache.previous.weight <= super::LIMIT);
}

#[test]
fn decoded_strike_bytes_share_the_generation_budget_and_oversize_is_not_retained() {
    use skrifa::bitmap::BitmapFormat;
    let mut cache = ColorCache::default();
    let key = |index| ((7, 0), 1, BitmapFormat::Cbdt, index);
    let decoded = image(super::LIMIT / 2 + 4096);
    for index in 0..6 {
        cache.remember_strike(key(index), Some(decoded.clone()));
        assert!(cache.current.weight <= super::LIMIT);
        assert!(cache.previous.weight <= super::LIMIT);
    }
    assert_eq!(
        cache.strike(key(4)).flatten().map(|image| image.data.len()),
        Some(decoded.data.len()),
        "insufficient promotion space does not discard a decoded hit"
    );
    assert!(cache.previous.strikes.contains_key(&key(4)));
    assert!(!cache.current.strikes.contains_key(&key(4)));
    cache.remember_strike(key(8), Some(image(super::LIMIT + 4096)));
    assert!(!cache.current.strikes.contains_key(&key(8)));
    assert!(!cache.previous.strikes.contains_key(&key(8)));
}

#[test]
fn replaying_full_previous_generations_keeps_failed_strikes_without_evicting_hits() {
    use skrifa::bitmap::BitmapFormat;
    let mut cache = ColorCache::default();
    let key = |index| ((7, 0), 1, BitmapFormat::Cbdt, index);
    for generation in 0..4 {
        let start = generation * super::ENTRIES;
        for index in start..start + super::ENTRIES {
            cache.remember_strike(key(index), None);
        }
        if generation > 0 {
            for index in start - super::ENTRIES..start {
                assert!(matches!(cache.strike(key(index)), Some(None)));
            }
        }
        assert_eq!(cache.current.strikes.len(), super::ENTRIES);
        assert!(cache.previous.strikes.len() <= super::ENTRIES);
        assert_eq!(cache.current.weight + cache.previous.weight, 0);
    }
}
