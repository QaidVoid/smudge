//! Tests for the run entry points that need no window.

use std::time::Duration;

use dpi::PhysicalSize;
use web_time::Instant;

use smudge_core::app::RepaintMode;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Rect, Size};
use smudge_core::widget::panel;
use smudge_core::window::{
    Capability, PopupPlace, SurfaceRole, WindowAttributes, WindowState as Geometry,
};

use super::{WindowOptions, run_view, run_with};
use crate::PlatformError;
#[cfg(not(target_os = "linux"))]
use crate::backend::winit::straight_rgba;
use crate::driver::opening_size;
#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
use crate::driver::{FIRST_FRAME_HOLD, HoldDecision, hold_decision};
use crate::driver::{Setup, WaitDecision, frame_flow, next_frame_at, observe_size, wait_decision};
use crate::present::Attempt;

/// Returns options with an opaque clear color, so a test only has to change
/// the field it checks.
fn options(clear_color: Color) -> WindowOptions {
    WindowAttributes::new()
        .size(Size::new(100.0, 100.0))
        .clear_color(clear_color)
        .into()
}

#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
#[test]
fn portal_appearance_reaches_the_first_frame_and_clears_on_a_later_report() {
    use crate::color_scheme::Appearance;
    use smudge_core::app::{App, AppConfig, RepaintMode};
    use smudge_core::stylesheet::Stylesheet;
    use smudge_core::theme::{ColorScheme, ColorToken, Theme};

    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 20.0,
                height: 20.0,
            },
            scale: 1.0,
            clear_color: ColorToken::WINDOW.into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    );
    app.add_stylesheet(Stylesheet::parse(
        "window.css",
        "@media (prefers-color-scheme: dark) { :root { --window: AccentColor; } }
         @media (prefers-contrast: more) { :root { --border: #010203; } }",
    ));
    let accent = Color::rgb(34, 136, 0);
    crate::driver::apply_appearance(
        &mut app,
        Appearance {
            scheme: Some(ColorScheme::Dark),
            accent: Some(accent),
            contrast: true,
        },
    );
    assert_eq!(app.frame().clear_color, accent);
    assert_eq!(
        app.root_theme().color(ColorToken::BORDER),
        Color::rgb(1, 2, 3)
    );

    crate::driver::apply_appearance(&mut app, Appearance::default());
    assert!(app.needs_frame());
    let light = Theme::light();
    assert_eq!(app.frame().clear_color, light.color(ColorToken::WINDOW));
    for token in [ColorToken::ACCENT, ColorToken::BORDER] {
        assert_eq!(app.root_theme().color(token), light.color(token));
    }
}

#[test]
fn a_translucent_clear_color_fails_before_any_window_opens() {
    let error = run_with(options(Color::rgba(20, 24, 30, 128)), panel, |_| {})
        .expect_err("a clear color that is not opaque must be rejected");

    assert!(matches!(error, PlatformError::ClearColor));
}

#[test]
fn run_view_rejects_a_translucent_clear_color_before_any_window_opens() {
    let error = run_view(options(Color::rgba(20, 24, 30, 128)), (), |_| {
        panel().into_any()
    })
    .expect_err("a clear color that is not opaque must be rejected");

    assert!(matches!(error, PlatformError::ClearColor));
}

#[test]
fn a_first_window_that_the_system_cannot_show_fails_before_any_window_opens() {
    let attributes = || options(Color::WHITE).window;
    #[cfg(not(target_os = "linux"))]
    let panel_of_a_shell = attributes().layer(smudge_core::window::LayerAttributes::new());
    let place = PopupPlace::new(Rect::new(0.0, 0.0, 10.0, 10.0));
    let popup = attributes().role(SurfaceRole::Popup(place));
    for (window, missing) in [
        #[cfg(not(target_os = "linux"))]
        (panel_of_a_shell.clone(), Capability::LayerShell),
        #[cfg(not(target_os = "linux"))]
        (panel_of_a_shell.visible(false), Capability::LayerShell),
        (popup.clone(), Capability::Popup),
        (popup.clear_color(Color::TRANSPARENT), Capability::Popup),
    ] {
        let setup = Setup::new(window.into(), panel, |_| {}).expect("the color is opaque");
        #[cfg(target_os = "linux")]
        let refused = super::Prepared::in_session(setup, false, true).err();
        #[cfg(not(target_os = "linux"))]
        let refused = super::Prepared::new(setup).err();
        let Some(PlatformError::Unsupported(named)) = refused else {
            panic!("the window system showed what it cannot: {refused:?}");
        };
        assert_eq!(named, missing);
    }
}

#[test]
fn a_due_timer_asks_for_its_frame_at_once() {
    let now = Instant::now();
    assert_eq!(
        wait_decision(Some(now - Duration::from_millis(1)), now),
        WaitDecision::Now,
        "a deadline in the past is due"
    );
    assert_eq!(
        wait_decision(Some(now), now),
        WaitDecision::Now,
        "a deadline exactly now is due"
    );
}

#[test]
fn an_animating_window_waiting_on_its_redraw_sleeps_until_woken() {
    let now = Instant::now();
    let next = now + Duration::from_millis(7);
    assert_eq!(
        frame_flow(wait_decision(Some(now), now)),
        None,
        "a due frame waits for the redraw it asked for, not a passed deadline"
    );
    assert_eq!(frame_flow(wait_decision(None, now)), None);
    assert_eq!(
        frame_flow(wait_decision(Some(next), now)),
        Some(next),
        "a paced frame sleeps until it is due"
    );
}

#[test]
fn a_future_timer_sets_the_wake_up_time() {
    let now = Instant::now();
    let deadline = now + Duration::from_millis(530);
    assert_eq!(
        wait_decision(Some(deadline), now),
        WaitDecision::Until(deadline)
    );
}

#[test]
fn no_timer_waits_for_events() {
    let now = Instant::now();
    assert_eq!(wait_decision(None, now), WaitDecision::Wait);
}

#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
#[test]
fn a_held_first_frame_waits_for_its_deadline_whatever_timer_is_due() {
    let now = Instant::now();
    let deadline = now + FIRST_FRAME_HOLD;
    assert_eq!(
        FIRST_FRAME_HOLD,
        Duration::from_secs(1),
        "the hold ends a second after the window was created"
    );
    assert_eq!(
        hold_decision(Some(deadline), now),
        HoldDecision::Until(deadline)
    );
    assert_eq!(
        hold_decision(Some(deadline), now + Duration::from_millis(999)),
        HoldDecision::Until(deadline),
        "a timer due before the deadline does not shorten the hold"
    );
}

#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
#[test]
fn a_held_first_frame_whose_deadline_has_passed_ends_the_hold() {
    let now = Instant::now();
    assert_eq!(
        hold_decision(Some(now), now),
        HoldDecision::Over,
        "the deadline itself ends the hold"
    );
    assert_eq!(
        hold_decision(Some(now - Duration::from_millis(1)), now),
        HoldDecision::Over
    );
}

#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
#[test]
fn a_window_that_holds_nothing_decides_on_its_timers() {
    let now = Instant::now();
    assert_eq!(hold_decision(None, now), HoldDecision::Free);
}

#[test]
fn a_frame_that_ran_early_waits_for_the_rest_of_the_period() {
    let started = Instant::now();
    let period = Duration::from_millis(16);
    let now = started + Duration::from_millis(3);

    assert_eq!(next_frame_at(started, period, now), Some(started + period));
}

#[test]
fn a_frame_that_ran_late_starts_the_next_at_once_without_catching_up() {
    let started = Instant::now();
    let period = Duration::from_millis(16);

    assert_eq!(
        next_frame_at(started, period, started + Duration::from_millis(40)),
        None,
        "a late frame asks for one frame now, not for the frames it missed"
    );
    assert_eq!(next_frame_at(started, period, started + period), None);
}

#[cfg(not(target_os = "linux"))]
#[test]
fn an_icon_reaches_the_window_system_with_straight_alpha() {
    let premultiplied = [128, 64, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0];

    assert_eq!(
        straight_rgba(&premultiplied),
        [255, 128, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]
    );
}

#[test]
fn maximizing_keeps_the_unmaximized_logical_content_size() {
    let requested = Size {
        width: 700.0,
        height: 400.0,
    };
    let maximized = PhysicalSize::new(1920, 1080);
    let geometry = observe_size(
        Geometry::default().with_size(requested),
        maximized.into(),
        1.5,
        true,
    );
    assert_eq!(geometry.size, requested, "opened maximized");
    assert!(geometry.maximized);

    let pixels = PhysicalSize::new(900, 480);
    let geometry = observe_size(geometry, pixels.into(), 1.5, false);
    let resized = Size {
        width: 600.0,
        height: 320.0,
    };
    assert_eq!(geometry.size, resized);
    assert!(!geometry.maximized);

    let geometry = observe_size(geometry, maximized.into(), 1.5, true);
    assert_eq!(geometry.size, resized, "maximized after a resize");
    let geometry = observe_size(geometry, (0, 0), 1.5, false);
    assert_eq!(geometry.size, resized, "minimized after a resize");
}

#[test]
fn a_window_opens_within_its_limits() {
    let attributes = WindowAttributes::new()
        .size(Size::new(200.0, 900.0))
        .min_size(Size::new(800.0, 100.0))
        .max_size(Size::new(1000.0, 600.0));
    assert_eq!(opening_size(&attributes), Size::new(800.0, 600.0));
}

#[test]
fn scripted_feedback_pairs_attempts_and_ignores_the_bootstrap() {
    use std::cell::RefCell;
    use std::ops::ControlFlow;
    use std::rc::Rc;

    use smudge_core::app::{App, AppConfig, RepaintMode};

    use crate::PresentStats;
    use crate::driver::FrameScript;

    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 20.0,
                height: 20.0,
            },
            scale: 1.0,
            clear_color: Color::rgb(0, 0, 0).into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    );
    let calls = Rc::new(RefCell::new(Vec::new()));
    let before = calls.clone();
    let after = calls.clone();
    let mut script = FrameScript {
        before: Box::new(move |step, app| {
            before.borrow_mut().push((step, None));
            if step == 0 {
                app.set_viewport(
                    Size {
                        width: 21.0,
                        height: 20.0,
                    },
                    1.0,
                );
            }
        }),
        after: Box::new(move |step, _, present| {
            after.borrow_mut().push((step, Some(present.is_some())));
            if present.is_some() {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        }),
        next: 0,
        finished: false,
    };

    assert_eq!(script.begin(false, &mut app), None);
    app.frame();
    assert!(calls.borrow().is_empty());

    let first = script.begin(true, &mut app).expect("first scripted frame");
    assert!(!crate::present::present_skipped(
        app.frame().damage,
        true,
        false
    ));
    script.complete(first, app.stats(), Some(PresentStats::default()));
    let second = script.begin(true, &mut app).expect("second scripted frame");
    assert!(crate::present::present_skipped(
        app.frame().damage,
        true,
        false
    ));
    script.complete(second, app.stats(), None);

    assert_eq!(
        calls.borrow().as_slice(),
        &[(0, None), (0, Some(true)), (1, None), (1, Some(false))]
    );
    assert!(script.finished);
    assert_eq!(script.begin(true, &mut app), None);
}

