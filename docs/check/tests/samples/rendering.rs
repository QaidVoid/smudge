//! Mirrors docs/guide/rendering.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]
#![allow(clippy::redundant_closure)] // samples stay as the page shows them

use smudge::prelude::*;

fn ask_for_the_gpu() {
    let options = WindowOptions {
        renderer: RendererChoice::Auto,
        ..WindowOptions::default()
    };
}

fn gpu_view_sample() {
    use smudge::gpu::{GpuViewExt, gpu_view};

    let camera = RwSignal::new(0.0_f32);
    let shown = camera.clone();
    let view = gpu_view(move |frame| {
        let mut encoder = frame.device.create_command_encoder(&Default::default());
        // Record the scene's passes into `frame.target` here.
        frame.queue.submit([encoder.finish()]);
    })
    .redraw_when(move || shown.get())
    .width(px(640.0))
    .height(px(480.0));
}

mod frame_keys {
    use super::*;
    use smudge::core::app::{App, AppConfig, FrameOutput, RepaintMode};

    fn keys_follow_each_other() {
        let width = RwSignal::new(10.0);
        let grown = width.clone();
        let config = AppConfig {
            viewport: Size::new(200.0, 100.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        };
        let mut app = App::new(config, move || {
            let bar = panel().background(Color::BLACK).height(px(10.0));
            panel().child(bar.width(move || px(grown.get())))
        });

        let first = app.frame().key().expect("the app made this frame");
        width.set(20.0);
        let frame = app.frame();
        let second = frame.key().expect("the app made this frame");
        assert!(second.follows(first));

        let recolored = FrameOutput {
            clear_color: Color::BLACK,
            ..frame
        };
        assert_eq!(recolored.key(), None);
    }

    #[test]
    fn the_second_key_follows_the_first() {
        keys_follow_each_other();
    }
}

#[test]
fn present_stats() {
    let stats = PresentStatsHandle::new();
    let reader = stats.clone();
    // Pass `stats: Some(stats)` in WindowOptions, then from anywhere on the main thread:
    let latest = reader.get();
    println!("copied {} bytes, damage only: {}", latest.bytes_copied, latest.with_damage);
}
