//! Tests for the run entry points that need no window.

use std::time::Duration;

use web_time::Instant;
use winit::dpi::{PhysicalPosition, PhysicalSize};

use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::widget::panel;
use smudge_core::window::WindowState as Geometry;

#[cfg(all(
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
use super::{FIRST_FRAME_HOLD, HoldDecision, hold_decision};
use super::{
    WaitDecision, WindowOptions, frame_flow, next_frame_at, observe_size, restore_position,
    run_view, run_with, straight_rgba, wait_decision,
};
use crate::PlatformError;

/// Returns options with an opaque clear color, so a test only has to change
/// the field it checks.
fn options(clear_color: Color) -> WindowOptions {
    WindowOptions {
        size: Size {
            width: 100.0,
            height: 100.0,
        },
        clear_color: clear_color.into(),
        ..WindowOptions::default()
    }
}

#[cfg(all(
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
    super::apply_appearance(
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

    super::apply_appearance(&mut app, Appearance::default());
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
        winit::event_loop::ControlFlow::Wait,
        "a due frame waits for the redraw it asked for, not a passed deadline"
    );
    assert_eq!(
        frame_flow(wait_decision(None, now)),
        winit::event_loop::ControlFlow::Wait
    );
    assert_eq!(
        frame_flow(wait_decision(Some(next), now)),
        winit::event_loop::ControlFlow::WaitUntil(next),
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
        maximized,
        1.5,
        true,
    );
    assert_eq!(geometry.size, requested, "opened maximized");
    assert!(geometry.maximized);

    let pixels = PhysicalSize::new(900, 480);
    let geometry = observe_size(geometry, pixels, 1.5, false);
    let resized = Size {
        width: 600.0,
        height: 320.0,
    };
    assert_eq!(geometry.size, resized);
    assert!(!geometry.maximized);

    let geometry = observe_size(geometry, maximized, 1.5, true);
    assert_eq!(geometry.size, resized, "maximized after a resize");
    let geometry = observe_size(geometry, PhysicalSize::new(0, 0), 1.5, false);
    assert_eq!(geometry.size, resized, "minimized after a resize");
}

#[test]
fn startup_position_checks_the_current_monitors() {
    let left = (
        PhysicalPosition::new(-1600, 0),
        PhysicalSize::new(1600, 900),
        2.0,
    );
    let main = (
        PhysicalPosition::new(0, 0),
        PhysicalSize::new(1920, 1080),
        1.0,
    );
    let saved = Point {
        x: -700.0,
        y: 120.0,
    };
    assert_eq!(
        restore_position(saved, [left, main]),
        Some(PhysicalPosition::new(-1400, 240))
    );
    assert_eq!(
        restore_position(saved, [main]),
        None,
        "left monitor was removed"
    );
    assert_eq!(
        restore_position(
            Point {
                x: -300.0,
                y: 600.0
            },
            [left, main]
        ),
        None
    );
    assert_eq!(
        restore_position(
            Point {
                x: 1920.0,
                y: 100.0
            },
            [main]
        ),
        None
    );
    assert_eq!(
        restore_position(
            Point {
                x: f32::NAN,
                y: 120.0
            },
            [main]
        ),
        None
    );
}

#[test]
fn startup_position_ignores_ambiguous_logical_coordinates() {
    let main = (
        PhysicalPosition::new(0, 0),
        PhysicalSize::new(1920, 1080),
        1.0,
    );
    let right = (
        PhysicalPosition::new(1920, 0),
        PhysicalSize::new(1920, 1080),
        2.0,
    );
    let saved = Point {
        x: 1200.0,
        y: 120.0,
    };
    assert_eq!(restore_position(saved, [main, right]), None);
}

#[test]
fn scripted_feedback_pairs_attempts_and_ignores_the_bootstrap() {
    use std::cell::RefCell;
    use std::ops::ControlFlow;
    use std::rc::Rc;

    use smudge_core::app::{App, AppConfig, RepaintMode};

    use super::FrameScript;
    use crate::PresentStats;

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

fn frame_feedback_test_script() -> super::FrameScript {
    super::FrameScript {
        before: Box::new(|_, _| {}),
        after: Box::new(|_, _, _| std::ops::ControlFlow::Continue(())),
        next: 0,
        finished: false,
    }
}

#[test]
fn a_successful_script_present_keeps_the_existing_immediate_redraw_cadence() {
    use super::request_immediate_redraw;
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
    use super::script_redraw_allowed;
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

    use super::script_redraw_allowed;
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
    let mut script = super::FrameScript {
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
    use super::PresentedFrame;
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

    use super::{FrameScript, PresentedFrame, observe_frame_attempt};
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