fn frame_feedback_test_script() -> crate::driver::FrameScript {
    crate::driver::FrameScript {
        before: Box::new(|_, _| {}),
        after: Box::new(|_, _, _| std::ops::ControlFlow::Continue(())),
        next: 0,
        finished: false,
    }
}

#[test]
fn a_successful_script_present_keeps_the_existing_immediate_redraw_cadence() {
    use crate::driver::request_immediate_redraw;
    let mut script = frame_feedback_test_script();
    assert!(request_immediate_redraw(true, true, None));
    assert!(!request_immediate_redraw(true, false, None));
    assert!(request_immediate_redraw(true, false, Some(&script)));
    assert!(!request_immediate_redraw(false, false, Some(&script)));
    script.finished = true;
    assert!(!request_immediate_redraw(true, false, Some(&script)));
}

#[test]
fn a_redraw_queued_behind_close_does_not_start_the_final_script_step() {
    use crate::driver::script_redraw_allowed;
    use smudge_core::app::{App, AppConfig, RepaintMode};

    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 20.0,
                height: 20.0,
            },
            scale: 1.0,
            clear_color: Color::rgb(0, 0, 0).into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    );
    let mut script = frame_feedback_test_script();
    app.frame();
    let step = script
        .begin(true, &mut app)
        .expect("first scripted attempt");
    app.frame();
    script.complete(step, app.stats(), Some(crate::PresentStats::default()));
    assert!(!script_redraw_allowed(Some(&script), true));
}

#[test]
fn an_exiting_loop_rejects_a_queued_script_redraw_before_starting_it() {
    use std::cell::Cell;
    use std::rc::Rc;

    use crate::driver::script_redraw_allowed;
    use smudge_core::app::{App, AppConfig, RepaintMode};

    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 20.0,
                height: 20.0,
            },
            scale: 1.0,
            clear_color: Color::rgb(0, 0, 0).into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    );
    app.frame();

    let callbacks = Rc::new(Cell::new(0));
    let before_calls = callbacks.clone();
    let after_calls = callbacks.clone();
    let mut script = crate::driver::FrameScript {
        before: Box::new(move |_, _| before_calls.set(before_calls.get() + 1)),
        after: Box::new(move |_, _, _| {
            after_calls.set(after_calls.get() + 1);
            std::ops::ControlFlow::Continue(())
        }),
        next: 0,
        finished: false,
    };
    if script_redraw_allowed(Some(&script), false) {
        let first = script
            .begin(true, &mut app)
            .expect("first active script step");
        app.frame();
        script.complete(first, app.stats(), Some(crate::PresentStats::default()));
    }
    assert_eq!(callbacks.get(), 2);

    if script_redraw_allowed(Some(&script), true) {
        let queued = script
            .begin(true, &mut app)
            .expect("step formerly queued for the script");
        app.frame();
        script.complete(queued, app.stats(), Some(crate::PresentStats::default()));
    }
    assert_eq!(callbacks.get(), 2);
    assert!(script_redraw_allowed(None, true));
}

#[test]
fn a_full_gpu_present_reports_surface_area_independent_of_damage() {
    use crate::present::PresentedFrame;
    use crate::{PresentStats, PresentStatsHandle};

    let stats = PresentStats {
        surface_width: 1920,
        surface_height: 1080,
        renderer: "gpu",
        ..PresentStats::default()
    };
    let handle = PresentStatsHandle::new();
    assert_eq!(handle.raster_pixels(), None);
    let drawn = PresentedFrame {
        stats,
        coverage: crate::present::RasterDraw::Full,
    };
    handle.store(drawn.stats, Some(drawn.full_surface_pixels()));
    assert_eq!(handle.get(), stats);
    assert_eq!(handle.raster_pixels(), Some(2_073_600));
    handle.store(stats, None);
    assert_eq!(handle.raster_pixels(), None);
}

#[test]
fn first_multi_region_coverage_is_counted_after_the_script_endpoint() {
    use std::cell::Cell;
    use std::ops::ControlFlow;
    use std::rc::Rc;

    use smudge_core::app::FrameStats;
    use smudge_core::geometry::PixelRect;

    use crate::driver::{FrameScript, observe_frame_attempt};
    use crate::present::PresentedFrame;
    use crate::{PresentStats, PresentStatsHandle, RasterCoverage};

    let counter = Rc::new(Cell::new(107u64));
    let endpoint = Rc::new(Cell::new(None));
    let observed_counter = counter.clone();
    let observed_endpoint = endpoint.clone();
    let mut script = FrameScript {
        before: Box::new(|_, _| {}),
        after: Box::new(move |_, _, present| {
            assert!(present.is_some());
            observed_endpoint.set(Some(observed_counter.get()));
            ControlFlow::Break(())
        }),
        next: 0,
        finished: false,
    };
    let stats = PresentStats {
        surface_width: 8,
        surface_height: 6,
        ..Default::default()
    };
    let mut coverage = RasterCoverage::default();
    let handle = PresentStatsHandle::new();
    let rectangles = [
        PixelRect {
            x: 1,
            y: 1,
            width: 4,
            height: 1,
        },
        PixelRect {
            x: 2,
            y: 0,
            width: 1,
            height: 3,
        },
    ];

    observe_frame_attempt(
        Some((0, &mut script)),
        &FrameStats::default(),
        Some(PresentedFrame {
            stats,
            coverage: crate::present::RasterDraw::Repairs,
        }),
        |frame| {
            let pixels = coverage.pixels(&rectangles);
            counter.set(counter.get() + 3);
            handle.store(frame.stats, pixels);
        },
    );

    assert_eq!(endpoint.get(), Some(107));
    assert_eq!(counter.get(), 110);
    assert_eq!(handle.raster_pixels(), Some(6));
    assert!(script.finished);
}

