//! Whole-frame behavior of the keyed virtual list, driven through the
//! headless harness.
//!
//! The list measures its viewport when the view paints and every mounted row
//! reports its laid-out height the same way, so each test settles the
//! harness after mounting and after every edit. The row heights are whole
//! numbers between 20 and 200, so every position the assertions compare is
//! exact in f32. The estimate sits at 100, which no row of the small lists
//! has, so the tests that tell a measurement from an estimate can rely on
//! the difference.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::element::{Element, Placement, RevealOrder};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{Handled, InputEvent, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Length, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextSystem, label};

use smudge_widgets::{
    ListScroll, ScrollExt, canvas, scroll, virtual_list_keyed, virtual_list_keyed_with_scroll,
};

/// The height of the list, in logical pixels.
const VIEWPORT_HEIGHT: f32 = 480.0;

/// The window the list sits in. Its height matches the list, so nothing
/// below the list can be mistaken for a row.
const WINDOW: Size = Size {
    width: 640.0,
    height: 480.0,
};

/// Where the tests park the pointer, over the middle of the viewport, so the
/// wheel events reach the list.
const POINTER: Point = Point { x: 320.0, y: 240.0 };

/// The rows the list mounts above and below the viewport.
const OVERSCAN: usize = 4;

/// The most rows a window can mount: 25 rows of 20 pixels touch the viewport
/// at worst, and the overscan adds four on each side.
const MOUNTED_BOUND: usize = 33;

/// The most rows the list mounts at once in a viewport this tall, whatever
/// the heights say: 256 or one per logical pixel of the viewport plus a
/// partial one, whichever is more, with the overscan on both sides.
const MAX_WINDOW_ROWS: usize = {
    let per_pixel = VIEWPORT_HEIGHT as usize + 1;
    let rows = if per_pixel > 256 { per_pixel } else { 256 };
    rows + 2 * OVERSCAN
};

/// The height the list starts from. No row of the small lists has it, so a
/// stale estimate cannot pass for a measurement in them.
const ESTIMATE: f32 = 100.0;

/// The number of cases the property test runs when `PROPTEST_CASES` is unset.
const DEFAULT_CASES: u32 = 64;

/// The proptest configuration the gate runs.
///
/// A failure is written to `tests/proptest-regressions/`, beside the test
/// that found it, and that file is kept under version control.
fn config() -> ProptestConfig {
    ProptestConfig {
        cases: DEFAULT_CASES,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/proptest-regressions/virtual_list_keyed.txt"
        )))),
        ..ProptestConfig::default()
    }
}

/// The true height of the row of `key`, from its key and a seed.
///
/// The values are whole numbers between 20 and 200, so the sums the
/// assertions make are exact in f32. The seed spreads the heights across the
/// property cases.
fn row_height(key: u64, seed: u64) -> f32 {
    20.0 + (key.wrapping_mul(37).wrapping_add(seed) % 181) as f32
}

/// How far the top of the row of `key` sits from the top of the list.
fn top_of(key: u64, seed: u64) -> f32 {
    (0..key).map(|at| row_height(at, seed)).sum()
}

/// One height signal per row, which the row's own binding reads, so a test
/// can grow a row while it stays mounted.
fn height_signals_for(count: u64, seed: u64) -> Vec<RwSignal<f32>> {
    (0..count)
        .map(|key| RwSignal::new(row_height(key, seed)))
        .collect()
}

/// Builds a keyed list of label rows whose row of `key` is as tall as
/// `heights` says, in a window the size of the viewport.
fn static_harness(items: RwSignal<Vec<u64>>, seed: u64, estimate: f32) -> Harness {
    Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        let items = items.clone();
        panel().column().child(
            virtual_list_keyed(
                move || Rc::from(items.get().as_slice()),
                |item| *item,
                estimate,
                move |item| {
                    panel()
                        .height(px(row_height(*item, seed)))
                        .child(label(format!("Key {item}")))
                },
            )
            .height(px(VIEWPORT_HEIGHT)),
        )
    })
}

/// Builds a keyed list whose row of `key` reads its height from
/// `heights[key]`, so a test can grow a row while it stays mounted.
fn keyed_harness(items: RwSignal<Vec<u64>>, heights: Vec<RwSignal<f32>>, estimate: f32) -> Harness {
    keyed_harness_following(items, heights, estimate, None)
}

/// Builds the list of [`keyed_harness`], following its end through
/// `following` when one is given.
fn keyed_harness_following(
    items: RwSignal<Vec<u64>>,
    heights: Vec<RwSignal<f32>>,
    estimate: f32,
    following: Option<RwSignal<bool>>,
) -> Harness {
    let bound_items = items;
    let bound_heights: Rc<[RwSignal<f32>]> = Rc::from(heights);
    Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        let items = bound_items.clone();
        let heights = Rc::clone(&bound_heights);
        let list = virtual_list_keyed(
            move || Rc::from(items.get().as_slice()),
            |item| *item,
            estimate,
            move |item| {
                let key = *item as usize;
                let heights = Rc::clone(&heights);
                panel()
                    .height(move || px(heights[key].get()))
                    .child(label(format!("Key {key}")))
            },
        )
        .height(px(VIEWPORT_HEIGHT));
        let list = match following.clone() {
            Some(following) => list.follow_end(following),
            None => list,
        };
        panel().column().child(list)
    })
}

/// Wheels the list by `down` logical pixels, scrolling down when positive.
fn wheel(harness: &mut Harness, down: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: down },
    });
}

/// Panics when the app still holds work that only a frame can finish.
fn assert_settled(harness: &mut Harness) {
    assert!(
        !harness.app().needs_frame(),
        "the frame left work pending, so the screen would not be settled \
         until another frame ran"
    );
}

/// Runs the frames that a paint-time report asks for, and checks each one
/// like the frame before it.
///
/// A keyed list can walk its offset while a batch of measurements changes
/// the heights behind the viewport, so settling may take a frame per batch.
fn settle(harness: &mut Harness) {
    for _ in 0..8 {
        if !harness.woken() {
            return;
        }
        harness.frame();
        assert_settled(harness);
        harness.assert_matches_full_repaint();
    }
    panic!("the list still woke the app after eight frames, so it never settles");
}

/// The screen top and height of every mounted row, from the layout dump.
///
/// Each row is one `MeasureRow` wrapper, as tall as its content. The rows
/// flow edge to edge from the anchored one, which sits where the index
/// puts it.
fn row_rects(harness: &Harness) -> Vec<(f32, f32)> {
    harness
        .layout_dump()
        .lines()
        .filter_map(|line| {
            let start = line.find("MeasureRow [")?;
            let numbers = &line[start + "MeasureRow [".len()..line.len() - 1];
            let values: Vec<f32> = numbers
                .split(", ")
                .filter_map(|value| value.parse().ok())
                .collect();
            Some((values[1], values[3] - values[1]))
        })
        .collect()
}

/// The mounted rows in screen order.
fn rows_by_position(harness: &Harness) -> Vec<(f32, f32)> {
    let mut rows = row_rects(harness);
    rows.sort_by(|first, second| first.0.total_cmp(&second.0));
    rows
}

/// The rows a full index over `keys` mounts at `offset`, as the screen top
/// and height each row should have, in list order.
///
/// The walk mirrors the index's contract: the first visible row is the last
/// one whose top sits at or before the offset, and the overscan reaches four
/// rows past the visible range on both sides.
fn expected_rows(keys: &[u64], height: impl Fn(u64) -> f32, offset: f32) -> Vec<(f32, f32)> {
    let tops: Vec<f32> = keys
        .iter()
        .scan(0.0f32, |top, key| {
            let here = *top;
            *top += height(*key);
            Some(here)
        })
        .collect();
    let first = tops.iter().rposition(|top| *top <= offset).unwrap_or(0);
    let last = tops
        .iter()
        .rposition(|top| *top <= offset + VIEWPORT_HEIGHT)
        .unwrap_or(0);
    let start = first.saturating_sub(OVERSCAN);
    let end = (last + OVERSCAN).min(keys.len() - 1);
    (start..=end)
        .map(|at| (tops[at] - offset, height(keys[at])))
        .collect()
}

