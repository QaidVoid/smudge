//! Observable native band dispatch and parity with the serial repaint.

use std::rc::Rc;

use smudge_core::image::Image;
use smudge_core::paint::{External, Shift};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_test::drawn::glyph_ops;

use super::*;
use crate::renderer::{Extent, Format, Painter};

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 640;
const DAMAGE: PixelRect = PixelRect {
    x: 11,
    y: 17,
    width: 999,
    height: 611,
};

/// Paints two fresh surfaces and reports the dispatched worker count.
fn compare(frame: &FrameOutput<'_>, limit: usize, expected_workers: usize) -> CpuRenderer {
    let mut serial = CpuRenderer::new(WIDTH, HEIGHT);
    assert_eq!(serial.render_with_workers(frame, 1), 1);
    let mut candidate = CpuRenderer::new(WIDTH, HEIGHT);
    assert_eq!(
        candidate.render_with_workers(frame, limit),
        expected_workers
    );
    assert_eq!(first_difference(&serial, &candidate), None);
    candidate
}

/// Builds a frame with transparent clear so alpha changes remain visible.
fn frame<'a>(
    list: &'a DisplayList,
    externals: &'a ExternalTable,
    damage: &'a [PixelRect],
    scale: f32,
) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals,
        damage,
        full: false,
        clear_color: Color::TRANSPARENT,
        scale,
    }
}

/// Registers a solid premultiplied external image with a non-thread-safe source.
fn external(externals: &mut ExternalTable, rect: Rect, color: [u8; 4]) -> PaintOp {
    let image = Image::from_premultiplied_rgba(1, 1, color.to_vec())
        .expect("the data holds one complete pixel");
    let source = Rc::new(std::cell::Cell::new(1));
    PaintOp::External {
        rect,
        radius: Corners::all(7.0),
        id: externals.insert(Rc::new(External::new(1, 0, Some(image), Some(source)))),
    }
}

#[test]
fn damage_below_half_a_megapixel_stays_on_the_caller() {
    let list = list_of(fill(Rect::new(0.0, 0.0, 996.0, 640.0), Color::BLACK));
    let externals = ExternalTable::default();
    for (height, workers) in [(499, 1), (500, 4)] {
        let area = PixelRect {
            width: 1000,
            height,
            ..DAMAGE
        };
        let renderer = compare(&frame(&list, &externals, &[area], 1.0), 8, workers);
        assert_eq!(pixel(&renderer, 400, 400), BLACK);
        assert_eq!(pixel(&renderer, 0, 0), [0; 4]);
    }
}

#[test]
fn overlapping_damage_below_half_a_megapixel_stays_on_the_caller() {
    let list = list_of(fill(Rect::new(0.0, 0.0, 1024.0, 640.0), Color::BLACK));
    let externals = ExternalTable::default();
    let damage = [
        PixelRect {
            width: 1000,
            height: 300,
            ..DAMAGE
        },
        PixelRect {
            y: 117,
            width: 1000,
            height: 300,
            ..DAMAGE
        },
    ];
    let result = compare(&frame(&list, &externals, &damage, 1.0), 4, 1);
    assert_eq!(pixel(&result, 400, 400), BLACK);
    assert_eq!(pixel(&result, 400, 420), [0; 4]);
}

#[test]
fn a_clipped_external_tail_replays_in_order_above_the_bands() {
    let mut list = DisplayList::new();
    let mut externals = ExternalTable::default();
    list.push_offset(Point { x: 17.0, y: 15.0 });
    list.push_clip(Rect::new(45.0, 132.0, 236.0, 451.0));
    list.push_op(external(
        &mut externals,
        Rect::new(15.0, 95.0, 275.0, 469.0),
        [140, 20, 0, 160],
    ));
    list.push_op(external(
        &mut externals,
        Rect::new(25.0, 100.0, 240.0, 418.0),
        [0, 30, 140, 192],
    ));
    list.pop_clip();
    list.pop_offset();
    list.push_op(fill(Rect::new(400.0, 52.0, 550.0, 510.0), Color::BLACK));
    list.finish();

    let result = compare(&frame(&list, &externals, &[DAMAGE], 1.0), 4, 4);
    assert_eq!(pixel(&result, 120, 220), [35, 35, 140, 232]);
    assert_eq!(pixel(&result, 61, 220), [0; 4]);
    assert_eq!(pixel(&result, 420, 220), BLACK);
}