/// The parts of a window that decide what it presents, over a buffer that
/// stands in for the window system's.
struct Paced {
    app: smudge_core::app::App,
    frames: crate::present::CpuFrames,
    pacing: crate::driver::Pacing,
    physical: PhysicalSize<u32>,
    scale: f32,
    buffer: Vec<u32>,
    submitted: u64,
    /// What the next presents find instead of a buffer.
    answers: std::collections::VecDeque<Attempt<()>>,
    /// How many presents asked for a buffer.
    attempts: u64,
    now: Instant,
}

impl Paced {
    fn new<E: IntoElement + 'static>(
        physical: PhysicalSize<u32>,
        frame_limit: Option<u64>,
        build: impl FnOnce() -> E + 'static,
    ) -> Paced {
        use smudge_core::app::{App, AppConfig, RepaintMode};

        Paced {
            app: App::new(
                AppConfig {
                    viewport: crate::driver::logical_size(physical.into(), 1.0),
                    scale: 1.0,
                    clear_color: Color::WHITE.into(),
                    repaint: RepaintMode::Damage,
                },
                build,
            ),
            frames: crate::present::CpuFrames::new(physical.width, physical.height, false),
            pacing: crate::driver::Pacing {
                drawable: physical.width > 0 && physical.height > 0,
                frame_limit,
                frames_presented: 0,
                frame_period: None,
                next_frame: None,
                covered: false,
                owed: false,
                misses: 0,
                limited: None,
            },
            physical,
            scale: 1.0,
            buffer: vec![0x00ab_cdef; (physical.width * physical.height) as usize],
            submitted: 0,
            answers: std::collections::VecDeque::new(),
            attempts: 0,
            now: Instant::now(),
        }
    }

    /// Takes a new extent, and returns whether the window asks for a redraw.
    fn resize(&mut self, width: u32, height: u32, scale: f32) -> bool {
        let physical = PhysicalSize::new(width, height);
        let changed = physical != self.physical || scale != self.scale;
        let (frames, buffer) = (&mut self.frames, &mut self.buffer);
        let taken = self
            .pacing
            .resize(physical.into(), changed, |width, height| {
                frames.resize(width.get(), height.get());
                buffer.clear();
                buffer.resize((width.get() * height.get()) as usize, 0x00ab_cdef);
                Ok(())
            })
            .expect("the buffer takes any size");
        if taken {
            self.app
                .set_viewport(crate::driver::logical_size(physical.into(), scale), scale);
            (self.physical, self.scale) = (physical, scale);
        }
        taken
    }

    /// Runs one frame, and returns whether the window asks for the next at
    /// once.
    ///
    /// A frame the window owes is drawn whole, as the GPU renderer draws
    /// every frame.
    fn redraw(&mut self) -> bool {
        let age = u8::from(!self.pacing.owed);
        self.pacing.begin();
        let driven = self.app.has_tick() || self.app.is_animating();
        let output = self.app.frame();
        let presented = self
            .pacing
            .attempt(driven, |cause| {
                if self
                    .frames
                    .skips(&output, None, cause.skips_unchanged(false))
                {
                    return Ok(Attempt::Skipped);
                }
                self.attempts += 1;
                if let Some(answer) = self.answers.pop_front() {
                    return Ok(answer);
                }
                self.frames.draw(&output, None, age, &mut self.buffer);
                self.frames.presented(&output);
                self.submitted += 1;
                Ok(Attempt::Presented(()))
            })
            .expect("the buffer never fails");
        let limit = self.app.frame_rate_limit();
        let limit = limit.and_then(|limit| crate::driver::Spacing::new(limit, None));
        self.pacing
            .schedule(presented.is_some(), driven, limit, None, self.now, self.now)
    }
}

/// Runs `build` in a fresh window and returns what it shows.
fn fresh<E: IntoElement + 'static>(
    window: &Paced,
    build: impl FnOnce() -> E + 'static,
) -> Vec<u32> {
    let mut fresh = Paced::new(PhysicalSize::new(1, 1), None, build);
    fresh.resize(window.physical.width, window.physical.height, window.scale);
    fresh.redraw();
    fresh.buffer
}

#[test]
fn an_empty_window_presents_nothing_and_comes_back_whole() {
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::style::{pct, px};

    for (width, height) in [(0, 600), (800, 0), (0, 0)] {
        for (restored, scale) in [((800, 600), 1.0), ((640, 480), 2.0)] {
            let extent = RwSignal::new(40.0);
            let build = |extent: RwSignal<f32>| {
                move || {
                    panel().width(pct(100.0)).height(pct(100.0)).child(
                        panel()
                            .width(move || px(extent.get()))
                            .height(px(20.0))
                            .background(Color::rgb(200, 30, 30)),
                    )
                }
            };
            let mut window =
                Paced::new(PhysicalSize::new(800, 600), Some(3), build(extent.clone()));
            assert!(window.redraw(), "the limit asks for the next frame");

            extent.set(90.0);
            assert!(!window.resize(width, height, 1.0));
            for _ in 0..4 {
                assert!(!window.redraw(), "an empty window asks for no frame");
            }
            assert_eq!(window.submitted, 1);
            assert_eq!(window.pacing.frames_presented, 1);

            assert!(window.resize(restored.0, restored.1, scale));
            assert!(window.redraw());
            assert_eq!(window.pacing.frames_presented, 2);
            assert!(
                window.buffer == fresh(&window, build(extent)),
                "the restored window shows all of its latest content"
            );
            assert!(!window.redraw(), "the limit is reached");
            assert!(window.pacing.reached_limit());
        }
    }
}

#[test]
fn a_window_that_opens_empty_presents_once_it_has_pixels() {
    let mut window = Paced::new(PhysicalSize::new(0, 0), Some(1), panel);
    assert!(!window.redraw());
    assert!(!window.resize(0, 0, 1.0));
    assert_eq!(window.pacing.frames_presented, 0);
    assert!(window.resize(80, 60, 1.0));
    assert!(!window.redraw());
    assert!(window.pacing.reached_limit());
}

#[test]
fn an_app_that_keeps_itself_awake_is_paced_while_its_window_is_empty() {
    use std::cell::Cell;
    use std::rc::Rc;

    let ticks = Rc::new(Cell::new(0));
    let mut window = Paced::new(PhysicalSize::new(80, 60), None, panel);
    let ticked = Rc::clone(&ticks);
    window.app.set_tick(move |_| ticked.set(ticked.get() + 1));
    window.redraw();
    window.resize(0, 0, 1.0);
    for _ in 0..3 {
        assert!(!window.redraw(), "nothing paces a frame that never shows");
        assert_eq!(
            window.pacing.next_frame,
            Some(window.now + crate::driver::DEFAULT_PERIOD)
        );
    }
    assert_eq!(ticks.get(), 4, "the app goes on while the window is empty");
    assert_eq!(window.submitted, 1);
}

#[test]
fn a_missed_present_is_attempted_again_without_regard_to_the_limit() {
    let mut window = Paced::new(PhysicalSize::new(80, 60), None, panel);
    window.app.set_tick(|_| {});
    let mut limit = None;
    window
        .app
        .configure(|_| limit = Some(smudge_core::window::limit_frame_rate(1.0)));
    window.answers = [Attempt::Missed].into();
    assert!(!window.redraw());
    let again = window.pacing.next_frame.expect("another attempt");
    assert_eq!(again - window.now, crate::driver::DEFAULT_PERIOD);
}

impl Paced {
    /// Moves the clock to when the window attempts a missed present again,
    /// runs that frame, and returns how long the window slept.
    fn retry(&mut self) -> Duration {
        let at = self.pacing.retry().expect("the window waits to try again");
        assert!(!self.pacing.retry_due(at - Duration::from_nanos(1)));
        assert!(self.pacing.retry_due(at));
        assert!(!self.pacing.retry_due(at), "one wake asks for one frame");
        let slept = at - self.now;
        self.now = at;
        self.redraw();
        slept
    }
}