#[test]
fn measured_reveal_shows_a_deep_target_in_a_grown_overscan_row() {
    TextSystem::bundled_only().install();
    for (target_key, offset, target_y) in [
        (25, 0.0, 3900.0),
        (197, 4000.0, 80.0),
        (499, 9500.0, 3900.0),
    ] {
        let height = RwSignal::new(20.0);
        let request = RwSignal::new(None::<RevealOrder>);
        let outer = RwSignal::new(0.0);
        let index = ListScroll::new();
        let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
            let height = height.clone();
            let request = request.clone();
            let outer = outer.clone();
            let index = index.clone();
            move || {
                let list = virtual_list_keyed_with_scroll(
                    || Rc::from((0..500).collect::<Vec<_>>()),
                    |key| *key,
                    20.0,
                    move |&key| {
                        if key != target_key {
                            return panel().height(px(20.0));
                        }
                        let height = height.clone();
                        let request = request.clone();
                        panel()
                            .height(move || px(height.get()))
                            .reveal_measured(move || {
                                Some((request.get()?, move |_: &Panel, _| {
                                    Some(Rect::new(0.0, target_y, 10.0, target_y + 20.0))
                                }))
                            })
                    },
                    None,
                    &index,
                )
                .height(px(VIEWPORT_HEIGHT))
                .shrink(0.0);
                scroll(
                    panel()
                        .column()
                        .child(list)
                        .child(panel().height(px(VIEWPORT_HEIGHT)).shrink(0.0)),
                )
                .offset(outer)
            }
        });
        harness.frame();
        harness.settle();
        index.seek(offset);
        harness.settle();
        let top = target_key as f32 * 20.0 - offset;
        assert!(row_rects(&harness).contains(&(top, 20.0)));
        height.set(30.0);
        harness.settle();
        assert_eq!(index.extent(), 10_010.0);
        outer.set(VIEWPORT_HEIGHT);
        harness.settle();
        height.set(4000.0);
        harness.settle();
        assert!(row_rects(&harness).iter().any(|&(_, h)| h == 4000.0));

        assert_eq!(index.extent(), 10_010.0);
        request.set(Some(RevealOrder::now()));
        harness.settle();
        assert!(
            row_rects(&harness).iter().any(|&(top, height)| {
                height == 4000.0
                    && top + target_y >= 0.0
                    && top + target_y + 20.0 <= VIEWPORT_HEIGHT - outer.get()
            }),
            "the measured target in row {target_key} must be visible after the list settles"
        );
    }
}

#[test]
fn ten_thousand_rows_mount_a_bounded_window_at_three_offsets() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..10_000).collect::<Vec<u64>>());
    let mut harness = static_harness(items, 0, ESTIMATE);
    harness.frame();
    settle(&mut harness);

    let keys: Vec<u64> = (0..10_000).collect();
    let mounted = row_rects(&harness).len();
    assert!(
        mounted <= MOUNTED_BOUND,
        "the top of the list mounted {mounted} rows"
    );
    assert_eq!(
        rows_by_position(&harness),
        expected_rows(&keys, |key| row_height(key, 0), 0.0),
        "the top of the list mounted the wrong rows"
    );

    // The middle of the list holds no measurement yet, so the rows mount at
    // estimated positions first. The row the offset lands in anchors the
    // view, and keeps its place on screen while the measurements of the
    // rows around it land.
    harness.move_to(POINTER);
    wheel(&mut harness, 5_000.0 * ESTIMATE);
    harness.frame();
    let anchored = anchored_row(&rows_by_position(&harness));
    settle(&mut harness);
    let middle = rows_by_position(&harness);
    assert!(
        middle.len() <= MOUNTED_BOUND,
        "the middle of the list mounted {} rows",
        middle.len()
    );
    let anchored = anchored.expect("a row sits at the top of the viewport");
    assert!(
        middle.contains(&anchored),
        "the anchored row {anchored:?} moved while the rows around it were measured"
    );
    assert_contiguous_over_viewport(&middle);

    // The end of the list: the last mounted row is the last key, and once
    // those rows are measured a scroll to the end puts its bottom on the
    // bottom of the viewport.
    wheel(&mut harness, 100_000_000.0);
    harness.frame();
    settle(&mut harness);
    wheel(&mut harness, 100_000_000.0);
    harness.frame();
    settle(&mut harness);
    let end = rows_by_position(&harness);
    assert!(
        end.len() <= MOUNTED_BOUND,
        "the end of the list mounted {} rows",
        end.len()
    );
    assert_contiguous_over_viewport(&end);
    let last_heights: Vec<f32> = end.iter().rev().map(|row| row.1).collect();
    let expected_heights: Vec<f32> = (0..end.len() as u64)
        .map(|back| row_height(9_999 - back, 0))
        .collect();
    assert_eq!(
        last_heights, expected_heights,
        "the window ends at the last key with every height measured"
    );
    let bottom = end.last().map(|row| row.0 + row.1);
    assert_eq!(
        bottom,
        Some(VIEWPORT_HEIGHT),
        "the last row ends at the bottom of the viewport"
    );
    harness.assert_matches_full_repaint();
}

/// The row the list anchors on: the last one whose top is at or above the
/// top of the viewport.
///
/// Before the measurements land, the rows sit where the estimates put them,
/// so the anchored row can end above the viewport while its estimate still
/// reaches into it.
fn anchored_row(rows: &[(f32, f32)]) -> Option<(f32, f32)> {
    rows.iter().rev().find(|row| row.0 <= 0.0).copied()
}

/// Panics unless the rows sit edge to edge and cover the whole viewport.
fn assert_contiguous_over_viewport(rows: &[(f32, f32)]) {
    for pair in rows.windows(2) {
        assert_eq!(
            pair[0].0 + pair[0].1,
            pair[1].0,
            "a row does not start where the row above it ends: {pair:?}"
        );
    }
    let first = rows.first().expect("the window holds rows");
    let last = rows.last().expect("the window holds rows");
    assert!(first.0 <= 0.0, "the rows start below the top: {first:?}");
    assert!(
        last.0 + last.1 >= VIEWPORT_HEIGHT,
        "the rows end above the bottom: {last:?}"
    );
}

#[test]
fn a_row_growing_above_the_anchor_keeps_every_mounted_row_where_it_was() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..60).collect::<Vec<u64>>());
    let heights = height_signals_for(60, 0);
    let mut harness = keyed_harness(items, heights.clone(), ESTIMATE);
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);

    // Rows 0 to 9 carry their measured heights by now, so scrolling exactly
    // to the top of key 9 anchors it, with key 5 mounted in the overscan
    // above the viewport.
    wheel(&mut harness, top_of(9, 0));
    harness.frame();
    settle(&mut harness);

    let before = rows_by_position(&harness);
    assert_eq!(before.len(), 13, "the window holds keys 5 to 17");
    assert!(
        before.iter().any(|(top, _)| *top == 0.0),
        "key 9 is anchored at the top of the viewport"
    );

    let growth = 40.0;
    heights[5].update(|height| *height += growth);
    harness.frame();
    settle(&mut harness);

    let after = rows_by_position(&harness);

    // The view compensates for the growth, so every row but the grown one
    // keeps its screen position, and the grown one keeps its place in the
    // list while moving up by the growth, still above the viewport.
    let moved: Vec<(f32, f32)> = after
        .iter()
        .filter(|row| !before.contains(row))
        .copied()
        .collect();
    let grown = (
        top_of(5, 0) - top_of(9, 0) - growth,
        row_height(5, 0) + growth,
    );
    assert_eq!(moved, vec![grown], "only the grown row changed on screen");
    assert!(
        grown.0 + grown.1 <= 0.0,
        "the grown row stayed above the viewport"
    );
    let emptied: Vec<(f32, f32)> = before
        .iter()
        .filter(|row| !after.contains(row))
        .copied()
        .collect();
    let old_grown = (top_of(5, 0) - top_of(9, 0), row_height(5, 0));
    assert_eq!(
        emptied,
        vec![old_grown],
        "only the grown row's place changed"
    );
}

