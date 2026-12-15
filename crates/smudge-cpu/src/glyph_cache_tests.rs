//! Behavior tests for the glyph mask cache.

use std::sync::Arc;

use smudge_core::geometry::{Color, Point};
use smudge_core::paint::FontBlob;
use smudge_text::{FontFamily, FontWeight, TextLayout, TextStyle, TextSystem};

use crate::glyph_cache::{GlyphCache, MAX_INSTANCES, MaskKey, Pixels};

/// Installs a bundled-only system, so the masks come from the bundled fonts
/// and nothing depends on the fonts installed on the machine.
fn setup() {
    TextSystem::bundled_only().install();
}

/// A font blob and the mask keys of one glyph of the letter at `index` in the
/// text, rasterized at 64 physical pixels.
///
/// The keys differ between calls by their size, in steps of 1/64 of a pixel,
/// so each call produces a distinct cache entry whose mask is as wide and tall
/// as the same ink.
fn keys(text: &str, index: usize, count: usize) -> (FontBlob, Vec<MaskKey>) {
    let style = TextStyle::default();
    let layout = TextLayout::new(text, &style, None);
    let runs = layout.glyph_runs_at(Point { x: 0.0, y: 64.0 }, Color::BLACK);
    let run = runs.first().expect("the text has at least one run");
    let glyph = run.glyphs[index];
    let keys = (0..count)
        .map(|step| MaskKey {
            font_id: run.font.id,
            font_index: run.font.index,
            glyph_id: glyph.id,
            size: 64 * 64 + step as i32,
            native_ppem: false,
            mask_cutoff: 0,
            embolden: 0,
            skew: 0,
            subpixel: 0,
            foreground: None,
            instance: 0,
        })
        .collect();
    (clone_font_blob(&run.font), keys)
}

/// Copies a run's font into a blob that outlives the layout.
fn clone_font_blob(font: &FontBlob) -> FontBlob {
    FontBlob {
        id: font.id,
        data: Arc::clone(&font.data),
        index: font.index,
    }
}

#[test]
fn repeated_draw_hits_the_cache() {
    setup();

    let (font, keys) = keys("M", 0, 1);
    let mut cache = GlyphCache::new();

    assert!(cache.entry(keys[0], &font, &[], Color::BLACK).is_some());
    assert_eq!(cache.misses(), 1, "the first draw rasterizes the mask");
    assert_eq!(cache.hits(), 0);

    assert!(cache.entry(keys[0], &font, &[], Color::BLACK).is_some());
    assert_eq!(cache.misses(), 1, "the second draw reuses the mask");
    assert_eq!(cache.hits(), 1);

    assert!(
        cache.entry(keys[0], &font, &[], Color::BLACK).is_some()
            && cache.entry(keys[0], &font, &[], Color::BLACK).is_some(),
        "the mask stays cached"
    );
    assert_eq!(cache.hits(), 3);
    assert_eq!(cache.misses(), 1);
}

#[test]
fn a_glyph_without_outline_is_cached_as_empty() {
    setup();

    let style = TextStyle::default();
    let layout = TextLayout::new("a b", &style, None);
    let runs = layout.glyph_runs_at(Point { x: 0.0, y: 20.0 }, Color::BLACK);
    let run = runs.first().expect("the text shapes to a run");
    let font = clone_font_blob(&run.font);
    let keys: Vec<_> = run
        .glyphs
        .iter()
        .map(|glyph| MaskKey {
            font_id: run.font.id,
            font_index: run.font.index,
            glyph_id: glyph.id,
            size: 14 * 64,
            native_ppem: false,
            mask_cutoff: 0,
            embolden: 0,
            skew: 0,
            subpixel: 0,
            foreground: None,
            instance: 0,
        })
        .collect();

    let mut cache = GlyphCache::new();
    let mut empty = false;
    for key in &keys {
        let mask = cache
            .entry(*key, &font, &[], Color::BLACK)
            .expect("every glyph gets a mask");
        empty |= mask.width() == 0;
    }
    assert!(empty, "the space has no outline, so one mask is empty");
    assert_eq!(
        cache.misses(),
        keys.len() as u64,
        "each glyph rasterized once"
    );

    for key in &keys {
        assert!(cache.entry(*key, &font, &[], Color::BLACK).is_some());
    }
    assert_eq!(
        cache.misses(),
        keys.len() as u64,
        "the empty mask is cached like any other"
    );
}

