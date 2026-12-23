//! The live line chart: what it draws of its samples, what a frame of it
//! repaints and what it tells assistive technology.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::channel::{UiSender, channel};
use smudge_core::element::{Element, show};
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::path::{PathPaint, Segment};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::chart::{LiveLine, LiveLineExt, LiveSeries, live_line};
use smudge_widgets::column;

const TICK: Duration = Duration::from_millis(16);

/// A chart of 100 by 40 logical pixels that lies 10 pixels inside its window.
fn chart(
    series: &LiveSeries,
    scale: f32,
    set: fn(Element<LiveLine>) -> Element<LiveLine>,
) -> Harness {
    let series = series.clone();
    let mut harness = Harness::new(120.0, 60.0, scale, move || {
        panel()
            .padding(px(10.0))
            .child(set(live_line(&series).width(px(100.0)).height(px(40.0))))
    });
    harness.settle();
    harness
}

fn plain(chart: Element<LiveLine>) -> Element<LiveLine> {
    chart
}

/// Shows the values from 0 to 38 over the 38 pixels that the line leaves
/// free, so a value is as high as its number.
fn exact(chart: Element<LiveLine>) -> Element<LiveLine> {
    chart.range(0.0..=38.0)
}

fn paths(harness: &Harness) -> Vec<std::sync::Arc<PathPaint>> {
    harness
        .list()
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Path(path)) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

/// The parts of the line between its gaps, relative to the lower left of the
/// place that an exact chart draws in.
fn parts(harness: &Harness) -> Vec<Vec<(f32, f32)>> {
    let mut parts: Vec<Vec<(f32, f32)>> = Vec::new();
    let at = |to: &Point| (to.x - 11.0, 49.0 - to.y);
    for path in paths(harness) {
        for segment in path.path.segments() {
            match segment {
                Segment::MoveTo(to) => parts.push(vec![at(to)]),
                Segment::LineTo(to) => parts.last_mut().expect("a start").push(at(to)),
                _ => panic!("the line has straight parts"),
            }
        }
    }
    parts
}