#[test]
fn a_row_growing_at_the_anchor_keeps_its_top_and_moves_the_rows_below() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..60).collect::<Vec<u64>>());
    let heights = height_signals_for(60, 0);
    let mut harness = keyed_harness(items, heights.clone(), ESTIMATE);
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);
    wheel(&mut harness, top_of(9, 0));
    harness.frame();
    settle(&mut harness);

    let before = rows_by_position(&harness);
    let grown = heights[9].get() + 40.0;

    heights[9].update(|height| *height += 40.0);
    harness.frame();
    settle(&mut harness);

    let after = rows_by_position(&harness);

    // The anchored row keeps its top and grows downward.
    let anchored = after
        .iter()
        .find(|(top, _)| *top == 0.0)
        .expect("the anchored row stays mounted");
    assert_eq!(anchored.1, grown, "the anchored row grew downward");

    // Every row above the anchor keeps its place, and every row below it
    // moves down by exactly the growth.
    for (top, height) in after.iter().filter(|(top, _)| *top < 0.0) {
        assert!(
            before.contains(&(*top, *height)),
            "a row above the anchor moved to {top}"
        );
    }
    for (top, height) in after.iter().filter(|(top, _)| *top > 0.0) {
        assert!(
            before.contains(&(*top - 40.0, *height)),
            "a row below the anchor moved to {top}, not by the growth alone"
        );
    }
    assert_eq!(
        after.iter().filter(|(top, _)| *top > 0.0).count(),
        before.iter().filter(|(top, _)| *top > 0.0).count(),
        "the rows below the anchor stayed mounted"
    );
}

#[test]
fn a_scroll_landing_in_the_frame_a_measurement_applies_is_not_lost() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..60).collect::<Vec<u64>>());
    let mut harness = static_harness(items, 0, ESTIMATE);
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);

    // The first wheel mounts rows the list has not measured, and their
    // reports land while the frame is over. The second wheel lands in the
    // frame that applies those reports, and must not be undone by the
    // re-aiming the measurements trigger.
    wheel(&mut harness, top_of(9, 0));
    harness.frame();
    let second = 123.0;
    wheel(&mut harness, second);
    harness.frame();
    settle(&mut harness);

    let offset = top_of(9, 0) + second;
    let keys: Vec<u64> = (0..60).collect();
    assert_eq!(
        rows_by_position(&harness),
        expected_rows(&keys, |key| row_height(key, 0), offset),
        "the scroll that landed with a measurement was lost"
    );
}

#[test]
fn a_filtered_item_list_keeps_the_surviving_rows_measured_heights() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..40).collect::<Vec<u64>>());
    let mut harness = keyed_harness(items.clone(), height_signals_for(40, 0), ESTIMATE);
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);

    // Scroll through the whole list, so every row mounts once and its
    // measured height lands in the index.
    for _ in 0..12 {
        wheel(&mut harness, 400.0);
        harness.frame();
        settle(&mut harness);
    }

    // Every row is measured now, so the way back is exact.
    wheel(&mut harness, -100_000.0);
    harness.frame();
    settle(&mut harness);
    let anchor_offset = top_of(20, 0);
    wheel(&mut harness, anchor_offset);
    harness.frame();
    settle(&mut harness);

    let keys: Vec<u64> = (0..40).collect();
    assert_eq!(
        rows_by_position(&harness),
        expected_rows(&keys, |key| row_height(key, 0), anchor_offset),
        "the anchor did not land on key 20 with the measured heights"
    );

    // Keep every other item. The survivors keep their measured heights, so
    // the anchored row stays at the top of the view and the rows around it
    // sit where their measured heights put them.
    items.update(|list| list.retain(|key| key % 2 == 0));
    harness.frame();
    settle(&mut harness);

    let survivors: Vec<u64> = (0..40).step_by(2).collect();
    let filtered_offset = (0..20)
        .step_by(2)
        .map(|key| row_height(key, 0))
        .sum::<f32>();
    assert_eq!(
        rows_by_position(&harness),
        expected_rows(&survivors, |key| row_height(key, 0), filtered_offset),
        "the filtered list did not keep the surviving rows' measured heights"
    );
}

// The mounted-window bound over random scrolls of a list whose heights the
// case seeds.
proptest! {
    #![proptest_config(config())]
    #[test]
    fn wheels_over_seeded_heights_keep_the_mounted_window_bounded(
        seed in 0u64..1_000,
        steps in prop::collection::vec(0.0f32..250_000.0, 1..=6),
    ) {
        TextSystem::bundled_only().install();
        let items = RwSignal::new((0..10_000).collect::<Vec<u64>>());
        let mut harness = static_harness(items, seed, ESTIMATE);
        harness.frame();
        settle(&mut harness);
        harness.move_to(POINTER);
        for step in steps {
            wheel(&mut harness, step);
            harness.frame();
            settle(&mut harness);
            let mounted = row_rects(&harness).len();
            assert!(
                mounted <= MOUNTED_BOUND,
                "the window mounted {mounted} rows after scrolling by {step}"
            );
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_row_growing_above_the_viewport_at_the_end_keeps_the_rows_in_view() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..60).collect::<Vec<u64>>());
    let heights = height_signals_for(60, 0);
    let mut harness = keyed_harness(items, heights.clone(), ESTIMATE);
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);
    for _ in 0..2 {
        wheel(&mut harness, 100_000.0);
        harness.frame();
        settle(&mut harness);
    }

    let before = rows_by_position(&harness);
    let bottom = before.last().map(|row| row.0 + row.1);
    assert_eq!(bottom, Some(VIEWPORT_HEIGHT), "the view sits at the end");
    // The rows are keys 59 and down, from the bottom, so the first mounted
    // row that sits wholly above the viewport names its key by its place.
    let above = before
        .iter()
        .rposition(|row| row.0 + row.1 <= 0.0)
        .expect("the overscan mounts a row above the viewport");
    let key = 59 - (before.len() - 1 - above);
    heights[key].update(|height| *height += 40.0);
    harness.frame();
    settle(&mut harness);

    let after = rows_by_position(&harness);
    let visible = |rows: &[(f32, f32)]| -> Vec<(f32, f32)> {
        rows.iter()
            .filter(|row| row.0 + row.1 > 0.0)
            .copied()
            .collect()
    };
    assert_eq!(
        visible(&after),
        visible(&before),
        "the rows in view did not move when a row above them grew"
    );
}

