//! The keys that tell which frame a target holds.

use std::rc::Rc;

use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use smudge_core::paint::{DisplayList, External, FrameKey, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Overflow, px};
use smudge_core::widget::panel;
use smudge_cpu::{CpuRenderer, XrgbRenderer};
use smudge_test::Harness;

const SIDE: u32 = 60;

/// An app with two boxes, whose widths the signals hold.
fn app(first: &RwSignal<f32>, second: &RwSignal<f32>) -> App {
    let config = AppConfig {
        viewport: Size::new(SIDE as f32, SIDE as f32),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let (first, second) = (first.clone(), second.clone());
    App::new(config, move || {
        let bar = |width: RwSignal<f32>, color| {
            panel()
                .height(px(10.0))
                .width(move || px(width.get()))
                .background(color)
        };
        panel()
            .column()
            .child(bar(first, Color::rgb(200, 0, 0)))
            .child(bar(second, Color::rgb(0, 0, 200)))
    })
}

fn widths() -> (RwSignal<f32>, RwSignal<f32>) {
    (RwSignal::new(10.0), RwSignal::new(10.0))
}

fn key(app: &mut App) -> FrameKey {
    app.frame().key().expect("the frame changed something")
}

#[test]
fn keys_count_the_frames_of_one_app_that_change_a_pixel() {
    let (first, second) = widths();
    let mut app = app(&first, &second);
    let start = key(&mut app);
    assert_eq!(app.frame().key(), None, "nothing changed");
    first.set(20.0);
    let next = key(&mut app);
    assert!(next.follows(start));
    assert!(!start.follows(next) && !next.follows(next));
    second.set(20.0);
    let last = key(&mut app);
    assert!(last.follows(next) && !last.follows(start));
}

#[test]
fn a_new_size_or_scale_starts_another_epoch() {
    let (first, second) = widths();
    let mut app = app(&first, &second);
    let start = key(&mut app);
    app.set_viewport(Size::new(30.0, 30.0), 1.0);
    let resized = key(&mut app);
    app.set_viewport(Size::new(30.0, 30.0), 2.0);
    let scaled = key(&mut app);
    assert_eq!(start.source, scaled.source);
    assert!(start.epoch != resized.epoch && resized.epoch != scaled.epoch);
    assert!(!resized.follows(start) && !scaled.follows(resized));

    app.set_repaint_mode(RepaintMode::Full);
    assert!(key(&mut app).follows(scaled), "a full repaint goes on");
}

#[test]
fn frames_of_two_apps_never_follow_each_other() {
    let (first, second) = widths();
    let mut one = app(&first, &second);
    let mut other = app(&first, &second);
    let start = key(&mut one);
    let foreign = key(&mut other);
    first.set(30.0);
    assert_ne!(start.source, foreign.source);
    assert_eq!(start.frame, foreign.frame);
    assert!(!key(&mut one).follows(foreign));
    assert!(!key(&mut other).follows(start));
}

#[test]
fn an_output_that_differs_from_the_frame_has_no_key() {
    let (first, second) = widths();
    let mut app = app(&first, &second);
    app.frame();
    first.set(30.0);
    let frame = app.frame();
    assert!(frame.key().is_some());

    let color = FrameOutput {
        clear_color: Color::BLACK,
        ..frame
    };
    assert_eq!(color.key(), None);
    let scale = FrameOutput {
        scale: 2.0,
        ..frame
    };
    assert_eq!(scale.key(), None);
    let full = FrameOutput {
        full: !frame.full,
        ..frame
    };
    assert_eq!(full.key(), None);

    let mut externals = frame.externals.clone();
    let same = FrameOutput {
        externals: &externals,
        ..frame
    };
    assert!(same.key().is_some(), "a clone holds the same");
    externals.insert(Rc::new(External::new(1, 0, None, None)));
    let more = FrameOutput {
        externals: &externals,
        ..frame
    };
    assert_eq!(more.key(), None);

    let mut list = frame.list.clone();
    let same = FrameOutput {
        list: &list,
        ..frame
    };
    assert!(same.key().is_some(), "a clone draws the same");
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 5.0, 5.0),
        radius: Corners::ZERO,
        brush: Color::BLACK.into(),
    });
    let more = FrameOutput {
        list: &list,
        ..frame
    };
    assert_eq!(more.key(), None);
    let built = FrameOutput {
        list: &DisplayList::new(),
        ..frame
    };
    assert_eq!(built.key(), None);
}

