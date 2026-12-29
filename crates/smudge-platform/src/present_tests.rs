//! Tests for drawing or copying a frame into the window buffer and for
//! choosing the region a present has to carry.

use std::rc::Rc;

use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use smudge_core::paint::{DisplayList, ExternalTable, FrameKey, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Shadow, px};
use smudge_core::widget::panel;
use smudge_cpu::{CpuRenderer, XrgbRenderer};
use smudge_widgets::{ScrollExt, column, scroll};

use super::{
    COLORS, CpuFrames, DamageHistory, Held, copy_rect, damage_region, draw_direct, present_skipped,
    tint_rects,
};

/// Returns a one-pixel rectangle at the given position, so tests can tell
/// rectangles apart by their position.
fn rect(x: u32, y: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width: 1,
        height: 1,
    }
}

#[test]
fn copy_rect_writes_only_the_rect() {
    let mut source = Vec::new();
    for y in 0..3u32 {
        for x in 0..4u32 {
            source.extend_from_slice(&[x as u8, y as u8, 32, 255]);
        }
    }
    let mut destination = [0x00aa_bbcc_u32; 12];

    copy_rect(
        &source,
        4,
        &mut destination,
        PixelRect {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        },
        COLORS,
    );

    assert_eq!(&destination[..4], &[0x00aa_bbcc; 4]);
    assert_eq!(
        &destination[4..8],
        &[0x00aa_bbcc, 0x0001_0120, 0x0002_0120, 0x00aa_bbcc]
    );
    assert_eq!(
        &destination[8..12],
        &[0x00aa_bbcc, 0x0001_0220, 0x0002_0220, 0x00aa_bbcc]
    );
}

#[test]
fn copy_rect_drops_the_alpha_channel() {
    let source = [200, 150, 100, 77];
    let mut destination = [0_u32; 1];

    copy_rect(
        &source,
        1,
        &mut destination,
        PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        COLORS,
    );

    assert_eq!(destination, [0x00c8_9664]);
}

#[test]
fn unknown_ages_copy_everything() {
    let history = DamageHistory::default();
    let mut out = Vec::new();

    for age in [0_u8, 4, 200] {
        assert!(!damage_region(
            age,
            &[rect(0, 0)],
            false,
            &history,
            &mut out
        ));
        assert!(out.is_empty());
    }
}

#[test]
fn a_full_current_frame_copies_everything() {
    let history = DamageHistory::default();
    let mut out = Vec::new();

    for age in [1_u8, 2, 3] {
        assert!(!damage_region(age, &[rect(0, 0)], true, &history, &mut out));
        assert!(out.is_empty());
    }
}

#[test]
fn age_one_presents_only_the_current_damage() {
    let mut history = DamageHistory::default();
    history.push(&[rect(9, 9)], false);
    let mut out = Vec::new();

    assert!(damage_region(1, &[rect(3, 4)], false, &history, &mut out));
    assert_eq!(out, [rect(3, 4)]);
}

#[test]
fn older_ages_add_the_damage_of_the_frames_they_cover() {
    let mut history = DamageHistory::default();
    history.push(&[rect(9, 9)], false);
    history.push(&[rect(1, 0)], false);
    history.push(&[rect(2, 0)], false);
    let mut out = Vec::new();

    assert!(damage_region(2, &[rect(0, 0)], false, &history, &mut out));
    assert_eq!(out, [rect(0, 0), rect(2, 0)]);

    assert!(damage_region(3, &[rect(0, 0)], false, &history, &mut out));
    assert_eq!(out, [rect(0, 0), rect(2, 0), rect(1, 0)]);
}

#[test]
fn age_one_ignores_a_full_previous_frame() {
    let mut history = DamageHistory::default();
    history.push(&[rect(0, 0)], true);
    let mut out = Vec::new();

    assert!(damage_region(1, &[rect(1, 1)], false, &history, &mut out));
    assert_eq!(out, [rect(1, 1)]);
}

#[test]
fn a_full_previous_frame_copies_everything_for_the_ages_it_covers() {
    let mut history = DamageHistory::default();
    history.push(&[rect(1, 0)], false);
    history.push(&[rect(2, 0)], true);
    let mut out = Vec::new();

    assert!(!damage_region(2, &[rect(0, 0)], false, &history, &mut out));
    assert!(out.is_empty());
    assert!(!damage_region(3, &[rect(0, 0)], false, &history, &mut out));
    assert!(out.is_empty());
}

#[test]
fn a_full_second_previous_frame_only_blocks_age_three() {
    let mut history = DamageHistory::default();
    history.push(&[rect(1, 0)], true);
    history.push(&[rect(2, 0)], false);
    let mut out = Vec::new();

    assert!(damage_region(2, &[rect(0, 0)], false, &history, &mut out));
    assert_eq!(out, [rect(0, 0), rect(2, 0)]);
    assert!(!damage_region(3, &[rect(0, 0)], false, &history, &mut out));
    assert!(out.is_empty());
}

#[test]
fn a_full_third_previous_frame_blocks_no_age() {
    let mut history = DamageHistory::default();
    history.push(&[rect(3, 0)], true);
    history.push(&[rect(2, 0)], false);
    history.push(&[rect(1, 0)], false);
    let mut out = Vec::new();

    for age in [1_u8, 2, 3] {
        assert!(damage_region(age, &[rect(0, 0)], false, &history, &mut out));
        assert_eq!(out[0], rect(0, 0));
    }
}