#[test]
fn zero_height_rows_between_visible_ones_mount_a_bounded_window() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..5_000).collect::<Vec<u64>>());
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        panel().column().child(
            virtual_list_keyed(
                move || Rc::from(items.get().as_slice()),
                |item| *item,
                20.0,
                // One row in fifty shows; the rest measure nothing, the way
                // rows a filter hides do.
                |item| panel().height(px(if item % 50 == 0 { 20.0 } else { 0.0 })),
            )
            .height(px(VIEWPORT_HEIGHT)),
        )
    });
    harness.frame();
    let mut mounted = row_rects(&harness).len();
    for _ in 0..400 {
        if !harness.woken() {
            break;
        }
        harness.frame();
        mounted = mounted.max(row_rects(&harness).len());
    }
    assert!(
        !harness.woken(),
        "the list kept asking for frames while it measured"
    );
    assert!(
        mounted <= MAX_WINDOW_ROWS,
        "rows that measure nothing pulled {mounted} rows into the window"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn many_small_rows_fill_a_tall_viewport_without_a_gap() {
    TextSystem::bundled_only().install();
    let tall = 1_200.0;
    let row = 4.0;
    let items = RwSignal::new((0..600).collect::<Vec<u64>>());
    let mut harness = Harness::new(WINDOW.width, tall, 1.0, move || {
        panel().column().child(
            virtual_list_keyed(
                move || Rc::from(items.get().as_slice()),
                |item| *item,
                row,
                move |_| panel().height(px(row)),
            )
            .height(px(tall)),
        )
    });
    harness.frame();
    settle(&mut harness);

    let rows = rows_by_position(&harness);
    for pair in rows.windows(2) {
        assert_eq!(
            pair[0].0 + pair[0].1,
            pair[1].0,
            "a row does not start where the row above it ends: {pair:?}"
        );
    }
    let bottom = rows.last().map_or(0.0, |last| last.0 + last.1);
    assert!(
        bottom >= tall,
        "{} rows of {row} pixels end at {bottom}, leaving the bottom of a \
         {tall}-pixel viewport blank",
        rows.len()
    );
}

#[test]
fn scrolling_does_not_run_the_items_closure() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..1_000).collect::<Vec<u64>>());
    let runs = Rc::new(Cell::new(0u32));
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
        let runs = Rc::clone(&runs);
        move || {
            panel().column().child(
                virtual_list_keyed(
                    move || {
                        runs.set(runs.get() + 1);
                        Rc::from(items.get().as_slice())
                    },
                    |item| *item,
                    ESTIMATE,
                    |item| panel().height(px(row_height(*item, 0))),
                )
                .height(px(VIEWPORT_HEIGHT)),
            )
        }
    });
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);
    let before = runs.get();
    for _ in 0..5 {
        wheel(&mut harness, 300.0);
        harness.frame();
        settle(&mut harness);
    }
    assert_eq!(
        runs.get(),
        before,
        "a frame that only scrolls reads no items"
    );
}

thread_local! {
    /// How many times a [`CountedKey`] was cloned on this test's thread.
    static KEY_CLONES: Cell<u64> = const { Cell::new(0) };
}

/// A key that counts its clones, so a test can tell a frame that copies the
/// window's keys from one that keeps them.
#[derive(Debug, PartialEq, Eq, Hash)]
struct CountedKey(u64);

impl Clone for CountedKey {
    fn clone(&self) -> Self {
        KEY_CLONES.with(|clones| clones.set(clones.get() + 1));
        CountedKey(self.0)
    }
}

#[test]
fn an_append_keys_each_item_once_and_keeps_the_index() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new(Rc::<[u64]>::from((0..10_000).collect::<Vec<u64>>()));
    let key_calls = Rc::new(Cell::new(0u64));
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
        let items = items.clone();
        let key_calls = Rc::clone(&key_calls);
        move || {
            let key_calls = Rc::clone(&key_calls);
            panel().column().child(
                virtual_list_keyed(
                    move || items.get(),
                    move |item| {
                        key_calls.set(key_calls.get() + 1);
                        CountedKey(*item)
                    },
                    ESTIMATE,
                    |item| panel().height(px(row_height(*item, 0))),
                )
                .height(px(VIEWPORT_HEIGHT)),
            )
        }
    });
    harness.frame();
    settle(&mut harness);

    key_calls.set(0);
    KEY_CLONES.with(|clones| clones.set(0));
    items.update(|list| {
        let mut grown = list.to_vec();
        grown.extend([10_000, 10_001]);
        *list = Rc::from(grown);
    });
    harness.frame();
    settle(&mut harness);
    let calls = key_calls.get();
    assert_eq!(calls, 10_002, "an append keys each item exactly once");
    // A rebuild clones every key into the index's positions; the window
    // and the anchor clone a few dozen at most.
    let clones = KEY_CLONES.with(Cell::get);
    assert!(
        clones < 1_000,
        "an append to 10,000 rows cloned {clones} keys, so it rebuilt the index"
    );
}

#[test]
fn an_edit_in_the_middle_with_an_append_rebuilds_the_index() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..40).collect::<Vec<u64>>());
    let mut harness = keyed_harness(items.clone(), height_signals_for(41, 0), ESTIMATE);
    harness.frame();
    settle(&mut harness);

    // Swapping two items in view and appending one in the same update must
    // show the swapped rows where the new order puts them.
    items.update(|list| {
        list.swap(1, 2);
        list.push(40);
    });
    harness.frame();
    settle(&mut harness);

    let keys: Vec<u64> = items.get();
    assert_eq!(
        rows_by_position(&harness),
        expected_rows(&keys, |key| row_height(key, 0), 0.0),
        "the rows do not follow the edited order"
    );
}

#[test]
fn a_scroll_inside_the_mounted_rows_copies_no_window() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new(Rc::<[u64]>::from((0..1_000).collect::<Vec<u64>>()));
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
        let items = items.clone();
        move || {
            panel().column().child(
                virtual_list_keyed(
                    move || items.get(),
                    |item| CountedKey(*item),
                    ESTIMATE,
                    |item| panel().height(px(row_height(*item, 0))),
                )
                .height(px(VIEWPORT_HEIGHT)),
            )
        }
    });
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);

    // Key 0 is 20 pixels tall, so steps of one pixel stay inside it and the
    // window keeps the same rows.
    let window = row_rects(&harness).len() as u64;
    let steps = 5;
    KEY_CLONES.with(|clones| clones.set(0));
    for _ in 0..steps {
        wheel(&mut harness, 1.0);
        harness.frame();
        settle(&mut harness);
    }
    let clones = KEY_CLONES.with(Cell::get);
    assert!(
        clones < steps * window,
        "{steps} scroll frames over {window} mounted rows cloned {clones} keys, so \
         each frame copied the window"
    );
}

#[test]
fn a_leading_run_of_empty_rows_shows_again_when_it_grows() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..60).collect::<Vec<u64>>());
    let heights = height_signals_for(60, 0);
    let empty = 0..10usize;
    for key in empty.clone() {
        heights[key].set(0.0);
    }
    let mut harness = keyed_harness(items, heights.clone(), ESTIMATE);
    harness.frame();
    settle(&mut harness);

    // The ten empty rows measured nothing at the top of the list. When they
    // grow back, the list must still hold them, so their new heights land
    // and the top of the list shows them again.
    for key in empty.clone() {
        heights[key].set(30.0);
    }
    harness.frame();
    settle(&mut harness);

    let keys: Vec<u64> = (0..60).collect();
    let height = |key: u64| {
        if empty.contains(&(key as usize)) {
            30.0
        } else {
            row_height(key, 0)
        }
    };
    assert_eq!(
        rows_by_position(&harness),
        expected_rows(&keys, height, 0.0),
        "the rows that grew back at the top of the list are not shown"
    );
}

/// Panics when two mounted rows overlap on screen.
fn assert_no_overlap(rows: &[(f32, f32)], frame: &str) {
    for pair in rows.windows(2) {
        assert!(
            pair[0].0 + pair[0].1 <= pair[1].0,
            "{frame}: a row overlaps the row below it: {pair:?}"
        );
    }
}

#[test]
fn no_frame_shows_overlapping_rows_while_rows_grow() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..60).collect::<Vec<u64>>());
    let heights = height_signals_for(60, 0);
    let mut harness = keyed_harness(items, heights.clone(), ESTIMATE);
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);
    wheel(&mut harness, top_of(9, 0));
    harness.frame();
    settle(&mut harness);
    let before = rows_by_position(&harness);
    let in_view = |rows: &[(f32, f32)]| -> Vec<(f32, f32)> {
        rows.iter().filter(|row| row.0 >= 0.0).copied().collect()
    };

    // Key 8 ends exactly at the top of the viewport. Growing it must not
    // reach into the view, not even in the frame before its measurement
    // lands in the index.
    heights[8].update(|height| *height += 40.0);
    harness.frame();
    let rows = rows_by_position(&harness);
    assert_no_overlap(&rows, "the frame a row above the anchor grew");
    assert_eq!(
        in_view(&rows),
        in_view(&before),
        "the rows in view moved in the frame a row above them grew"
    );
    settle(&mut harness);

    // The anchored row streams: it grows every frame, and every frame shows
    // the rows below it pushed down by exactly its growth.
    for step in 1..=5 {
        heights[9].update(|height| *height += 12.0);
        harness.frame();
        let rows = rows_by_position(&harness);
        assert_no_overlap(&rows, &format!("streaming frame {step}"));
        let anchored = rows
            .iter()
            .find(|row| row.0 == 0.0)
            .expect("the anchored row keeps its top");
        assert_eq!(
            anchored.1,
            heights[9].get(),
            "frame {step} shows the new height"
        );
    }
    settle(&mut harness);
    harness.assert_matches_full_repaint();
}