fn heights(harness: &Harness) -> Vec<f32> {
    parts(harness).concat().iter().map(|at| at.1).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn wave(count: usize) -> Vec<f32> {
    let beat =
        |at: f32| (-((at - 12.0) / 4.0).powi(2)).exp() + 0.3 * (-((at - 26.0) / 6.0).powi(2)).exp();
    (0..count)
        .map(|at| 512.0 + at as f32 * 0.01 + 9.0 * beat((at % 50) as f32))
        .collect()
}

#[test]
fn the_newest_sample_is_at_the_right_edge_and_the_oldest_leaves_at_the_left() {
    let series = LiveSeries::new(4);
    let mut harness = chart(&series, 1.0, exact);
    assert!(paths(&harness).is_empty(), "nothing is drawn yet");
    series.extend(&[1.0, 2.0]);
    harness.settle();
    let line = parts(&harness).concat();
    assert!(near(line[0].0, 98.0 / 3.0 * 2.0) && near(line[0].1, 1.0));
    assert!(near(line[1].0, 98.0) && near(line[1].1, 2.0));
    series.extend(&[3.0, 4.0, 5.0]);
    harness.settle();
    let line = parts(&harness).concat();
    assert_eq!(line.len(), 4);
    assert!(near(line[0].0, 0.0) && near(line[0].1, 2.0));
    assert!(near(line[3].0, 98.0) && near(line[3].1, 5.0));
}

#[test]
fn a_missing_sample_and_a_value_that_is_no_number_break_the_line() {
    for gap in [
        None,
        Some(f32::NAN),
        Some(f32::INFINITY),
        Some(f32::NEG_INFINITY),
    ] {
        let series = LiveSeries::new(8);
        let mut harness = chart(&series, 1.0, exact);
        series.extend(&[1.0, 2.0]);
        series.push(gap);
        assert_eq!(series.latest(), None);
        series.extend(&[4.0, 5.0]);
        assert_eq!(series.latest(), Some(5.0));
        harness.settle();
        let parts = parts(&harness);
        assert_eq!(parts.len(), 2, "{gap:?}");
        assert_eq!((parts[0].len(), parts[1].len()), (2, 2));
    }
}

#[test]
fn a_sample_between_two_gaps_shows_as_a_dot() {
    let series = LiveSeries::new(5);
    let mut harness = chart(&series, 1.0, exact);
    series.push(None);
    series.push(Some(19.0));
    series.push(None);
    harness.settle();
    assert_eq!(parts(&harness).len(), 1);
    let ink = harness.ink_bounds().expect("a dot");
    assert!(ink.width() >= 2.0 && ink.width() <= 4.0, "{ink:?}");
}

#[test]
fn the_line_passes_through_every_peak() {
    for capacity in [90, 100, 101, 250, 999, 10_000] {
        let series = LiveSeries::new(capacity);
        let mut harness = chart(&series, 1.0, exact);
        let apart = 97.max(capacity / 30);
        let samples: Vec<_> = (0..capacity)
            .map(|at| match at % apart {
                13 => 20.0 + (at / apart % 18) as f32,
                60 => 9.0 - (at / apart % 9) as f32,
                _ => 10.0,
            })
            .collect();
        for shift in 0..5 {
            series.extend(if shift == 0 {
                &samples
            } else {
                &samples[shift..=shift]
            });
            harness.settle();
            let line = parts(&harness).concat();
            let step = 98.0 / (capacity - 1) as f32;
            for (at, &sample) in samples.iter().enumerate().skip(shift) {
                if sample != 10.0 {
                    let x = (at - shift) as f32 * step;
                    let hit = line
                        .iter()
                        .any(|to| (to.0 - x).abs() < 0.02 && near(to.1, sample));
                    assert!(hit, "{capacity} samples, {sample} at {at} after {shift}");
                }
            }
        }
    }
}

#[test]
fn a_gap_inside_a_column_parts_the_samples_around_it() {
    let series = LiveSeries::new(400);
    let mut harness = chart(&series, 1.0, exact);
    let gap = f32::NAN;
    series.extend(&[0.0, gap, 38.0, gap, gap].repeat(80));
    harness.settle();
    for part in parts(&harness) {
        assert!(near(part[0].1, part[1].1), "{part:?}");
        assert!(part.len() == 2 && part[1].0 - part[0].0 < 0.1, "{part:?}");
    }
    assert_eq!(parts(&harness).len(), 160);
}

#[test]
fn a_column_keeps_a_peak_beside_a_higher_one() {
    let series = LiveSeries::new(201);
    let mut harness = chart(&series, 1.0, exact);
    let mut samples = [0.0; 201];
    samples[3..6].copy_from_slice(&[20.0, 0.0, 38.0]);
    series.extend(&samples);
    harness.settle();
    let heights = heights(&harness);
    assert!(heights.iter().any(|at| near(*at, 20.0)), "{heights:?}");
    assert!(heights.iter().any(|at| near(*at, 38.0)));
}

#[test]
fn the_line_ends_at_the_newest_sample() {
    let series = LiveSeries::new(400);
    let mut harness = chart(&series, 1.0, exact);
    series.extend(&[5.0; 395]);
    series.extend(&[0.0, 38.0, 19.0, 19.0, 19.0]);
    harness.settle();
    let line = parts(&harness).concat();
    let end = line[line.len() - 1];
    assert!(near(end.0, 98.0) && near(end.1, 19.0), "{end:?}");
}

#[test]
fn a_series_outlives_the_view_that_made_it() {
    let first = RwSignal::new(true);
    let made: Rc<RefCell<Option<LiveSeries>>> = Rc::default();
    let (shows, stays, slot) = (first.clone(), first.clone(), Rc::clone(&made));
    let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
        let kept = Rc::clone(&slot);
        panel()
            .child(show(
                move || shows.get(),
                move || {
                    let series = LiveSeries::new(4);
                    let chart = live_line(&series).height(px(40.0));
                    *slot.borrow_mut() = Some(series);
                    chart
                },
            ))
            .child(show(
                move || !stays.get(),
                move || {
                    let series = kept.borrow().clone().expect("the first view made it");
                    live_line(&series).width(px(100.0)).height(px(40.0))
                },
            ))
    });
    harness.settle();
    first.set(false);
    harness.settle();
    let series = made.borrow().clone().expect("the first view made it");
    assert!(paths(&harness).is_empty());
    series.push(Some(1.0));
    assert!(harness.woken());
    harness.settle();
    assert_eq!(paths(&harness).len(), 1);
    assert!(!series.is_empty());
}