#[test]
fn a_fractionally_clipped_external_stays_serial_and_blends_its_edges() {
    let mut list = DisplayList::new();
    let mut externals = ExternalTable::default();
    list.push_offset(Point { x: 17.0, y: 15.0 });
    list.push_clip(Rect::new(45.25, 132.5, 235.5, 451.0));
    list.push_op(external(
        &mut externals,
        Rect::new(15.0, 95.0, 275.0, 469.0),
        [140, 20, 0, 160],
    ));
    list.pop_clip();
    list.pop_offset();
    list.finish();

    let result = compare(&frame(&list, &externals, &[DAMAGE], 1.0), 4, 1);
    let interior = pixel(&result, 100, 160);
    assert_ne!(interior, [0; 4]);
    assert_eq!(pixel(&result, 61, 220), [0; 4]);
    let head = pixel(&result, 100, 147);
    let lead = pixel(&result, 62, 220);
    for (name, edge, full) in [
        ("head row", head, interior),
        ("lead column", lead, pixel(&result, 100, 220)),
    ] {
        assert!(edge < full, "{name} {edge:?} draws at least {full:?}");
        assert!(
            edge[..3].iter().any(|channel| *channel > 0) || edge[3] > 0,
            "{name} {edge:?} is empty"
        );
    }
    let corner = pixel(&result, 62, 147);
    assert!(
        corner < interior,
        "corner {corner:?} draws at least {interior:?}"
    );
}

#[test]
fn drawing_above_an_external_image_stays_in_serial_paint_order() {
    let mut list = DisplayList::new();
    let mut externals = ExternalTable::default();
    list.push_op(external(
        &mut externals,
        Rect::new(10.0, 40.0, 220.0, 520.0),
        [150, 0, 0, 160],
    ));
    list.push_op(fill(Rect::new(100.0, 80.0, 320.0, 550.0), Color::BLACK));
    list.finish();

    let result = compare(&frame(&list, &externals, &[DAMAGE], 1.0), 4, 1);
    assert_eq!(pixel(&result, 103, 350), BLACK);
    assert_eq!(pixel(&result, 40, 350), [150, 0, 0, 160]);
}

#[test]
fn an_external_image_inside_a_group_keeps_the_groups_opacity() {
    let mut list = DisplayList::new();
    let mut externals = ExternalTable::default();
    list.push_group(0.5);
    list.push_op(external(
        &mut externals,
        Rect::new(10.0, 40.0, 220.0, 520.0),
        [150, 0, 0, 160],
    ));
    list.pop_group();
    list.finish();

    let result = compare(&frame(&list, &externals, &[DAMAGE], 1.0), 4, 1);
    assert_eq!(pixel(&result, 40, 350), [75, 0, 0, 80]);
}

#[test]
fn offset_clips_glyphs_and_paths_in_nested_groups_match_across_bands() {
    TextSystem::bundled_only().install();
    let mut list = DisplayList::new();
    list.push_group(0.7);
    list.push_offset(Point {
        x: 12.325,
        y: 19.175,
    });
    list.push_clip(Rect::new(53.5, 10.1, 410.65, 416.125));
    list.push_op(fill(
        Rect::new(0.0, 13.0, 430.0, 426.0),
        Color::rgba(240, 60, 10, 130),
    ));
    list.push_group(0.65);
    list.push_offset(Point {
        x: 3.175,
        y: -6.375,
    });
    let path = Path::polygon([
        Point { x: 7.243, y: 9.57 },
        Point {
            x: 330.675,
            y: 22.412,
        },
        Point {
            x: 181.319,
            y: 445.14,
        },
    ]);
    let glow = Stroke::new(9.0, Color::rgba(200, 90, 20, 220)).with_blur(17.0);
    list.push_op(PaintOp::Path(Arc::new(
        PathPaint::filled(path, Color::rgba(4, 100, 196, 210)).with_stroke(glow),
    )));
    for y in [108.75, 236.75, 364.75] {
        let layout = TextLayout::new(
            "Ag",
            &TextStyle {
                size: 28.0,
                ..TextStyle::default()
            },
            None,
        );
        let at = Point { x: 91.325, y };
        list.extend_ops(&glyph_ops(layout.paint_runs(), at, Color::WHITE));
    }
    list.pop_offset();
    list.pop_group();
    list.pop_clip();
    list.pop_offset();
    list.pop_group();
    list.finish();

    let externals = ExternalTable::default();
    let damage = [DAMAGE];
    let frame = frame(&list, &externals, &damage, 1.25);
    for workers in [2, 4] {
        let result = compare(&frame, workers, workers);
        assert_eq!(pixel(&result, 70, 350), [0; 4]);
        assert_ne!(pixel(&result, 130, 350), [0; 4]);
    }
}