/// The bottom edge of the lowest mounted row on screen.
fn last_bottom(harness: &Harness) -> f32 {
    let rows = rows_by_position(harness);
    let last = rows.last().expect("the list mounts rows");
    last.0 + last.1
}

/// The mounted rows that show in the viewport.
fn visible_rows(harness: &Harness) -> Vec<(f32, f32)> {
    rows_by_position(harness)
        .into_iter()
        .filter(|row| row.0 + row.1 > 0.0 && row.0 < VIEWPORT_HEIGHT)
        .collect()
}

/// A following list in its harness, with the signals that drive it.
struct Following {
    /// The harness the list runs in.
    harness: Harness,
    /// The keys the list shows.
    items: RwSignal<Vec<u64>>,
    /// The height of the row of each key.
    heights: Vec<RwSignal<f32>>,
    /// The list's follow signal.
    following: RwSignal<bool>,
}

/// Builds a following list of the first `count` of `total` rows, settled at
/// its end.
fn following_list(count: u64, total: u64) -> Following {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..count).collect::<Vec<u64>>());
    let heights = height_signals_for(total, 0);
    let following = RwSignal::new(true);
    let mut harness = keyed_harness_following(
        items.clone(),
        heights.clone(),
        ESTIMATE,
        Some(following.clone()),
    );
    harness.frame();
    settle(&mut harness);
    harness.move_to(POINTER);
    Following {
        harness,
        items,
        heights,
        following,
    }
}

#[test]
fn a_following_list_shows_a_resized_last_row_in_the_frame_the_viewport_changes() {
    for viewport in [100.0, 200.0, 230.0] {
        for full in [30.0, 70.0, 140.0, 280.0] {
            let height = RwSignal::new(50.0);
            let index = ListScroll::new();
            let (read, down) = (height.clone(), index.clone());
            let mut harness = Harness::new(180.0, 200.0, 1.0, move || {
                virtual_list_keyed_with_scroll(
                    || Rc::from((0..8).collect::<Vec<_>>()),
                    |key| *key,
                    50.0,
                    move |&key| {
                        let height = read.clone();
                        panel()
                            .height(move || px(if key == 7 { height.get() } else { 50.0 }))
                            .shrink(0.0)
                    },
                    None,
                    &down,
                )
                .follow_end(RwSignal::new(true))
            });
            harness.settle();
            assert_eq!(index.offset(), 200.0);
            height.set(full);
            harness.app().set_viewport(Size::new(180.0, viewport), 1.0);
            for expected in [200.0f32.min(400.0 - viewport), 350.0 + full - viewport] {
                harness.frame();
                assert_eq!(
                    (last_bottom(&harness), index.offset()),
                    (viewport, expected),
                    "viewport {viewport}, last row {full}"
                );
            }
            harness.settle();
            assert_eq!(last_bottom(&harness), viewport);
        }
    }
}

/// Appends the next `count` keys to `items`.
fn append(items: &RwSignal<Vec<u64>>, count: u64) {
    items.update(|items| {
        let next = items.len() as u64;
        items.extend(next..next + count);
    });
}

#[test]
fn appends_while_following_keep_the_last_row_at_the_bottom_edge() {
    let Following {
        mut harness, items, ..
    } = following_list(20, 60);
    assert_eq!(
        last_bottom(&harness),
        VIEWPORT_HEIGHT,
        "the list starts at its end"
    );
    for round in 0..10 {
        // Each append mounts rows taller or shorter than the estimate,
        // which the frame that mounts them lays out before any of their
        // measurements reach the index.
        append(&items, 1 + round % 3);
        harness.frame();
        assert_eq!(
            last_bottom(&harness),
            VIEWPORT_HEIGHT,
            "the frame of append {round} shows the last row off the bottom edge"
        );
        settle(&mut harness);
        assert_eq!(
            last_bottom(&harness),
            VIEWPORT_HEIGHT,
            "append {round} settled with the last row off the bottom edge"
        );
    }
}

#[test]
fn appending_after_a_wheel_step_up_moves_nothing_in_view() {
    let Following {
        mut harness,
        items,
        following,
        ..
    } = following_list(20, 60);
    wheel(&mut harness, -50.0);
    harness.frame();
    settle(&mut harness);
    assert!(!following.get(), "a step up from the end stops following");
    let before = visible_rows(&harness);

    append(&items, 3);
    harness.frame();
    assert_eq!(
        visible_rows(&harness),
        before,
        "the frame of the append moved the rows in view of a list that stopped following"
    );
    settle(&mut harness);

    assert_eq!(
        visible_rows(&harness),
        before,
        "an append moved the rows in view of a list that stopped following"
    );
    assert!(!following.get(), "an append turned following back on");
}

#[test]
fn a_wheel_step_back_to_the_end_follows_the_next_append() {
    let Following {
        mut harness,
        items,
        following,
        ..
    } = following_list(20, 60);
    wheel(&mut harness, -50.0);
    harness.frame();
    settle(&mut harness);
    wheel(&mut harness, 100.0);
    harness.frame();
    settle(&mut harness);
    assert!(following.get(), "a step down to the end follows again");

    append(&items, 2);
    harness.frame();
    assert_eq!(
        last_bottom(&harness),
        VIEWPORT_HEIGHT,
        "the append after the step back was not followed"
    );
    settle(&mut harness);
    assert_eq!(last_bottom(&harness), VIEWPORT_HEIGHT);
}

#[test]
fn a_last_row_growing_every_frame_keeps_its_bottom_edge_in_view() {
    let Following {
        mut harness,
        heights,
        ..
    } = following_list(20, 60);
    for frame in 0..30 {
        heights[19].update(|height| *height += 13.0);
        harness.frame();
        assert_eq!(
            last_bottom(&harness),
            VIEWPORT_HEIGHT,
            "frame {frame} of the growth shows the last row's bottom edge out of view"
        );
        harness.assert_matches_full_repaint();
    }
    settle(&mut harness);
    assert_eq!(last_bottom(&harness), VIEWPORT_HEIGHT);
}

#[test]
fn a_following_list_receiving_appends_matches_a_full_repaint() {
    let Following {
        mut harness, items, ..
    } = following_list(20, 60);
    for _ in 0..12 {
        append(&items, 2);
        harness.frame();
        harness.assert_matches_full_repaint();
        settle(&mut harness);
    }
}

/// Streams appends of rows far taller than the estimate into a following
/// list, so the newest row's measurement is always still on its way.
fn stream_tall_rows(harness: &mut Harness, items: &RwSignal<Vec<u64>>, heights: &[RwSignal<f32>]) {
    for _ in 0..6 {
        let next = items.read(|items| items.len());
        heights[next].set(300.0);
        append(items, 1);
        harness.frame();
    }
    assert_eq!(
        last_bottom(harness),
        VIEWPORT_HEIGHT,
        "the list followed the stream"
    );
}

/// The item edit that lands in the frame a test stops following in.
#[derive(Clone, Copy, Debug)]
enum Edit {
    /// No edit.
    Nothing,
    /// One key appended.
    Append,
    /// The first key removed and one appended, as a capped log does.
    Roll,
}

impl Edit {
    /// Every edit a test runs through.
    const ALL: [Edit; 3] = [Edit::Nothing, Edit::Append, Edit::Roll];