#[test]
fn a_larger_scale_brings_back_the_samples_that_shared_a_column() {
    let series = LiveSeries::new(300);
    let mut harness = chart(&series, 1.0, exact);
    series.extend(&(0..300).map(|at| (at % 5) as f32).collect::<Vec<_>>());
    harness.settle();
    let size = Size::new(120.0, 60.0);
    harness.app().set_viewport(size, 4.0);
    harness.settle();
    assert_eq!(heights(&harness).len(), 300);
}

#[test]
fn a_hidden_chart_asks_for_no_frames_and_is_up_to_date_when_it_returns() {
    let series = LiveSeries::new(4);
    let hidden = RwSignal::new(false);
    let (shown, hides) = (series.clone(), hidden.clone());
    let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
        exact(live_line(&shown))
            .width(px(100.0))
            .height(px(40.0))
            .hidden(move || hides.get())
    });
    harness.settle();
    hidden.set(true);
    harness.settle();
    series.push(Some(2.0));
    harness.settle();
    harness.advance(Duration::from_secs(2));
    harness.settle();
    for _ in 0..100 {
        series.push(Some(3.0));
        assert!(!harness.woken());
    }
    hidden.set(false);
    harness.settle();
    assert_eq!(heights(&harness).len(), 4);
    assert_eq!(told(&mut harness).1.as_deref(), Some("3"));
    harness.assert_matches_full_repaint();
    series.push(Some(4.0));
    assert!(harness.woken());
}

