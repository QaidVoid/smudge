use std::time::Duration;

#[cfg(feature = "gif")]
use gif::{DisposalMethod, Encoder, Frame, Repeat};
#[cfg(feature = "gif")]
use smudge_core::geometry::{PixelRect, Point};
#[cfg(feature = "gif")]
use smudge_core::reactive::RenderEffect;
#[cfg(feature = "gif")]
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_widgets::image;

use crate::decode::{Budgets, decode_with_budgets};

use super::tests::{in_app, wait_for_images, wake_when_done};
use super::*;

#[cfg(feature = "gif")]
const PALETTE: [u8; 12] = [255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
#[cfg(any(feature = "gif", feature = "png"))]
const CLEAR: [u8; 4] = [0, 0, 0, 0];

#[cfg(feature = "gif")]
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

#[cfg(feature = "gif")]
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

fn load_animation(harness: &mut Harness, bytes: &[u8]) -> ImageSource {
    let ready = wake_when_done(harness);
    let source = in_app(harness, || load_image_bytes(bytes));
    wait_for_images(harness, &ready, std::slice::from_ref(&source));
    source
}

fn mount_scaled_animation(
    harness: &mut Harness,
    bytes: &[u8],
    retained: usize,
    natural: (u32, u32),
    stored: (u32, u32),
) -> ImageSource {
    let decoded = decode_with_budgets(
        bytes,
        Budgets {
            retained,
            ..Budgets::default()
        },
    )
    .expect("scaled animation");
    assert_eq!(decoded.bytes(), retained);
    let source = in_app(harness, || {
        let root = Owner::app_root().expect("app root");
        ImageSource(Some(Source::new(&root, Some(Ok(Arc::new(decoded))))))
    });
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    let first = source.image().expect("first playback frame");
    assert_eq!(first.natural_size(), natural);
    assert_eq!((first.width(), first.height()), stored);
    source
}

fn assert_work_limit(bytes: &[u8], animation: usize) {
    assert_eq!(
        decode_with_budgets(
            bytes,
            Budgets {
                animation,
                ..Budgets::default()
            },
        )
        .err(),
        Some(ImageError::TooLarge)
    );
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[cfg(feature = "gif")]
#[test]
fn mounted_gif_obeys_both_delays_and_damages_only_its_image() {
    let mut harness = Harness::new(40.0, 32.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(4, 7, Some(Repeat::Infinite)));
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

#[cfg(feature = "gif")]
#[test]
fn conditional_gif_resumes_after_its_timer_expires_under_reduced_motion() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(1, 2, Some(Repeat::Infinite)));
    let (visible, set_visible) = signal_local(true);
    let draw = source.clone();
    harness
        .app()
        .remount(|| image(move || if visible.get() { draw.image() } else { None }));
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(RED));
    set_visible.set(false);
    harness.frame();
    harness.app().set_reduced_motion(true);
    harness.advance(ms(50));
    assert_eq!(harness.app().next_deadline(), None);
    harness.app().set_reduced_motion(false);
    harness.frame();
    assert_eq!(&source.image().expect("paused GIF").pixels()[..4], &RED);
    assert_eq!(harness.app().next_deadline(), None);
    set_visible.set(true);
    harness.frame();
    for _ in 0..2 {
        for (color, delay) in [(RED, 10), (BLUE, 20)] {
            assert_eq!(harness.pixel(0, 0), Some(color));
            assert_eq!(
                harness.app().next_deadline(),
                Some(harness.app().now() + ms(delay))
            );
            harness.advance(ms(delay - 1));
            assert_eq!(harness.pixel(0, 0), Some(color));
            harness.advance(ms(1));
        }
    }
    assert_eq!(harness.pixel(0, 0), Some(RED));
}

