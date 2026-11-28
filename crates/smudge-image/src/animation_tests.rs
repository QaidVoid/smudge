use std::time::Duration;

use gif::{DisposalMethod, Encoder, Frame, Repeat};
use smudge_core::geometry::{PixelRect, Point};
use smudge_core::reactive::RenderEffect;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_widgets::image;

use super::tests::{in_app, wait_for_images, wake_when_done};
use super::*;

const PALETTE: [u8; 12] = [255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

fn gif_bytes(size: (u16, u16), frames: &[Frame<'_>], repeat: Option<Repeat>) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut enc = Encoder::new(&mut bytes, size.0, size.1, &PALETTE).expect("GIF header");
        if let Some(repeat) = repeat {
            enc.set_repeat(repeat).expect("GIF repeat extension");
        }
        for frame in frames {
            enc.write_frame(frame).expect("GIF frame");
        }
    }
    bytes
}

fn timed_gif(first: u16, second: u16, repeat: Option<Repeat>) -> Vec<u8> {
    gif_bytes(
        (2, 2),
        &[
            Frame {
                width: 2,
                height: 2,
                delay: first,
                buffer: vec![0; 4].into(),
                ..Frame::default()
            },
            Frame {
                width: 2,
                height: 2,
                delay: second,
                buffer: vec![1; 4].into(),
                ..Frame::default()
            },
        ],
        repeat,
    )
}

fn load_gif(harness: &mut Harness, bytes: &[u8]) -> ImageSource {
    let ready = wake_when_done(harness);
    let source = in_app(harness, || load_image_bytes(bytes));
    wait_for_images(harness, &ready, std::slice::from_ref(&source));
    source
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn mounted_gif_obeys_both_delays_and_damages_only_its_image() {
    let mut harness = Harness::new(40.0, 32.0, 1.0, panel);
    let source = load_gif(&mut harness, &timed_gif(4, 7, Some(Repeat::Infinite)));
    harness
        .app()
        .remount(|| panel().child(image(source).width(px(8.0)).height(px(6.0))));
    harness.frame();
    assert_eq!(harness.pixel(1, 1), Some(RED));
    assert!(harness.advance(ms(39)).damage.is_empty());
    assert_eq!(harness.pixel(1, 1), Some(RED));
    let changed = harness.advance(ms(1));
    assert!(!changed.layout_ran);
    assert_eq!(
        changed.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 8,
            height: 6
        }]
    );
    assert_eq!(harness.pixel(1, 1), Some(BLUE));
    assert!(harness.advance(ms(69)).damage.is_empty());
    assert_eq!(harness.pixel(1, 1), Some(BLUE));
    harness.advance(ms(1));
    assert_eq!(harness.pixel(1, 1), Some(RED));
    harness.assert_matches_full_repaint();
}

#[test]
fn closure_playback_stops_on_unmount_even_if_the_source_survives() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_gif(&mut harness, &timed_gif(1, 9, Some(Repeat::Infinite)));
    let draw = source.clone();
    harness
        .app()
        .remount(|| image(move || draw.image()).width(px(8.0)).height(px(8.0)));
    harness.frame();
    harness.advance(ms(10));
    assert_eq!(harness.pixel(1, 1), Some(BLUE));
    assert!(harness.app().next_deadline().is_some());
    harness.app().remount(panel);
    harness.frame();
    assert_eq!(harness.app().next_deadline(), None);
    harness.advance(ms(500));
    assert_eq!(
        &source.image().expect("source survived").pixels()[..4],
        &BLUE
    );
}

#[test]
fn ordinary_reads_including_handlers_and_effects_do_not_play_gif() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_gif(&mut harness, &timed_gif(1, 1, Some(Repeat::Infinite)));
    let handler = source.clone();
    let effect = source.clone();
    let presses = Rc::new(std::cell::Cell::new(0));
    let counted = Rc::clone(&presses);
    harness.app().remount(|| {
        RenderEffect::new(move || {
            assert_eq!(&effect.image().expect("GIF loaded").pixels()[..4], &RED)
        });
        panel().on_press(move || {
            counted.set(counted.get() + 1);
            assert_eq!(&handler.image().expect("GIF loaded").pixels()[..4], &RED);
        })
    });
    harness.frame();
    harness.click(Point { x: 1.0, y: 1.0 });
    assert_eq!(presses.get(), 1);
    assert!(in_app(&mut harness, || source.image()).is_some());
    assert_eq!(harness.app().next_deadline(), None);
    harness.advance(ms(100));
    assert_eq!(&source.image().expect("GIF loaded").pixels()[..4], &RED);
}