#[test]
fn an_unreadable_glyph_mask_keeps_the_frame_serial() {
    TextSystem::bundled_only().install();
    let mut run = TextLayout::new("Ag", &TextStyle::default(), None)
        .paint_runs()
        .into_iter()
        .next()
        .expect("the label shapes one run");
    run.glyphs[0].id = u32::MAX;
    let list = list_of(glyph_op(run));
    compare(
        &frame(&list, &ExternalTable::default(), &[DAMAGE], 1.0),
        4,
        1,
    );
}

#[test]
fn instance_number_reuse_during_warming_keeps_the_frame_serial() {
    TextSystem::bundled_only().install();
    let run = TextLayout::new("Ag", &TextStyle::default(), None)
        .paint_runs()
        .into_iter()
        .next()
        .expect("the label shapes one run");
    let mut list = DisplayList::new();
    for coord in 1..=crate::glyph_cache::MAX_INSTANCES + 1 {
        let mut run = run.clone();
        run.coords = vec![coord as i16];
        list.push_op(glyph_op(run));
    }
    list.finish();
    compare(
        &frame(&list, &ExternalTable::default(), &[DAMAGE], 1.0),
        4,
        1,
    );
}

/// Where the tests draw a lone run.
const AT: Point = Point { x: 30.0, y: 40.0 };

fn glyph_op(run: GlyphRun) -> PaintOp {
    glyph_ops([run], AT, Color::BLACK).remove(0)
}

fn glyph_frame_list(template: &GlyphRun, ids: &[u64]) -> DisplayList {
    let mut list = DisplayList::new();
    for (i, id) in ids.iter().enumerate() {
        let mut run = template.clone();
        run.font.id = run.font.id.wrapping_add(*id);
        let offset = Point {
            x: 40.0 * i as f32,
            y: 0.0,
        };
        for glyph in &mut run.glyphs {
            glyph.x += offset.x;
        }
        run.ink_bounds = run.ink_bounds.translated(offset);
        list.push_op(glyph_op(run));
    }
    list.finish();
    list
}

#[test]
fn warmed_bands_draw_resident_old_glyphs_and_fall_back_if_one_is_evicted() {
    use crate::draw::warm_glyphs;
    use crate::glyph_cache::GlyphCache;

    TextSystem::bundled_only().install();
    let glyph = TextLayout::new("M", &TextStyle::default(), None)
        .paint_runs()
        .into_iter()
        .next()
        .expect("a run with one glyph");
    let mut probe = GlyphCache::new();
    assert!(warm_glyphs(
        &mut probe,
        &glyph,
        AT,
        Color::BLACK,
        1.0,
        Shift::default(),
        false,
    ));
    let budget = probe.bytes();
    assert!(budget > 0);
    let mut serial = CpuRenderer::new(WIDTH, HEIGHT);
    let mut candidate = CpuRenderer::new(WIDTH, HEIGHT);
    candidate.painter.glyphs = GlyphCache::with_budget(budget);
    let externals = ExternalTable::default();
    let damage = [DAMAGE];
    for ids in [&[1][..], &[2][..], &[1, 2][..], &[2, 1, 3][..]] {
        let list = glyph_frame_list(&glyph, ids);
        let frame = frame(&list, &externals, &damage, 1.0);
        assert_eq!(serial.render_with_workers(&frame, 1), 1);
        let workers = candidate.render_with_workers(&frame, 4);
        assert_eq!(first_difference(&serial, &candidate), None);
        if ids.len() > 1 {
            assert_eq!(workers, if ids.len() == 2 { 4 } else { 1 });
        }
    }
}

/// How many paints without a use release path scratch at the latest.
const SETTLED: usize = 64;

/// A filled path whose bounds are `rect`, crossed by a stroke.
fn path_list(rect: Rect) -> DisplayList {
    let path = Path::polygon([
        Point {
            x: rect.x0,
            y: rect.y0,
        },
        Point {
            x: rect.x1,
            y: rect.y1,
        },
        Point {
            x: rect.x0,
            y: rect.y1,
        },
        Point {
            x: rect.x1,
            y: rect.y0,
        },
    ]);
    let mut list = DisplayList::new();
    list.push_offset(Point { x: 0.375, y: 0.625 });
    list.push_clip(Rect::new(3.5, 2.25, 1000.5, 611.75));
    list.push_op(PaintOp::Path(Arc::new(
        PathPaint::filled(path, Color::rgba(4, 100, 196, 210))
            .with_stroke(smudge_core::path::Stroke::new(3.0, Color::BLACK)),
    )));
    list.pop_clip();
    list.pop_offset();
    list.finish();
    list
}

