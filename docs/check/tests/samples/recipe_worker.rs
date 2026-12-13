//! Mirrors docs/guide/recipes/work-off-the-ui-thread.md: its Rust samples,
//! held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
//! The behavior tests at the bottom run the recipe's shape on the native
//! targets only, since the web build spawns no threads.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smudge::core::channel::UiSender;

enum Export {
    Progress(f32),
    Done(String),
}

fn spawn_export(
    path: String,
    sender: UiSender<Export>,
    cancelled: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for chunk in 0..40 {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            if sender.send(Export::Progress(chunk as f32 / 40.0)).is_err() {
                return;
            }
        }
        sender.send(Export::Done(format!("Saved {path}"))).ok();
    })
}

use smudge::core::channel::channel;
use smudge::prelude::*;
use smudge::widgets::progress;

fn export_report(
    cancelled: Arc<AtomicBool>,
    share: RwSignal<Option<f32>>,
    busy: RwSignal<bool>,
    status: RwSignal<String>,
) -> UiSender<Export> {
    channel(move |event: Export| {
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        match event {
            Export::Progress(chunk) => share.set(Some(chunk)),
            Export::Done(message) => {
                share.set(Some(1.0));
                busy.set(false);
                status.set(message);
            }
        }
    })
}

fn export_view(path: String) -> Element<Panel> {
    let share = RwSignal::new(None::<f32>);
    let busy = RwSignal::new(true);
    let status = RwSignal::new(format!("Exporting {path}"));
    let cancelled = Arc::new(AtomicBool::new(false));

    let report = export_report(cancelled.clone(), share.clone(), busy.clone(), status.clone());
    spawn_export(path, report, cancelled.clone());

    let halt = cancelled.clone();
    let cancelled_status = status.clone();
    let cancelled_share = share.clone();
    let cancelled_busy = busy.clone();
    column()
        .gap(12.0)
        .child(progress(move || share.get()).accessible_label("Export progress"))
        .child(label(move || status.get()))
        .child(
            button("Cancel")
                .disabled(move || !busy.get())
                .on_press(move || {
                    halt.store(true, Ordering::Relaxed);
                    cancelled_share.set(None);
                    cancelled_busy.set(false);
                    cancelled_status.set(String::from("Cancelled"));
                }),
        )
}

#[test]
fn the_view_and_the_window_build() {
    use smudge::prelude::*;

    fn main() -> Result<(), PlatformError> {
        run_with(
            WindowOptions {
                title: String::from("Export"),
                size: Size::new(320.0, 140.0),
                clear_color: Color::WHITE.into(),
                ..WindowOptions::default()
            },
            || export_view(String::from("island.map")),
            |_| {},
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod a_job_reports_and_cancels {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::prelude::*;

    use super::{Export, export_report, spawn_export};

    fn report_app() -> App {
        TextSystem::bundled_only().install();
        App::new(
            AppConfig {
                viewport: Size::new(240.0, 120.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            panel,
        )
    }

    #[test]
    fn a_job_reports_done_through_the_channel() {
        let share = RwSignal::new(None::<f32>);
        let busy = RwSignal::new(true);
        let status = RwSignal::new(String::from("Exporting island.map"));
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut app = report_app();
        let mut job = None;
        app.configure(|_| {
            let sender = export_report(
                cancelled.clone(), share.clone(), busy.clone(), status.clone(),
            );
            job = Some(spawn_export(String::from("island.map"), sender, cancelled));
        });
        job.expect("the app started the worker").join().expect("the worker finished");
        app.frame();

        assert_eq!(status.get(), "Saved island.map");
        assert_eq!(share.get(), Some(1.0), "Done carries the full share");
        assert!(!busy.get(), "Done ends the busy state");
    }

    #[test]
    fn a_cancel_drops_every_report_that_lands_after_it() {
        let share = RwSignal::new(None::<f32>);
        let busy = RwSignal::new(true);
        let status = RwSignal::new(String::from("Exporting island.map"));
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut app = report_app();
        let mut sender = None;
        app.configure(|_| {
            sender = Some(export_report(
                cancelled.clone(), share.clone(), busy.clone(), status.clone(),
            ));
        });
        let sender = sender.expect("the app created the report channel");
        assert!(sender.send(Export::Progress(0.5)).is_ok());
        assert!(sender.send(Export::Done(String::from("Saved island.map"))).is_ok());

        cancelled.store(true, Ordering::Relaxed);
        share.set(None);
        busy.set(false);
        status.set(String::from("Cancelled"));
        app.frame();

        assert_eq!(share.get(), None, "no in-flight report overwrites the cancel");
        assert_eq!(status.get(), "Cancelled", "no Done lands after the cancel");
        assert!(!busy.get());
    }
}
