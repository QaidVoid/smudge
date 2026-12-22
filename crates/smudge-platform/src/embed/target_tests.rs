//! Tests for the targets of a host and what they still show.

use proptest::prelude::*;
use smudge_core::App;
use smudge_core::app::{AppConfig, RepaintMode};
use smudge_core::geometry::{Color, PixelRect, Size};
use smudge_core::widget::panel;

use super::{BadTarget, Frames, PixelFormat, PixelTarget, Presentation};

const SIZE: (u32, u32) = (6, 4);
const PIXELS: usize = (SIZE.0 * SIZE.1) as usize;

fn check(length: usize, size: (u32, u32), stride: u32) -> Result<(), BadTarget> {
    PixelTarget {
        pixels: &mut vec![0; length],
        width: size.0,
        height: size.1,
        stride,
        format: PixelFormat::Xrgb8888,
        age: 0,
    }
    .check(SIZE)
}

#[test]
fn the_last_row_of_a_target_needs_no_padding() {
    assert_eq!(check(32 * 3 + 24, SIZE, 32), Ok(()));
    assert_eq!(
        check(32 * 3 + 23, SIZE, 32),
        Err(BadTarget::Length { needed: 120 })
    );
}

#[test]
fn a_target_of_another_size_or_with_a_bad_stride_is_turned_down() {
    let target = (4, 6);
    assert_eq!(
        check(1000, target, 24),
        Err(BadTarget::Size {
            surface: SIZE,
            target
        })
    );
    assert_eq!(check(1000, SIZE, 20), Err(BadTarget::Stride));
    assert_eq!(check(1000, SIZE, 26), Err(BadTarget::Stride));
    let needed = u64::from(u32::MAX - 3) * 3 + 24;
    let needed = usize::try_from(needed).unwrap_or(usize::MAX);
    assert_eq!(
        check(1000, SIZE, u32::MAX - 3),
        Err(BadTarget::Length { needed })
    );
}

/// A buffer of the host, with the pixels it holds and the shown frame it holds
/// them from.
#[derive(Clone)]
struct Buffer {
    pixels: [u32; PIXELS],
    frame: Option<usize>,
}

fn rects() -> impl Strategy<Value = Vec<PixelRect>> {
    let rect = (0..SIZE.0, 0..SIZE.1).prop_flat_map(|(x, y)| {
        (1..=SIZE.0 - x, 1..=SIZE.1 - y).prop_map(move |(width, height)| PixelRect {
            x,
            y,
            width,
            height,
        })
    });
    prop::collection::vec(rect, 0..3)
}

/// What the host does with one frame.
#[derive(Clone, Copy, Debug)]
enum Outcome {
    Shown,
    Discarded,
    Unreported,
    Stale,
}

fn outcome() -> impl Strategy<Value = Outcome> {
    prop_oneof![
        5 => Just(Outcome::Shown),
        2 => Just(Outcome::Discarded),
        1 => Just(Outcome::Unreported),
        1 => Just(Outcome::Stale),
    ]
}

proptest! {
    /// Each frame repaints its damage in a color of its own, so a buffer that
    /// missed a frame holds a color the scene does not.
    #[test]
    fn every_buffer_ends_up_as_the_frame_whatever_became_of_the_others(
        frames in prop::collection::vec((rects(), 0..3_usize, outcome(), any::<bool>()), 1..40),
        counts_empty in any::<bool>(),
    ) {
        let surface = App::new(
            AppConfig {
                viewport: Size::new(1.0, 1.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            panel,
        )
        .root_surface();
        let mut state = Frames::new(SIZE);
        let mut buffers = vec![Buffer { pixels: [u32::MAX; PIXELS], frame: None }; 3];
        let mut scene = [0; PIXELS];
        let mut shown = 0;
        let mut screen = [u32::MAX; PIXELS];
        let mut earlier = None;
        for (at, (damage, buffer, outcome, changed)) in frames.into_iter().enumerate() {
            fill(&mut scene, &damage, at as u32 + 1);
            if changed {
                state.reset();
            }
            let buffer = &mut buffers[buffer];
            let age = buffer.frame.map_or(0, |frame| (shown - frame).min(255) as u8);
            state.begin(&damage, false, age);
            let rendered = state.rendered(surface);
            for rect in rendered.written {
                copy(&mut buffer.pixels, &scene, *rect);
            }
            prop_assert_eq!(buffer.pixels, scene);
            let mut next = screen;
            for rect in rendered.damage {
                copy(&mut next, &scene, *rect);
            }
            prop_assert_eq!(next, scene);
            let token = rendered.token;
            let empty = rendered.damage.is_empty();
            buffer.frame = None;
            match outcome {
                Outcome::Shown => {
                    prop_assert!(!state.presented(token, Presentation::Shown));
                    prop_assert!(!state.presented(token, Presentation::Discarded));
                    if !empty || counts_empty {
                        shown += 1;
                    }
                    buffer.frame = Some(shown - 1);
                    screen = scene;
                }
                Outcome::Discarded => {
                    prop_assert_eq!(state.presented(token, Presentation::Discarded), !empty);
                }
                Outcome::Unreported => {}
                Outcome::Stale => if let Some(earlier) = earlier {
                    prop_assert!(!state.presented(earlier, Presentation::Shown));
                },
            }
            earlier = Some(token);
        }
    }
}

fn fill(pixels: &mut [u32; PIXELS], rects: &[PixelRect], color: u32) {
    let colors = [color; PIXELS];
    for &rect in rects {
        copy(pixels, &colors, rect);
    }
}

fn copy(to: &mut [u32; PIXELS], from: &[u32; PIXELS], rect: PixelRect) {
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            let at = (y * SIZE.0 + x) as usize;
            to[at] = from[at];
        }
    }
}
