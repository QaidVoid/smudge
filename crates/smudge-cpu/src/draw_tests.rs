//! Pixel-level behavior of blurred rounded rectangles on CPU surfaces.

use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{
    DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph, Shift,
};

use super::GlyphPlacement;
use crate::{CpuRenderer, XrgbRenderer};

const WIDTH: u32 = 96;
const HEIGHT: u32 = 80;
const RECT: Rect = Rect::new(24.0, 20.0, 72.0, 60.0);
const COLOR: Color = Color::rgba(130, 75, 220, 200);
const FULL: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: WIDTH,
    height: HEIGHT,
};

fn shadow(radius: f32, blur: f32) -> PaintOp {
    PaintOp::Shadow {
        rect: RECT,
        radius,
        blur,
        color: COLOR,
    }
}

fn list_of(op: PaintOp) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(op);
    list.finish();
    list
}

fn frame<'a>(
    externals: &'a ExternalTable,
    list: &'a DisplayList,
    damage: &'a [PixelRect],
    scale: f32,
    clear_color: Color,
) -> FrameOutput<'a> {
    FrameOutput {
        externals,
        list,
        damage,
        full: false,
        clear_color,
        scale,
    }
}

fn render(op: PaintOp, scale: f32) -> CpuRenderer {
    let mut renderer = CpuRenderer::new(WIDTH, HEIGHT);
    renderer.render(&frame(
        &ExternalTable::default(),
        &list_of(op),
        &[FULL],
        scale,
        Color::TRANSPARENT,
    ));
    renderer
}

fn pixel(renderer: &CpuRenderer, x: u32, y: u32) -> [u8; 4] {
    let index = ((y * WIDTH + x) * 4) as usize;
    renderer.pixels()[index..index + 4]
        .try_into()
        .expect("a pixel has four channels")
}

#[test]
fn shadow_zero_blur_matches_rounded_fill() {
    let rect = Rect::new(12.25, 10.75, 52.5, 45.25);
    for scale in [1.0, 1.5] {
        for radius in [0.0, 6.0, 40.0, -3.0, f32::NAN] {
            let shadow = render(
                PaintOp::Shadow {
                    rect,
                    radius,
                    blur: 0.0,
                    color: COLOR,
                },
                scale,
            );
            let fill = render(
                PaintOp::FillRect {
                    rect,
                    radius: Corners::all(radius),
                    brush: COLOR.into(),
                },
                scale,
            );
            assert_eq!(
                shadow.pixels(),
                fill.pixels(),
                "scale={scale}, radius={radius}"
            );
        }
    }
}

/// The area of pixel `(x, y)` inside `rect` once scaled by `scale`, as an
/// alpha out of 255.
fn area_alpha(rect: Rect, scale: f32, x: u32, y: u32) -> u8 {
    let overlap = |start: f32, end: f32, at: u32| {
        ((end * scale).min(at as f32 + 1.0) - (start * scale).max(at as f32)).clamp(0.0, 1.0)
    };
    (overlap(rect.x0, rect.x1, x) * overlap(rect.y0, rect.y1, y) * 255.0 + 0.5) as u8
}

#[test]
fn a_square_fill_covers_every_pixel_by_its_area() {
    let square = |x0, y0, x1, y1, scale| {
        let rect = Rect::new(x0, y0, x1, y1);
        let renderer = render(
            PaintOp::FillRect {
                rect,
                radius: Corners::ZERO,
                brush: Color::BLACK.into(),
            },
            scale,
        );
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(
                    pixel(&renderer, x, y),
                    [0, 0, 0, area_alpha(rect, scale, x, y)],
                    "{rect:?} at {scale}, pixel ({x}, {y})"
                );
            }
        }
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
            .map(|(x, y)| pixel(&renderer, (x * scale) as u32, (y * scale) as u32)[3])
    };
    assert_eq!(square(0.875, 0.875, 4.125, 4.125, 1.0), [4; 4]);
    assert_eq!(square(0.5, 0.5, 4.5, 4.5, 1.0), [64; 4]);
    for scale in [1.0, 1.25, 1.5] {
        for shift in [0.0, 0.7, 3.3] {
            square(0.9 + shift, 1.9 + shift, 6.1 + shift, 5.2 + shift, scale);
        }
        square(2.7, 0.9, 2.8, 5.1, scale);
    }
}

#[test]
fn a_square_corner_beside_rounded_ones_covers_its_area() {
    let rect = Rect::new(0.875, 0.875, 20.125, 20.125);
    let mixed = render(
        PaintOp::FillRect {
            rect,
            radius: Corners {
                top_left: 0.0,
                ..Corners::all(6.0)
            },
            brush: Color::BLACK.into(),
        },
        1.0,
    );
    let rounded = render(
        PaintOp::FillRect {
            rect,
            radius: Corners::all(6.0),
            brush: Color::BLACK.into(),
        },
        1.0,
    );
    for y in 0..22 {
        for x in 0..22 {
            let expected = if x < 7 && y < 7 {
                [0, 0, 0, area_alpha(rect, 1.0, x, y)]
            } else {
                pixel(&rounded, x, y)
            };
            assert_eq!(pixel(&mixed, x, y), expected, "pixel ({x}, {y})");
        }
    }
}

