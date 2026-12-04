//! Tinted image sampling, blending and damaged repaint behavior.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_cpu::{CpuRenderer, XrgbRenderer};

/// Builds an image from complete premultiplied RGBA texels.
fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> Image {
    Image::from_premultiplied_rgba(width, height, pixels.iter().flatten().copied().collect())
        .expect("the texels fill the image")
}

/// Builds a list with one image operation.
fn image_list(image: Image, tint: Option<Color>, rect: Rect) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::Image {
        rect,
        radius: Corners::ZERO,
        image,
        tint,
    });
    list.finish();
    list
}

/// Covers a square surface.
fn whole(size: u32) -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        width: size,
        height: size,
    }
}

/// Builds a frame that preserves alpha in its clear color.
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

/// Checks the observable pixels in both renderer formats.
fn assert_pixels(list: &DisplayList, size: u32, expected: &[[u8; 4]]) {
    let damage = [whole(size)];
    let externals = ExternalTable::default();
    let frame = frame(&externals, list, &damage, 1.0, Color::TRANSPARENT);
    let mut cpu = CpuRenderer::new(size, size);
    cpu.render(&frame);
    assert_eq!(cpu.pixels().as_chunks::<4>().0, expected);

    let mut xrgb = XrgbRenderer::new(size, size);
    let mut words = vec![0xff12_3456; (size * size) as usize];
    xrgb.render_into(&frame, &mut words);
    let expected: Vec<u32> = expected
        .iter()
        .map(|&[r, g, b, _]| u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
        .collect();
    assert_eq!(words, expected);
}

#[test]
fn tinted_image_uses_source_alpha_and_ignores_source_rgb() {
    for source in [
        [
            [255, 0, 0, 255],
            [0, 128, 0, 128],
            [0, 0, 0, 0],
            [0, 0, 64, 64],
        ],
        [
            [0, 0, 0, 255],
            [128, 0, 128, 128],
            [0, 0, 0, 0],
            [64, 64, 0, 64],
        ],
    ] {
        for (alpha, expected) in [
            (
                255,
                [
                    [200, 100, 50, 255],
                    [100, 50, 25, 128],
                    [0; 4],
                    [50, 25, 13, 64],
                ],
            ),
            (
                128,
                [
                    [100, 50, 25, 128],
                    [50, 25, 13, 64],
                    [0; 4],
                    [25, 13, 6, 32],
                ],
            ),
            (0, [[0; 4]; 4]),
        ] {
            let list = image_list(
                image(2, 2, &source),
                Some(Color::rgba(200, 100, 50, alpha)),
                Rect::new(0.0, 0.0, 2.0, 2.0),
            );
            assert_pixels(&list, 2, &expected);
        }
    }
}

#[test]
fn tinted_image_bilinearly_samples_alpha_before_tinting() {
    let list = image_list(
        image(
            2,
            2,
            &[
                [0, 0, 0, 0],
                [64, 0, 0, 64],
                [0, 128, 0, 128],
                [0, 0, 255, 255],
            ],
        ),
        Some(Color::rgba(200, 100, 50, 128)),
        Rect::new(0.0, 0.0, 3.0, 3.0),
    );
    assert_pixels(
        &list,
        3,
        &[
            [0, 0, 0, 0],
            [13, 6, 3, 16],
            [25, 13, 6, 32],
            [25, 13, 6, 32],
            [44, 22, 11, 56],
            [63, 31, 16, 80],
            [50, 25, 13, 64],
            [75, 38, 19, 96],
            [100, 50, 25, 128],
        ],
    );
}

#[test]
fn tinted_image_keeps_rounded_coverage_clip_and_damage_on_both_surfaces() {
    for scale in [1.0, 1.5] {
        let size = (12.0 * scale) as u32;
        let scene = |tinted: bool| {
            let mut list = DisplayList::new();
            list.push_clip(Rect::new(2.0, 1.0, 10.0, 10.0));
            list.push_op(PaintOp::Image {
                rect: Rect::new(1.0, 1.0, 11.0, 11.0),
                radius: Corners::all(4.0),
                image: if tinted {
                    image(1, 1, &[[0, 128, 0, 128]])
                } else {
                    image(1, 1, &[[50, 25, 13, 64]])
                },
                tint: tinted.then_some(Color::rgba(200, 100, 50, 128)),
            });
            list.pop_clip();
            list.finish();
            list
        };
        let tinted = scene(true);
        let reference = scene(false);
        let all = [whole(size)];
        let clear = Color::rgba(20, 40, 60, 128);
        let mut expected = CpuRenderer::new(size, size);
        expected.render(&frame(
            &ExternalTable::default(),
            &reference,
            &all,
            scale,
            clear,
        ));
        let at = |x: u32, y: u32| {
            let start = ((y * size + x) * 4) as usize;
            &expected.pixels()[start..start + 4]
        };
        assert_eq!(at(0, 0), &[10, 20, 30, 128]);
        assert_ne!(
            at((2.0 * scale) as u32, scale as u32),
            at(size / 2, size / 2)
        );
        assert_ne!(at(size / 2, size / 2), at(0, 0));

        let mut damage = Vec::new();
        for y in 0..size {
            for x in 0..size {
                damage.push(PixelRect {
                    x,
                    y,
                    width: 1,
                    height: 1,
                });
            }
        }
        let mut cpu = CpuRenderer::new(size, size);
        let mut xrgb = XrgbRenderer::new(size, size);
        let mut words = vec![0xff12_3456; (size * size) as usize];
        for area in &damage {
            let externals = ExternalTable::default();
            let frame = frame(
                &externals,
                &tinted,
                std::slice::from_ref(area),
                scale,
                clear,
            );
            cpu.render(&frame);
            xrgb.render_into(&frame, &mut words);
        }
        assert_eq!(cpu.pixels(), expected.pixels(), "scale {scale}");
        let expected_words: Vec<u32> = expected
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, _]| u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
            .collect();
        assert_eq!(words, expected_words, "scale {scale}");

        let area = PixelRect {
            x: size / 2,
            y: size / 2,
            width: 1,
            height: 1,
        };
        words.fill(0xff12_3456);
        xrgb.render_into(
            &frame(&ExternalTable::default(), &tinted, &[area], scale, clear),
            &mut words,
        );
        for (index, &word) in words.iter().enumerate() {
            if index == (area.y * size + area.x) as usize {
                assert_eq!(word, expected_words[index]);
            } else {
                assert_eq!(word, 0xff12_3456);
            }
        }
    }
}