#[cfg(feature = "gif")]
#[test]
fn conditional_gif_keeps_playing_until_the_last_reader_stops() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(1, 2, Some(Repeat::Infinite)));
    let first = source.clone();
    let second = source.clone();
    let (first_visible, show_first) = signal_local(true);
    let (second_visible, show_second) = signal_local(true);
    harness.app().remount(|| {
        panel()
            .child(image(move || {
                if first_visible.get() {
                    first.image()
                } else {
                    None
                }
            }))
            .child(image(move || {
                if second_visible.get() {
                    second.image()
                } else {
                    None
                }
            }))
    });
    harness.frame();
    harness.advance(ms(4));
    show_first.set(false);
    harness.frame();
    assert_eq!(
        harness.app().next_deadline(),
        Some(harness.app().now() + ms(6))
    );
    harness.advance(ms(6));
    assert_eq!(&source.image().expect("playing GIF").pixels()[..4], &BLUE);
    harness.advance(ms(20));
    assert_eq!(&source.image().expect("playing GIF").pixels()[..4], &RED);
    show_second.set(false);
    harness.frame();
    harness.advance(ms(10));
    assert_eq!(harness.app().next_deadline(), None);
    assert!(harness.advance(ms(100)).damage.is_empty());
}

#[cfg(feature = "gif")]
fn scheduled_by(run: impl FnOnce()) -> usize {
    let before = crate::animation::SCHEDULED.get();
    run();
    crate::animation::SCHEDULED.get() - before
}

#[cfg(feature = "gif")]
#[test]
fn any_number_of_readers_of_one_source_schedule_each_advance_once() {
    let bytes = timed_gif(1, 2, Some(Repeat::Infinite));
    for readers in [1, 2, 500] {
        let mut harness = Harness::new(4.0, 500.0, 1.0, panel);
        let source = load_animation(&mut harness, &bytes);
        let mounted = scheduled_by(|| {
            harness.app().remount(|| {
                (0..readers).fold(panel().column(), |column, _| {
                    column.child(image(source.clone()).width(px(1.0)).height(px(1.0)))
                })
            });
            harness.frame();
        });
        assert_eq!(mounted, 1, "{readers} readers");
        for (color, delay) in [(BLUE, 10), (RED, 20), (BLUE, 10)] {
            let advanced = scheduled_by(|| {
                harness.advance(ms(delay));
            });
            assert_eq!(advanced, 1, "{readers} readers");
            for y in 0..readers as u32 {
                assert_eq!(harness.pixel(0, y), Some(color), "reader {y}");
            }
        }
        harness.app().remount(panel);
        harness.frame();
        assert_eq!(harness.app().next_deadline(), None);
    }
}

#[cfg(feature = "gif")]
#[test]
fn distinct_sources_of_one_cached_animation_play_independently() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let bytes = timed_gif(1, 2, Some(Repeat::Infinite));
    let first = load_animation(&mut harness, &bytes);
    let second = load_animation(&mut harness, &bytes);
    let ids = [&first, &second].map(|source| source.image().expect("GIF loaded").id());
    assert_eq!(ids[0], ids[1]);
    let (shown, show) = signal_local(false);
    let (draw_first, draw_second) = (first.clone(), second.clone());
    harness.app().remount(|| {
        panel().child(image(draw_first)).child(image(move || {
            if shown.get() {
                draw_second.image()
            } else {
                None
            }
        }))
    });
    harness.frame();
    harness.advance(ms(5));
    show.set(true);
    assert_eq!(
        scheduled_by(|| {
            harness.frame();
        }),
        1
    );
    harness.advance(ms(5));
    assert_eq!(&first.image().expect("GIF loaded").pixels()[..4], &BLUE);
    assert_eq!(&second.image().expect("GIF loaded").pixels()[..4], &RED);
    harness.advance(ms(5));
    assert_eq!(&second.image().expect("GIF loaded").pixels()[..4], &BLUE);
}