#[test]
fn reduced_motion_shows_first_frame_and_cancels_the_pending_tick() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_gif(&mut harness, &timed_gif(1, 2, Some(Repeat::Infinite)));
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    harness.advance(ms(10));
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
    harness.app().set_reduced_motion(true);
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(RED));
    assert_eq!(&source.image().expect("GIF loaded").pixels()[..4], &RED);
    assert_eq!(harness.app().next_deadline(), None);
    assert!(harness.advance(ms(100)).damage.is_empty());
    harness.app().set_reduced_motion(false);
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
    harness.advance(ms(20));
    assert_eq!(harness.pixel(0, 0), Some(RED));
}

#[test]
fn gif_defaults_to_one_play_and_holds_its_final_frame() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_gif(&mut harness, &timed_gif(0, 1, None));
    harness.app().remount(|| image(source));
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(RED));
    assert!(harness.advance(ms(9)).damage.is_empty());
    harness.advance(ms(1));
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
    assert_eq!(harness.app().next_deadline(), None);
    assert!(harness.advance(ms(100)).damage.is_empty());
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
}

#[test]
fn gif_composites_transparency_and_restores_background_and_previous_regions() {
    let frame = |left, w, dispose, indices: Vec<u8>| Frame {
        left,
        width: w,
        height: 1,
        dispose,
        delay: 1,
        transparent: Some(3),
        buffer: indices.into(),
        ..Frame::default()
    };
    let bytes = gif_bytes(
        (3, 1),
        &[
            frame(0, 3, DisposalMethod::Keep, vec![0, 0, 0]),
            frame(0, 2, DisposalMethod::Previous, vec![1, 3]),
            frame(1, 1, DisposalMethod::Background, vec![2]),
            frame(2, 1, DisposalMethod::Keep, vec![1]),
        ],
        None,
    );
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_gif(&mut harness, &bytes);
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    for (index, expected) in [
        [RED, RED, RED],
        [BLUE, RED, RED],
        [RED, GREEN, RED],
        [RED, CLEAR, BLUE],
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            source.image().expect("GIF frame").pixels(),
            expected.as_flattened(),
            "frame {index}"
        );
        harness.advance(ms(10));
    }
}

#[test]
fn gif_cache_budget_counts_all_composited_frames() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    in_app(&mut harness, || set_cache_capacity(16));
    let bytes = timed_gif(2, 3, None);
    let first = load_gif(&mut harness, &bytes);
    let id = first.image().expect("decoded").id();
    let second = in_app(&mut harness, || load_image_bytes(bytes.as_slice()));
    assert_eq!(second.image().expect("held frames shared").id(), id);
    drop((first, second));
    let reloaded = in_app(&mut harness, || load_image_bytes(bytes));
    assert_eq!(reloaded.state(), LoadState::Loading);
}

#[test]
fn removing_one_of_two_mounted_consumers_keeps_the_shared_gif_playing() {
    use smudge_core::element::show;

    let first_visible = RwSignal::new(true);
    let shown = first_visible.clone();
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_gif(&mut harness, &timed_gif(2, 3, Some(Repeat::Infinite)));
    let first = source.clone();
    let second = source.clone();
    harness.app().remount(|| {
        panel()
            .child(show(
                move || shown.get(),
                move || image(first.clone()).height(px(2.0)),
            ))
            .child(image(move || second.image()).height(px(2.0)))
    });
    harness.frame();
    harness.advance(ms(20));
    assert_eq!(&source.image().expect("decoded GIF").pixels()[..4], &BLUE);
    first_visible.set(false);
    harness.frame();
    assert!(harness.app().next_deadline().is_some());
    harness.advance(ms(30));
    assert_eq!(&source.image().expect("decoded GIF").pixels()[..4], &RED);
}

#[test]
fn gif_rejects_the_frame_that_would_exceed_the_total_pixel_budget() {
    let tiny = Frame {
        width: 1,
        height: 1,
        buffer: vec![0].into(),
        ..Frame::default()
    };
    let bytes = gif_bytes(
        (2048, 2048),
        &[tiny.clone(), tiny.clone(), tiny.clone(), tiny.clone(), tiny],
        None,
    );
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    assert_eq!(
        load_gif(&mut harness, &bytes).state(),
        LoadState::Failed(ImageError::TooLarge)
    );
}

#[test]
fn gif_rejects_too_many_tiny_frames_even_below_the_pixel_budget() {
    let tiny = Frame {
        width: 1,
        height: 1,
        buffer: vec![0].into(),
        ..Frame::default()
    };
    let bytes = gif_bytes((1, 1), &vec![tiny; 16_385], None);
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    assert_eq!(
        load_gif(&mut harness, &bytes).state(),
        LoadState::Failed(ImageError::TooLarge)
    );
}