#[test]
fn shadow_negative_and_nonfinite_blur_match_zero() {
    let zero = render(shadow(12.0, 0.0), 1.0);
    for blur in [-12.0, f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
        let invalid = render(shadow(12.0, blur), 1.0);
        assert_eq!(invalid.pixels(), zero.pixels(), "blur={blur}");
    }
}

#[test]
fn shadow_blur_is_symmetric_about_both_axes() {
    let renderer = render(shadow(12.0, 12.0), 1.0);
    assert!(pixel(&renderer, 48, 40)[3] > 190);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let alpha = pixel(&renderer, x, y)[3];
            assert!(
                alpha.abs_diff(pixel(&renderer, WIDTH - 1 - x, y)[3]) <= 1,
                "horizontal reflection at ({x}, {y})"
            );
            assert!(
                alpha.abs_diff(pixel(&renderer, x, HEIGHT - 1 - y)[3]) <= 1,
                "vertical reflection at ({x}, {y})"
            );
        }
    }
}

#[test]
fn shadow_alpha_falls_off_outside_the_edge() {
    let renderer = render(shadow(12.0, 12.0), 1.0);
    let mut previous = pixel(&renderer, 48, 40)[3];
    for x in [72, 74, 76, 78, 80] {
        let sample = pixel(&renderer, x, 40);
        assert!(
            sample[3] > 0 && sample[3] < previous,
            "x={x}, sample={sample:?}"
        );
        for (actual, channel) in sample[..3].iter().zip([COLOR.r, COLOR.g, COLOR.b]) {
            let expected = ((u32::from(channel) * u32::from(sample[3]) + 127) / 255) as u8;
            assert!(actual.abs_diff(expected) <= 1);
        }
        previous = sample[3];
    }
    assert_eq!(pixel(&renderer, 0, 40), [0; 4]);
    assert_eq!(pixel(&renderer, 95, 40), [0; 4]);
}

#[test]
fn shadow_rounded_corners_reduce_corner_alpha() {
    let square = render(shadow(0.0, 12.0), 1.0);
    let rounded = render(shadow(16.0, 12.0), 1.0);
    let square_corner = pixel(&square, 24, 20)[3];
    let rounded_corner = pixel(&rounded, 24, 20)[3];
    assert!(square_corner > rounded_corner + 20);
    assert!(pixel(&square, 48, 40)[3].abs_diff(pixel(&rounded, 48, 40)[3]) <= 2);
}

#[test]
fn shadow_replays_offsets_clips_groups_and_damage_on_both_surfaces() {
    let offset = Point { x: 3.25, y: -1.5 };
    let clip = Rect::new(15.0, 16.0, 70.0, 56.0);
    let mut scoped = DisplayList::new();
    scoped.push_offset(offset);
    scoped.push_clip(clip);
    scoped.push_group(0.6);
    scoped.push_op(shadow(12.0, 12.0));
    scoped.pop_group();
    scoped.pop_clip();
    scoped.pop_offset();
    scoped.finish();
    let mut translated = DisplayList::new();
    translated.push_clip(clip.translated(offset));
    translated.push_group(0.6);
    translated.push_op(PaintOp::Shadow {
        rect: RECT.translated(offset),
        radius: 12.0,
        blur: 12.0,
        color: COLOR,
    });
    translated.pop_group();
    translated.pop_clip();
    translated.finish();
    let tiles = [
        PixelRect {
            x: 0,
            y: 0,
            width: 43,
            height: 37,
        },
        PixelRect {
            x: 43,
            y: 0,
            width: WIDTH - 43,
            height: 37,
        },
        PixelRect {
            x: 0,
            y: 37,
            width: 43,
            height: HEIGHT - 37,
        },
        PixelRect {
            x: 43,
            y: 37,
            width: WIDTH - 43,
            height: HEIGHT - 37,
        },
    ];
    let mut expected = CpuRenderer::new(WIDTH, HEIGHT);
    expected.render(&frame(
        &ExternalTable::default(),
        &translated,
        &[FULL],
        1.25,
        Color::WHITE,
    ));
    let externals = ExternalTable::default();
    let tiled_frame = frame(&externals, &scoped, &tiles, 1.25, Color::WHITE);
    let mut tiled = CpuRenderer::new(WIDTH, HEIGHT);
    tiled.render(&tiled_frame);
    assert!(
        expected
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| *pixel != [255; 4])
    );
    assert_eq!(tiled.pixels(), expected.pixels());
    let mut xrgb = XrgbRenderer::new(WIDTH, HEIGHT);
    let mut words = vec![0; (WIDTH * HEIGHT) as usize];
    xrgb.render_into(&tiled_frame, &mut words);
    for (index, (&word, pixel)) in words
        .iter()
        .zip(expected.pixels().as_chunks::<4>().0)
        .enumerate()
    {
        let expected = u32::from(pixel[0]) << 16 | u32::from(pixel[1]) << 8 | u32::from(pixel[2]);
        assert_eq!(word, expected, "pixel {index}");
    }
}