#[test]
fn missing_history_copies_everything() {
    let mut history = DamageHistory::default();
    let mut out = Vec::new();

    assert!(!damage_region(1, &[rect(0, 0)], false, &history, &mut out));

    history.push(&[rect(1, 0)], false);
    assert!(damage_region(1, &[rect(0, 0)], false, &history, &mut out));
    assert!(!damage_region(2, &[rect(0, 0)], false, &history, &mut out));

    history.push(&[rect(2, 0)], false);
    assert!(damage_region(2, &[rect(0, 0)], false, &history, &mut out));
    assert!(!damage_region(3, &[rect(0, 0)], false, &history, &mut out));

    history.push(&[rect(3, 0)], false);
    assert!(damage_region(3, &[rect(0, 0)], false, &history, &mut out));

    history.clear();
    assert!(!damage_region(1, &[rect(0, 0)], false, &history, &mut out));
}

#[test]
fn the_ring_keeps_only_the_last_three_frames() {
    let mut history = DamageHistory::default();
    history.push(&[rect(9, 9)], false);
    history.push(&[rect(1, 0)], false);
    history.push(&[rect(2, 0)], false);
    history.push(&[rect(3, 0)], false);
    let mut out = Vec::new();

    assert!(damage_region(3, &[rect(0, 0)], false, &history, &mut out));
    assert_eq!(out, [rect(0, 0), rect(3, 0), rect(2, 0)]);
}

#[test]
fn a_frame_without_damage_copies_everything() {
    let mut history = DamageHistory::default();
    history.push(&[rect(1, 0)], false);
    history.push(&[rect(2, 0)], false);
    let mut out = Vec::new();

    for age in [1_u8, 2, 3] {
        assert!(!damage_region(age, &[], false, &history, &mut out));
        assert!(out.is_empty());
    }
}

#[test]
fn an_unchanged_frame_with_a_tick_skips_its_present() {
    assert!(present_skipped(&[], true, false));
}

#[test]
fn an_unchanged_frame_without_a_tick_presents_to_restore_the_window() {
    assert!(!present_skipped(&[], false, false));
}

#[test]
fn an_unchanged_frame_with_a_tick_presents_while_the_damage_overlay_is_on() {
    assert!(!present_skipped(&[], true, true));
}

#[test]
fn a_changed_frame_with_a_tick_presents() {
    assert!(!present_skipped(&[rect(0, 0)], true, false));
}

#[test]
fn a_region_that_changes_every_frame_is_copied_once() {
    let wide = PixelRect {
        x: 0,
        y: 0,
        width: 4,
        height: 4,
    };
    let mut history = DamageHistory::default();
    history.push(&[rect(9, 9)], false);
    history.push(&[rect(5, 5), wide], false);
    history.push(&[wide], false);
    let mut out = Vec::new();

    assert!(damage_region(3, &[wide], false, &history, &mut out));
    assert_eq!(
        out,
        [wide, rect(5, 5)],
        "the rectangles the current damage contains add nothing to copy"
    );
}

/// Returns a rectangle from its position and size.
fn area(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn a_past_strip_that_overlaps_the_current_one_merges_into_it() {
    let mut history = DamageHistory::default();
    history.push(&[area(90, 90, 1, 1)], false);
    history.push(&[area(10, 40, 20, 100)], false);
    let mut out = Vec::new();

    assert!(damage_region(
        2,
        &[area(10, 0, 20, 100)],
        false,
        &history,
        &mut out
    ));
    assert_eq!(
        out,
        [area(10, 0, 20, 140)],
        "the union holds fewer pixels than the two strips drawn apart"
    );
}

#[test]
fn past_rectangles_whose_union_adds_pixels_stay_apart() {
    let across = area(0, 10, 100, 4);
    let down = area(10, 0, 4, 100);
    let mut history = DamageHistory::default();
    history.push(&[area(90, 90, 1, 1)], false);
    history.push(&[down], false);
    let mut out = Vec::new();

    assert!(damage_region(2, &[across], false, &history, &mut out));
    assert_eq!(out, [across, down], "two crossing bars stay two bars");
}

#[test]
fn the_tint_changes_only_the_pixels_inside_the_damage_rect() {
    let outside = 0x0010_2030_u32;
    let mut buffer = [outside; 9];

    tint_rects(
        &mut buffer,
        3,
        &[PixelRect {
            x: 1,
            y: 1,
            width: 1,
            height: 1,
        }],
        COLORS,
    );

    assert_eq!(buffer[4], 0x006a_2c36);
    let mut expected = [outside; 9];
    expected[4] = buffer[4];
    assert_eq!(buffer, expected);
}

#[test]
fn the_tint_blends_toward_its_color_instead_of_replacing() {
    let mut buffer = [0x00ff_ffff_u32];

    tint_rects(
        &mut buffer,
        1,
        &[PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        }],
        COLORS,
    );

    assert_eq!(buffer, [0x00ff_b7b7]);
}

#[test]
fn a_surface_with_alpha_keeps_it_on_both_paths_and_under_the_tint() {
    let list = DisplayList::new();
    let whole = PixelRect {
        width: 2,
        height: 2,
        ..rect(0, 0)
    };
    let frame = FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &[whole],
        full: true,
        clear_color: Color::rgba(0, 0, 255, 51),
        scale: 1.0,
    };
    let mut plain = [0; 4];
    CpuFrames::with_alpha(2, 2, false).draw(&frame, None, 0, &mut plain);
    assert_eq!(plain, [0x3300_0033; 4]);

    let mut tinted = plain;
    tint_rects(&mut tinted, 2, &[whole], u32::MAX);
    let mut shown = [0; 4];
    CpuFrames::with_alpha(2, 2, true).draw(&frame, None, 0, &mut shown);
    assert_eq!(shown, tinted);
    assert_eq!(shown[0] >> 24, 96 + (51 * 159 + 127) / 255);
}