#[test]
fn an_output_keeps_the_key_while_its_damage_covers_that_of_the_frame() {
    let (first, second) = widths();
    let mut app = app(&first, &second);
    app.frame();
    first.set(30.0);
    let frame = app.frame();
    let [rect] = frame.damage else {
        panic!("one box changed")
    };
    let with = |damage: &[PixelRect]| FrameOutput { damage, ..frame }.key();
    let wider = PixelRect {
        width: rect.width + 5,
        ..*rect
    };
    assert!(with(&[wider]).is_some());
    let half = PixelRect {
        width: rect.width - 1,
        ..*rect
    };
    assert_eq!(with(&[half]), None);
    assert_eq!(with(&[]), None);
}

/// Buffers that an app presents itself, with the key of the frame that each one
/// holds and the damage of the last frames.
struct Buffers {
    renderer: XrgbRenderer,
    buffers: Vec<(Vec<u32>, Option<FrameKey>)>,
    shown: Vec<(FrameKey, Vec<PixelRect>)>,
}

impl Buffers {
    fn new(count: usize) -> Buffers {
        Buffers {
            renderer: XrgbRenderer::new(SIDE, SIDE),
            buffers: vec![(vec![0x00ab_cdef; (SIDE * SIDE) as usize], None); count],
            shown: Vec::new(),
        }
    }

    /// Draws `frame` into the oldest buffer, from what the frames since brought
    /// when their keys follow each other, and returns the buffer and whether it
    /// was drawn as a whole.
    fn draw(&mut self, frame: &FrameOutput<'_>) -> (&[u32], bool) {
        let whole = [PixelRect {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        }];
        let key = frame.key().expect("a frame of the app");
        self.shown.push((key, frame.damage.to_vec()));
        let (pixels, held) = &mut self.buffers[0];
        let mut damage = Vec::new();
        let mut next = None;
        for (key, rects) in self.shown.iter().rev() {
            if next.is_some_and(|next: FrameKey| !next.follows(*key)) {
                break;
            }
            next = Some(*key);
            if *held == Some(*key) {
                break;
            }
            damage.extend_from_slice(rects);
        }
        let proven = held.is_some() && next == *held;
        let damage = if proven { &damage[..] } else { &whole };
        self.renderer
            .render_into(&FrameOutput { damage, ..*frame }, pixels);
        *held = Some(key);
        self.buffers.rotate_left(1);
        let last = self.buffers.len() - 1;
        (&self.buffers[last].0, !proven)
    }
}

fn whole_frame(frame: &FrameOutput<'_>) -> Vec<u32> {
    let mut full = CpuRenderer::new(SIDE, SIDE);
    let damage = &[PixelRect {
        x: 0,
        y: 0,
        width: SIDE,
        height: SIDE,
    }];
    full.render(&FrameOutput { damage, ..*frame });
    let pixels = full.pixels().as_chunks::<4>().0.iter();
    pixels
        .map(|&[r, g, b, _]| u32::from_be_bytes([0, r, g, b]))
        .collect()
}

#[test]
fn keys_bring_buffers_of_any_age_up_to_date_and_find_a_skipped_frame() {
    for count in [2, 3] {
        let (first, second) = widths();
        let mut app = app(&first, &second);
        let mut buffers = Buffers::new(count);
        let mut whole = Vec::new();
        for step in 0..14 {
            let changed = [&first, &second][step % 2];
            changed.set(12.0 + 3.0 * step as f32);
            let frame = app.frame();
            if step == 8 {
                continue;
            }
            let (shown, was_whole) = buffers.draw(&frame);
            assert!(shown == whole_frame(&frame), "step {step} of {count}");
            whole.extend(was_whole.then_some(step));
        }
        let expected: Vec<_> = (0..count).chain(9..9 + count).collect();
        assert_eq!(whole, expected, "only new buffers and those from before");
    }
}

#[test]
fn a_scroll_over_an_opaque_ground_moves_and_repaints_like_a_full_frame() {
    let offset = RwSignal::new(Point::default());
    let at = offset.clone();
    let mut harness = Harness::new(120.0, 160.0, 1.25, move || {
        let row = |at: u32| {
            let shade = (at * 37 % 200) as u8;
            panel()
                .shrink(0.0)
                .height(px(17.6))
                .background(Color::rgb(shade, 90, 200 - shade))
        };
        let list = panel()
            .column()
            .grow(1.0)
            .overflow(Overflow::Scroll)
            .scroll_offset(move || at.get());
        panel()
            .column()
            .padding(px(4.0))
            .width(px(120.0))
            .height(px(160.0))
            .background(Color::rgb(20, 30, 40))
            .child(list.children((0..60).map(row)))
    });
    harness.frame();
    let mut moved = 0;
    for step in 1..30 {
        offset.set(Point {
            x: 0.0,
            y: (step * 7 % 40) as f32 * 4.0,
        });
        harness.frame();
        moved += usize::from(harness.list().moves().is_some());
        harness.assert_matches_full_repaint();
    }
    assert!(moved > 10, "only {moved} frames moved pixels");
}