    /// Applies the edit to `items`.
    fn apply(self, items: &RwSignal<Vec<u64>>) {
        match self {
            Edit::Nothing => {}
            Edit::Append => append(items, 1),
            Edit::Roll => items.update(|items| {
                let next = items.last().map_or(0, |last| last + 1);
                items.remove(0);
                items.push(next);
            }),
        }
    }
}

/// The tops of the visible rows.
fn visible_tops(harness: &Harness) -> Vec<f32> {
    visible_rows(harness).iter().map(|row| row.0).collect()
}

#[test]
fn a_wheel_step_off_a_stream_of_tall_rows_moves_the_view_by_the_step() {
    // The step lands in a frame of its own, then in frames that also edit
    // the items, as every step does into a list that grows every frame.
    for edit in Edit::ALL {
        let Following {
            mut harness,
            items,
            heights,
            ..
        } = following_list(20, 60);
        stream_tall_rows(&mut harness, &items, &heights);
        let before = visible_rows(&harness);

        edit.apply(&items);
        wheel(&mut harness, -10.0);
        harness.frame();
        settle(&mut harness);

        // The step moved the view up by ten pixels, so every row that stayed
        // in view sits ten pixels lower.
        let moved: Vec<(f32, f32)> = before
            .iter()
            .map(|row| (row.0 + 10.0, row.1))
            .filter(|row| row.0 < VIEWPORT_HEIGHT)
            .collect();
        assert_eq!(
            visible_rows(&harness),
            moved,
            "the step off the end moved the view by more than the step, edit: {edit:?}"
        );
    }
}

#[test]
fn stopping_a_follow_off_a_stream_of_tall_rows_moves_nothing() {
    for edit in Edit::ALL {
        let Following {
            mut harness,
            items,
            heights,
            following,
        } = following_list(20, 60);
        stream_tall_rows(&mut harness, &items, &heights);
        let before = visible_tops(&harness);

        edit.apply(&items);
        following.set(false);
        harness.frame();
        assert_eq!(
            visible_tops(&harness),
            before,
            "the frame that stopped following moved the rows in view, edit: {edit:?}"
        );
        settle(&mut harness);
        assert_eq!(
            visible_tops(&harness),
            before,
            "stopping the follow moved the rows in view, edit: {edit:?}"
        );
    }
}

#[test]
fn a_tiny_row_seen_once_does_not_widen_a_measured_following_window() {
    TextSystem::bundled_only().install();
    let items = RwSignal::new((0..200).collect::<Vec<u64>>());
    let heights: Vec<RwSignal<f32>> = (0..200)
        .map(|key| RwSignal::new(if key == 0 { 1.0 } else { 100.0 }))
        .collect();
    let following = RwSignal::new(false);
    let mut harness = keyed_harness_following(items, heights, ESTIMATE, Some(following.clone()));
    harness.frame();
    settle(&mut harness);
    following.set(true);
    harness.frame();
    settle(&mut harness);

    assert_eq!(
        last_bottom(&harness),
        VIEWPORT_HEIGHT,
        "the list follows its end"
    );
    // Five rows of 100 pixels fill the viewport, and the overscan adds four
    // above them.
    assert!(
        row_rects(&harness).len() <= 10,
        "a following window of measured rows mounted {} rows",
        row_rects(&harness).len()
    );
}

#[test]
fn a_batch_of_short_rows_appended_while_following_fills_the_viewport() {
    let Following {
        mut harness,
        items,
        heights,
        ..
    } = following_list(20, 60);
    // The last row, which shows, measures 20 pixels, and the batch lays out
    // at 24 against an estimate of 100.
    heights[19].set(20.0);
    harness.frame();
    settle(&mut harness);
    for height in &heights[20..50] {
        height.set(24.0);
    }
    append(&items, 30);
    for frame in 0..4 {
        harness.frame();
        let rows = rows_by_position(&harness);
        let first = rows.first().expect("the list mounts rows");
        assert!(
            first.0 <= 0.0,
            "frame {frame} after the batch leaves the top {} pixels of the viewport empty",
            first.0
        );
        assert_eq!(last_bottom(&harness), VIEWPORT_HEIGHT);
    }
    settle(&mut harness);
}

fn resize_mounted_labels(pending: bool) {
    use smudge_widgets::virtual_lines;

    TextSystem::bundled_only().install();
    let height = RwSignal::new(40.0);
    let font = RwSignal::new(40.0);
    let estimate = height.clone();
    let read = font.clone();
    let mut harness = Harness::new(200.0, 120.0, 1.0, move || {
        virtual_lines(
            || 7,
            move || estimate.get(),
            None,
            move |index| {
                let size = read.clone();
                label(format!("Row {index}"))
                    .font_size(move || size.get())
                    .line_height(1.0)
                    .min_height(px(40.0))
            },
        )
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 50.0, y: 50.0 });
    wheel(&mut harness, 20.0);
    harness.frame();
    harness.settle();
    let before = rows_by_position(&harness);
    assert_eq!(before.len(), 7);
    assert_eq!(before[0], (-20.0, 40.0));

    if pending {
        font.set(60.0);
        harness.frame();
    } else {
        font.set(20.0);
    }
    height.set(20.0);
    harness.frame();
    harness.settle();
    let resized = rows_by_position(&harness);
    wheel(&mut harness, 1_000_000.0);
    harness.frame();
    harness.settle();
    let end = rows_by_position(&harness);
    let actual = if pending { 60.0 } else { 40.0 };
    assert!(
        harness
            .app()
            .semantics_nodes()
            .iter()
            .any(|node| node.value.as_deref() == Some("Row 6") && node.bounds.y1 == 120.0),
        "last row unreachable: {end:?}"
    );
    assert_eq!(
        (resized[0], *end.last().expect("last mounted row")),
        ((-actual / 2.0, actual), (120.0 - actual, actual)),
        "resized={resized:?}, end={end:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_smaller_stride_keeps_the_anchor_and_extent_of_unchanged_mounted_rows() {
    resize_mounted_labels(false);
}

#[test]
fn a_smaller_stride_keeps_the_latest_height_reported_before_the_change() {
    resize_mounted_labels(true);
}

/// Heights that are whole pixels, and heights that are not.
const HEIGHTS: [fn(u64) -> f32; 2] = [
    |key| row_height(key, 3),
    |key| 40.0 + (key % 7) as f32 * 0.3,
];

/// How often a row was mounted and painted.
#[derive(Default)]
struct Counts {
    mounted: Cell<u32>,
    painted: Cell<u32>,
}

/// Builds a list of `items` with a color of its own for each row, and counts
/// how often each one was mounted and painted.
fn counting_harness(
    items: &RwSignal<Vec<u64>>,
    height: fn(u64) -> f32,
    following: Option<RwSignal<bool>>,
) -> (Harness, Rc<[Counts]>) {
    TextSystem::bundled_only().install();
    let rows: Rc<[Counts]> = (0..400).map(|_| Counts::default()).collect();
    let (items, counts) = (items.clone(), Rc::clone(&rows));
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        let (items, counts) = (items.clone(), Rc::clone(&counts));
        let list = virtual_list_keyed(
            move || Rc::from(items.get()),
            |key| *key,
            ESTIMATE,
            move |&key| {
                let counts = Rc::clone(&counts);
                counts[key as usize].mounted.update(|count| count + 1);
                canvas(move |painter| {
                    counts[key as usize].painted.update(|count| count + 1);
                    let all = Rect::from_origin_size(Point::default(), painter.size());
                    painter.fill_rect(all, Corners::default(), key_color(key));
                })
                .height(px(height(key)))
            },
        )
        .height(px(VIEWPORT_HEIGHT));
        match following.clone() {
            Some(following) => list.follow_end(following),
            None => list,
        }
    });
    harness.settle();
    harness.move_to(POINTER);
    (harness, rows)
}

/// A color that no other of 400 rows has, and that is not the background's.
fn key_color(key: u64) -> Color {
    Color::rgb(40 + (key % 100) as u8, 10 * (key / 100) as u8, 90)
}

