use std::cell::RefCell;
use std::sync::Arc;

use smudge_core::widget::panel;
use smudge_test::Harness;

use super::*;
use crate::{ImageError, ImageSource, LoadState, Source};

const DONE: LoadState = LoadState::Failed(ImageError::UnsupportedFormat);

/// Queues work that holds a clone of `payload` until it runs or is dropped.
fn queue(harness: &mut Harness, payload: &Arc<()>) -> ImageSource {
    let held = Arc::clone(payload);
    let started = RefCell::new(None);
    harness.app().configure(|_| {
        let root = Owner::app_root().expect("inside the app");
        let source = Source::new(&root, None);
        let run = move || {
            drop(held);
            Err(ImageError::UnsupportedFormat)
        };
        submit(&root, Job::Test(Box::new(run), source.waiter()));
        started.replace(Some(ImageSource(Some(source))));
    });
    started.into_inner().expect("configure ran")
}

fn outstanding(payload: &Arc<()>) -> usize {
    Arc::strong_count(payload) - 1
}

fn assert_idle(harness: &mut Harness) {
    assert!(!harness.app().needs_frame());
    assert_eq!(harness.app().next_deadline(), None);
}

#[test]
fn a_canceled_backlog_does_not_delay_the_first_live_load() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let payload = Arc::new(());
    for _ in 0..100 {
        drop(queue(&mut harness, &payload));
    }
    let visible = queue(&mut harness, &payload);
    assert_eq!(outstanding(&payload), 101);
    harness.frame();
    assert_eq!(outstanding(&payload), 0);
    harness.frame();
    assert_eq!(visible.state(), DONE);
    harness.frame();
    assert_idle(&mut harness);
}

#[test]
fn live_loads_run_in_order_one_per_frame_and_canceled_ones_free_their_bytes() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let payload = Arc::new(());
    let mut live = Vec::new();
    for _ in 0..3 {
        drop(queue(&mut harness, &payload));
        live.push(queue(&mut harness, &payload));
        drop(queue(&mut harness, &payload));
    }
    for finished in 0..=3 {
        harness.frame();
        assert_eq!(outstanding(&payload), 2_usize.saturating_sub(finished));
        for (index, source) in live.iter().enumerate() {
            let expected = if index < finished {
                DONE
            } else {
                LoadState::Loading
            };
            assert_eq!(source.state(), expected, "load {index} after {finished}");
        }
    }
}

#[test]
fn a_burst_of_canceled_loads_frees_its_bytes_and_lets_the_app_sleep() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    harness.frame();
    let payload = Arc::new(());
    for _ in 0..100 {
        drop(queue(&mut harness, &payload));
    }
    harness.app().run_due_timers();
    assert_eq!(outstanding(&payload), 0);
    assert_idle(&mut harness);

    let next = queue(&mut harness, &payload);
    harness.frame();
    harness.frame();
    assert_eq!(next.state(), DONE);
}

#[test]
fn replacing_loads_faster_than_they_are_served_keeps_only_the_live_ones() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let payload = Arc::new(());
    let mut wanted = Vec::new();
    for _ in 0..50 {
        wanted.clear();
        wanted.push(queue(&mut harness, &payload));
        wanted.push(queue(&mut harness, &payload));
        harness.frame();
        assert_eq!(outstanding(&payload), 1);
    }
    harness.frame();
    harness.frame();
    assert!(wanted.iter().all(|source| source.state() == DONE));
}

#[cfg(feature = "png")]
mod bytes {
    use super::*;
    use crate::cache::Request;
    use crate::{LoadResolution, app_cache};

    fn png(red: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().expect("PNG header");
        writer
            .write_image_data(&[red, 0, 0, 255])
            .expect("PNG data");
        writer.finish().expect("PNG end");
        bytes
    }

    fn load(harness: &mut Harness, bytes: &[u8], mode: LoadResolution) -> ImageSource {
        let started = RefCell::new(None);
        harness.app().configure(|_| {
            let root = Owner::app_root().expect("inside the app");
            let cache = app_cache(&root);
            let key = cache.bytes_key(bytes, mode);
            let source = Source::new(&root, None);
            match cache.request(&key, source.waiter()) {
                Request::Decode => submit(&root, Job::Bytes(cache, key, bytes.to_vec(), mode)),
                Request::Pending => (),
                Request::Hit(..) => panic!("each test loads new bytes"),
            }
            started.replace(Some(ImageSource(Some(source))));
        });
        started.into_inner().expect("configure ran")
    }

    fn red(source: &ImageSource) -> Option<u8> {
        source.image().map(|image| image.pixels()[0])
    }

    #[test]
    fn canceled_thumbnails_and_previews_do_not_delay_a_visible_image() {
        let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
        for n in 0..10 {
            drop(load(&mut harness, &png(n), LoadResolution::Full));
            drop(load(&mut harness, &png(n), LoadResolution::Preview));
        }
        let visible = load(&mut harness, &png(200), LoadResolution::Preview);
        let after = load(&mut harness, &png(201), LoadResolution::Full);
        harness.frame();
        harness.frame();
        assert_eq!(red(&visible), Some(200));
        assert_eq!(after.state(), LoadState::Loading);
        harness.frame();
        assert_eq!(red(&after), Some(201));
    }

    #[test]
    fn a_load_repeated_after_its_cancellation_still_finishes() {
        let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
        let bytes = png(7);
        drop(load(&mut harness, &bytes, LoadResolution::Full));
        let before_turn = load(&mut harness, &bytes, LoadResolution::Full);
        harness.frame();
        harness.frame();
        assert_eq!(red(&before_turn), Some(7));

        let bytes = png(8);
        drop(load(&mut harness, &bytes, LoadResolution::Full));
        harness.app().run_due_timers();
        let after_turn = load(&mut harness, &bytes, LoadResolution::Full);
        harness.frame();
        harness.frame();
        assert_eq!(red(&after_turn), Some(8));
    }

    #[test]
    fn a_shared_load_outlives_the_request_that_started_it() {
        let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
        let bytes = png(9);
        let first = load(&mut harness, &bytes, LoadResolution::Full);
        let second = load(&mut harness, &bytes, LoadResolution::Full);
        drop(first);
        harness.frame();
        harness.frame();
        assert_eq!(red(&second), Some(9));
        harness.frame();
        assert_idle(&mut harness);
    }
}
