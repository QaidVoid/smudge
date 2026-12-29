use super::*;
use crate::geometry::{Point, Size};
use proptest::prelude::*;

fn any_logical_rect() -> impl Strategy<Value = Rect> {
    (-12.0f32..78.0, -12.0f32..66.0, 0.0f32..41.0, 0.0f32..41.0).prop_map(
        |(x, y, width, height)| Rect::from_origin_size(Point { x, y }, Size { width, height }),
    )
}

fn pixels(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

fn accumulate(rects: &[Rect]) -> DamageAccumulator {
    let mut damage = DamageAccumulator::new();
    for rect in rects {
        damage.add_clipped(*rect, *rect);
    }
    damage
}

proptest! {
    #[test]
    fn output_is_disjoint_and_covers_every_clipped_input_pixel(
        inputs in prop::collection::vec(
            (any_logical_rect(), prop::option::of(any_logical_rect()), prop::option::of(any_logical_rect())),
            0..32,
        ),
        scale in prop_oneof![Just(1.0f32), Just(1.25), Just(1.5), Just(2.0)],
        width in 65u32..104,
        height in 65u32..104,
    ) {
        let mut damage = DamageAccumulator::new();
        for &(bounds, clip, inside) in &inputs {
            if let Some(inside) = inside {
                damage.add_clipped_inside(bounds, clip.unwrap_or(bounds), inside);
            } else {
                damage.add_clipped(bounds, clip.unwrap_or(bounds));
            }
        }
        let output = damage.finish(scale, width, height);
        for (index, &rect) in output.iter().enumerate() {
            prop_assert!(rect.area() > 0 && pixels(0, 0, width, height).contains_rect(rect));
            for &other in &output[..index] {
                prop_assert!(rect.intersect(other).is_none(), "{rect:?} overlaps {other:?}");
            }
        }
        let mut covered = vec![false; (width * height) as usize];
        for rect in output {
            for y in rect.y..rect.y + rect.height {
                let left = (y * width + rect.x) as usize;
                covered[left..left + rect.width as usize].fill(true);
            }
        }
        for (bounds, clip, inside) in inputs {
            let mut touched = PixelRect::from_logical(bounds, scale, width, height);
            for clip in clip.into_iter().chain(inside) {
                let clip = PixelRect::from_logical(clip, scale, width, height);
                touched = touched.and_then(|rect| clip.and_then(|clip| rect.intersect(clip)));
            }
            if let Some(rect) = touched {
                for y in rect.y..rect.y + rect.height {
                    for x in rect.x..rect.x + rect.width {
                        prop_assert!(covered[(y * width + x) as usize], "missing pixel ({}, {}) in {:?}", x, y, output);
                    }
                }
            }
        }
    }

    #[test]
    fn gathering_what_a_scroll_moved_changes_no_damage(
        nodes in prop::collection::vec((0u32..300, 0u32..300, 1u32..120, 1u32..60), 1..24),
        step in 0u32..40,
    ) {
        let surface = pixels(0, 0, 320, 320);
        let moved = |y| nodes.iter().map(move |&(x, top, width, height)| pixels(x, top + y, width, height));
        let inputs: Vec<PixelRect> = moved(0).zip(moved(step)).flat_map(|(from, to)| [from, to]).filter_map(|rect| rect.intersect(surface)).collect();
        let limit = surface.area() * 3 / 5;
        let mut every_input = Vec::new();
        let covered = TileGrid::default().merge(&inputs, 10, 100, &mut every_input, limit);
        if covered > limit {
            every_input = vec![surface];
        }
        let mut damage = DamageAccumulator::new();
        for rect in inputs {
            let rect = Rect::new(rect.x as f32, rect.y as f32, (rect.x + rect.width) as f32, (rect.y + rect.height) as f32);
            damage.add_clipped(rect, rect);
        }
        prop_assert_eq!(damage.finish(1.0, 320, 320), every_input);
    }
}

#[test]
fn one_clipped_rect_passes_through_even_above_the_area_limit() {
    let mut damage = DamageAccumulator::new();
    damage.add_clipped_inside(
        Rect::new(-2.0, -2.0, 90.0, 80.0),
        Rect::new(1.0, 1.0, 99.0, 99.0),
        Rect::new(0.0, 0.0, 99.0, 70.25),
    );
    damage.add_clipped(
        Rect::new(101.0, 101.0, 102.0, 102.0),
        Rect::new(101.0, 101.0, 102.0, 102.0),
    );
    assert_eq!(damage.finish(1.25, 100, 100), &[pixels(1, 1, 99, 87)]);
}

#[test]
fn bounds_and_clip_sharing_only_a_pixel_damage_that_pixel() {
    let mut damage = DamageAccumulator::new();
    damage.add_clipped(Rect::new(0.0, 2.0, 8.0, 4.0), Rect::new(0.0, 0.0, 8.0, 2.0));
    assert_eq!(damage.finish(1.25, 10, 10), &[pixels(0, 2, 10, 1)]);
}

#[test]
fn two_changes_in_one_tile_emit_their_bounds() {
    let mut damage = accumulate(&[
        Rect::new(34.0, 33.0, 36.0, 35.0),
        Rect::new(52.0, 51.0, 54.0, 53.0),
    ]);
    assert_eq!(damage.finish(1.0, 96, 96), &[pixels(34, 33, 20, 20)]);
}

#[test]
fn a_diagonal_across_many_tiles_stays_separate() {
    let rects: Vec<_> = (0..80)
        .map(|tile| {
            let start = (tile * 32 + 4) as f32;
            Rect::new(start, start, start + 2.0, start + 2.0)
        })
        .collect();
    let expected: Vec<_> = (0..80)
        .map(|tile| pixels(tile * 32 + 4, tile * 32 + 4, 2, 2))
        .collect();
    assert_eq!(accumulate(&rects).finish(1.0, 2560, 2560), expected);
}

#[test]
fn matching_runs_merge_only_across_consecutive_rows() {
    let mut damage = accumulate(&[
        Rect::new(26.0, 3.0, 36.0, 8.0),
        Rect::new(21.0, 55.0, 40.0, 60.0),
        Rect::new(21.0, 66.0, 25.0, 69.0),
        Rect::new(18.0, 131.0, 25.0, 136.0),
    ]);
    assert_eq!(
        damage.finish(1.0, 128, 160),
        &[
            pixels(21, 3, 19, 57),
            pixels(21, 66, 4, 3),
            pixels(18, 131, 7, 5),
        ]
    );
}

#[test]
fn fallback_counts_tile_bounds_and_requires_strictly_more_than_sixty_percent() {
    let mut damage = accumulate(&[
        Rect::new(0.0, 0.0, 60.0, 32.0),
        Rect::new(0.0, 32.0, 60.0, 64.0),
    ]);
    assert_eq!(damage.finish(1.0, 100, 64), &[pixels(0, 0, 60, 64)]);
    damage.add_clipped(
        Rect::new(60.0, 32.0, 61.0, 33.0),
        Rect::new(60.0, 32.0, 61.0, 33.0),
    );
    assert_eq!(damage.finish(1.0, 100, 64), &[pixels(0, 0, 100, 64)]);
}

#[test]
fn merged_run_area_does_not_trigger_the_full_surface_fallback() {
    let mut damage = accumulate(&[
        Rect::new(0.0, 0.0, 1.0, 1.0),
        Rect::new(63.0, 31.0, 64.0, 32.0),
    ]);
    assert_eq!(damage.finish(1.0, 64, 40), &[pixels(0, 0, 64, 32)]);
}

#[test]
fn tile_grid_does_not_keep_damage_from_the_previous_frame() {
    let mut damage = accumulate(&[
        Rect::new(1.0, 1.0, 2.0, 2.0),
        Rect::new(65.0, 65.0, 66.0, 66.0),
    ]);
    assert_eq!(
        damage.finish(1.0, 128, 128),
        &[pixels(1, 1, 1, 1), pixels(65, 65, 1, 1)]
    );
    damage.clear();
    damage.add_clipped(
        Rect::new(10.0, 10.0, 11.0, 11.0),
        Rect::new(10.0, 10.0, 11.0, 11.0),
    );
    damage.add_clipped(
        Rect::new(65.0, 1.0, 66.0, 2.0),
        Rect::new(65.0, 1.0, 66.0, 2.0),
    );
    assert_eq!(
        damage.finish(1.0, 128, 128),
        &[pixels(10, 10, 1, 1), pixels(65, 1, 1, 1)]
    );
}

#[test]
fn oversized_surface_keeps_a_disjoint_partial_union() {
    let extent = 2_147_483_648.0;
    let mut damage = accumulate(&[
        Rect::new(0.0, 0.0, extent, 64.0),
        Rect::new(16.0, 16.0, 32.0, extent),
    ]);
    let output = damage.finish(1.0, u32::MAX, u32::MAX);
    assert_eq!(
        output.iter().map(|r| r.area()).sum::<u64>(),
        (extent as u64) * 64 + (extent as u64 - 64) * 16
    );
    for (index, rect) in output.iter().enumerate() {
        for other in &output[..index] {
            assert!(rect.intersect(*other).is_none());
        }
    }
    assert!(
        output
            .iter()
            .any(|r| r.contains_rect(pixels(extent as u32 - 1, 63, 1, 1)))
    );
    assert!(
        output
            .iter()
            .any(|r| r.contains_rect(pixels(31, extent as u32 - 1, 1, 1)))
    );
}

#[test]
fn a_full_frame_is_one_rect_covering_the_surface() {
    let mut damage = DamageAccumulator::new();
    damage.add_clipped(Rect::new(1.0, 1.0, 2.0, 2.0), Rect::new(1.0, 1.0, 2.0, 2.0));
    damage.add_full();
    assert_eq!(
        damage.finish(2.0, 40, 30),
        &[PixelRect {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        }]
    );
}

#[test]
fn an_empty_rect_is_not_damage() {
    let mut damage = accumulate(&[Rect::default(), Rect::new(5.0, 5.0, 5.0, 20.0)]);
    assert!(damage.is_empty());
    assert!(damage.finish(1.0, 100, 100).is_empty());
}

#[test]
fn a_rect_outside_the_surface_is_not_damage() {
    let mut damage = accumulate(&[Rect::new(200.0, 200.0, 300.0, 300.0)]);
    assert!(!damage.is_empty());
    assert!(damage.finish(1.0, 100, 100).is_empty());
}

#[test]
fn damage_partly_outside_the_surface_is_clamped() {
    let mut damage = accumulate(&[Rect::new(-10.0, -10.0, 10.0, 10.0)]);
    assert_eq!(
        damage.finish(1.0, 100, 100),
        &[PixelRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        }]
    );
}