#[test]
fn a_frame_paints_the_plot_once_however_many_samples_came() {
    TextSystem::bundled_only().install();
    let series = LiveSeries::new(2000);
    let shown = series.clone();
    let mut harness = Harness::new(200.0, 100.0, 1.5, move || {
        column()
            .child(label("Pulse"))
            .child(live_line(&shown).width(px(120.0)).height(px(40.0)))
            .child(label("Seconds"))
    });
    series.extend(&wave(2000));
    harness.settle();
    for count in [1, 10, 1000] {
        for &sample in &wave(count) {
            series.push(Some(sample));
        }
        let frame = harness.frame();
        assert_eq!(frame.nodes_painted, 1, "{count}");
        assert!(!frame.layout_ran && !frame.full);
        assert_eq!(frame.damage.len(), 1);
        let damage = frame.damage[0];
        assert!(damage.width <= 181 && damage.height <= 61, "{damage:?}");
        let paths = paths(&harness);
        assert_eq!(paths.len(), 1);
        let points = paths[0].path.segments().len();
        assert!(points > 180 && points <= 4 * 181, "{points} points");
        assert_eq!(harness.settle(), 0, "and no frame follows");
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_chart_asks_for_no_frame_without_new_samples() {
    let series = LiveSeries::new(4);
    let mut harness = chart(&series, 1.0, plain);
    let quiet = |harness: &mut Harness| {
        harness.advance(Duration::from_secs(5));
        !harness.woken() && !harness.app().needs_frame() && harness.app().next_deadline().is_none()
    };
    assert!(quiet(&mut harness));
    series.push(None);
    series.extend(&[f32::NAN; 9]);
    series.extend(&[]);
    series.clear();
    assert!(!harness.woken(), "gaps alone show nothing");
    series.push(Some(1.0));
    assert!(harness.woken());
    harness.settle();
    harness.advance(Duration::from_secs(1));
    harness.settle();
    assert!(quiet(&mut harness), "after the value was told");
    series.extend(&[]);
    assert!(!harness.woken(), "nothing came");
    series.extend(&[f32::NAN; 4]);
    assert!(harness.woken(), "the last value leaves");
    harness.settle();
    assert!(paths(&harness).is_empty());
    series.push(None);
    assert!(!harness.woken());
}

#[test]
fn an_automatic_range_moves_in_steps() {
    let series = LiveSeries::new(100);
    let mut harness = chart(&series, 1.0, plain);
    let swing = [500.4, 507.0];
    series.extend(&swing.repeat(50));
    harness.settle();
    let first = heights(&harness);
    assert!(first.iter().all(|at| (0.0..=38.0).contains(at)));
    let (low, high) = (first[0].min(first[1]), first[0].max(first[1]));
    assert!(high - low > 19.0, "they use most of the chart");
    for lift in [0.1, 0.2, 0.3, 0.4] {
        series.extend(&swing.map(|value| value - lift));
        harness.settle();
        let now = heights(&harness);
        assert_eq!(now[..90], first[..90], "the range stays by {lift}");
    }
    series.push(Some(530.0));
    harness.settle();
    let grown = heights(&harness);
    assert!(
        grown.iter().all(|at| (0.0..=38.0).contains(at)),
        "it grows at once"
    );
    assert!(grown[0] < 19.0 && grown[1] < 19.0);
    for _ in 0..49 {
        series.extend(&swing);
        harness.settle();
    }
    let now = heights(&harness);
    assert!(near(now[1], grown[99]), "the outlier still shows");
    assert_eq!(now[2..4], grown[1..3], "and the range stays");
    series.extend(&swing);
    harness.settle();
    let after = heights(&harness);
    let span = after.iter().fold(0.0_f32, |most, at| most.max(*at));
    assert!(span > 30.0, "and takes the range along when it leaves");
}

#[test]
fn a_small_signal_fills_the_chart_far_from_zero() {
    let series = LiveSeries::new(300);
    let mut harness = chart(&series, 1.0, plain);
    series.extend(&wave(300));
    harness.settle();
    let heights = heights(&harness);
    let low = heights.iter().copied().fold(f32::INFINITY, f32::min);
    let high = heights.iter().copied().fold(0.0, f32::max);
    assert!(
        low >= 0.0 && high <= 38.0 && high - low > 19.0,
        "{low} to {high}"
    );
}

#[test]
fn a_small_change_on_a_large_offset_fills_the_chart() {
    for (offset, change) in [(200.0, 0.5), (1.0e6, 1.0), (1.0e6, 0.5), (-3.0e30, 1.0e25)] {
        let series = LiveSeries::new(50);
        let mut harness = chart(&series, 1.0, plain);
        series.extend(&[offset - change, offset + change].repeat(25));
        harness.settle();
        let heights = heights(&harness);
        let (low, high) = (heights[0], heights[1]);
        assert!(
            low >= 0.0 && high <= 38.0 && high - low > 19.0,
            "{low} to {high}"
        );
    }
}

#[test]
fn a_constant_signal_runs_through_the_middle() {
    for value in [0.0, 72.0, -3.5, 1.0e-30, f32::MAX, f32::MIN] {
        let series = LiveSeries::new(10);
        let mut harness = chart(&series, 1.0, plain);
        series.extend(&[value; 10]);
        harness.settle();
        let heights = heights(&harness);
        assert!(!heights.is_empty());
        assert!(
            heights.iter().all(|at| near(*at, 19.0)),
            "{value}: {heights:?}"
        );
    }
}

#[test]
fn the_border_cuts_what_leaves_a_fixed_range() {
    let series = LiveSeries::new(3);
    let mut harness = chart(&series, 1.0, |chart| chart.range(0.0..=1.0));
    series.extend(&[-1.0e30, 0.5, f32::MAX]);
    harness.settle();
    let ink = harness.ink_bounds().expect("a line");
    assert!(ink.y0 >= 10.0 && ink.y1 <= 50.0, "{ink:?}");
    assert!(ink.y0 <= 11.0 && ink.y1 >= 49.0, "it goes on to the border");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_steep_line_enters_a_fixed_range_at_its_place() {
    let series = LiveSeries::new(2);
    let mut harness = chart(&series, 1.0, |chart| chart.range(0.0..=1.0));
    for samples in [[-1000.0, 1.0e9], [1.0e9, -1000.0]] {
        series.extend(&samples);
        harness.settle();
        let ink = harness.ink_bounds().expect("a line");
        let left = if samples[0] < 0.0 { 10.0 } else { 107.0 };
        assert!(ink.x0 >= left && ink.x1 <= left + 3.0, "{ink:?}");
        assert!(ink.y0 <= 11.0 && ink.y1 >= 49.0);
    }
    series.extend(&[5.0, 9.0]);
    harness.settle();
    assert_eq!(harness.ink_bounds(), None);
}

#[test]
fn a_range_without_a_size_is_chosen_from_the_samples() {
    let ranges: [fn(Element<LiveLine>) -> Element<LiveLine>; 3] = [
        |chart| chart.range(5.0..=5.0),
        |chart| chart.range(f32::NAN..=5.0),
        |chart| chart.range(0.0..=f32::INFINITY),
    ];
    for range in ranges {
        let series = LiveSeries::new(3);
        let mut harness = chart(&series, 1.0, range);
        series.extend(&[7.0; 3]);
        harness.settle();
        assert!(near(heights(&harness)[0], 19.0));
    }
}

#[test]
fn a_chart_without_room_or_width_draws_nothing_and_a_tiny_one_draws() {
    let series = LiveSeries::new(0);
    series.extend(&[1.0, 2.0, 3.0]);
    assert_eq!(series.latest(), Some(3.0), "it keeps one sample at least");
    for width in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let shown = series.clone();
        let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
            live_line(&shown)
                .line_width(width)
                .width(px(20.0))
                .height(px(20.0))
        });
        harness.settle();
        assert_eq!(harness.ink_bounds(), None, "{width}");
    }
    let many = LiveSeries::new(1000);
    many.extend(&wave(1000));
    for side in [0.0, 1.0, 2.0, 2.5, 3.0, 4.0] {
        let shown = many.clone();
        let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
            panel().child(live_line(&shown).width(px(side)).height(px(side)))
        });
        harness.settle();
        harness.assert_matches_full_repaint();
        assert_eq!(harness.ink_bounds().is_some(), side > 2.0, "{side}");
    }
}