#[test]
fn filling_the_budget_drops_the_older_generation() {
    setup();

    // One mask of the letter at 64 px, to size the budget in masks rather
    // than bytes.
    let (font, probe) = keys("M", 0, 1);
    let mut probe_cache = GlyphCache::new();
    probe_cache
        .entry(probe[0], &font, &[], Color::BLACK)
        .expect("the probe rasterizes");
    let mask_bytes = probe_cache.bytes();
    let mut cache = GlyphCache::with_budget(mask_bytes * 10);

    let (font, keys) = keys("M", 0, 40);
    for key in &keys {
        assert!(cache.entry(*key, &font, &[], Color::BLACK).is_some());
    }

    // Forty masks of about ten masks' worth of budget rotated the
    // generations at least three times, so the first mask has been dropped
    // from both.
    assert_eq!(cache.misses(), 40, "every distinct key rasterized once");
    let misses = cache.misses();
    assert!(
        cache.entry(keys[0], &font, &[], Color::BLACK).is_some(),
        "a dropped mask rasterizes again"
    );
    assert_eq!(cache.misses(), misses + 1, "the first mask was evicted");

    assert!(
        cache.entry(keys[39], &font, &[], Color::BLACK).is_some(),
        "the last mask rasterized"
    );
    assert_eq!(
        cache.misses(),
        misses + 1,
        "a recently rasterized mask is still cached"
    );
    assert!(
        cache.bytes() <= mask_bytes * 10,
        "the current generation stays within the budget"
    );
}

#[test]
fn a_hit_in_the_previous_generation_moves_back_to_the_current_one() {
    setup();

    let (font, probe) = keys("M", 0, 1);
    let mut probe_cache = GlyphCache::new();
    probe_cache
        .entry(probe[0], &font, &[], Color::BLACK)
        .expect("the probe rasterizes");
    let mask_bytes = probe_cache.bytes();
    let mut cache = GlyphCache::with_budget(mask_bytes * 6);

    let (font, keys) = keys("M", 0, 12);
    for key in &keys[..6] {
        cache
            .entry(*key, &font, &[], Color::BLACK)
            .expect("each mask rasterizes");
    }
    // The cache is full, so this rotation moves the first six masks into the
    // previous generation.
    cache
        .entry(keys[6], &font, &[], Color::BLACK)
        .expect("the mask rasterizes");

    // Reading the first mask brings it back to the current generation, so the
    // rotation that follows drops the second generation's masks, not this one.
    cache
        .entry(keys[0], &font, &[], Color::BLACK)
        .expect("the mask is still cached");
    for key in &keys[7..] {
        cache
            .entry(*key, &font, &[], Color::BLACK)
            .expect("each mask rasterizes");
    }

    let misses = cache.misses();
    cache
        .entry(keys[0], &font, &[], Color::BLACK)
        .expect("the mask is still cached");
    assert_eq!(cache.misses(), misses, "the mask survived the rotation");
}

/// The font, the glyph of the letter W and the variation coordinates of the
/// test variable font at `weight`.
fn variable_w(weight: f32) -> (FontBlob, u32, Vec<i16>) {
    TextSystem::bundled_only().install();
    TextSystem::with(|system| system.register_font(smudge_test::VARIABLE_FONT))
        .expect("the test font is a font");
    let style = TextStyle {
        family: FontFamily::named(smudge_test::VARIABLE_FAMILY),
        weight: FontWeight::new(weight),
        ..TextStyle::default()
    };
    let layout = TextLayout::new("W", &style, None);
    let runs = layout.glyph_runs_at(Point { x: 0.0, y: 64.0 }, Color::BLACK);
    let run = runs.first().expect("the text has a run");
    (
        clone_font_blob(&run.font),
        run.glyphs[0].id,
        run.coords.clone(),
    )
}

/// The key of `glyph` in `font` at 64 physical pixels and the instance
/// numbered `instance`.
fn variable_key(font: &FontBlob, glyph: u32, instance: u32) -> MaskKey {
    MaskKey {
        font_id: font.id,
        font_index: font.index,
        glyph_id: glyph,
        instance,
        size: 64 * 64,
        native_ppem: false,
        mask_cutoff: 0,
        embolden: 0,
        skew: 0,
        subpixel: 0,
        foreground: None,
    }
}