#[test]
fn a_missed_first_frame_is_presented_once_without_input() {
    let mut window = Paced::new(PhysicalSize::new(80, 60), Some(1), panel);
    window.answers = [Attempt::Missed].into();
    assert!(!window.redraw());
    assert_eq!(window.pacing.frames_presented, 0);
    window.retry();
    assert_eq!((window.submitted, window.pacing.frames_presented), (1, 1));
    assert!(window.pacing.reached_limit());
    assert_eq!(window.pacing.retry(), None);
}

#[test]
fn a_surface_that_keeps_missing_is_asked_less_and_less_often() {
    let mut window = Paced::new(PhysicalSize::new(80, 60), None, panel);
    window.answers = vec![Attempt::Missed; 20].into();
    assert!(!window.redraw());
    let slept: Vec<_> = (0..20).map(|_| window.retry()).collect();
    assert_eq!(slept[0], crate::driver::DEFAULT_PERIOD);
    assert!(slept.is_sorted());
    assert!(slept[19] > Duration::from_secs(1) && slept[19] < Duration::from_secs(2));
    assert_eq!((window.attempts, window.submitted), (21, 1));
    assert_eq!(window.pacing.retry(), None, "the window is idle again");

    window.answers = [Attempt::Missed].into();
    window.redraw();
    assert_eq!(
        window.retry(),
        crate::driver::DEFAULT_PERIOD,
        "a present starts the waits over"
    );
}

#[test]
fn an_owed_frame_survives_later_frames_without_damage() {
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::style::px;

    let extent = RwSignal::new(10.0);
    let build = |extent: RwSignal<f32>| {
        move || {
            panel().child(
                panel()
                    .width(move || px(extent.get()))
                    .height(px(20.0))
                    .background(Color::rgb(200, 30, 30)),
            )
        }
    };
    let mut window = Paced::new(PhysicalSize::new(80, 60), None, build(extent.clone()));
    window.app.set_tick(|_| {});
    window.redraw();
    window.redraw();
    assert_eq!(window.submitted, 1, "an unchanged frame is skipped");
    assert!(!window.pacing.owed);

    window.answers = vec![Attempt::Missed; 3].into();
    extent.set(30.0);
    assert!(!window.redraw(), "a miss does not redraw at once");
    assert_eq!(
        window.pacing.next_frame,
        Some(window.now + crate::driver::DEFAULT_PERIOD)
    );
    window.redraw();
    extent.set(50.0);
    window.redraw();
    window.redraw();
    assert_eq!(window.submitted, 2);
    assert!(window.buffer == fresh(&window, build(extent)));
    window.redraw();
    assert_eq!(window.submitted, 2, "nothing is owed anymore");
}

#[test]
fn a_covered_window_waits_until_it_shows() {
    let mut window = Paced::new(PhysicalSize::new(80, 60), Some(1), panel);
    window.answers = [Attempt::Missed, Attempt::Covered].into();
    window.redraw();
    window.retry();
    assert_eq!(
        window.pacing.retry(),
        None,
        "nothing polls a covered window"
    );
    assert_eq!(window.pacing.frames_presented, 0);
    assert!(window.pacing.uncovered());
    window.redraw();
    assert_eq!((window.submitted, window.pacing.frames_presented), (1, 1));
    assert!(!window.pacing.uncovered(), "a shown frame is not owed");
}

#[test]
fn a_covered_window_ticks_without_presenting_until_it_shows() {
    use std::cell::Cell;
    use std::rc::Rc;

    for reported in [false, true] {
        let ticks = Rc::new(Cell::new(0));
        let mut window = Paced::new(PhysicalSize::new(80, 60), Some(2), panel);
        let ticked = Rc::clone(&ticks);
        window.app.set_tick(move |_| ticked.set(ticked.get() + 1));
        window.redraw();
        let asked = if reported {
            window.pacing.cover();
            1
        } else {
            window.answers = [Attempt::Covered].into();
            window.app.set_repaint_mode(RepaintMode::Damage);
            window.redraw();
            2
        };
        let before = ticks.get();
        for _ in 0..3 {
            window.app.set_repaint_mode(RepaintMode::Damage);
            assert!(!window.redraw());
            assert_eq!(
                window.pacing.next_frame,
                Some(window.now + crate::driver::DEFAULT_PERIOD)
            );
        }
        assert_eq!(ticks.get(), before + 3, "the app goes on");
        assert_eq!(window.attempts, asked, "nothing asks for a buffer");
        assert_eq!((window.submitted, window.pacing.frames_presented), (1, 1));

        assert!(window.pacing.uncovered(), "the window owes what it hid");
        window.redraw();
        assert_eq!((window.submitted, window.pacing.frames_presented), (2, 2));
        assert!(!window.pacing.owed);
    }
}

#[test]
fn a_resize_presents_again_in_a_window_never_reported_uncovered() {
    for (width, height) in [(80, 60), (100, 70)] {
        let mut window = Paced::new(PhysicalSize::new(80, 60), Some(1), panel);
        window.answers = [Attempt::Covered].into();
        window.redraw();
        assert!(
            window.resize(width, height, 1.0),
            "the resize asks to redraw"
        );
        window.redraw();
        assert_eq!((window.submitted, window.pacing.frames_presented), (1, 1));
    }
}

#[test]
fn a_window_that_loses_its_pixels_stops_asking_for_a_missed_frame() {
    let mut window = Paced::new(PhysicalSize::new(80, 60), Some(1), panel);
    window.answers = [Attempt::Missed].into();
    window.redraw();
    window.resize(0, 0, 1.0);
    assert_eq!(window.pacing.retry(), None);
    window.redraw();
    assert_eq!(window.attempts, 1);
    assert!(window.resize(80, 60, 1.0));
    window.redraw();
    assert_eq!((window.submitted, window.pacing.frames_presented), (1, 1));
}

#[test]
fn a_failed_present_or_resize_counts_no_frame() {
    let lost = || PlatformError::Renderer(String::from("lost"));
    let mut window = Paced::new(PhysicalSize::new(80, 60), Some(1), panel);
    assert!(
        window
            .pacing
            .attempt(false, |_| Err::<Attempt<()>, _>(lost()))
            .is_err()
    );
    assert_eq!(window.pacing.frames_presented, 0);

    window.resize(0, 0, 1.0);
    let extent = window.physical;
    assert!(
        window
            .pacing
            .resize(extent.into(), false, |_, _| Err(lost()))
            .is_err()
    );
    window.redraw();
    assert_eq!(window.submitted, 0, "the extent was never taken");
    assert!(window.resize(80, 60, 1.0));
    window.redraw();
    assert_eq!((window.submitted, window.pacing.frames_presented), (1, 1));
}

#[cfg(not(target_arch = "wasm32"))]
mod pointer_focus {
    use smudge_core::geometry::Point;
    use smudge_core::input::{InputEvent, PointerButton};
    use smudge_core::semantics::Role;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    #[cfg(feature = "a11y")]
    use smudge_a11y::Projection;

    #[cfg(feature = "a11y")]
    use crate::a11y_delivery::{A11yDelivery, A11yWork};

    fn press(window: &mut Harness) {
        window.event(InputEvent::pointer_down(
            Point { x: 5.0, y: 5.0 },
            PointerButton::Primary,
        ));
    }

    #[cfg(feature = "a11y")]
    fn animation() -> impl smudge_core::element::IntoElement {
        use smudge_widgets::{CanvasExt, canvas};
        canvas(|_| {})
            .animate(true)
            .size(smudge_core::geometry::Size::new(10.0, 20.0))
    }

    #[cfg(feature = "a11y")]
    struct Reader {
        delivery: A11yDelivery,
        projection: Projection,
    }

    #[cfg(feature = "a11y")]
    impl Reader {
        fn new(window: &mut Harness) -> Self {
            Self {
                delivery: A11yDelivery::activate(window.app()),
                projection: Projection::new("Test"),
            }
        }

        fn before_wait(&mut self, window: &mut Harness) -> A11yWork {
            let woke = window.woken();
            self.delivery.work(window.app(), woke, true, false)
        }