/// The side of the surface the swap chain tests draw, in physical pixels.
const CHAIN_SIZE: u32 = 64;

/// One translucent, rounded box per entry, in logical pixels.
fn boxes_list(boxes: &[(Rect, Color)]) -> DisplayList {
    let mut list = DisplayList::new();
    for &(rect, color) in boxes {
        list.push_op(PaintOp::FillRect {
            rect,
            radius: Corners::all(3.0),
            brush: color.into(),
        });
    }
    list.finish();
    list
}

/// Returns a full repaint of `list` as the `0x00RRGGBB` words a window
/// shows.
fn full_xrgb(list: &DisplayList, scale: f32) -> Vec<u32> {
    full_xrgb_of(CHAIN_SIZE, list, scale)
}

/// Returns a full repaint of a surface with sides of `side` pixels.
fn full_xrgb_of(side: u32, list: &DisplayList, scale: f32) -> Vec<u32> {
    let mut renderer = CpuRenderer::new(side, side);
    renderer.render(&FrameOutput {
        list,
        externals: &ExternalTable::default(),
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width: side,
            height: side,
        }],
        full: true,
        clear_color: Color::WHITE,
        scale,
    });
    let mut buffer = vec![0; (side * side) as usize];
    copy_rect(
        renderer.pixels(),
        side,
        &mut buffer,
        PixelRect {
            x: 0,
            y: 0,
            width: side,
            height: side,
        },
        COLORS,
    );
    buffer
}

#[test]
fn direct_presents_match_a_full_repaint_at_every_buffer_age() {
    for buffers in 1..=3_usize {
        for scale in [1.0, 1.5] {
            let side = CHAIN_SIZE as f32 / scale;
            let mut seed = 0x9e37_79b9_u32 ^ buffers as u32;
            let mut next = move || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed
            };
            let mut boxes: Vec<(Rect, Color)> = (0..6)
                .map(|index| {
                    let at = index as f32 * 6.0;
                    (
                        Rect::new(at, at, at + 12.0, at + 9.0),
                        Color::rgba(40 * index as u8, 90, 200, 150 + 15 * index as u8),
                    )
                })
                .collect();
            let mut renderer = XrgbRenderer::new(CHAIN_SIZE, CHAIN_SIZE);
            let mut chain =
                vec![vec![0xffff_ffff_u32; (CHAIN_SIZE * CHAIN_SIZE) as usize]; buffers];
            let mut presented_at = vec![None; buffers];
            let mut history = DamageHistory::default();
            let mut region = Vec::new();

            for frame_index in 0..40_usize {
                // The first frame and every thirteenth repaint everything,
                // every eleventh changes nothing as a window system redraw
                // does, and the rest move one or two boxes.
                let full = frame_index % 13 == 0;
                let mut damage = Vec::new();
                if full {
                    damage.push(PixelRect {
                        x: 0,
                        y: 0,
                        width: CHAIN_SIZE,
                        height: CHAIN_SIZE,
                    });
                } else if frame_index % 11 != 0 {
                    for _ in 0..1 + next() % 2 {
                        let index = next() as usize % boxes.len();
                        let old = boxes[index].0;
                        let x = (next() % 400) as f32 / 400.0 * (side - 14.0);
                        let y = (next() % 400) as f32 / 400.0 * (side - 11.0);
                        let moved = Rect::new(x, y, x + 13.5, y + 10.25);
                        boxes[index].0 = moved;
                        for rect in [old, moved] {
                            damage.extend(PixelRect::from_logical(
                                rect, scale, CHAIN_SIZE, CHAIN_SIZE,
                            ));
                        }
                    }
                }
                let list = boxes_list(&boxes);
                let slot = frame_index % buffers;
                let age = presented_at[slot].map_or(0, |at: usize| (frame_index - at) as u8);
                let output = FrameOutput {
                    list: &list,
                    externals: &ExternalTable::default(),
                    damage: &damage,
                    full,
                    clear_color: Color::WHITE,
                    scale,
                };

                draw_direct(
                    &mut renderer,
                    &output,
                    age,
                    &history,
                    &mut super::Moves::default(),
                    &mut region,
                    &mut chain[slot],
                );
                history.push(&damage, full);
                presented_at[slot] = Some(frame_index);

                let expected = full_xrgb(&list, scale);
                let wrong = chain[slot]
                    .iter()
                    .zip(&expected)
                    .position(|(shown, expected)| shown != expected);
                assert_eq!(
                    wrong, None,
                    "{buffers} buffers at scale {scale}, frame {frame_index} at age {age}"
                );
            }
        }
    }
}

#[test]
fn a_frame_without_damage_draws_only_what_the_buffer_misses() {
    let list = boxes_list(&[(Rect::new(4.0, 4.0, 20.0, 20.0), Color::BLACK)]);
    let mut renderer = XrgbRenderer::new(CHAIN_SIZE, CHAIN_SIZE);
    let mut buffer = vec![0x0012_3456_u32; (CHAIN_SIZE * CHAIN_SIZE) as usize];
    let mut history = DamageHistory::default();
    history.push(&[rect(0, 0)], true);
    let mut region = Vec::new();
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: false,
        clear_color: Color::WHITE,
        scale: 1.0,
    };

    let with_damage = draw_direct(
        &mut renderer,
        &frame,
        1,
        &history,
        &mut super::Moves::default(),
        &mut region,
        &mut buffer,
    );

    assert!(!with_damage, "a frame without damage presents everything");
    assert!(
        buffer.iter().all(|&pixel| pixel == 0x0012_3456),
        "a buffer that holds the previous frame needs no pixel drawn"
    );
}