/// The mask bytes of `glyph` at `coords`, rasterized by a cache of its own.
fn fresh_mask(font: &FontBlob, glyph: u32, coords: &[i16]) -> Vec<u8> {
    let mut cache = GlyphCache::new();
    let instance = cache.instance(coords);
    cache
        .entry(
            variable_key(font, glyph, instance),
            font,
            coords,
            Color::BLACK,
        )
        .expect("the glyph has a mask")
        .data()
        .to_vec()
}

#[test]
fn each_instance_of_a_variable_font_gets_its_own_mask() {
    let (font, glyph, light) = variable_w(300.0);
    let (_, _, heavy) = variable_w(800.0);
    let mut cache = GlyphCache::new();

    let first = cache.instance(&light);
    let second = cache.instance(&heavy);

    let light_mask = cache
        .entry(
            variable_key(&font, glyph, first),
            &font,
            &light,
            Color::BLACK,
        )
        .expect("the glyph has a mask")
        .data()
        .to_vec();
    let heavy_mask = cache
        .entry(
            variable_key(&font, glyph, second),
            &font,
            &heavy,
            Color::BLACK,
        )
        .expect("the glyph has a mask")
        .data()
        .to_vec();
    assert_ne!(light_mask, heavy_mask);
    assert_eq!(light_mask, fresh_mask(&font, glyph, &light));
    assert_eq!(heavy_mask, fresh_mask(&font, glyph, &heavy));
    assert_eq!(
        fresh_mask(&font, glyph, &vec![0; light.len()]),
        fresh_mask(&font, glyph, &[]),
        "all zero coordinates draw the default instance"
    );
}

#[test]
fn starting_over_past_the_instance_limit_never_serves_a_stale_mask() {
    let (font, glyph, light) = variable_w(300.0);
    let (_, _, heavy) = variable_w(800.0);
    let mut cache = GlyphCache::new();

    let number = cache.instance(&light);
    cache.entry(
        variable_key(&font, glyph, number),
        &font,
        &light,
        Color::BLACK,
    );
    let default = variable_key(&font, glyph, cache.instance(&[]));
    cache.entry(default, &font, &[], Color::BLACK);
    for step in 1..=MAX_INSTANCES as i16 {
        let coords = [step * 16];
        let number = cache.instance(&coords);
        cache.entry(
            variable_key(&font, glyph, number),
            &font,
            &coords,
            Color::BLACK,
        );
    }

    let number = cache.instance(&heavy);
    let mask = cache
        .entry(
            variable_key(&font, glyph, number),
            &font,
            &heavy,
            Color::BLACK,
        )
        .expect("the glyph has a mask")
        .data()
        .to_vec();
    assert_eq!(mask, fresh_mask(&font, glyph, &heavy));

    let misses = cache.misses();
    cache.entry(default, &font, &[], Color::BLACK);
    assert_eq!(
        cache.misses(),
        misses,
        "the default instance's masks outlive a start-over"
    );
}

/// The COLR test font as a blob under its own id.
fn colr_font() -> FontBlob {
    FontBlob {
        id: u64::MAX - 1,
        data: Arc::new(smudge_test::COLR_FONT.to_vec()),
        index: 0,
    }
}

/// The key of `glyph` of the COLR test font at 32 physical pixels.
fn colr_key(glyph: u32) -> MaskKey {
    MaskKey {
        font_id: u64::MAX - 1,
        font_index: 0,
        glyph_id: glyph,
        instance: 0,
        size: 32 * 64,
        native_ppem: false,
        mask_cutoff: 0,
        embolden: 0,
        skew: 0,
        subpixel: 0,
        foreground: None,
    }
}

#[test]
fn a_color_entry_counts_four_bytes_a_pixel() {
    let font = colr_font();
    let mut cache = GlyphCache::new();
    let entry = cache
        .entry(colr_key(1), &font, &[], Color::BLACK)
        .expect("the emoji rasterizes");
    assert_eq!(entry.pixels(), Pixels::Color);
    let expected = entry.width() as usize * entry.height() as usize * 4;
    assert!(expected > 0);
    assert_eq!(cache.bytes(), expected);
}