        fn publish(&mut self, window: &mut Harness) -> Option<accesskit::TreeUpdate> {
            let woke = window.woken();
            let size = window.app().surface_size();
            self.delivery
                .update(&mut self.projection, window.app(), size, 1.0, woke)
        }

        fn after_frame(&mut self, window: &mut Harness) -> Option<accesskit::TreeUpdate> {
            let woke = window.woken();
            let driven = window.app().has_tick() || window.app().is_animating();
            if self.delivery.work(window.app(), woke, false, driven) == A11yWork::Publish {
                self.publish(window)
            } else {
                None
            }
        }
    }

    #[cfg(feature = "a11y")]
    fn activate(window: &mut Harness) -> (Reader, accesskit::TreeUpdate) {
        window.settle();
        let mut reader = Reader::new(window);
        assert_eq!(reader.before_wait(window), A11yWork::Publish);
        let initial = reader.publish(window).expect("the initial tree");
        (reader, initial)
    }

    #[cfg(feature = "a11y")]
    fn focused(window: &mut Harness) -> accesskit::NodeId {
        let button = window
            .app()
            .focused()
            .expect("the press focuses the button");
        accesskit::NodeId(button.as_u64())
    }

    #[test]
    fn pointer_focus_without_a_reader_leaves_the_window_idle() {
        let mut window = Harness::new(20.0, 20.0, 1.0, || panel().focusable().role(Role::Button));
        window.settle();
        let _ = window.app().take_a11y_changes();
        press(&mut window);

        assert!(window.app().focused().is_some());
        assert!(window.app().has_a11y_changes());
        #[cfg(feature = "a11y")]
        assert_eq!(
            A11yDelivery::default().work(window.app(), false, true, false),
            A11yWork::Idle
        );
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn pointer_focus_reaches_the_reader_once_without_a_redraw() {
        let mut window = Harness::new(20.0, 20.0, 1.0, || panel().focusable().role(Role::Button));
        let (mut reader, initial) = activate(&mut window);
        let button = initial
            .nodes
            .iter()
            .find(|(_, node)| node.role() == accesskit::Role::Button)
            .expect("the button is in the initial tree")
            .0;
        assert_ne!(initial.focus, button);
        press(&mut window);

        assert_eq!(reader.before_wait(&mut window), A11yWork::Publish);
        let update = reader.publish(&mut window).expect("the focus update");
        assert_eq!(update.focus, button);
        assert!(update.nodes.is_empty());
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn pointer_focus_with_paint_waits_for_the_frame() {
        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            panel()
                .focusable()
                .role(Role::Button)
                .pressed(|style| style.background(smudge_core::geometry::Color::BLACK))
        });
        let (mut reader, _) = activate(&mut window);
        press(&mut window);

        let button = focused(&mut window);
        assert!(window.app().needs_frame());
        assert_eq!(reader.before_wait(&mut window), A11yWork::Redraw);
        assert!(!window.frame().damage.is_empty());
        let update = reader.after_frame(&mut window).expect("the focus update");
        assert_eq!(update.focus, button);
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn pointer_focus_that_hides_the_control_waits_for_its_binding() {
        use smudge_core::reactive::{RwSignal, prelude::*};

        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            let hidden = RwSignal::new(false);
            let read = hidden.clone();
            panel()
                .focusable()
                .role(Role::Button)
                .hidden(move || read.get())
                .on_focus(move |focused| {
                    if focused {
                        hidden.set(true);
                        smudge_core::window::set_title("Hidden");
                    }
                })
        });
        let (mut reader, initial) = activate(&mut window);
        press(&mut window);