/// Returns the keys whose rows show in the middle of the viewport, from the
/// top down.
fn shown_keys(harness: &Harness) -> Vec<u64> {
    let mut keys: Vec<u64> = (0..WINDOW.height as u32)
        .map(|y| {
            let [red, green, ..] = harness.pixel(320, y).expect("the pixel is in the window");
            u64::from(red - 40) + 100 * u64::from(green / 10)
        })
        .collect();
    keys.dedup();
    keys
}

/// Runs `step` for each of `steps` and checks after it that no row was painted
/// more often than it was mounted, and that every row on screen was painted
/// since it was.
///
/// A row may be mounted and painted shortly before it comes into view, because
/// the first layout goes by estimated heights.
fn assert_paints_only_what_appears<T>(
    harness: &mut Harness,
    rows: &[Counts],
    steps: impl IntoIterator<Item = T>,
    mut step: impl FnMut(&mut Harness, T),
) {
    for at in steps {
        step(harness, at);
        harness.settle();
        harness.assert_matches_full_repaint();
        let shown = shown_keys(harness);
        assert!(
            shown.is_sorted_by(|a, b| b - a == 1),
            "{shown:?} leaves none out"
        );
        for (key, row) in (0..).zip(rows) {
            let (mounted, painted) = (row.mounted.get(), row.painted.get());
            assert!(
                painted <= mounted && (painted == mounted || !shown.contains(&key)),
                "row {key} was mounted {mounted} times and painted {painted} times, \
                 and {shown:?} show"
            );
        }
    }
}

#[test]
fn a_scroll_paints_exactly_the_rows_that_come_into_view() {
    for height in HEIGHTS {
        for step in [37.0, 150.0] {
            let items = RwSignal::new((0..400).collect());
            let (mut harness, rows) = counting_harness(&items, height, None);
            let turns = (6000.0 / step) as usize;
            let steps = std::iter::repeat_n(step, turns).chain(std::iter::repeat_n(-step, turns));
            assert_paints_only_what_appears(&mut harness, &rows, steps, wheel);
        }
    }
}

#[test]
fn a_row_added_to_a_followed_list_repaints_no_other_row() {
    for height in HEIGHTS {
        let items = RwSignal::new((0..100).collect::<Vec<_>>());
        let following = Some(RwSignal::new(true));
        let (mut harness, rows) = counting_harness(&items, height, following);
        assert_eq!(shown_keys(&harness).last(), Some(&99));
        assert_paints_only_what_appears(&mut harness, &rows, 100..160, |_, key| {
            items.update(|items| items.push(key));
        });
        assert_eq!(shown_keys(&harness).last(), Some(&159));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..config() })]

    /// A row that enters or leaves the window makes none of the others taller
    /// or shorter, which would move the end and let the row in or out again.
    #[test]
    fn a_followed_list_of_any_heights_comes_to_rest(
        heights in prop::collection::vec(11.0f32..90.0, 160),
        viewport in 100.0f32..300.0,
        above in 0.0f32..20.0,
    ) {
        let heights: Rc<[f32]> = heights.into();
        let items = RwSignal::new((0..60).collect::<Vec<usize>>());
        let shown = items.clone();
        let mut harness = Harness::new(100.0, 320.0, 1.0, move || {
            let (heights, shown) = (Rc::clone(&heights), shown.clone());
            let list = virtual_list_keyed(
                move || Rc::from(shown.get()),
                |key| *key,
                40.0,
                move |key| panel().height(px(heights[*key])),
            );
            panel()
                .column()
                .child(panel().height(px(above)).shrink(0.0))
                .child(
                    list.height(px(viewport))
                        .shrink(0.0)
                        .follow_end(RwSignal::new(true)),
                )
        });
        harness.settle();
        for key in 60..160 {
            items.update(|items| items.push(key));
            let mut frames = 0;
            while harness.woken() || harness.app().needs_frame() {
                harness.frame();
                frames += 1;
                prop_assert!(frames < 6, "row {key} leaves the app without rest");
            }
        }
    }
}

#[test]
fn a_followed_list_ends_at_the_end_of_its_viewport() {
    for step in [0.0, 0.3, 0.5, 0.7] {
        let items = RwSignal::new((0..60u64).collect::<Vec<_>>());
        let shown = items.clone();
        let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
            let shown = shown.clone();
            virtual_list_keyed(
                move || Rc::from(shown.get()),
                |key| *key,
                40.0,
                move |key| panel().height(px(30.0 + (key % 7) as f32 * step)),
            )
            .height(px(200.0))
            .follow_end(RwSignal::new(true))
        });
        harness.settle();
        harness.move_to(Point { x: 50.0, y: 50.0 });
        for key in 60..140 {
            items.update(|items| items.push(key));
            harness.settle();
            if key % 9 == 0 {
                wheel(&mut harness, -333.0);
                harness.settle();
                wheel(&mut harness, 9999.0);
                harness.settle();
            }
            let last = rows_by_position(&harness).last().copied();
            let end = last.map(|(top, height)| top + height);
            assert_eq!(end, Some(200.0), "after row {key} with steps of {step}");
        }
    }
}

/// The next row leaves the last line of the one above it in view.
#[test]
fn a_row_of_any_height_keeps_its_bottom_border() {
    for heights in [
        [31.9; 5],
        [20.1, 128.4, 20.0, 20.0, 20.0],
        [20.3, 56.6, 66.6, 20.0, 20.0],
    ] {
        for scale in [1.0, 1.5] {
            let mut harness = Harness::new(100.0, 220.0, scale, move || {
                virtual_list_keyed(
                    || Rc::from((0..100).collect::<Vec<usize>>()),
                    |key| *key,
                    30.0,
                    move |key| {
                        let row = panel().height(px(heights[key % 5]));
                        row.background(Color::WHITE)
                            .border(1.0)
                            .border_color(Color::BLACK)
                    },
                )
                .height(px(220.0))
            });
            harness.settle();
            harness.move_to(Point { x: 50.0, y: 50.0 });
            for step in 0..60 {
                wheel(&mut harness, 20.0);
                harness.settle();
                for (top, height) in rows_by_position(&harness) {
                    let end = top + height;
                    if top < 0.0 || end > 220.0 {
                        continue;
                    }
                    let last = harness.pixel(50, (end * scale) as u32 - 1);
                    assert_eq!(
                        last,
                        Some([0, 0, 0, 255]),
                        "the row from {top} to {end} at scale {scale} after {step} steps"
                    );
                }
            }
        }
    }
}

/// A translucent row that ends with a black line on its right half.
fn lined_row(height: f32) -> Element<Panel> {
    let inset = Edges {
        top: Length::Auto,
        right: px(0.0),
        bottom: px(0.0),
        left: px(50.0),
    };
    let line = panel().absolute().inset(inset).height(px(1.0));
    panel()
        .height(px(height))
        .shrink(0.0)
        .background(Color::rgba(0, 0, 0, 100))
        .child(line.background(Color::BLACK))
}