/// The path scratch capacity of the caller and every worker, in bytes.
fn path_scratch(painter: &Painter) -> [usize; 4] {
    let mut held = [painter.scratch.paths.capacity(); 4];
    for (held, worker) in held[1..].iter_mut().zip(&painter.workers) {
        *held = worker.paths.capacity();
    }
    held
}

#[test]
fn idle_path_scratch_is_released_on_every_worker() {
    let externals = ExternalTable::default();
    let large = path_list(Rect::new(0.0, 0.0, 1000.0, 620.0));
    let small = path_list(Rect::new(10.0, 10.0, 30.0, 30.0));
    let plain = list_of(fill(Rect::new(0.0, 0.0, 900.0, 600.0), Color::BLACK));
    let damage = [surface_of(WIDTH, HEIGHT)];
    let mut renderer = CpuRenderer::new(WIDTH, HEIGHT);
    let drew = renderer.render_with_workers(&frame(&large, &externals, &damage, 1.0), 4);
    assert_eq!(drew, 4);
    let peak = path_scratch(&renderer.painter);
    assert!(peak.iter().all(|&held| held >= 1000 * 600 * 4), "{peak:?}");

    renderer.resize(64, 64);
    let damage = [surface_of(64, 64)];
    for _ in 0..SETTLED {
        renderer.render_with_workers(&frame(&small, &externals, &damage, 1.0), 1);
    }
    let [caller, workers @ ..] = path_scratch(&renderer.painter);
    assert!((1..64 * 64 * 4).contains(&caller), "caller holds {caller}");
    assert_eq!(workers, [0; 3]);

    for _ in 0..SETTLED {
        renderer.render_with_workers(&frame(&plain, &externals, &damage, 1.0), 1);
    }
    assert_eq!(path_scratch(&renderer.painter), [0; 4]);

    renderer.resize(WIDTH, HEIGHT);
    let mut fresh = CpuRenderer::new(WIDTH, HEIGHT);
    let damage = [surface_of(WIDTH, HEIGHT)];
    let again = frame(&large, &externals, &damage, 1.0);
    renderer.render_with_workers(&again, 4);
    fresh.render_with_workers(&again, 1);
    assert_eq!(first_difference(&fresh, &renderer), None);
}

#[test]
fn recurring_paths_keep_their_scratch() {
    let externals = ExternalTable::default();
    let path = path_list(Rect::new(0.0, 0.0, 60.0, 60.0));
    let plain = list_of(fill(Rect::new(0.0, 0.0, 60.0, 60.0), Color::BLACK));
    let damage = [surface_of(64, 64)];
    let mut renderer = CpuRenderer::new(64, 64);
    renderer.render(&frame(&path, &externals, &damage, 1.0));
    let [held, ..] = path_scratch(&renderer.painter);
    for paint in 1..=5 * SETTLED {
        let list = if paint % 8 == 0 { &path } else { &plain };
        renderer.render(&frame(list, &externals, &damage, 1.0));
        assert_eq!(path_scratch(&renderer.painter)[0], held, "paint {paint}");
    }
}

#[test]
fn a_path_repaints_the_same_bytes_from_partial_damage_and_bands() {
    let externals = ExternalTable::default();
    let list = path_list(Rect::new(5.25, 7.5, 990.25, 603.5));
    let parts = [
        PixelRect {
            height: 300,
            ..DAMAGE
        },
        PixelRect {
            y: 317,
            height: 311,
            ..DAMAGE
        },
    ];
    let mut whole = CpuRenderer::new(WIDTH, HEIGHT);
    whole.render_with_workers(&frame(&list, &externals, &[DAMAGE], 1.0), 1);
    for workers in [1, 4] {
        let result = compare(&frame(&list, &externals, &parts, 1.0), workers, workers);
        assert_eq!(first_difference(&whole, &result), None);
        let mut words = vec![0; (WIDTH * HEIGHT) as usize];
        let frame = frame(&list, &externals, &parts, 1.0);
        Painter::new().paint(
            bytemuck::cast_slice_mut(&mut words),
            Extent::packed(WIDTH, HEIGHT),
            &frame,
            Format::Xrgb,
            Some(workers),
        );
        for (word, pixel) in words.iter().zip(whole.pixels().as_chunks::<4>().0) {
            let [red, green, blue, _] = pixel.map(u32::from);
            assert_eq!(*word, red << 16 | green << 8 | blue);
        }
    }
}

/// The whole of a surface of `width` by `height` pixels.
fn surface_of(width: u32, height: u32) -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }
}