#[test]
fn a_glyph_that_uses_the_text_color_is_cached_once_per_color() {
    let font = colr_font();
    let mut cache = GlyphCache::new();
    let red = Color::rgb(200, 0, 0);
    let blue = Color::rgb(0, 0, 200);
    let size = |cache: &mut GlyphCache, color| {
        let entry = cache
            .entry(colr_key(3), &font, &[], color)
            .expect("the star rasterizes");
        assert_eq!(entry.pixels(), Pixels::Color);
        entry.width() as usize * entry.height() as usize * 4
    };
    let red_bytes = size(&mut cache, red);
    assert_eq!(cache.bytes(), red_bytes);
    let blue_bytes = size(&mut cache, blue);
    assert_eq!(cache.bytes(), red_bytes + blue_bytes);
    let misses = cache.misses();
    size(&mut cache, red);
    assert_eq!(cache.misses(), misses, "the red star is cached");
    assert_eq!(cache.bytes(), red_bytes + blue_bytes);
}

#[test]
fn a_foreground_marker_resolves_an_image_left_in_the_previous_generation() {
    let font = colr_font();
    let key = colr_key(3);
    let red = Color::rgb(200, 0, 0);
    let blue = Color::rgb(0, 0, 200);
    let mut sizing = GlyphCache::new();
    let entry = sizing
        .entry(key, &font, &[], red)
        .expect("the star rasterizes");
    assert_eq!(entry.pixels(), Pixels::Color);
    let expected = entry.data().to_vec();
    let budget = expected.len();
    assert!(budget > 0);

    let mut cache = GlyphCache::with_budget(budget);
    assert_eq!(
        cache
            .entry(key, &font, &[], red)
            .expect("the first color")
            .data(),
        expected,
    );
    assert_ne!(
        cache
            .entry(key, &font, &[], blue)
            .expect("the second color")
            .data(),
        expected,
    );
    assert_generation_budget(&cache, budget);
    let misses = cache.misses();
    let hits = cache.hits();
    assert_eq!(
        cache
            .entry(key, &font, &[], red)
            .expect("the old color stays resident")
            .data(),
        expected,
    );
    assert_eq!(cache.misses(), misses);
    assert_eq!(cache.hits(), hits + 2);
    assert!(cache.current.contains_key(&key));
    assert!(
        cache
            .previous
            .contains_key(&super::with_foreground(key, red))
    );
    #[cfg(not(target_family = "wasm"))]
    {
        let yellow = Color::rgb(200, 200, 0);
        assert_eq!(
            cache
                .resident_entry(key, red)
                .expect("a band can read the old color")
                .data(),
            expected,
        );
        assert!(cache.resident_entry(key, yellow).is_none());
    }
    assert_generation_budget(&cache, budget);
}

#[test]
fn emboldened_color_glyphs_share_one_image() {
    let font = colr_font();
    let mut cache = GlyphCache::new();
    let plain = cache
        .entry(colr_key(1), &font, &[], Color::BLACK)
        .expect("the emoji rasterizes")
        .data()
        .to_vec();
    let bytes = cache.bytes();
    let bold = MaskKey {
        embolden: 40,
        ..colr_key(1)
    };
    let entry = cache
        .entry(bold, &font, &[], Color::BLACK)
        .expect("the emboldened emoji resolves");
    assert_eq!(entry.pixels(), Pixels::Color);
    assert!(
        entry.data() == plain,
        "embolden leaves a color glyph as it is"
    );
    assert_eq!(cache.bytes(), bytes, "the image is stored once");
    #[cfg(not(target_family = "wasm"))]
    assert!(
        cache
            .resident_entry(bold, Color::BLACK)
            .is_some_and(|entry| entry.data() == plain)
    );
}

fn assert_generation_budget(cache: &GlyphCache, budget: usize) {
    for generation in [&cache.current, &cache.previous] {
        let bytes: usize = generation.values().map(|mask| mask.data().len()).sum();
        let payloads = generation
            .values()
            .filter(|mask| !mask.data().is_empty())
            .count();
        assert!(
            bytes <= budget || payloads == 1,
            "generation held {payloads} pixel payloads with {bytes} bytes for {budget} bytes of budget"
        );
    }
    assert_eq!(
        cache.bytes(),
        cache.current.values().map(|mask| mask.data().len()).sum()
    );
}