#[test]
fn a_label_for_an_empty_series_wakes_only_when_that_changes() {
    let series = LiveSeries::new(4);
    let runs = Rc::new(Cell::new(0));
    let (read, counted) = (series.clone(), Rc::clone(&runs));
    let mut harness = Harness::new(50.0, 50.0, 1.0, move || {
        panel().width(move || {
            counted.set(counted.get() + 1);
            px(if read.is_empty() { 10.0 } else { 20.0 })
        })
    });
    harness.settle();
    assert!(series.is_empty());
    for _ in 0..10 {
        series.push(Some(1.0));
        harness.settle();
    }
    assert_eq!(runs.get(), 2);
    assert!(!series.is_empty());
    series.clear();
    harness.settle();
    assert_eq!((runs.get(), series.is_empty()), (3, true));
    assert_eq!(series.latest(), None);
}

#[test]
fn samples_arrive_from_another_thread() {
    let series = LiveSeries::new(100);
    let sender: Rc<Cell<Option<UiSender<Vec<f32>>>>> = Rc::default();
    let (shown, slot) = (series.clone(), Rc::clone(&sender));
    let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
        let samples = shown.clone();
        slot.set(Some(channel(move |batch: Vec<f32>| samples.extend(&batch))));
        live_line(&shown).width(px(100.0)).height(px(40.0))
    });
    harness.settle();
    let sender = sender.take().expect("the view made a channel");
    std::thread::spawn(move || {
        for at in 0..10 {
            sender.send(vec![at as f32; 3]).expect("the app lives");
        }
    })
    .join()
    .expect("the thread ends");
    harness.settle();
    assert_eq!(series.latest(), Some(9.0));
    assert_eq!(paths(&harness)[0].path.segments().len(), 30);
}