#[cfg(feature = "gif")]
#[test]
fn a_reader_that_joins_and_leaves_mid_frame_adds_no_deadline() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(1, 2, Some(Repeat::Infinite)));
    let (shown, show) = signal_local(false);
    let late = source.clone();
    harness.app().remount(|| {
        panel()
            .child(image(source))
            .child(image(move || if shown.get() { late.image() } else { None }))
    });
    harness.frame();
    harness.advance(ms(4));
    show.set(true);
    harness.frame();
    show.set(false);
    harness.frame();
    harness.advance(ms(6));
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
    assert_eq!(
        harness.app().next_deadline(),
        Some(harness.app().now() + ms(20))
    );
}

#[cfg(feature = "gif")]
#[test]
fn closure_playback_stops_on_unmount_even_if_the_source_survives() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(1, 9, Some(Repeat::Infinite)));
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

#[cfg(feature = "gif")]
#[test]
fn ordinary_reads_including_handlers_and_effects_do_not_play_gif() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(1, 1, Some(Repeat::Infinite)));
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

#[cfg(feature = "gif")]
#[test]
fn each_widget_displays_a_shared_animation_with_its_own_motion_setting() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let mut source_app = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut source_app, &timed_gif(1, 2, Some(Repeat::Infinite)));
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    assert_eq!(source_app.app().next_deadline(), None);
    assert_eq!(
        harness.app().next_deadline(),
        Some(harness.app().now() + ms(10))
    );
    harness.advance(ms(10));
    source_app.app().remount(|| image(source.clone()));
    source_app.frame();
    assert_eq!(source_app.pixel(0, 0), Some(BLUE));
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
    harness.app().set_reduced_motion(true);
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(RED));
    assert_eq!(harness.app().next_deadline(), None);
    let still = in_app(&mut harness, || source.image().unwrap());
    assert_eq!(&still.pixels()[..4], &RED);
    assert_eq!(&source.image().unwrap().pixels()[..4], &BLUE);
    source_app.advance(ms(20));
    assert_eq!(source_app.pixel(0, 0), Some(RED));
    source_app.advance(ms(10));
    harness.frame();
    assert_eq!(source_app.pixel(0, 0), Some(BLUE));
    assert_eq!(harness.pixel(0, 0), Some(RED));

    assert!(harness.advance(ms(100)).damage.is_empty());
    harness.app().set_reduced_motion(false);
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(BLUE));
    harness.advance(ms(20));
    assert_eq!(harness.pixel(0, 0), Some(RED));
    harness.advance(ms(10));
    source_app.app().set_reduced_motion(true);
    source_app.frame();
    assert_eq!(&source.image().expect("GIF loaded").pixels()[..4], &RED);
    let (closing, mark_closing) = signal_local(false);
    let earlier = in_app(&mut harness, Owner::new);
    earlier.with(|| {
        Owner::on_cleanup(move || {
            mark_closing.set(true);
            smudge_core::reactive::flush();
        })
    });
    let (out, observed) = std::sync::mpsc::channel();
    harness.app().remount(|| {
        image(move || {
            let LoadState::Ready(frame) = source.state() else {
                panic!("loaded animation")
            };
            out.send((closing.get(), frame.pixels()[..4].to_vec()))
                .unwrap();
            Some(frame)
        })
    });
    assert_eq!(observed.try_recv().unwrap(), (false, BLUE.to_vec()));
    assert_eq!(harness.app().next_deadline(), None);
    harness
        .app()
        .configure(|_| Owner::app_root().unwrap().cleanup());
    assert_eq!(observed.try_recv().unwrap(), (true, RED.to_vec()));
}

#[cfg(feature = "gif")]
#[test]
fn gif_defaults_to_one_play_and_holds_its_final_frame() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(0, 1, None));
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

#[cfg(feature = "gif")]
fn disposing_gif() -> Vec<u8> {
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
    gif_bytes(
        (3, 1),
        &[
            frame(0, 3, DisposalMethod::Keep, vec![0, 0, 0]),
            frame(0, 2, DisposalMethod::Previous, vec![1, 3]),
            frame(1, 1, DisposalMethod::Background, vec![2]),
            frame(2, 1, DisposalMethod::Keep, vec![1]),
        ],
        None,
    )
}