#[test]
fn a_surface_with_no_pixels_has_no_damage() {
    let mut damage = DamageAccumulator::new();
    damage.add_clipped(
        Rect::new(0.0, 0.0, 10.0, 10.0),
        Rect::new(0.0, 0.0, 10.0, 10.0),
    );
    assert!(damage.finish(1.0, 0, 100).is_empty());
    damage.add_full();
    assert!(damage.finish(1.0, 100, 0).is_empty());
}

#[test]
fn a_rect_with_a_non_finite_coordinate_is_dropped() {
    let mut damage = accumulate(&[Rect::new(0.0, 0.0, f32::INFINITY, 10.0)]);
    assert!(damage.finish(1.0, 100, 100).is_empty());
}

#[test]
fn clear_removes_collected_damage() {
    let mut damage = DamageAccumulator::new();
    damage.add_full();
    damage.clear();
    assert!(damage.is_empty());
    assert!(damage.finish(1.0, 100, 100).is_empty());
}

#[test]
fn overlapping_damage_saturates_the_pre_merge_pixel_total() {
    let extent = 4_294_967_296.0;
    let full = Rect::new(0.0, 0.0, extent, extent);
    let mut damage = accumulate(&[full, full]);
    let (rects, before_merge) = damage.finish_measured(1.0, u32::MAX, u32::MAX);
    assert_eq!(before_merge, u64::MAX);
    assert_eq!(
        rects,
        &[PixelRect {
            x: 0,
            y: 0,
            width: u32::MAX,
            height: u32::MAX
        }]
    );
}