/// What the only image of the app tells: its name and its value.
fn told(harness: &mut Harness) -> (Option<String>, Option<String>) {
    let nodes = harness.app().semantics_nodes();
    let node = nodes
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Image)
        .expect("the chart is an image");
    (node.label, node.value)
}

#[test]
fn assistive_technology_gets_a_new_value_once_a_second_at_most() {
    let series = LiveSeries::new(600);
    let next = Rc::new(Cell::new(0.0));
    let (shown, value) = (series.clone(), Rc::clone(&next));
    let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
        let fed = shown.clone();
        timer::every(TICK, move || fed.push(Some(value.get()))).detach();
        live_line(&shown)
            .accessible_label("Pulse")
            .width(px(100.0))
            .height(px(40.0))
    });
    harness.settle();
    harness.app().take_a11y_changes();
    let mut changes = 0;
    for at in 0..300 {
        next.set(70.123_45 + at as f32);
        assert_eq!(harness.advance(TICK).nodes_painted, 1);
        let taken = harness.app().take_a11y_changes();
        assert!(taken.announcements.is_empty());
        changes += usize::from(!taken.changed.is_empty() || taken.reset);
    }
    assert!((4..=6).contains(&changes), "{changes} in 4.8 seconds");
    changes = 0;
    for at in 0..300 {
        next.set(if at % 2 == 0 { f32::NAN } else { 1.0 });
        harness.advance(TICK);
        let taken = harness.app().take_a11y_changes();
        changes += usize::from(!taken.changed.is_empty() || taken.reset);
    }
    assert!((4..=6).contains(&changes), "{changes} with gaps");
    let (name, value) = told(&mut harness);
    assert_eq!(name.as_deref(), Some("Pulse"));
    assert_eq!(value.as_deref(), Some("1"));
    series.clear();
    assert_eq!(told(&mut harness).1, None, "nothing is measured");
}

#[test]
fn assistive_technology_hears_of_the_last_value() {
    for last in [Some(3.0), None] {
        let series = LiveSeries::new(600);
        let shown = series.clone();
        let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
            for (at, value) in [(1500, Some(1.0)), (1516, Some(2.0)), (1532, last)] {
                let fed = shown.clone();
                timer::after(Duration::from_millis(at), move || fed.push(value));
            }
            live_line(&shown).width(px(100.0)).height(px(40.0))
        });
        harness.settle();
        harness.app().take_a11y_changes();
        harness.advance(Duration::from_millis(1500));
        assert_eq!(harness.app().take_a11y_changes().changed.len(), 1);
        for _ in 0..2 {
            assert_eq!(harness.advance(TICK).nodes_painted, 1);
        }
        harness.advance(Duration::from_millis(900));
        assert!(harness.app().take_a11y_changes().changed.is_empty());
        let frame = harness.advance(Duration::from_millis(100));
        assert_eq!(frame.nodes_painted, 0, "the line stays as it is");
        assert_eq!(harness.app().take_a11y_changes().changed.len(), 1);
        let value = last.map(|value: f32| value.to_string());
        assert_eq!(told(&mut harness).1, value);
        assert_eq!(harness.settle(), 0);
        assert_eq!(harness.app().next_deadline(), None);
    }
}

#[test]
fn a_value_is_told_as_it_is() {
    for (value, words) in [
        (72.0, "72"),
        (98.654_3, "98.6543"),
        (-0.012_345, "-0.012345"),
        (123_456.0, "123456"),
        (0.0, "0"),
        (1.0e-20, "0.00000000000000000001"),
    ] {
        let series = LiveSeries::new(2);
        let mut harness = chart(&series, 1.0, plain);
        series.push(Some(value));
        harness.settle();
        assert_eq!(
            told(&mut harness),
            (Some("Live chart".into()), Some(words.into()))
        );
    }
}