#[cfg(feature = "gif")]
#[test]
fn gif_composites_transparency_and_restores_background_and_previous_regions() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &disposing_gif());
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

#[cfg(feature = "gif")]
#[test]
fn gif_cache_budget_counts_all_composited_frames() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    in_app(&mut harness, || set_cache_capacity(16));
    let bytes = timed_gif(2, 3, None);
    let first = load_animation(&mut harness, &bytes);
    let id = first.image().expect("decoded").id();
    let second = in_app(&mut harness, || load_image_bytes(bytes.as_slice()));
    assert_eq!(second.image().expect("held frames shared").id(), id);
    drop((first, second));
    let reloaded = in_app(&mut harness, || load_image_bytes(bytes));
    assert_eq!(reloaded.state(), LoadState::Loading);
}

#[cfg(feature = "gif")]
#[test]
fn removing_one_of_two_mounted_consumers_keeps_the_shared_gif_playing() {
    use smudge_core::element::show;

    let first_visible = RwSignal::new(true);
    let shown = first_visible.clone();
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(2, 3, Some(Repeat::Infinite)));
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

#[cfg(feature = "gif")]
#[test]
fn removing_the_reader_that_started_the_frame_keeps_its_deadline_for_the_rest() {
    use smudge_core::element::show;

    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &timed_gif(2, 3, Some(Repeat::Infinite)));
    let visible = [RwSignal::new(true), RwSignal::new(true)];
    let rows = visible.clone();
    let draw = source.clone();
    harness.app().remount(|| {
        rows.into_iter().fold(panel(), |column, shown| {
            let draw = draw.clone();
            column.child(show(
                move || shown.get(),
                move || image(draw.clone()).height(px(2.0)),
            ))
        })
    });
    harness.frame();
    harness.advance(ms(5));
    visible[0].set(false);
    harness.frame();
    assert_eq!(
        harness.app().next_deadline(),
        Some(harness.app().now() + ms(15))
    );
    harness.advance(ms(15));
    assert_eq!(&source.image().expect("playing GIF").pixels()[..4], &BLUE);

    visible[1].set(false);
    harness.frame();
    assert_eq!(harness.app().next_deadline(), None);
    assert!(harness.advance(ms(100)).damage.is_empty());
    assert_eq!(&source.image().expect("paused GIF").pixels()[..4], &BLUE);

    for shown in &visible {
        shown.set(true);
    }
    harness.frame();
    assert_eq!(
        harness.app().next_deadline(),
        Some(harness.app().now() + ms(30))
    );
    harness.advance(ms(30));
    assert_eq!(&source.image().expect("resumed GIF").pixels()[..4], &RED);
    harness.app().set_reduced_motion(true);
    harness.frame();
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "gif")]
#[test]
fn gif_scales_snapshots_after_compositing_and_keeps_their_timing() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = mount_scaled_animation(&mut harness, &disposing_gif(), 32, (3, 1), (2, 1));
    assert_plays(
        &mut harness,
        &source,
        &[
            (&[RED, RED], 10),
            (&[[85, 0, 170, 255], RED], 10),
            (&[[170, 85, 0, 255]; 2], 10),
            (&[[170, 0, 0, 170], [0, 0, 170, 170]], 10),
        ],
    );
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "gif")]
#[test]
fn gif_rejects_work_over_the_total_source_canvas_budget() {
    assert_work_limit(&disposing_gif(), 3 * 4 * 4 - 1);
}

#[cfg(feature = "gif")]
#[test]
fn gif_can_reject_excess_composition_work_without_decoding_pixels() {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 2, 1, &PALETTE).expect("GIF header");
    encoder
        .write_lzw_pre_encoded_frame(&Frame {
            width: 2,
            height: 1,
            buffer: vec![2, 0x68].into(),
            ..Frame::default()
        })
        .expect("frame descriptor with undecodable LZW data");
    encoder
        .write_frame(&Frame {
            width: 1,
            height: 1,
            buffer: vec![0].into(),
            ..Frame::default()
        })
        .expect("second frame");
    encoder.into_inner().expect("GIF trailer");
    assert_work_limit(&bytes, 8);
    assert_eq!(
        crate::decode::decode(&bytes).err(),
        Some(ImageError::Corrupt)
    );
}