        assert!(window.app().focused().is_some());
        assert!(window.woken());
        assert!(!window.app().needs_frame());
        let title = window
            .app()
            .take_window_title()
            .expect("focus sets the title");
        reader.projection.set_title(title);
        reader.delivery.full = true;
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        window.frame();
        let update = reader.after_frame(&mut window).expect("a full update");
        assert_eq!(update.focus, initial.focus);
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| *id == initial.focus && node.label() == Some("Hidden"))
        );
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_focus_that_waits_is_not_on_a_row_that_was_scrolled_away() {
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::style::{Overflow, px};

        let top = RwSignal::new(0.0);
        let scrolled = top.clone();
        let mut window = Harness::new(20.0, 20.0, 1.0, move || {
            let row = || {
                let row = panel().focusable().role(Role::Button);
                row.height(px(20.0)).shrink(0.0)
            };
            let top = scrolled.clone();
            panel()
                .column()
                .height(px(20.0))
                .overflow(Overflow::Scroll)
                .scroll_offset(move || Point {
                    x: 0.0,
                    y: top.get(),
                })
                .children([row(), row()])
        });
        window.settle();
        let mut reader = Reader::new(&mut window);
        reader.projection.leave_out_hidden();
        let initial = reader.publish(&mut window).expect("the initial tree");
        press(&mut window);
        window.settle();
        let first = focused(&mut window);
        let update = reader.publish(&mut window).expect("the focus update");
        assert_eq!(update.focus, first);
        top.set(20.0);
        window.settle();
        let update = reader.publish(&mut window).expect("the scrolled view");
        assert_eq!(update.focus, first, "it keeps the focus out of sight");

        press(&mut window);
        let second = focused(&mut window);
        assert_ne!(second, first);
        let size = window.app().surface_size();
        let update = reader
            .delivery
            .update(&mut reader.projection, window.app(), size, 1.0, true)
            .expect("the update without the row");
        assert_eq!(update.focus, initial.focus, "the row has left the tree");
        let update = reader.publish(&mut window).expect("the focus");
        assert_eq!(update.focus, second);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_window_drag_releases_the_press_before_publishing_focus() {
        for active in [false, true] {
            let mut window = Harness::new(20.0, 20.0, 1.0, || {
                panel()
                    .focusable()
                    .role(Role::Button)
                    .on_pointer_down(|_| smudge_core::window::start_move())
            });
            window.settle();
            let mut reader = Reader::new(&mut window);
            if active {
                reader.publish(&mut window).expect("the initial tree");
            } else {
                reader.delivery = A11yDelivery::default();
            }
            press(&mut window);
            assert!(matches!(
                window.app().take_window_commands().as_slice(),
                [(_, smudge_core::window::WindowCommand::Move)]
            ));
            let button = focused(&mut window);
            assert!(!window.woken() && !window.app().needs_frame());

            window.app().release_press();
            assert!(!window.woken());
            assert!(window.app().needs_frame());
            if !active {
                assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
                continue;
            }
            assert_eq!(reader.before_wait(&mut window), A11yWork::Redraw);
            window.frame();
            assert_eq!(
                reader
                    .after_frame(&mut window)
                    .expect("the focus update")
                    .focus,
                button
            );
            assert_eq!(window.settle(), 0);
        }
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn cancelling_a_window_drag_can_change_the_title_without_moving_focus() {
        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            panel()
                .on_pointer_down(|_| smudge_core::window::start_move())
                .on_pointer_cancel(|| smudge_core::window::set_title("Moving"))
        });
        let (mut reader, initial) = activate(&mut window);
        press(&mut window);
        assert!(!window.app().has_a11y_changes());
        assert!(!window.woken() && !window.app().needs_frame());
        window.app().release_press();
        let title = window
            .app()
            .take_window_title()
            .expect("the cancellation sets a title");
        reader.projection.set_title(title);
        reader.delivery.full = true;
        assert!(window.app().needs_frame());
        assert_eq!(reader.before_wait(&mut window), A11yWork::Redraw);
        window.frame();
        let update = reader.after_frame(&mut window).expect("a full update");
        assert_eq!(update.focus, initial.focus);
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| *id == initial.focus && node.label() == Some("Moving"))
        );
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    fn withdrawing_button() -> impl smudge_core::element::IntoElement {
        use smudge_core::element::Element;
        use smudge_core::paint::PaintOp;
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::widget::{PaintCx, Widget};

        struct HideOnPress(RwSignal<bool>);

        impl Widget for HideOnPress {
            fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
                if cx.style.paint.background.is_some() {
                    self.0.set(true);
                }
            }
        }

        let hidden = RwSignal::new(false);
        Element::new(HideOnPress(hidden.clone()))
            .width(smudge_core::style::px(10.0))
            .height(smudge_core::style::px(20.0))
            .focusable()
            .role(Role::Button)
            .hidden(move || hidden.get())
            .pressed(|style| style.background(smudge_core::geometry::Color::BLACK))
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_binding_woken_during_paint_withdraws_focus_before_publication() {
        let mut window = Harness::new(20.0, 20.0, 1.0, withdrawing_button);
        let (mut reader, initial) = activate(&mut window);
        press(&mut window);
        assert!(window.app().needs_frame());
        window.frame();
        assert!(window.app().focused().is_some());
        assert!(window.woken());
        assert!(reader.after_frame(&mut window).is_none());
        window.frame();
        assert_eq!(
            reader
                .after_frame(&mut window)
                .expect("the focus update")
                .focus,
            initial.focus
        );
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn pointer_focus_is_published_while_the_press_animation_runs() {
        use smudge_core::animation::Spring;
        use smudge_core::geometry::Color;

        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            panel()
                .focusable()
                .role(Role::Button)
                .background(Color::WHITE)
                .pressed(|style| style.background(Color::BLACK))
                .transition(Spring::SMOOTH)
        });
        let (mut reader, _) = activate(&mut window);
        press(&mut window);
        assert!(window.app().needs_frame());
        window.frame();
        assert!(window.app().is_animating());
        let button = focused(&mut window);
        assert_eq!(
            reader
                .after_frame(&mut window)
                .expect("the focus update")
                .focus,
            button
        );
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn messages_for_the_next_tick_do_not_delay_the_initial_tree_or_focus() {
        use smudge_core::channel::channel;

        let mut sender = None;
        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            sender = Some(channel(|()| {}));
            panel().focusable().role(Role::Button)
        });
        let sender = sender.expect("the channel was mounted");
        window
            .app()
            .set_tick(move |_| sender.send(()).expect("the channel is open"));
        let mut reader = Reader::new(&mut window);
        window.frame();
        assert!(window.app().needs_frame());
        let initial = reader.after_frame(&mut window).expect("a full update");
        press(&mut window);
        let button = focused(&mut window);
        assert_ne!(initial.focus, button);
        assert!(initial.nodes.iter().any(|(id, _)| *id == button));

        assert!(window.frame().damage.is_empty());
        assert!(window.app().needs_frame());
        assert_eq!(
            reader
                .after_frame(&mut window)
                .expect("the focus update")
                .focus,
            button
        );
        for _ in 0..3 {
            assert!(window.frame().damage.is_empty());
            assert!(window.app().needs_frame());
            assert!(reader.after_frame(&mut window).is_none());
            assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        }
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn recurring_paint_wakes_deliver_the_tree_and_one_focus_transition() {
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::style::px;
        use smudge_widgets::scroll;
        use std::time::Duration;

        for resizing in [true, false] {
            let tall = RwSignal::new(false);
            let read = tall.clone();
            let mut window = Harness::new(20.0, 20.0, 1.0, || {
                let row = panel().row().child(
                    panel()
                        .width(px(10.0))
                        .height(px(20.0))
                        .focusable()
                        .role(Role::Button),
                );
                if resizing {
                    row.child(
                        scroll(panel().height(px(40.0)))
                            .width(px(10.0))
                            .height(move || px(if read.get() { 15.0 } else { 10.0 })),
                    )
                } else {
                    row.child(animation())
                }
            });
            if resizing {
                window
                    .app()
                    .set_tick(move |_| tall.update(|value| *value = !*value));
            }
            let mut reader = Reader::new(&mut window);
            let mut button = None;
            let mut root = None;
            for frame in 0..7 {
                if frame == 2 {
                    press(&mut window);
                    button = Some(focused(&mut window));
                }
                window.advance(Duration::from_millis(16));
                assert!(window.woken(), "resizing={resizing}, frame={frame}");
                let update = reader.after_frame(&mut window);
                if frame == 0 || frame == 3 || resizing {
                    let update = update.expect("the tree or focus changed");
                    if frame == 0 {
                        root = Some(update.tree.expect("the first tree is full").root);
                    }
                    assert_eq!(Some(update.focus), if frame >= 3 { button } else { root });
                } else {
                    assert!(update.is_none());
                }
                assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
            }
        }
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_fresh_press_cannot_use_confirmation_from_an_earlier_animation_frame() {
        use std::time::Duration;

        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            panel().row().child(withdrawing_button()).child(animation())
        });
        let mut reader = Reader::new(&mut window);
        let step = Duration::from_millis(16);
        window.advance(step);
        assert!(window.woken());
        let initial = reader.after_frame(&mut window).expect("the initial tree");
        let root = initial.tree.expect("the first update is full").root;
        assert_eq!(initial.focus, root);
        press(&mut window);
        window.advance(step);
        let button = focused(&mut window);
        assert!(window.woken());
        assert!(reader.after_frame(&mut window).is_none());
        assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
        window.advance(step);
        assert!(window.app().focused().is_none());
        assert!(window.woken());
        let update = reader
            .after_frame(&mut window)
            .expect("the button was withdrawn");
        assert_eq!(update.focus, root);
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| *id == root && !node.children().contains(&button))
        );
        window.advance(step);
        assert!(reader.after_frame(&mut window).is_none());
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn confirmation_belongs_to_one_reader_and_one_indexed_stop() {
        use smudge_core::input::Key;
        use smudge_text::{Span, rich_text};
        use std::rc::Rc;
        use std::time::Duration;

        let mut window = Harness::new(100.0, 40.0, 1.0, || {
            panel()
                .row()
                .child(rich_text(Rc::from([
                    Span::link("One", || {}),
                    Span::link("Two", || {}),
                ])))
                .child(animation())
        });
        let mut reader = Reader::new(&mut window);
        let step = Duration::from_millis(16);
        window.advance(step);
        let initial = reader.after_frame(&mut window).expect("the initial tree");
        let mut last = initial.focus;
        for (reactivate, stop) in [(false, 0), (false, 1), (true, 1)] {
            let revision = window.app().focus_revision();
            if reactivate {
                reader.delivery = A11yDelivery::default();
                window.advance(step);
                assert!(reader.after_frame(&mut window).is_none());
                reader.delivery = A11yDelivery::activate(window.app());
            } else {
                window.press_key(Key::Tab);
            }
            window.advance(step);
            assert!(window.woken());
            let first = reader.after_frame(&mut window);
            if reactivate {
                let update = first.expect("reactivation rebuilds the tree");
                assert_eq!(update.focus, update.tree.expect("a full tree").root);
            } else if let Some(update) = first {
                assert_eq!(update.focus, last);
            }
            window.advance(step);
            assert!(window.woken());
            let update = reader
                .after_frame(&mut window)
                .expect("the stop was confirmed");
            assert_eq!(
                reader
                    .projection
                    .link_target(update.focus)
                    .map(|(_, index)| index),
                Some(stop)
            );
            last = update.focus;
            assert_eq!(window.app().focus_revision() != revision, !reactivate);
            let (owner, index) = window.app().focused_stop().expect("the link has focus");
            let revision = window.app().focus_revision();
            assert!(window.app().request_focus_stop(owner, index));
            assert_eq!(window.app().focus_revision(), revision);
        }
        let revision = window.app().focus_revision();
        window.app().remount(panel);
        assert!(window.app().focused().is_none());
        assert_ne!(window.app().focus_revision(), revision);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn two_paint_wakes_withdraw_the_button_before_its_focus_can_be_sent() {
        use smudge_core::element::Element;
        use smudge_core::paint::PaintOp;
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::style::px;
        use smudge_core::widget::{PaintCx, Widget};
        use std::time::Duration;

        struct Withdraw {
            opacity_only: bool,
            wide: RwSignal<bool>,
            hidden: RwSignal<bool>,
        }
        impl Widget for Withdraw {
            fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
                if cx.style.paint.background.is_some() {
                    let original = if self.opacity_only {
                        cx.style.paint.opacity == 1.0
                    } else {
                        cx.rect.width() == 10.0
                    };
                    if original {
                        self.wide.set(true);
                    } else {
                        self.hidden.set(true);
                    }
                }
            }
        }
        for (animated, opacity_only, revisit) in [
            (true, false, true),
            (true, true, false),
            (true, false, false),
            (false, false, false),
        ] {
            let mut window = Harness::new(60.0, 20.0, 1.0, || {
                let wide = RwSignal::new(false);
                let hidden = RwSignal::new(false);
                let opacity = wide.clone();
                let button = Element::new(Withdraw {
                    opacity_only,
                    wide: wide.clone(),
                    hidden: hidden.clone(),
                })
                .opacity(move || {
                    if opacity_only && opacity.get() {
                        0.5
                    } else {
                        1.0
                    }
                })
                .width(move || {
                    px(if !opacity_only && wide.get() {
                        15.0
                    } else {
                        10.0
                    })
                })
                .height(px(20.0))
                .focusable()
                .role(Role::Button)
                .hidden(move || hidden.get())
                .pressed(|s| s.background(smudge_core::geometry::Color::BLACK));
                let row = panel().row().child(button);
                let row = if revisit {
                    row.child(
                        panel()
                            .focusable()
                            .role(Role::Button)
                            .width(px(10.0))
                            .height(px(20.0)),
                    )
                } else {
                    row
                };
                if animated {
                    row.child(animation())
                } else {
                    row
                }
            });
            let step = Duration::from_millis(16);
            let mut reader = Reader::new(&mut window);
            let mut root = None;
            for _ in 0..2 {
                window.advance(step);
                if let Some(update) = reader.after_frame(&mut window) {
                    root = Some(update.focus);
                }
            }
            let root = root.expect("the initial tree reaches the reader");
            if revisit {
                window.press_key(smudge_core::input::Key::Tab);
                let first = focused(&mut window);
                window.advance(step);
                assert!(reader.after_frame(&mut window).is_none());
                window.press_key(smudge_core::input::Key::Tab);
                assert_ne!(focused(&mut window), first);
            }
            press(&mut window);
            let button = focused(&mut window);
            let mut withdrawn = false;
            for frame in 0..4 {
                window.advance(step);
                if frame < 2 {
                    assert!(window.woken());
                    assert_eq!(focused(&mut window), button);
                }
                if let Some(update) = reader.after_frame(&mut window) {
                    assert!(animated || frame >= 2, "idle bindings must settle first");
                    assert_eq!(
                        update.focus, root,
                        "animated={animated}, revisit={revisit}, frame={frame}"
                    );
                    withdrawn |= update
                        .nodes
                        .iter()
                        .any(|(id, node)| *id == root && !node.children().contains(&button));
                }
            }
            assert!(window.app().focused().is_none());
            assert!(withdrawn);
        }
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn rapid_focus_changes_keep_the_tree_and_announcements_available() {
        use smudge_core::semantics::{Announcer, Politeness};
        use smudge_core::style::px;
        use std::time::Duration;

        let announcer = Announcer::new();
        let mut window = Harness::new(60.0, 20.0, 1.0, || {
            let button = || {
                panel()
                    .focusable()
                    .role(Role::Button)
                    .width(px(20.0))
                    .height(px(20.0))
            };
            panel()
                .row()
                .announcer(&announcer)
                .child(button())
                .child(button())
                .child(animation())
        });
        let step = Duration::from_millis(16);
        let mut reader = Reader::new(&mut window);
        let mut root = None;
        let mut messages = 0;
        for frame in 0..6 {
            if frame > 0 {
                window.click(Point {
                    x: if frame % 2 == 0 { 5.0 } else { 25.0 },
                    y: 5.0,
                });
                announcer.announce("Saved", Politeness::Polite);
            }
            window.advance(step);
            assert!(window.woken());
            if let Some(update) = reader.after_frame(&mut window) {
                let root = root.get_or_insert_with(|| {
                    update.tree.as_ref().expect("the first update is full").root
                });
                assert_eq!(update.focus, *root);
                messages += update
                    .nodes
                    .iter()
                    .filter(|(_, node)| {
                        node.role() == accesskit::Role::Status && node.label() == Some("Saved")
                    })
                    .count();
            }
            if frame >= 1 {
                assert!(root.is_some(), "the initial tree was withheld");
                assert_eq!(messages, frame);
            }
        }
        assert!(!window.app().has_a11y_changes());
        let button = focused(&mut window);
        window.advance(step);
        let update = reader
            .after_frame(&mut window)
            .expect("focus still needs confirmation");
        assert_eq!(update.focus, button);
        assert!(update.nodes.is_empty());
        window.advance(step);
        assert!(reader.after_frame(&mut window).is_none());
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_moving_target_takes_focus_without_reusing_a_hidden_or_disabled_link() {
        use smudge_core::input::Key;
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::style::px;
        use smudge_text::{Span, rich_text};
        use std::rc::Rc;
        use std::time::Duration;

        for remove in [true, false] {
            let withdrawn = RwSignal::new(false);
            let read = withdrawn.clone();
            let width = RwSignal::new(20.0);
            let size = width.clone();
            let mut window = Harness::new(120.0, 40.0, 1.0, || {
                let link = rich_text(Rc::from([Span::link("First", || {})]));
                let link = if remove {
                    link.hidden(move || read.get())
                } else {
                    link.disabled(move || read.get())
                };
                panel()
                    .row()
                    .child(link)
                    .child(
                        panel()
                            .width(move || px(size.get()))
                            .height(px(20.0))
                            .role(Role::Button)
                            .focusable(),
                    )
                    .child(animation())
            });
            let step = Duration::from_millis(16);
            let mut reader = Reader::new(&mut window);
            window.advance(step);
            let root = reader.after_frame(&mut window).expect("initial tree").focus;
            window.press_key(Key::Tab);
            window.advance(step);
            let _ = reader.after_frame(&mut window);
            window.advance(step);
            let link = reader
                .after_frame(&mut window)
                .expect("confirmed link")
                .focus;
            assert!(reader.projection.link_target(link).is_some());
            window.press_key(Key::Tab);
            let button = focused(&mut window);
            withdrawn.set(true);
            for frame in 0..5 {
                reader.delivery.full = frame == 1;
                width.set(21.0 + frame as f32);
                window.advance(step);
                assert!(window.woken());
                let update = reader.after_frame(&mut window).expect("changing bounds");
                assert_eq!(reader.projection.link_target(link).is_none(), remove);
                assert_eq!(update.tree.is_some(), frame == 1);
                assert_eq!(update.focus, if frame < 2 { root } else { button });
            }
        }
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn recurring_channel_resizes_deliver_the_tree_announcements_and_focus() {
        use smudge_core::channel::{UiSender, channel};
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::semantics::{Announcer, Politeness};
        use smudge_core::style::px;
        use smudge_widgets::scroll;
        use std::cell::OnceCell;
        use std::rc::Rc;

        let sender = Rc::new(OnceCell::<UiSender<u32>>::new());
        let next = sender.clone();
        let announcer = Announcer::new();
        let mut window = Harness::new(40.0, 20.0, 1.0, || {
            let tall = RwSignal::new(false);
            let read = tall.clone();
            let tx = channel(move |remaining| {
                tall.update(|value| *value = !*value);
                if remaining > 1 {
                    next.get()
                        .expect("the channel is mounted")
                        .send(remaining - 1)
                        .expect("the view is alive");
                }
            });
            assert!(sender.set(tx).is_ok());
            panel()
                .row()
                .announcer(&announcer)
                .child(
                    panel()
                        .focusable()
                        .role(Role::Button)
                        .width(px(20.0))
                        .height(px(20.0)),
                )
                .child(
                    scroll(panel().height(px(40.0)))
                        .width(px(20.0))
                        .height(move || px(if read.get() { 15.0 } else { 10.0 })),
                )
        });
        sender
            .get()
            .expect("the channel is mounted")
            .send(10)
            .expect("the view is alive");
        let mut reader = Reader::new(&mut window);
        let mut root = None;
        let mut transitions = Vec::new();
        let mut button = None;
        let mut announcements = 0;
        for frame in 0..10 {
            if frame == 4 {
                press(&mut window);
                button = Some(focused(&mut window));
                announcer.announce("Saved", Politeness::Polite);
            }
            window.frame();
            assert!(window.woken());
            assert!(!window.app().is_animating() && !window.app().has_tick());
            if let Some(update) = reader.after_frame(&mut window) {
                if let Some(tree) = update.tree {
                    assert!(root.replace(tree.root).is_none());
                }
                if transitions.last() != Some(&update.focus) {
                    transitions.push(update.focus);
                }
                announcements += update
                    .nodes
                    .iter()
                    .filter(|(_, node)| {
                        node.role() == accesskit::Role::Status && node.label() == Some("Saved")
                    })
                    .count();
            }
            assert_eq!(reader.before_wait(&mut window), A11yWork::Idle);
            if frame >= 2 {
                assert!(
                    root.is_some(),
                    "the initial tree must arrive while resizes continue"
                );
            }
        }
        assert_eq!(announcements, 1);
        assert_eq!(
            transitions,
            [root.expect("window"), button.expect("pressed button")]
        );
        window.frame();
        assert!(!window.woken());
        assert!(reader.after_frame(&mut window).is_none());

        sender
            .get()
            .expect("the channel is mounted")
            .send(1)
            .expect("the view is alive");
        window.frame();
        assert!(window.woken());
        assert!(reader.after_frame(&mut window).is_none());
        window.frame();
        assert!(!window.woken());
        let update = reader
            .after_frame(&mut window)
            .expect("the isolated resize settled");
        assert_eq!(Some(update.focus), button);
        assert_eq!(window.settle(), 0);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn activation_during_a_paint_wake_sends_the_initial_tree_on_the_first_frame() {
        let mut window = Harness::new(20.0, 20.0, 1.0, withdrawing_button);
        window.settle();
        let mut reader = Reader::new(&mut window);
        press(&mut window);
        window.frame();
        assert!(window.woken());
        assert!(window.app().focused().is_some());
        let first = reader
            .after_frame(&mut window)
            .expect("a reader needs the initial tree");
        assert_eq!(
            first.focus,
            first.tree.expect("the first update is full").root
        );
        window.frame();
        assert!(window.app().focused().is_none());
        let next = reader
            .after_frame(&mut window)
            .expect("the button was withdrawn");
        assert_eq!(next.focus, first.focus);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_reader_replacing_another_during_delivery_gets_a_fresh_full_tree() {
        use crate::a11y_delivery::ReaderEvent as WindowEvent;
        use accesskit::{Action, ActionRequest, TreeId};
        use smudge_core::semantics::{Announcer, Politeness};
        use std::cell::Cell;
        use std::rc::Rc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let generation = AtomicUsize::new(0);
        let message = Announcer::new();
        let calls = Rc::new(Cell::new(0));
        let clicked = calls.clone();
        let mut window = Harness::new(20.0, 20.0, 1.0, || {
            panel()
                .announcer(&message)
                .focusable()
                .role(Role::Button)
                .on_press(move || clicked.set(clicked.get() + 1))
        });
        let (mut reader, initial) = activate(&mut window);
        press(&mut window);
        let button = focused(&mut window);
        let prepared = reader.publish(&mut window).expect("focus-only update");
        assert!(prepared.tree.is_none() && prepared.nodes.is_empty());
        message.announce("Old", Politeness::Polite);
        window.frame();
        generation.fetch_add(1, Ordering::AcqRel);
        let accepted = reader.delivery.accept(
            &generation,
            prepared,
            &mut reader.projection,
            window.app(),
            ((20, 20), 1.0),
            false,
        );
        assert_eq!(
            accepted
                .tree
                .expect("the replacement needs a full tree")
                .root,
            initial.focus
        );
        assert!(accepted.nodes.iter().any(|(id, _)| *id == button));
        assert!(
            accepted
                .nodes
                .iter()
                .all(|(_, node)| node.role() != accesskit::Role::Status)
        );
        assert_eq!(accepted.focus, button);

        let action = || {
            WindowEvent::ActionRequested(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: button,
                data: None,
            })
        };
        message.announce("New", Politeness::Polite);
        window.frame();
        for (reader_id, event) in [
            (0, WindowEvent::AccessibilityDeactivated),
            (0, action()),
            (1, WindowEvent::InitialTreeRequested),
            (1, action()),
        ] {
            reader.delivery.event(
                window.app(),
                &reader.projection,
                &generation,
                reader_id,
                event,
            );
        }
        assert_eq!(calls.get(), 1);
        let fresh = reader
            .after_frame(&mut window)
            .expect("the replacement's announcement");
        assert!(fresh.tree.is_none());
        assert!(
            fresh
                .nodes
                .iter()
                .any(|(_, node)| node.role() == accesskit::Role::Status
                    && node.label() == Some("New"))
        );
        assert!(reader.after_frame(&mut window).is_none());

        generation.fetch_add(1, Ordering::AcqRel);
        assert!(reader.delivery.event(
            window.app(),
            &reader.projection,
            &generation,
            2,
            WindowEvent::InitialTreeRequested
        ));
        let again = reader
            .publish(&mut window)
            .expect("each activation needs a full tree");
        assert!(again.tree.is_some());
        assert_eq!(again.focus, button);
    }

    #[cfg(feature = "a11y")]
    #[test]
    fn a_link_losing_its_indexed_stop_cannot_keep_fallback_focus() {
        use smudge_core::element::Element;
        use smudge_core::geometry::Rect;
        use smudge_core::input::Key;
        use smudge_core::paint::PaintOp;
        use smudge_core::reactive::{RwSignal, prelude::*};
        use smudge_core::semantics::{Semantics, TextRun};
        use smudge_core::style::px;
        use smudge_core::tree::Dirty;
        use smudge_core::widget::{PaintCx, Widget};
        use std::time::Duration;
        struct Link(bool);
        struct Change;
        impl Widget for Link {
            fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
            fn focus_stops(&self) -> usize {
                usize::from(self.0)
            }
            fn semantics(&self) -> Option<Semantics> {
                Some(Semantics {
                    links: std::iter::once(0..1).collect(),
                    text_runs: vec![TextRun {
                        start: 0,
                        text: "A".to_owned(),
                        character_lengths: vec![1],
                        word_starts: vec![0],
                        character_positions: vec![0.0],
                        character_widths: vec![8.0],
                        bounds: Rect::new(0.0, 0.0, 8.0, 10.0),
                        right_to_left: false,
                        continues_line: false,
                    }],
                    ..Semantics::new(Role::Label)
                })
            }
        }
        let enabled = RwSignal::new(true);
        let read = enabled.clone();
        let mut window = Harness::new(60.0, 20.0, 1.0, || {
            panel()
                .row()
                .child(
                    Element::new(Link(true))
                        .width(px(20.0))
                        .height(px(20.0))
                        .bind(
                            Change,
                            move || read.get(),
                            |link, enabled| {
                                link.0 = enabled;
                                Dirty::Paint
                            },
                        ),
                )
                .child(
                    panel()
                        .focusable()
                        .role(Role::Button)
                        .width(px(20.0))
                        .height(px(20.0)),
                )
                .child(animation())
        });
        let mut reader = Reader::new(&mut window);
        let step = Duration::from_millis(16);
        window.advance(step);
        let root = reader.after_frame(&mut window).expect("initial tree").focus;
        window.press_key(Key::Tab);
        window.advance(step);
        let _ = reader.after_frame(&mut window);
        window.advance(step);
        let link = reader.after_frame(&mut window).expect("link focus").focus;
        assert!(reader.projection.link_target(link).is_some());
        window.press_key(Key::Tab);
        let button = focused(&mut window);
        enabled.set(false);
        window.advance(step);
        let update = reader.after_frame(&mut window).expect("link update");
        assert!(reader.projection.link_target(link).is_some());
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| *id == link && !node.supports_action(accesskit::Action::Focus))
        );
        assert_eq!(update.focus, root);
        window.advance(step);
        assert_eq!(
            reader.after_frame(&mut window).expect("button focus").focus,
            button
        );
    }
}

#[cfg(not(target_os = "linux"))]
#[test]
fn an_event_loop_that_ends_itself_lost_its_connection() {
    use winit::error::EventLoopError;

    use crate::backend::winit::ended_by;

    let lost = ended_by(EventLoopError::ExitFailure(1));
    assert!(matches!(lost, PlatformError::Disconnected));
    let failed = ended_by(EventLoopError::RecreationAttempt);
    assert!(matches!(failed, PlatformError::Backend(_)));
}