#[test]
fn a_frame_without_layers_frees_the_buffers_of_earlier_ones() {
    use super::Layers;

    let spare = |layers: &Layers| layers.spare.iter().map(Vec::capacity).sum::<usize>();
    let mut layers = Layers::new();
    let mut pixels = vec![0; FULL.area() as usize * 4];
    let mut glyphs = crate::glyph_cache::GlyphCache::new();
    let mut paths = super::PathScratch::default();
    let mut base = super::Canvas {
        pixels: &mut pixels,
        width: WIDTH,
        left: 0,
        top: 0,
        surface: (WIDTH, HEIGHT),
        scale: 1.0,
        glyphs: super::GlyphMasks::Live(&mut glyphs),
        externals: None,
        paths: &mut paths,
        glows: &[],
        turn: None,
    };

    layers.open(Some(FULL), 0.5);
    layers.close(&mut base);
    layers.settle();
    assert!(
        spare(&layers) >= FULL.area() as usize * 4,
        "a fade keeps its buffer"
    );

    let small = PixelRect {
        x: 0,
        y: 0,
        width: 4,
        height: 4,
    };
    layers.open(Some(small), 0.5);
    layers.close(&mut base);
    layers.settle();
    assert!(
        spare(&layers) < FULL.area() as usize * 4,
        "a smaller frame shrinks it"
    );

    layers.settle();
    assert_eq!(spare(&layers), 0, "a frame without layers frees it");
}

#[test]
fn a_glyph_keeps_its_row_on_both_sides_of_the_start_of_the_surface() {
    let run = GlyphRun {
        font: FontBlob {
            id: 0,
            data: Arc::new(Vec::new()),
            index: 0,
        },
        size: 16.0,
        glyphs: vec![PositionedGlyph {
            id: 1,
            x: 0.0,
            y: 0.5,
        }],
        embolden: 0.0,
        skew: 0.0,
        coords: Vec::new(),
        ink_bounds: Rect::default(),
    };
    let row = |down: f32| {
        let mut shift = Shift::default();
        shift.push_offset(Point { x: 0.0, y: down });
        let placement = GlyphPlacement::new(&run, Point::default(), Color::BLACK, 1.0, shift)
            .expect("a run that draws");
        let row = placement
            .positions(0)
            .map(|(_, _, y)| y as f32 - down)
            .next();
        row.expect("a glyph")
    };
    for down in [-9.0, -1.0, 0.0, 9.0] {
        assert_eq!(row(down), 1.0, "{down} pixels down");
    }
}

/// Blends one channel by a plain division.
fn mixed(source: u8, target: u8, alpha: u32) -> u8 {
    let sum = u32::from(source) * alpha + u32::from(target) * (255 - alpha) + 127;
    (sum / 255) as u8
}

#[test]
fn blending_two_channels_at_once_changes_no_byte() {
    for source in 0..=255u8 {
        for below in [0, 1, 40, 127, 128, 200, 254, 255, source] {
            for alpha in 0..=255u32 {
                let color = Color::rgb(source, !source, below);
                let before = [below, source, !below, !below];
                let mut target = before;
                super::blend(&mut target, color, alpha);
                let expected = [
                    mixed(source, below, alpha),
                    mixed(!source, source, alpha),
                    mixed(below, !below, alpha),
                    mixed(255, !below, alpha),
                ];
                assert_eq!(target, expected, "{color:?} at {alpha} over {before:?}");
            }
        }
    }
}

#[test]
fn a_mask_scales_its_coverage_by_the_alpha_of_the_ink() {
    let coverage: Vec<u8> = (0..=255).collect();
    for alpha in 0..=255 {
        let ink = Color::rgba(200, 40, 90, alpha);
        let mut row = [[7, 130, 250, 255]; 256];
        super::blend_mask(&mut row, ink, &coverage);
        for (pixel, coverage) in row.iter().zip(&coverage) {
            let part = (u32::from(*coverage) * u32::from(alpha) + 127) / 255;
            let expected = [
                mixed(200, 7, part),
                mixed(40, 130, part),
                mixed(90, 250, part),
                255,
            ];
            assert_eq!(*pixel, expected, "coverage {coverage} at {alpha}");
        }
    }
}