#[cfg(feature = "gif")]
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
        load_animation(&mut harness, &bytes).state(),
        LoadState::Failed(ImageError::TooLarge)
    );
}

#[cfg(feature = "png")]
struct ApngFrame {
    rect: (u32, u32, u32, u32),
    delay: (u16, u16),
    dispose: png::DisposeOp,
    blend: png::BlendOp,
    pixels: Vec<[u8; 4]>,
}

#[cfg(feature = "png")]
fn apng_bytes(
    size: (u32, u32),
    plays: u32,
    hidden: Option<&[[u8; 4]]>,
    frames: &[ApngFrame],
) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .set_animated(frames.len() as u32, plays)
        .expect("APNG animation control");
    if hidden.is_some() {
        encoder.set_sep_def_img(true).expect("APNG default image");
    }
    let mut writer = encoder.write_header().expect("APNG header");
    if let Some(pixels) = hidden {
        writer
            .write_image_data(pixels.as_flattened())
            .expect("APNG default image data");
    }
    for frame in frames {
        let (x, y, w, h) = frame.rect;
        writer.reset_frame_position().expect("APNG frame position");
        writer.set_frame_dimension(w, h).expect("APNG frame size");
        writer
            .set_frame_position(x, y)
            .expect("APNG frame position");
        writer
            .set_frame_delay(frame.delay.0, frame.delay.1)
            .expect("APNG frame delay");
        writer.set_dispose_op(frame.dispose).expect("APNG dispose");
        writer.set_blend_op(frame.blend).expect("APNG blend");
        writer
            .write_image_data(frame.pixels.as_flattened())
            .expect("APNG frame data");
    }
    writer.finish().expect("APNG end");
    bytes
}

#[cfg(feature = "png")]
fn apng_frame(rect: (u32, u32, u32, u32), pixels: Vec<[u8; 4]>) -> ApngFrame {
    ApngFrame {
        rect,
        delay: (1, 100),
        dispose: png::DisposeOp::None,
        blend: png::BlendOp::Source,
        pixels,
    }
}

/// Checks that each frame shows for exactly its delay.
fn assert_plays(harness: &mut Harness, source: &ImageSource, frames: &[(&[[u8; 4]], u64)]) {
    for (index, (pixels, delay)) in frames.iter().enumerate() {
        let shown = || source.image().expect("decoded frame").pixels().to_vec();
        assert_eq!(shown(), pixels.as_flattened(), "frame {index}");
        harness.advance(ms(delay - 1));
        assert_eq!(shown(), pixels.as_flattened(), "frame {index} ends early");
        harness.advance(ms(1));
    }
}

