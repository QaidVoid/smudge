//! Behavior tests for drawing into pixels of the caller's layout.
//!
//! Every test compares the pixels with what a full repaint by [`CpuRenderer`]
//! gives, reordered to the caller's channels.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, PixelRect};
use smudge_core::paint::{DisplayList, ExternalTable};

use super::{ChannelOrder, PixelRenderer, PixelsError};
use crate::CpuRenderer;
use crate::xrgb::tests::{frame, scene};

/// A byte the padding and the untouched pixels hold.
const UNTOUCHED: u8 = 0xa7;

/// A translucent background, so the alpha of the pixels counts as well.
const CLEAR: Color = Color::rgba(17, 36, 237, 111);

/// Returns the premultiplied RGBA pixels of a full repaint of `list`.
fn full(list: &DisplayList, (width, height): (u32, u32), scale: f32) -> Vec<[u8; 4]> {
    let mut renderer = CpuRenderer::new(width, height);
    let externals = ExternalTable::default();
    let whole = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    renderer.render(&FrameOutput {
        clear_color: CLEAR,
        ..frame(&externals, list, &whole, scale)
    });
    renderer.pixels().as_chunks::<4>().0.to_vec()
}

/// Draws the parts of `list` inside `damage` with one renderer, for two
/// surfaces in turn, and checks every byte of both.
fn check(size: (u32, u32), padding: u32, scale: f32, damage: &[PixelRect]) {
    let externals = ExternalTable::default();
    let mut renderer = PixelRenderer::new();
    for (step, order) in [(1, ChannelOrder::Rgba), (4, ChannelOrder::Bgra)] {
        let list = scene(step);
        let expected = full(&list, size, scale);
        let stride = (size.0 + padding) * 4;
        let mut pixels = vec![UNTOUCHED; (stride * (size.1 - 1) + size.0 * 4) as usize];
        renderer
            .render_into(
                &FrameOutput {
                    clear_color: CLEAR,
                    ..frame(&externals, &list, damage, scale)
                },
                &mut pixels,
                size,
                stride,
                order,
            )
            .expect("the pixels hold the surface");
        for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (index as u32 % (stride / 4), index as u32 / (stride / 4));
            let drawn = damage.iter().any(|rect| {
                (rect.x..rect.x + rect.width).contains(&x)
                    && (rect.y..rect.y + rect.height).contains(&y)
            });
            let want = if drawn {
                let [red, green, blue, alpha] = expected[(y * size.0 + x) as usize];
                match order {
                    ChannelOrder::Rgba => [red, green, blue, alpha],
                    ChannelOrder::Bgra => [blue, green, red, alpha],
                }
            } else {
                [UNTOUCHED; 4]
            };
            assert_eq!(*pixel, want, "pixel ({x}, {y}) in {order:?}");
        }
    }
}

#[test]
fn damage_lands_in_padded_rows_and_nothing_else_changes() {
    let damage = [
        PixelRect {
            x: 3,
            y: 5,
            width: 30,
            height: 20,
        },
        PixelRect {
            x: 20,
            y: 20,
            width: 28,
            height: 28,
        },
    ];
    for padding in [0, 5] {
        check((48, 48), padding, 1.5, &damage);
    }
}

#[test]
fn a_large_repaint_on_several_threads_keeps_to_padded_rows() {
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: 1024,
        height: 640,
    };
    check((1024, 640), 7, 20.0, &[whole]);
}

#[test]
fn pixels_that_do_not_hold_the_frame_are_refused_and_left_alone() {
    let rect = |x, y, width, height| PixelRect {
        x,
        y,
        width,
        height,
    };
    let whole = rect(0, 0, 2, 2);
    let list = scene(1);
    for (length, size, stride, damage, reason) in [
        (15, (2, 2), 8, whole, PixelsError::Length { needed: 16 }),
        (64, (2, 2), 9, whole, PixelsError::Stride),
        (64, (2, 2), 4, whole, PixelsError::Stride),
        (
            64,
            (2, 2),
            8,
            rect(1, 0, 2, 1),
            PixelsError::Damage(rect(1, 0, 2, 1)),
        ),
        (
            64,
            (2, 2),
            8,
            rect(0, u32::MAX, 1, u32::MAX),
            PixelsError::Damage(rect(0, u32::MAX, 1, u32::MAX)),
        ),
        (0, (0, 2), 0, whole, PixelsError::Damage(whole)),
        (
            64,
            (1, u32::MAX),
            u32::MAX - 3,
            whole,
            PixelsError::Length {
                needed: u64::from(u32::MAX - 3) * u64::from(u32::MAX - 1) + 4,
            },
        ),
    ] {
        let mut pixels = vec![UNTOUCHED; length];
        let result = PixelRenderer::new().render_into(
            &frame(
                &ExternalTable::default(),
                &list,
                &[rect(0, 0, 0, 0), damage],
                1.0,
            ),
            &mut pixels,
            size,
            stride,
            ChannelOrder::Rgba,
        );
        assert_eq!(result, Err(reason));
        assert!(pixels.iter().all(|&byte| byte == UNTOUCHED), "{reason:?}");
    }
}

#[test]
fn a_surface_without_pixels_takes_an_empty_frame() {
    let result = PixelRenderer::new().render_into(
        &frame(&ExternalTable::default(), &DisplayList::new(), &[], 1.0),
        &mut [],
        (0, 4),
        0,
        ChannelOrder::Rgba,
    );
    assert_eq!(result, Ok(()));
}