#[test]
fn without_areas_any_damaged_pixel_stands_for_the_whole_surface() {
    let mut damage = accumulate(&[
        Rect::new(200.0, 200.0, 300.0, 300.0),
        Rect::new(1.0, 1.0, 2.0, 2.0),
        Rect::new(80.0, 80.0, 90.0, 90.0),
    ]);
    damage.set_areas(false);
    assert_eq!(damage.finish(1.0, 100, 100), [pixels(0, 0, 100, 100)]);
    damage.set_areas(true);
    assert_eq!(damage.finish(1.0, 100, 100).len(), 2);
}

#[test]
fn without_areas_a_rect_outside_the_surface_is_still_no_damage() {
    let mut damage = accumulate(&[Rect::new(200.0, 200.0, 300.0, 300.0)]);
    damage.set_areas(false);
    assert!(damage.finish(1.0, 100, 100).is_empty());
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn too_many_areas_become_the_whole_surface() {
    let corners = [
        Rect::new(1.0, 1.0, 2.0, 2.0),
        Rect::new(80.0, 80.0, 90.0, 90.0),
    ];
    let mut damage = accumulate(&corners);
    damage.limit(2);
    assert_eq!(damage.finish(1.0, 100, 100).len(), 2);
    let mut damage = accumulate(&corners);
    damage.limit(1);
    assert_eq!(damage.finish(1.0, 100, 100), [pixels(0, 0, 100, 100)]);
}

#[test]
fn damage_near_a_reader_grows_into_it_and_from_there_into_the_next_one() {
    let mut damage = accumulate(&[Rect::new(10.0, 10.0, 12.0, 12.0)]);
    let readers = [
        (pixels(15, 0, 20, 40), 8),
        (pixels(30, 0, 40, 40), 16),
        (pixels(60, 60, 20, 20), 16),
    ];
    damage.set_readers(readers.into_iter());
    let output = damage.finish(1.0, 200, 200).to_vec();
    let covers = |x, y| {
        output
            .iter()
            .any(|rect| rect.contains_rect(pixels(x, y, 1, 1)))
    };
    assert!(covers(10, 10) && covers(19, 19), "{output:?}");
    assert!(covers(35, 19), "the second reader sees the first one");
    assert!(!covers(60, 60) && !covers(80, 10), "{output:?}");
}

#[test]
fn a_reader_brings_no_damage_back_from_the_last_frame() {
    let far = Rect::new(150.0, 150.0, 160.0, 160.0);
    let mut damage = accumulate(&[Rect::new(10.0, 10.0, 12.0, 12.0), far]);
    damage.finish(1.0, 200, 200);
    damage.clear();
    damage.add_clipped(
        Rect::new(10.0, 10.0, 12.0, 12.0),
        Rect::new(0.0, 0.0, 50.0, 50.0),
    );
    damage.set_readers([(pixels(0, 0, 20, 20), 4)].into_iter());
    let output = damage.finish(1.0, 60, 60);
    assert!(
        output.iter().all(|rect| rect.x + rect.width <= 20),
        "{output:?}"
    );
}