#[cfg(feature = "png")]
#[test]
fn apng_blends_and_disposes_its_frames_and_plays_its_count() {
    use png::{BlendOp, DisposeOp};

    let half_blue = [0, 0, 255, 128];
    let bytes = apng_bytes(
        (3, 1),
        2,
        None,
        &[
            apng_frame((0, 0, 3, 1), vec![RED; 3]),
            ApngFrame {
                delay: (2, 100),
                dispose: DisposeOp::Previous,
                blend: BlendOp::Over,
                ..apng_frame((0, 0, 2, 1), vec![half_blue, CLEAR])
            },
            ApngFrame {
                delay: (3, 0),
                dispose: DisposeOp::Background,
                ..apng_frame((1, 0, 1, 1), vec![GREEN])
            },
            ApngFrame {
                delay: (1, 1000),
                ..apng_frame((2, 0, 1, 1), vec![BLUE])
            },
        ],
    );
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &bytes);
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    let play: [(&[[u8; 4]], u64); 4] = [
        (&[RED, RED, RED], 10),
        (&[[127, 0, 128, 255], RED, RED], 20),
        (&[RED, GREEN, RED], 30),
        (&[RED, CLEAR, BLUE], 10),
    ];
    assert_plays(&mut harness, &source, &play);
    assert_plays(&mut harness, &source, &play[..3]);
    assert_eq!(
        source.image().expect("final frame").pixels(),
        [RED, CLEAR, BLUE].as_flattened()
    );
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "png")]
#[test]
fn apng_default_image_outside_the_animation_shows_only_under_reduced_motion() {
    let bytes = apng_bytes(
        (1, 1),
        0,
        Some(&[GREEN]),
        &[
            apng_frame((0, 0, 1, 1), vec![RED]),
            apng_frame((0, 0, 1, 1), vec![BLUE]),
        ],
    );
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &bytes);
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    assert_plays(
        &mut harness,
        &source,
        &[(&[RED], 10), (&[BLUE], 10), (&[RED], 10)],
    );
    harness.app().set_reduced_motion(true);
    harness.frame();
    assert_eq!(harness.pixel(0, 0), Some(GREEN));
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "png")]
fn apng_with_hidden_image() -> Vec<u8> {
    apng_bytes(
        (3, 1),
        0,
        Some(&[GREEN; 3]),
        &[
            apng_frame((0, 0, 1, 1), vec![RED]),
            ApngFrame {
                delay: (3, 100),
                blend: png::BlendOp::Over,
                ..apng_frame((0, 0, 1, 1), vec![[0, 0, 255, 128]])
            },
        ],
    )
}

#[cfg(feature = "png")]
#[test]
fn apng_scales_the_separate_default_and_composited_frames_under_one_budget() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source =
        mount_scaled_animation(&mut harness, &apng_with_hidden_image(), 24, (3, 1), (2, 1));
    assert_plays(
        &mut harness,
        &source,
        &[
            (&[[170, 0, 0, 170], CLEAR], 10),
            (&[[85, 0, 85, 170], CLEAR], 30),
        ],
    );
    harness.app().set_reduced_motion(true);
    harness.frame();
    let still = source.image().expect("scaled default image");
    assert_eq!(still.natural_size(), (3, 1));
    assert_eq!((still.width(), still.height()), (2, 1));
    assert_eq!(still.pixels(), [GREEN; 2].as_flattened());
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "png")]
#[test]
fn apng_default_image_counts_toward_the_source_canvas_budget() {
    assert_work_limit(&apng_with_hidden_image(), 3 * 4 * 3 - 1);
}

#[cfg(feature = "png")]
#[test]
fn truncated_apng_frame_fails_the_load() {
    let bytes = apng_bytes(
        (2, 1),
        0,
        None,
        &[
            apng_frame((0, 0, 2, 1), vec![RED; 2]),
            apng_frame((0, 0, 2, 1), vec![BLUE; 2]),
        ],
    );
    let end = bytes
        .windows(4)
        .rposition(|chunk| chunk == b"fdAT")
        .expect("second frame data");
    assert_eq!(
        crate::decode::decode(&bytes[..end + 6]).err(),
        Some(ImageError::Corrupt)
    );
}

#[cfg(feature = "webp")]
struct WebpFrame {
    offset: (u32, u32),
    size: (u32, u32),
    millis: u32,
    pixels: Vec<[u8; 4]>,
}

