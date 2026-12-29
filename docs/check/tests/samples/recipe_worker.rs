//! Mirrors docs/guide/recipes/work-off-the-ui-thread.md: its Rust samples,
//! held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
//! The view lives in recipe_worker_view.rs, so the behavior tests at the
//! bottom can mount it over a worker they hold. They run on the native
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

include!("recipe_worker_view.rs");

#[cfg(not(target_arch = "wasm32"))]
mod without_progress {
    use smudge::prelude::*;

    fn write_file(path: &str) -> String { format!("Saved {path}") }

    use smudge::core::task::{spawn, spawn_blocking};

    fn save_view(path: String) -> Element<Panel> {
        let status = RwSignal::new(format!("Exporting {path}"));
        let shown = status.clone();
        spawn(async move {
            status.set(spawn_blocking(move || write_file(&path)).await);
        })
        .detach();
        column().child(label(move || shown.get()))
    }

    #[test]
    fn the_view_shows_what_the_job_returns() {
        use smudge::core::app::{App, AppConfig, RepaintMode};
        use smudge::core::semantics::Role;

        TextSystem::bundled_only().install();
        let mut app = App::new(
            AppConfig {
                viewport: Size::new(240.0, 120.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            || save_view(String::from("island.map")),
        );
        let (wake, woken) = std::sync::mpsc::channel();
        app.set_remote_waker(move || { let _ = wake.send(()); });
        loop {
            app.run_tasks();
            app.frame();
            let nodes = app.semantics_nodes();
            let shown = nodes.iter().find(|node| node.role == Role::Label);
            let text = shown.and_then(|node| node.value.as_deref());
            if text == Some("Saved island.map") {
                break;
            }
            assert_eq!(text, Some("Exporting island.map"));
            let patience = std::time::Duration::from_secs(20);
            woken.recv_timeout(patience).expect("the job ends");
        }
    }
}

#[test]
fn the_view_and_the_window_build() {
    use smudge::prelude::*;

    fn main() -> Result<(), PlatformError> {
        run_with(
            WindowAttributes::new()
                .title("Export")
                .size(Size::new(320.0, 140.0))
                .clear_color(Color::WHITE),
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
}

/// The recipe's view over a worker the test holds: `spawn_export` hands the
/// sender out instead of starting a thread.
#[cfg(not(target_arch = "wasm32"))]
mod a_held_worker {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::core::channel::UiSender;
    use smudge::core::input::{InputEvent, PointerButton};
    use smudge::core::semantics::{Role, SemanticsNode};
    use smudge::core::timer::VirtualClock;

    use super::Export;

    include!("recipe_worker_view.rs");

    thread_local! {
        static REPORT: RefCell<Option<UiSender<Export>>> = const { RefCell::new(None) };
    }

    fn spawn_export(_: String, sender: UiSender<Export>, _: Arc<AtomicBool>) {
        REPORT.set(Some(sender));
    }

    struct Recipe {
        app: App,
        clock: VirtualClock,
        woken: Rc<Cell<bool>>,
        report: UiSender<Export>,
    }

    impl Recipe {
        fn mount(reduced_motion: bool) -> Recipe {
            TextSystem::bundled_only().install();
            let clock = VirtualClock::new(Instant::now());
            let mut app = App::with_clock(
                AppConfig {
                    viewport: Size::new(320.0, 140.0),
                    scale: 1.0,
                    clear_color: Color::WHITE.into(),
                    repaint: RepaintMode::Damage,
                },
                clock.clone().into(),
                || export_view(String::from("island.map")),
            );
            app.set_reduced_motion(reduced_motion);
            let woken = Rc::new(Cell::new(false));
            let wake = woken.clone();
            app.set_wake_callback(move || wake.set(true));
            app.frame();
            let report = REPORT.take().expect("the view started its worker");
            Recipe { app, clock, woken, report }
        }

        fn deliver(&mut self, event: Export) {
            assert!(self.report.send(event).is_ok(), "the view is mounted");
            self.app.frame();
        }

        fn node(&self, role: Role) -> SemanticsNode {
            self.app
                .semantics_nodes()
                .into_iter()
                .find(|node| node.role == role)
                .expect("the view shows the node")
        }

        fn share(&self) -> Option<f64> {
            self.node(Role::ProgressBar).range.map(|range| range.value)
        }

        fn status(&self) -> Option<String> {
            self.node(Role::Label).value
        }

        fn click_cancel(&mut self) {
            let bounds = self.node(Role::Button).bounds;
            let position = Point { x: bounds.x0 + 8.0, y: bounds.y0 + 8.0 };
            let button = PointerButton::Primary;
            self.app.handle_event(InputEvent::pointer_moved(position));
            self.app.handle_event(InputEvent::pointer_down(position, button));
            self.app.handle_event(InputEvent::pointer_up(position, button));
            self.app.frame();
        }

        /// The frames a window would draw over three seconds: for motion,
        /// for a signal a timer writes, and for a pending change.
        fn frames_while_idle(&mut self) -> usize {
            let mut frames = 0;
            for _ in 0..180 {
                self.clock.advance(Duration::from_millis(17));
                self.app.run_due_timers();
                if self.woken.take() || self.app.is_animating() || self.app.needs_frame() {
                    self.app.frame();
                    frames += 1;
                }
            }
            frames
        }
    }

    #[test]
    fn cancelling_settles_the_view_whatever_the_worker_still_sends() {
        for reduced_motion in [false, true] {
            for reported in [None, Some(0.5)] {
                let mut recipe = Recipe::mount(reduced_motion);
                assert!(recipe.frames_while_idle() > 0, "an unknown share moves");
                if let Some(share) = reported {
                    recipe.deliver(Export::Progress(share));
                }

                recipe.click_cancel();
                recipe.frames_while_idle();
                let shown = f64::from(reported.unwrap_or(0.0));
                let assert_cancelled = |recipe: &Recipe| {
                    assert_eq!(recipe.share(), Some(shown), "the bar keeps its share");
                    assert_eq!(recipe.status().as_deref(), Some("Cancelled"));
                    assert!(recipe.node(Role::Button).disabled);
                };
                assert_cancelled(&recipe);
                for late in [Export::Progress(0.75), Export::Done(String::from("Saved"))] {
                    recipe.deliver(late);
                    assert_cancelled(&recipe);
                }
                assert_eq!(recipe.frames_while_idle(), 0, "nothing keeps moving");
                assert_eq!(recipe.app.next_deadline(), None);
            }
        }
    }

    #[test]
    fn a_finished_job_shows_a_full_bar_and_settles() {
        let mut recipe = Recipe::mount(false);
        recipe.deliver(Export::Progress(0.5));
        assert!(!recipe.node(Role::Button).disabled);
        recipe.deliver(Export::Done(String::from("Saved island.map")));

        assert_eq!(recipe.share(), Some(1.0));
        assert_eq!(recipe.status().as_deref(), Some("Saved island.map"));
        assert!(recipe.node(Role::Button).disabled);
        recipe.frames_while_idle();
        assert_eq!(recipe.frames_while_idle(), 0);
    }
}