/// A window's buffers as a platform hands them out in turn, each filled with
/// garbage until a frame is drawn into it.
struct SwapChain {
    /// The buffers, one `0x00RRGGBB` word per pixel.
    buffers: Vec<Vec<u32>>,
    /// The present each buffer last showed, by its index.
    presented_at: Vec<Option<usize>>,
    /// How many presents happened.
    presents: usize,
    /// Whether the platform reports buffer ages, or only ever age 0.
    reports_ages: bool,
}

impl SwapChain {
    fn new(count: usize, side: u32, reports_ages: bool) -> SwapChain {
        SwapChain {
            buffers: vec![vec![0x00ab_cdef; (side * side) as usize]; count],
            presented_at: vec![None; count],
            presents: 0,
            reports_ages,
        }
    }

    /// Replaces every buffer with a fresh one of garbage, as a resize does.
    fn resize(&mut self, side: u32) {
        let presents = self.presents;
        *self = SwapChain::new(self.buffers.len(), side, self.reports_ages);
        self.presents = presents;
    }

    /// Draws `frame` into the next buffer, presents it, and returns what the
    /// draw did and the buffer's contents.
    fn present(
        &mut self,
        frames: &mut CpuFrames,
        frame: &FrameOutput<'_>,
    ) -> (super::Drawn, &[u32]) {
        self.present_over(frames, frame, None)
    }

    /// Draws `frame`, with `over` drawn over it when there is one, into the
    /// next buffer, presents it, and returns what the draw did and the
    /// buffer's contents.
    fn present_over(
        &mut self,
        frames: &mut CpuFrames,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
    ) -> (super::Drawn, &[u32]) {
        let slot = self.presents % self.buffers.len();
        let age = match self.presented_at[slot] {
            Some(at) if self.reports_ages => (self.presents - at) as u8,
            _ => 0,
        };
        let drawn = frames.draw(frame, over, age, &mut self.buffers[slot]);
        frames.presented(frame);
        self.presented_at[slot] = Some(self.presents);
        self.presents += 1;
        (drawn, &self.buffers[slot])
    }
}

/// The damage of moving a box from `from` to `to`, in physical pixels at
/// scale 1.
fn moved(from: Rect, to: Rect) -> Vec<PixelRect> {
    [from, to]
        .into_iter()
        .filter_map(|rect| PixelRect::from_logical(rect, 1.0, CHAIN_SIZE, CHAIN_SIZE))
        .collect()
}

/// Runs `frames` through a swap chain for `count` frames, the first a full
/// repaint and the rest moving one box, and calls `check` with each frame's
/// index, what the draw did and whether the buffer matched a full repaint.
fn run_frames(
    frames: &mut CpuFrames,
    chain: &mut SwapChain,
    count: usize,
    mut check: impl FnMut(usize, &super::Drawn),
) {
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: CHAIN_SIZE,
        height: CHAIN_SIZE,
    };
    let mut at = Rect::new(2.0, 2.0, 14.0, 12.0);
    for index in 0..count {
        let next = Rect::new(at.x0 + 3.0, at.y0 + 2.0, at.x1 + 3.0, at.y1 + 2.0);
        let damage = if index == 0 {
            vec![whole]
        } else {
            moved(at, next)
        };
        if index > 0 {
            at = next;
        }
        let list = boxes_list(&[(at, Color::rgba(30, 90, 200, 180))]);
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &damage,
            full: index == 0,
            clear_color: Color::WHITE,
            scale: 1.0,
        };
        let (drawn, shown) = chain.present(frames, &frame);
        assert!(
            shown == full_xrgb(&list, 1.0).as_slice(),
            "frame {index} does not match a full repaint"
        );
        check(index, &drawn);
    }
}

#[test]
fn a_triple_buffered_surface_keeps_drawing_into_its_buffers() {
    let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
    let mut chain = SwapChain::new(3, CHAIN_SIZE, true);

    run_frames(&mut frames, &mut chain, 12, |index, drawn| {
        assert_eq!(drawn.bytes_copied, 0, "frame {index} copied from a pixmap");
        assert_eq!(drawn.with_damage, index >= 3, "frame {index}");
    });
}

#[test]
fn a_surface_without_buffer_ages_falls_back_to_copying_the_whole_frame() {
    let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
    let mut chain = SwapChain::new(2, CHAIN_SIZE, false);
    let whole_bytes = u64::from(CHAIN_SIZE * CHAIN_SIZE * 4);

    run_frames(&mut frames, &mut chain, 10, |index, drawn| {
        let expected = if index < 3 { 0 } else { whole_bytes };
        assert_eq!(drawn.bytes_copied, expected, "frame {index}");
        assert!(
            !drawn.with_damage,
            "frame {index} presented only part of the surface"
        );
    });
}