/// A list of rows with these heights, which lie below the pointer.
fn lined_list(heights: Rc<[f32]>, scroll: ListScroll, scale: f32) -> Harness {
    let mut harness = Harness::new(100.0, 300.0, scale, move || {
        let (heights, keys) = (Rc::clone(&heights), (0..heights.len()).collect());
        virtual_list_keyed_with_scroll(
            move || Rc::clone(&keys),
            |key: &usize| *key,
            30.0,
            move |key| lined_row(heights[*key]),
            None,
            &scroll,
        )
        .height(px(300.0))
    });
    harness.settle();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..config() })]

    /// Where a scroll puts the edge that two rows share inside a pixel, both
    /// cover their part of it, which is at most ten shades lighter than one
    /// row. A pixel between the rows or under both would differ by far more.
    #[test]
    fn rows_of_any_height_touch_at_every_scale_and_scroll(
        heights in prop::collection::vec(11.0f32..45.0, 60),
        scale in prop::sample::select(vec![1.0f32, 1.25, 1.5, 2.0]),
        whole in any::<bool>(),
        steps in prop::collection::vec(-120.0f32..260.0, 1..10),
    ) {
        let mut harness = lined_list(heights.into(), ListScroll::new(), scale);
        for step in steps {
            wheel(&mut harness, if whole { step.round() } else { step });
            harness.settle();
            harness.assert_matches_full_repaint();
            let column = |x: f32| {
                let at = (x * scale) as u32;
                (0..(300.0 * scale) as u32)
                    .map(|y| harness.pixel(at, y).expect("the pixel is in the window")[0])
                    .collect::<Vec<_>>()
            };
            let lightest = if whole && scale.fract() == 0.0 { 155 } else { 165 };
            let fill = column(20.0);
            prop_assert!(fill.iter().all(|shade| (155..=lightest).contains(shade)), "{:?}", fill);
            let lines = column(80.0);
            let ink: Vec<f32> = lines
                .split(|shade| *shade >= 155)
                .filter(|line| !line.is_empty())
                .map(|line| line.iter().map(|shade| 1.0 - f32::from(*shade) / 155.0).sum())
                .collect();
            prop_assert!(ink.len() > 4);
            for line in &ink[1..ink.len() - 1] {
                prop_assert!((line - scale).abs() < 0.1, "a line of {line} pixels");
            }
        }
    }

    #[test]
    fn a_scrolled_list_draws_like_all_of_its_rows(
        seed in 0u64..100,
        scale in prop::sample::select(vec![1.0f32, 1.25, 1.5, 2.0]),
        steps in prop::collection::vec(-120.0f32..260.0, 1..10),
    ) {
        let heights: Rc<[f32]> = (0..200).map(|key| (row_height(key, seed) / 4.0).ceil()).collect();
        let scroll = ListScroll::new();
        let mut harness = lined_list(Rc::clone(&heights), scroll.clone(), scale);
        for step in steps {
            wheel(&mut harness, step);
            harness.settle();
        }
        let offset = scroll.offset();
        let mut all = Harness::new(100.0, 300.0, scale, move || {
            let rows = panel()
                .column()
                .height(px(300.0))
                .scroll_offset(Point { x: 0.0, y: offset });
            heights.iter().fold(rows, |rows, height| rows.child(lined_row(*height)))
        });
        all.settle();
        for y in 0..(300.0 * scale) as u32 {
            for x in [20.0, 80.0] {
                let x = (x * scale) as u32;
                prop_assert_eq!(harness.pixel(x, y), all.pixel(x, y), "at {}, {}", x, y);
            }
        }
    }
}

#[test]
fn a_focused_row_takes_no_keys_once_it_left_the_window() {
    let heard = RwSignal::new(0);
    let counts = heard.clone();
    let mut harness = Harness::new(200.0, 300.0, 1.0, move || {
        let counts = counts.clone();
        virtual_list_keyed(
            || (0..100).collect::<Rc<[u64]>>(),
            |key| *key,
            30.0,
            move |_| {
                let counts = counts.clone();
                panel().height(px(30.0)).on_key(move |event| {
                    counts.update(|count| *count += u32::from(event.pressed));
                    Handled::No
                })
            },
        )
        .height(px(300.0))
    });
    harness.settle();
    harness.click(Point { x: 50.0, y: 15.0 });
    harness.press_key(Key::Character("a".into()));
    assert_eq!(heard.get(), 1);

    let mut scrolled = 0.0;
    while scrolled < 30.0 * (OVERSCAN + 1) as f32 {
        wheel(&mut harness, 10.0);
        harness.frame();
        scrolled += 10.0;
    }
    harness.press_key(Key::Character("a".into()));
    assert_eq!(heard.get(), 1, "the row is gone from the window");
}

#[test]
fn nodes_in_different_rows_measure_their_distance() {
    let placed: Rc<RefCell<BTreeMap<u64, Rect>>> = Rc::default();
    let heard = Rc::new(Cell::new(0u32));
    let first = RwSignal::new(30.0);
    let mut harness = {
        let (placed, heard, first) = (Rc::clone(&placed), Rc::clone(&heard), first.clone());
        Harness::new(200.0, 300.0, 1.0, move || {
            let (placed, heard, first) = (Rc::clone(&placed), Rc::clone(&heard), first.clone());
            virtual_list_keyed(
                || (0..100).collect::<Rc<[u64]>>(),
                |key| *key,
                30.0,
                move |key| {
                    let (key, first) = (*key, first.clone());
                    let (placed, heard) = (Rc::clone(&placed), Rc::clone(&heard));
                    let mark = panel().height(px(10.0)).on_layout(move |rect| {
                        placed.borrow_mut().insert(key, rect);
                        heard.set(heard.get() + 1);
                    });
                    panel()
                        .column()
                        .padding(px(5.0))
                        .height(move || px(if key == 0 { first.get() } else { 30.0 }))
                        .child(mark)
                },
            )
            .height(px(300.0))
        })
    };
    harness.settle();
    let distance = |from: u64, to: u64| {
        let placed = placed.borrow();
        placed[&to].y0 - placed[&from].y0
    };
    assert_eq!(distance(1, 4), 90.0);

    let before = heard.get();
    harness.move_to(Point { x: 50.0, y: 50.0 });
    wheel(&mut harness, 10.0);
    harness.settle();
    assert_eq!(heard.get(), before, "a scroll inside the mounted rows");
    wheel(&mut harness, -10.0);
    harness.settle();

    first.set(50.0);
    harness.settle();
    assert_eq!(distance(0, 4), 140.0, "the first row grew");
    assert_eq!(distance(1, 4), 90.0);
}

#[test]
fn a_popup_and_the_accessibility_tree_follow_a_row_far_down() {
    const POPUP: Color = Color::rgb(200, 30, 30);
    let index = ListScroll::new();
    let list = index.clone();
    let mut harness = Harness::new(200.0, 300.0, 1.0, move || {
        virtual_list_keyed_with_scroll(
            || (0..1000).collect::<Rc<[u64]>>(),
            |key| *key,
            30.0,
            |key| {
                let anchor = panel()
                    .role(Role::Button)
                    .accessible_label(format!("Row {key}"))
                    .width(px(40.0))
                    .height(px(20.0));
                let popup = || {
                    panel()
                        .role(Role::Dialog)
                        .width(px(80.0))
                        .height(px(50.0))
                        .background(POPUP)
                };
                let open = RwSignal::new(*key == 800);
                panel()
                    .height(px(30.0))
                    .child(anchor.overlay(open, Placement::Below, popup))
            },
            None,
            &list,
        )
        .height(px(300.0))
    });
    harness.settle();
    index.seek_fraction(0.8);
    harness.settle();
    harness.move_to(Point { x: 50.0, y: 50.0 });
    wheel(&mut harness, 24_000.0 - 100.0 - index.offset());
    harness.settle();

    for top in [100.0, 93.0] {
        assert_eq!(index.offset(), 24_000.0 - top);
        let nodes = harness.app().semantics_nodes();
        let row = nodes
            .iter()
            .find(|node| node.label.as_deref() == Some("Row 800"));
        let row = row.expect("the row is mounted").bounds;
        assert_eq!(row, Rect::new(0.0, top, 40.0, top + 20.0));
        let popup = nodes.iter().find(|node| node.role == Role::Dialog);
        let popup = popup.expect("the popup is open").bounds;
        assert_eq!((popup.x0, popup.y0), (0.0, top + 20.0));
        let red = Some([POPUP.r, POPUP.g, POPUP.b, 255]);
        assert_eq!(harness.pixel(70, top as u32 + 21), red);
        assert_eq!(harness.pixel(70, top as u32 + 69), red);
        assert_ne!(harness.pixel(70, top as u32 + 71), red);
        wheel(&mut harness, 7.0);
        harness.settle();
    }
}
