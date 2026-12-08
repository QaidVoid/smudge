//! Pixel-level behavior of blurred rounded rectangles on CPU surfaces.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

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
                    color: COLOR,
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
    let mut paths = Vec::new();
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