#[test]
fn a_resize_forgets_the_frames_presented_before_it() {
    for reports_ages in [true, false] {
        let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
        let mut chain = SwapChain::new(1, CHAIN_SIZE, reports_ages);
        run_frames(&mut frames, &mut chain, 6, |_, _| {});

        // The resized buffers hold garbage while the platform still claims
        // the one buffer holds the last frame, and the frame after the
        // resize damages only the box it moved.
        frames.resize(CHAIN_SIZE, CHAIN_SIZE);
        chain.resize(CHAIN_SIZE);
        chain.presented_at[0] = Some(chain.presents - 1);
        let from = Rect::new(20.0, 20.0, 30.0, 30.0);
        let to = Rect::new(24.0, 22.0, 34.0, 32.0);
        let damage = moved(from, to);
        let list = boxes_list(&[(to, Color::rgba(30, 90, 200, 180))]);
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &damage,
            full: false,
            clear_color: Color::WHITE,
            scale: 1.0,
        };
        let (drawn, shown) = chain.present(&mut frames, &frame);

        assert!(!drawn.with_damage, "ages {reports_ages}");
        assert!(
            shown == full_xrgb(&list, 1.0).as_slice(),
            "ages {reports_ages}: the frame after a resize does not match a full repaint"
        );
    }
}

#[cfg(feature = "_devtools")]
/// Where the overlay of the overlay tests draws its opaque square.
const OVERLAY_SQUARE: Rect = Rect {
    x0: 40.0,
    y0: 40.0,
    x1: 60.0,
    y1: 60.0,
};

#[cfg(feature = "_devtools")]
/// Whether the pixel at `x`, `y` lies in the overlay's square.
fn in_overlay(x: u32, y: u32) -> bool {
    let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
    x > OVERLAY_SQUARE.x0 && x < OVERLAY_SQUARE.x1 && y > OVERLAY_SQUARE.y0 && y < OVERLAY_SQUARE.y1
}

#[cfg(feature = "_devtools")]
/// The overlay's list in the overlay tests: an opaque red square with sharp
/// corners, so every pixel inside it is red.
fn overlay_list() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: OVERLAY_SQUARE,
        radius: Corners::all(0.0),
        brush: Color::rgb(220, 30, 30).into(),
    });
    list.finish();
    list
}

#[cfg(feature = "_devtools")]
/// The list of the app's frame in the overlay tests: a box at `at`.
fn app_frame(at: Rect) -> DisplayList {
    boxes_list(&[(at, Color::rgba(30, 90, 200, 180))])
}

#[cfg(feature = "_devtools")]
#[test]
fn an_overlay_shows_over_the_frames_and_leaves_no_pixel_behind() {
    for reports_ages in [true, false] {
        overlay_over_frames(reports_ages);
    }
}

/// Shows an overlay over moving frames and hides it again, on a surface
/// that reports buffer ages or one that does not, whose frames stay on the
/// pixmap after the overlay is hidden.
#[cfg(feature = "_devtools")]
fn overlay_over_frames(reports_ages: bool) {
    let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
    let mut chain = SwapChain::new(3, CHAIN_SIZE, reports_ages);
    run_frames(&mut frames, &mut chain, 6, |_, _| {});

    let overlay = overlay_list();
    let externals = ExternalTable::default();
    let over = |damage: &'static [PixelRect]| FrameOutput {
        list: &overlay,
        externals: &externals,
        damage,
        full: false,
        clear_color: Color::TRANSPARENT,
        scale: 1.0,
    };
    frames.set_overlay(true);
    let mut at = Rect::new(2.0, 30.0, 14.0, 40.0);
    for index in 0..4 {
        let next = Rect::new(at.x0 + 3.0, at.y0, at.x1 + 3.0, at.y1);
        // The first frame changes the whole scene, as the run before it
        // drew another one.
        let damage = if index == 0 {
            vec![PixelRect {
                x: 0,
                y: 0,
                width: CHAIN_SIZE,
                height: CHAIN_SIZE,
            }]
        } else {
            moved(at, next)
        };
        at = next;
        let list = app_frame(at);
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &damage,
            full: false,
            clear_color: Color::WHITE,
            scale: 1.0,
        };
        let (drawn, shown) = chain.present_over(&mut frames, &frame, Some(&over(&[])));
        assert!(
            !drawn.with_damage,
            "ages {reports_ages}, frame {index}: an open overlay presents everything"
        );
        let app = full_xrgb(&list, 1.0);
        for y in 0..CHAIN_SIZE {
            for x in 0..CHAIN_SIZE {
                let pixel = shown[(y * CHAIN_SIZE + x) as usize];
                if in_overlay(x, y) {
                    assert_eq!(pixel, 0x00dc_1e1e, "frame {index}: the overlay at {x}, {y}");
                } else if !(x as f32 + 1.0 > OVERLAY_SQUARE.x0 - 1.0
                    && (x as f32) < OVERLAY_SQUARE.x1 + 1.0
                    && y as f32 + 1.0 > OVERLAY_SQUARE.y0 - 1.0
                    && (y as f32) < OVERLAY_SQUARE.y1 + 1.0)
                {
                    assert_eq!(
                        pixel,
                        app[(y * CHAIN_SIZE + x) as usize],
                        "frame {index}: the app's pixel at {x}, {y}"
                    );
                }
            }
        }
    }

    frames.set_overlay(false);
    for index in 0..4 {
        let next = Rect::new(at.x0 + 3.0, at.y0, at.x1 + 3.0, at.y1);
        let damage = moved(at, next);
        at = next;
        let list = app_frame(at);
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &damage,
            full: false,
            clear_color: Color::WHITE,
            scale: 1.0,
        };
        let (drawn, shown) = chain.present(&mut frames, &frame);
        assert!(
            shown == full_xrgb(&list, 1.0).as_slice(),
            "ages {reports_ages}, frame {index}: closing kept an overlay pixel"
        );
        if reports_ages {
            assert_eq!(
                drawn.bytes_copied, 0,
                "frame {index}: back to drawing straight in"
            );
            assert_eq!(drawn.with_damage, index >= 3, "frame {index}");
        } else {
            assert!(
                !drawn.with_damage,
                "frame {index}: a surface with no ages presents everything"
            );
        }
    }
}