/// Wraps lossless frames from the encoder in the chunks of an animated WebP.
#[cfg(feature = "webp")]
fn webp_bytes(size: (u32, u32), loops: u16, frames: &[WebpFrame]) -> Vec<u8> {
    let u24 = |value: u32| value.to_le_bytes()[..3].to_vec();
    let chunk = |fourcc: &[u8], payload: &[u8]| {
        let mut bytes = fourcc.to_vec();
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    };
    let mut body = b"WEBP".to_vec();
    let mut header = vec![0x12, 0, 0, 0];
    header.extend(u24(size.0 - 1));
    header.extend(u24(size.1 - 1));
    body.extend(chunk(b"VP8X", &header));
    let mut anim = vec![0; 4];
    anim.extend_from_slice(&loops.to_le_bytes());
    body.extend(chunk(b"ANIM", &anim));
    for frame in frames {
        let mut still = Vec::new();
        image_webp::WebPEncoder::new(&mut still)
            .encode(
                frame.pixels.as_flattened(),
                frame.size.0,
                frame.size.1,
                image_webp::ColorType::Rgba8,
            )
            .expect("WebP frame");
        let mut anmf = u24(frame.offset.0 / 2);
        anmf.extend(u24(frame.offset.1 / 2));
        anmf.extend(u24(frame.size.0 - 1));
        anmf.extend(u24(frame.size.1 - 1));
        anmf.extend(u24(frame.millis));
        anmf.push(0);
        anmf.extend_from_slice(&still[12..]);
        body.extend(chunk(b"ANMF", &anmf));
    }
    chunk(b"RIFF", &body)
}

#[cfg(feature = "webp")]
fn two_frame_webp(loops: u16) -> Vec<u8> {
    webp_bytes(
        (2, 1),
        loops,
        &[
            WebpFrame {
                offset: (0, 0),
                size: (2, 1),
                millis: 20,
                pixels: vec![RED, BLUE],
            },
            WebpFrame {
                offset: (0, 0),
                size: (1, 1),
                millis: 5,
                pixels: vec![GREEN],
            },
        ],
    )
}

#[cfg(feature = "webp")]
#[test]
fn animated_webp_composites_plays_its_count_and_honors_reduced_motion() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = load_animation(&mut harness, &two_frame_webp(2));
    let draw = source.clone();
    harness.app().remount(|| image(draw));
    harness.frame();
    let play: [(&[[u8; 4]], u64); 2] = [(&[RED, BLUE], 20), (&[GREEN, BLUE], 10)];
    assert_plays(&mut harness, &source, &play);
    harness.app().set_reduced_motion(true);
    harness.frame();
    assert_eq!(
        source.image().expect("first frame").pixels(),
        [RED, BLUE].as_flattened()
    );
    assert_eq!(harness.app().next_deadline(), None);
    harness.app().set_reduced_motion(false);
    harness.frame();
    assert_plays(&mut harness, &source, &play[..1]);
    assert_eq!(
        source.image().expect("final frame").pixels(),
        [GREEN, BLUE].as_flattened()
    );
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "webp")]
#[test]
fn animated_webp_scales_whole_composited_frames_and_keeps_their_timing() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let source = mount_scaled_animation(&mut harness, &two_frame_webp(1), 8, (2, 1), (1, 1));
    assert_plays(
        &mut harness,
        &source,
        &[(&[[128, 0, 128, 255]], 20), (&[[0, 128, 128, 255]], 10)],
    );
    assert_eq!(harness.app().next_deadline(), None);
}

#[cfg(feature = "webp")]
#[test]
fn animated_webp_rejects_work_over_the_total_source_canvas_budget() {
    assert_work_limit(&two_frame_webp(2), 2 * 4 * 2 - 1);
}

#[cfg(feature = "webp")]
#[test]
fn truncated_animated_webp_fails_the_load() {
    let bytes = two_frame_webp(0);
    assert_eq!(
        crate::decode::decode(&bytes[..bytes.len() - 4]).err(),
        Some(ImageError::Corrupt)
    );
}

#[cfg(all(feature = "png", feature = "webp"))]
#[test]
fn still_png_and_webp_show_their_image_without_playback() {
    let png = apng_still();
    let webp = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lossless.webp"),
    )
    .expect("read the fixture");
    for bytes in [png, webp] {
        let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
        let source = load_animation(&mut harness, &bytes);
        harness.app().remount(|| image(source));
        harness.frame();
        assert_eq!(harness.pixel(0, 0), Some(RED));
        assert_eq!(harness.app().next_deadline(), None);
    }
}

#[cfg(all(feature = "png", feature = "webp"))]
fn apng_still() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("PNG header");
    writer.write_image_data(&RED).expect("PNG data");
    writer.finish().expect("PNG end");
    bytes
}