/// Six charts below each other: a full one, one that is partly filled, one
/// with gaps, a constant one, an empty one and one with a small change on a
/// large offset.
fn sheet() -> Element<Panel> {
    let of = |samples: &[f32]| {
        let series = LiveSeries::new(300);
        series.extend(samples);
        live_line(&series)
            .height(px(48.0))
            .shrink(0.0)
            .padding(px(4.0))
            .border(1.0)
            .border_color(Color::rgb(200, 205, 215))
    };
    let mut gap = wave(300);
    gap[110..170].fill(f32::NAN);
    gap[200] = f32::NAN;
    gap[202] = f32::NAN;
    column()
        .width(px(200.0))
        .padding(px(6.0))
        .gap(6.0)
        .child(of(&wave(400)))
        .child(of(&wave(120)))
        .child(of(&gap).line_width(1.0).text_color(Color::rgb(200, 40, 40)))
        .child(of(&[72.0; 300]))
        .child(of(&[]))
        .child(of(&wave(300)
            .iter()
            .map(|value| 200.0 + (value - 512.0) * 0.05)
            .collect::<Vec<_>>()))
}

#[test]
fn the_line_in_each_state() {
    let mut harness = Harness::new(200.0, 336.0, 2.0, sheet);
    harness.settle();
    insta::assert_binary_snapshot!(".png", harness.png());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_line_keeps_what_each_column_shows(
        samples in prop::collection::vec(
            prop_oneof![9 => 0.0_f32..38.0, 1 => Just(f32::NAN)],
            2..900,
        ),
        scale in prop::sample::select(vec![1.0_f32, 1.5, 3.0]),
    ) {
        let series = LiveSeries::new(samples.len());
        let mut harness = chart(&series, scale, exact);
        series.extend(&samples);
        harness.settle();
        let parts = parts(&harness);
        let step = 98.0 / (samples.len() - 1) as f64;
        let runs = samples.split(|value| value.is_nan()).filter(|run| !run.is_empty());
        prop_assert_eq!(parts.len(), runs.count());
        let mut drawn = vec![false; samples.len()];
        for (x, height) in parts.concat() {
            let number = (f64::from(x) / step).round() as usize;
            prop_assert!(near(height, samples[number]));
            drawn[number] = true;
        }
        let column = |number: usize| {
            let right = 109.0 - (samples.len() - 1 - number) as f64 * step;
            (right * f64::from(scale)).floor() as u32
        };
        let mut from = 0;
        while from < samples.len() {
            let shares = |number: &usize| {
                column(*number) == column(from) && !samples[*number].is_nan()
            };
            let to = (from..samples.len()).take_while(shares).count() + from;
            if from == to {
                from += 1;
                continue;
            }
            let has = |value: f32| (from..to).any(|at| drawn[at] && samples[at] == value);
            prop_assert!(drawn[from] && drawn[to - 1]);
            prop_assert!(has(samples[from..to].iter().copied().fold(f32::INFINITY, f32::min)));
            prop_assert!(has(samples[from..to].iter().copied().fold(0.0, f32::max)));
            prop_assert!(drawn[from..to].iter().filter(|drawn| **drawn).count() <= 4);
            from = to;
        }
    }

    #[test]
    fn any_samples_repaint_as_a_full_frame_does(
        capacity in 1_usize..400,
        scale in prop::sample::select(vec![1.0_f32, 1.25, 2.0, 3.0]),
        steps in prop::collection::vec(
            prop::collection::vec(prop_oneof![
                6 => -100.0_f32..100.0,
                1 => Just(f32::NAN),
                1 => prop::num::f32::ANY,
            ], 0..60),
            1..8,
        ),
    ) {
        let series = LiveSeries::new(capacity);
        let mut harness = chart(&series, scale, plain);
        for samples in steps {
            series.extend(&samples);
            harness.settle();
            harness.assert_matches_full_repaint();
            let points: usize = paths(&harness).iter().map(|path| path.path.segments().len()).sum();
            prop_assert_eq!(points == 0, series.is_empty());
        }
    }
}