#[cfg(feature = "_devtools")]
#[test]
fn a_change_in_the_overlay_alone_presents() {
    let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
    frames.set_overlay(true);
    let list = app_frame(Rect::new(2.0, 2.0, 14.0, 12.0));
    let still = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: false,
        clear_color: Color::WHITE,
        scale: 1.0,
    };
    let overlay = overlay_list();
    let quiet = FrameOutput {
        list: &overlay,
        externals: &ExternalTable::default(),
        damage: &[],
        full: false,
        clear_color: Color::TRANSPARENT,
        scale: 1.0,
    };
    let damage = [rect(45, 45)];
    let changed = FrameOutput {
        damage: &damage,
        ..quiet
    };
    assert!(frames.skips(&still, Some(&quiet), true));
    assert!(!frames.skips(&still, Some(&changed), true));
}

fn raster_frame<'a>(
    list: &'a DisplayList,
    externals: &'a ExternalTable,
    damage: &'a [PixelRect],
    full: bool,
) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals,
        damage,
        full,
        clear_color: Color::WHITE,
        scale: 1.0,
    }
}

#[test]
fn raster_pixels_include_direct_age_repairs_but_not_double_counting() {
    let list = DisplayList::default();
    let externals = ExternalTable::default();
    let horizontal = [PixelRect {
        x: 1,
        y: 1,
        width: 4,
        height: 1,
    }];
    let vertical = [PixelRect {
        x: 2,
        y: 0,
        width: 1,
        height: 3,
    }];
    let whole = [PixelRect {
        x: 0,
        y: 0,
        width: 8,
        height: 6,
    }];
    let full = raster_frame(&list, &externals, &whole, true);
    let older = raster_frame(&list, &externals, &horizontal, false);
    let current = raster_frame(&list, &externals, &vertical, false);
    let mut buffer = [0u32; 48];
    let mut frames = CpuFrames::new(8, 6, false);

    let first = frames.draw(&full, None, 0, &mut buffer);
    frames.presented(&full);
    let full_area = frames.raster_pixels(first.coverage);
    assert_eq!(first.bytes_copied, 0);
    frames.draw(&older, None, 1, &mut buffer);
    frames.presented(&older);

    let repair = frames.draw(&current, None, 2, &mut buffer);
    frames.presented(&current);
    let repair_area = frames.raster_pixels(repair.coverage);
    assert!(repair.with_damage);
    assert_eq!(frames.region(), &[vertical[0], horizontal[0]]);
    assert_eq!(repair.bytes_copied, 0);
    let unknown_age = frames.draw(&current, None, 0, &mut buffer);
    frames.presented(&current);
    let unknown_age_area = frames.raster_pixels(unknown_age.coverage);
    assert!(!unknown_age.with_damage);
    assert_eq!(unknown_age.bytes_copied, 0);

    assert_eq!(
        (full_area, repair_area, unknown_age_area),
        (Some(48), Some(6), Some(48))
    );
}

#[test]
fn raster_pixels_distinguish_a_stale_pixmap_from_full_presentation_copies() {
    let list = DisplayList::default();
    let externals = ExternalTable::default();
    let damage = [PixelRect {
        x: 1,
        y: 1,
        width: 2,
        height: 2,
    }];
    let small = raster_frame(&list, &externals, &damage, false);
    let empty = raster_frame(&list, &externals, &[], false);
    let mut buffer = [0u32; 48];
    let mut frames = CpuFrames::new(8, 6, true);

    let stale = frames.draw(&small, None, 0, &mut buffer);
    frames.presented(&small);
    let stale_area = frames.raster_pixels(stale.coverage);
    let retained = frames.draw(&small, None, 0, &mut buffer);
    frames.presented(&small);
    let retained_area = frames.raster_pixels(retained.coverage);
    let copy_only = frames.draw(&empty, None, 0, &mut buffer);
    frames.presented(&empty);
    let copy_only_area = frames.raster_pixels(copy_only.coverage);

    assert_eq!(
        [
            stale.bytes_copied,
            retained.bytes_copied,
            copy_only.bytes_copied
        ],
        [192; 3]
    );
    assert_eq!(
        [stale_area, retained_area, copy_only_area],
        [Some(48), Some(4), Some(0)]
    );
}

#[test]
fn raster_coverage_counts_the_union_and_rejects_unrepresentable_edges() {
    let mut coverage = super::RasterCoverage::default();
    let horizontal = PixelRect {
        x: 1,
        y: 1,
        width: 4,
        height: 1,
    };
    let vertical = PixelRect {
        x: 2,
        y: 0,
        width: 1,
        height: 3,
    };
    let overflow = PixelRect {
        x: u32::MAX - 1,
        y: 1,
        width: 3,
        height: 1,
    };
    assert_eq!(coverage.pixels(&[horizontal, vertical]), Some(6));
    assert_eq!(coverage.pixels(&[horizontal, horizontal]), Some(4));
    assert_eq!(coverage.pixels(&[]), Some(0));
    assert_eq!(coverage.pixels(&[overflow]), None);
}