fn vary_font(base: &FontBlob, key: MaskKey, index: u64) -> (FontBlob, MaskKey) {
    let mut blob = clone_font_blob(base);
    blob.id = blob.id.wrapping_add(index);
    let key = MaskKey {
        font_id: blob.id,
        ..key
    };
    (blob, key)
}

#[test]
fn older_hits_keep_the_payload_budget_under_repeated_rotations() {
    setup();
    let (base, keys) = keys("M", 0, 1);
    let key = keys[0];
    let mut probe = GlyphCache::new();
    let expected = probe
        .entry(key, &base, &[], Color::BLACK)
        .expect("drawable probe")
        .data()
        .to_vec();
    let budget = expected.len();
    assert!(budget > 0);

    let mut cache = GlyphCache::with_budget(budget);
    for newest in 1..16 {
        for index in (1..=newest).rev() {
            let (font, key) = vary_font(&base, key, index);
            let resident = cache.current.contains_key(&key) || cache.previous.contains_key(&key);
            let misses = cache.misses();
            let mask = cache
                .entry(key, &font, &[], Color::BLACK)
                .expect("the mark draws");
            assert_eq!(mask.data(), expected);
            assert_eq!(
                cache.misses(),
                misses + u64::from(!resident),
                "resident hits do not rasterize"
            );
            assert_generation_budget(&cache, budget);
        }
    }
}

#[test]
fn an_oversize_hit_keeps_the_small_and_large_payloads_separate() {
    setup();
    let (font, keys) = keys("M", 0, 1);
    let small = keys[0];
    let huge = MaskKey {
        size: 96 * 64,
        ..small
    };
    let mut probe = GlyphCache::new();
    let budget = probe
        .entry(small, &font, &[], Color::BLACK)
        .expect("small mask")
        .data()
        .len();
    let big_len = probe
        .entry(huge, &font, &[], Color::BLACK)
        .expect("large mask")
        .data()
        .len();
    assert!(big_len > budget);

    let mut cache = GlyphCache::with_budget(budget);
    for (key, bytes) in [
        (huge, big_len),
        (small, budget),
        (huge, big_len),
        (small, budget),
    ] {
        assert_eq!(
            cache
                .entry(key, &font, &[], Color::BLACK)
                .expect("mask stays drawable")
                .data()
                .len(),
            bytes
        );
        assert_generation_budget(&cache, budget);
    }
    assert_eq!(cache.misses(), 2);
}

#[test]
fn empty_masks_bound_metadata_even_without_pixel_payloads() {
    use crate::glyph_cache::GlyphMask;

    setup();
    let (base, keys) = keys("a b", 1, 1);
    let key = keys[0];
    let records = 8;
    let budget = records * std::mem::size_of::<(MaskKey, GlyphMask)>();
    let mut cache = GlyphCache::with_budget(budget);
    let mut peak_by_generation = 0;
    let mut peak_live = 0;
    let mut peak_slots = 0;
    for batch in 0..16 {
        for index in 1..=32 {
            let (font, key) = vary_font(&base, key, batch * 32 + index);
            assert!(
                cache
                    .entry(key, &font, &[], Color::BLACK)
                    .expect("space has a mask")
                    .data()
                    .is_empty()
            );
            let misses = cache.misses();
            assert!(
                cache
                    .entry(key, &font, &[], Color::BLACK)
                    .expect("space remains resident")
                    .data()
                    .is_empty()
            );
            assert_eq!(cache.misses(), misses);
        }
        peak_by_generation = peak_by_generation
            .max(cache.current.len())
            .max(cache.previous.len());
        peak_live = peak_live.max(cache.current.len() + cache.previous.len());
        peak_slots = peak_slots.max(cache.current.capacity() + cache.previous.capacity());
        assert_generation_budget(&cache, budget);
        assert_eq!(cache.bytes(), 0);
        assert!(cache.previous.values().all(|mask| mask.data().is_empty()));
    }
    println!(
        "peak empty masks: {peak_by_generation} in one generation, {peak_live} live, {peak_slots} hash slots, {} bytes of live records, zero pixel bytes",
        peak_live * std::mem::size_of::<(MaskKey, GlyphMask)>(),
    );
    assert!(
        peak_by_generation <= records,
        "empty records grew beyond their generation limit"
    );
}