/// An app whose two bars are as wide as the signals say.
fn bars() -> (App, RwSignal<f32>, RwSignal<f32>) {
    let config = AppConfig {
        viewport: Size::new(CHAIN_SIZE as f32, CHAIN_SIZE as f32),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let (first, second) = (RwSignal::new(10.0), RwSignal::new(10.0));
    let widths = [first.clone(), second.clone()];
    let app = App::new(config, move || {
        panel().column().children(widths.map(|width| {
            panel()
                .height(px(10.0))
                .width(move || px(width.get()))
                .background(Color::rgb(200, 0, 0))
        }))
    });
    (app, first, second)
}

/// Draws the next frame into the buffer of `chain` and checks its pixels.
/// Returns whether the present carried only what changed.
fn show(app: &mut App, frames: &mut CpuFrames, chain: &mut SwapChain) -> bool {
    let frame = app.frame();
    let (drawn, shown) = chain.present(frames, &frame);
    let side = shown.len().isqrt() as u32;
    assert!(shown == full_xrgb_of(side, frame.list, 1.0).as_slice());
    drawn.with_damage
}

#[test]
fn a_frame_that_was_never_drawn_makes_every_buffer_whole_again() {
    for buffers in 1..=3 {
        let (mut app, first, second) = bars();
        let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
        let mut chain = SwapChain::new(buffers, CHAIN_SIZE, true);
        for step in 0..5 {
            first.set(12.0 + step as f32);
            let part = show(&mut app, &mut frames, &mut chain);
            assert_eq!(part, step >= buffers);
        }
        first.set(40.0);
        app.frame();
        for step in 0..5 {
            second.set(20.0 + step as f32);
            let part = show(&mut app, &mut frames, &mut chain);
            assert_eq!(part, step >= buffers, "{buffers} buffers");
        }
    }
}

#[test]
fn a_present_that_failed_leaves_its_frame_out_of_what_a_buffer_holds() {
    let (mut app, first, second) = bars();
    let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
    let mut chain = SwapChain::new(1, CHAIN_SIZE, true);
    show(&mut app, &mut frames, &mut chain);
    first.set(30.0);
    let mut lost = vec![0; (CHAIN_SIZE * CHAIN_SIZE) as usize];
    frames.draw(&app.frame(), None, 1, &mut lost);
    second.set(30.0);
    assert!(!show(&mut app, &mut frames, &mut chain));
}

#[test]
fn a_lost_frame_after_one_that_changed_nothing_leaves_no_stale_pixel() {
    for buffers in 1..=3 {
        let (mut app, first, second) = bars();
        let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
        let mut chain = SwapChain::new(buffers, CHAIN_SIZE, true);
        for step in 0..5 {
            first.set(12.0 + step as f32);
            show(&mut app, &mut frames, &mut chain);
        }
        show(&mut app, &mut frames, &mut chain);
        second.set(18.0);
        assert!(
            show(&mut app, &mut frames, &mut chain),
            "an unchanged frame loses nothing"
        );
        show(&mut app, &mut frames, &mut chain);
        first.set(40.0);
        app.frame();
        second.set(30.0);
        assert!(!show(&mut app, &mut frames, &mut chain));
    }
}

#[test]
fn a_pixmap_that_missed_a_frame_is_drawn_as_a_whole() {
    let (mut app, first, second) = bars();
    let mut frames = CpuFrames::new(CHAIN_SIZE, CHAIN_SIZE, false);
    let mut chain = SwapChain::new(1, CHAIN_SIZE, false);
    for step in 0..6 {
        first.set(12.0 + step as f32);
        show(&mut app, &mut frames, &mut chain);
    }
    assert!(matches!(frames.target, super::CpuTarget::Pixmap(_)));
    first.set(40.0);
    app.frame();
    second.set(30.0);
    show(&mut app, &mut frames, &mut chain);
}

#[test]
fn the_ring_names_the_frame_of_a_buffer_only_when_every_key_follows() {
    let (mut app, first, _) = bars();
    let mut keys = Vec::new();
    for step in 0..5 {
        first.set(12.0 + step as f32);
        keys.push(app.frame().key().expect("a changed frame"));
    }
    app.set_viewport(Size::new(CHAIN_SIZE as f32, CHAIN_SIZE as f32), 1.0);
    let after = app.frame().key().expect("a changed frame");
    let (mut other, ..) = bars();
    let foreign = other.frame().key().expect("a changed frame");

    let ring = |held: &[Option<FrameKey>]| {
        let mut history = DamageHistory::default();
        for key in held {
            history.push(&[rect(0, 0)], false);
            history.entries[0].key = *key;
        }
        history
    };
    let [a, b, c, d, _] = keys[..] else {
        panic!("five frames")
    };
    let history = ring(&[Some(a), Some(b), Some(c)]);
    assert_eq!(history.held(1, Some(d)), Held::Frame(c));
    assert_eq!(history.held(3, Some(d)), Held::Frame(a));
    assert_eq!(history.held(4, Some(d)), Held::Unproven, "beyond the ring");
    assert_eq!(history.held(1, None), Held::Unproven);
    assert_eq!(history.held(1, Some(keys[4])), Held::Gap);
    assert_eq!(history.held(1, Some(after)), Held::Gap, "another epoch");
    assert_eq!(history.held(1, Some(foreign)), Held::Gap, "another app");
    let history = ring(&[Some(b), None, Some(c)]);
    assert_eq!(history.held(1, Some(d)), Held::Frame(c));
    assert_eq!(history.held(2, Some(d)), Held::Gap, "a frame without a key");
    let mut history = ring(&[Some(b), Some(c), Some(c)]);
    assert_eq!(history.held(1, Some(c)), Held::Gap, "the same frame again");
    assert_eq!(history.held(2, Some(d)), Held::Gap, "a frame shown twice");
    history.entries[0].damage.clear();
    assert_eq!(
        history.held(3, Some(d)),
        Held::Frame(b),
        "an unchanged frame"
    );
}

/// The side of the view that scrolls.
const VIEW_SIZE: u32 = 256;

/// An app with rows in a scroll view, and the signal that scrolls it.
fn rows_in_a_view() -> (App, RwSignal<f32>) {
    let config = AppConfig {
        viewport: Size::new(VIEW_SIZE as f32, VIEW_SIZE as f32),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let offset = RwSignal::new(0.0);
    let held = offset.clone();
    let app = App::new(config, move || {
        let row = |index: u8| {
            panel()
                .height(px(16.0))
                .background(Color::rgb(index * 2, 255 - index, 90))
        };
        scroll(column().children((0..100).map(row)))
            .offset(held)
            .width(px(VIEW_SIZE as f32))
            .height(px(VIEW_SIZE as f32))
    });
    (app, offset)
}

#[test]
fn a_scroll_moves_pixels_in_a_buffer_that_is_at_most_two_frames_old() {
    for (buffers, ages) in [(1, true), (2, true), (3, true), (1, false)] {
        let (mut app, offset) = rows_in_a_view();
        let mut frames = CpuFrames::new(VIEW_SIZE, VIEW_SIZE, false);
        let mut chain = SwapChain::new(buffers, VIEW_SIZE, ages);
        let whole = u64::from(VIEW_SIZE) * u64::from(VIEW_SIZE);
        let mut drawn = Vec::new();
        for step in 0..12 {
            offset.set(8.0 + step as f32 * 4.0);
            let frame = app.frame();
            let (report, shown) = chain.present(&mut frames, &frame);
            assert!(shown == full_xrgb_of(VIEW_SIZE, frame.list, 1.0).as_slice());
            drawn.push(frames.raster_pixels(report.coverage).expect("known"));
            let shown: u64 = frames.region().iter().map(|rect| rect.area()).sum();
            assert_eq!(shown, whole, "the window shows all that moved");
        }
        let moved = drawn[8..].iter().all(|pixels| pixels * 2 < whole);
        assert_eq!(moved, buffers < 3, "{buffers} buffers: {drawn:?}");
    }
}

#[test]
fn a_scroll_after_a_lost_or_failed_frame_shows_no_stale_row() {
    for drawn in [false, true] {
        let (mut app, offset) = rows_in_a_view();
        let mut frames = CpuFrames::new(VIEW_SIZE, VIEW_SIZE, false);
        let mut chain = SwapChain::new(1, VIEW_SIZE, true);
        for step in 0..4 {
            offset.set(8.0 + step as f32 * 4.0);
            show(&mut app, &mut frames, &mut chain);
        }
        offset.set(28.0);
        let lost = app.frame();
        if drawn {
            let mut buffer = vec![0; (VIEW_SIZE * VIEW_SIZE) as usize];
            frames.draw(&lost, None, 1, &mut buffer);
        }
        for step in 0..2 {
            offset.set(32.0 + step as f32 * 4.0);
            show(&mut app, &mut frames, &mut chain);
        }
    }
}

#[test]
fn a_transparent_surface_matches_a_full_repaint_while_a_shadow_fades_and_it_resizes() {
    const BLUE: Color = Color::rgba(0, 40, 200, 160);
    for (shows_damage, count) in [(false, 1), (false, 2), (false, 3), (true, 2)] {
        let strength = RwSignal::new(200_u8);
        let depth = strength.clone();
        let mut app = App::new(
            AppConfig {
                viewport: Size::new(64.0, 64.0),
                scale: 1.0,
                clear_color: Color::TRANSPARENT.into(),
                repaint: RepaintMode::Damage,
            },
            move || {
                let card = panel()
                    .size(Size::new(30.0, 24.0))
                    .corner_radius(8.0)
                    .background(BLUE)
                    .shadows(move || {
                        let color = Color::rgba(0, 0, 0, depth.get());
                        let offset = Point { x: 0.0, y: 2.0 };
                        Rc::<[Shadow]>::from([Shadow::new(offset, 5.0, color)])
                    });
                panel().padding(px(14.0)).child(card)
            },
        );
        let mut side = 64;
        let mut chain = SwapChain::new(count, side, true);
        let mut frames = CpuFrames::with_alpha(side, side, shows_damage);
        let steps = [200_u8, 150, 90, 90, 30, 0, 0, 60, 255, 10, 0, 140];
        for (step, alpha) in steps.into_iter().enumerate() {
            strength.set(alpha);
            if step == 7 {
                side = 80;
                app.set_viewport(Size::new(80.0, 80.0), 1.0);
                chain.resize(side);
                frames = CpuFrames::with_alpha(side, side, shows_damage);
            }
            let output = app.frame();
            let whole = [PixelRect {
                x: 0,
                y: 0,
                width: side,
                height: side,
            }];
            let mut fresh = vec![0; (side * side) as usize];
            let full = FrameOutput {
                damage: &whole,
                full: true,
                ..output
            };
            CpuFrames::with_alpha(side, side, false).draw(&full, None, 0, &mut fresh);
            assert_eq!(fresh[0], 0, "nothing is in the corner");
            let drawn = chain.present(&mut frames, &output).1.to_vec();
            if !shows_damage {
                assert!(drawn == fresh, "step {step} with {count} buffers");
                continue;
            }
            for (at, (drawn, fresh)) in drawn.iter().zip(&fresh).enumerate() {
                assert!(drawn >> 24 >= fresh >> 24, "pixel {at} of step {step}");
            }
        }
    }
}
