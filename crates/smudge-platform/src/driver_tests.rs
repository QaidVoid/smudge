//! Tests for the run loop, driven by a window system in memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::animation::Spring;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::channel::channel;
use smudge_core::dropped_file::DroppedFile;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect, Point, Size};
use smudge_core::image::Image;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{WritingDirection, pct, px};
use smudge_core::theme::ColorValue;
use smudge_core::widget::panel;
use smudge_core::window::{self, Cursor, Haptic, OpenUrlError, WindowAttributes};
use smudge_core::{task, timer};
use smudge_text::{TextInputExt, TextSystem, text_input};

use super::{DEFAULT_PERIOD, Driver};
use crate::backend::fake::FakeLoop;
use crate::backend::{BackendEvent, PlatformEvent};
use crate::present::CpuFrames;
#[cfg(feature = "gpu")]
use crate::present::PresentStatsHandle;
use crate::{PlatformError, WindowOptions};

const MS: Duration = Duration::from_millis(1);

/// A counter whose bar grows by ten pixels with every press on it.
fn counter(count: RwSignal<u32>) -> impl IntoElement + 'static {
    let pressed = count.clone();
    panel().width(pct(100.0)).height(pct(100.0)).child(
        panel()
            .width(move || px(20.0 + 10.0 * count.get() as f32))
            .height(px(20.0))
            .background(Color::rgb(200, 30, 30))
            .cursor(Cursor::Pointer)
            .on_press(move || pressed.update(|count| *count += 1)),
    )
}

/// The events of a click on the bar of [`counter`].
fn click() -> BackendEvent {
    let position = Point { x: 5.0, y: 5.0 };
    let button = PointerButton::Primary;
    BackendEvent::Input(vec![
        InputEvent::pointer_moved(position),
        InputEvent::pointer_down(position, button),
        InputEvent::pointer_up(position, button),
    ])
}

/// Draws a new [`counter`] at `count` on a new surface like the one of
/// `driver`.
fn repainted(driver: &Driver, count: u32) -> Vec<u32> {
    let (width, height) = driver.app.surface_size();
    let config = AppConfig {
        viewport: super::logical_size((width, height), driver.panes[0].scale),
        scale: driver.panes[0].scale,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || counter(RwSignal::new(count)));
    let mut buffer = vec![0; width as usize * height as usize];
    CpuFrames::new(width, height, false).draw(&app.frame(), None, 0, &mut buffer);
    buffer
}

fn whole(width: u32, height: u32) -> Vec<PixelRect> {
    vec![PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }]
}

#[test]
fn an_app_keeps_its_state_from_one_surface_to_the_next() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let count = RwSignal::new(0);
    let shown = count.clone();
    let mut driver = system.start(move || counter(shown), |_| {});
    assert_eq!(system.settle(&mut driver), None);
    assert!(
        screen.presents.borrow().is_empty(),
        "there is no surface yet"
    );

    system.create(&mut driver, 120, 80, 1.0);
    assert_eq!(*screen.presents.borrow(), [whole(120, 80)]);
    system.send(&mut driver, click());
    assert_eq!(count.get(), 1);
    system.send(
        &mut driver,
        BackendEvent::Configured {
            size: (160, 90),
            scale: 1.0,
            maximized: false,
        },
    );
    assert_eq!(screen.presents.borrow().last(), Some(&whole(160, 90)));

    system.lose(&mut driver);
    let presents = screen.presents.borrow().len();
    system.send(&mut driver, BackendEvent::Redraw(None));
    system.send(&mut driver, click());
    assert_eq!(count.get(), 2, "the app still takes input");
    assert_eq!(system.settle(&mut driver), None, "the loop is idle");
    assert_eq!(screen.presents.borrow().len(), presents);

    system.create(&mut driver, 240, 160, 2.0);
    assert_eq!(screen.presents.borrow().len(), presents + 1);
    assert_eq!(screen.presents.borrow().last(), Some(&whole(240, 160)));
    let pixels = screen.pixels.borrow().clone();
    assert!(pixels == repainted(&driver, 2));
    let size = Size {
        width: 120.0,
        height: 80.0,
    };
    driver.app.configure(|_| assert_eq!(window::size(), size));
    assert_eq!(pixels[79], 0x00c8_1e1e, "the bar is 40 pixels wide at 2x");
    assert_eq!(pixels[80], 0x00ff_ffff);

    system.lose(&mut driver);
    system.send(&mut driver, BackendEvent::Closed);
    assert!(driver.closing());
    assert_eq!(screen.presents.borrow().len(), presents + 1);
    driver.finish().expect("a closed window is no error");
}

#[test]
fn a_surface_keeps_its_name_when_its_window_is_created_again() {
    let mut system = FakeLoop::new();
    let mut driver = system.start(panel, |_| {});
    let name = driver.app.root_surface();
    system.create(&mut driver, 120, 80, 1.0);
    system.lose(&mut driver);
    system.create(&mut driver, 160, 90, 2.0);
    assert_eq!(driver.app.root_surface(), name);
    assert_ne!(system.start(panel, |_| {}).app.root_surface(), name);
}

#[test]
fn an_unchanged_app_paints_all_of_its_next_surface() {
    let mut system = FakeLoop::new();
    let mut driver = system.start(|| counter(RwSignal::new(3)), |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    let before = system.screen.pixels.take();
    system.lose(&mut driver);
    system.create(&mut driver, 120, 80, 1.0);
    let screen = &system.screen;
    assert_eq!(*screen.presents.borrow(), [whole(120, 80), whole(120, 80)]);
    assert!(*screen.pixels.borrow() == before);
}

#[test]
fn an_animated_app_stands_still_without_a_surface_but_its_timers_run() {
    let mut system = FakeLoop::new();
    let (ticks, runs) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (ticked, ran) = (Rc::clone(&ticks), Rc::clone(&runs));
    let mut driver = system.start(
        move || {
            timer::after(20 * MS, move || ran.set(ran.get() + 1));
            panel()
        },
        move |app| app.set_tick(move |_| ticked.set(ticked.get() + 1)),
    );
    system.send(&mut driver, BackendEvent::Redraw(None));
    system.pass(&mut driver, 50 * MS);
    assert_eq!((ticks.get(), runs.get()), (0, 1));
}

#[test]
fn an_app_without_a_surface_runs_on_timers_deadlines_and_wakes() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let count = RwSignal::new(0);
    let heard = Rc::new(Cell::new(0));
    let (hand_over, sender) = mpsc::channel();
    let mut driver = system.start(
        {
            let (count, heard) = (count.clone(), Rc::clone(&heard));
            move || {
                let messages = channel(move |value: u32| heard.set(value));
                hand_over.send(messages).expect("the test waits for it");
                let timed = count.clone();
                timer::after(20 * MS, move || timed.update(|count| *count += 1));
                counter(count)
            }
        },
        |_| {},
    );
    let sender = sender.recv().expect("the app was built");

    for round in 0..2 {
        let late = count.clone();
        let at = system.clock.now() + 30 * MS;
        driver.add_deadline(at, Box::new(move |_| late.update(|count| *count += 10)));
        system.pass(&mut driver, 40 * MS);
        assert_eq!(count.get(), 11 + 10 * round);

        let sent = std::thread::spawn({
            let sender = sender.clone();
            move || sender.send(round + 1).is_ok()
        });
        assert_eq!(system.sleep(&mut driver, None), None, "the wake is over");
        assert!(sent.join().expect("the thread only sends"));
        let presents = screen.presents.borrow().len();
        assert_eq!(presents, round as usize, "nothing was presented");
        assert_eq!(heard.get(), round + 1);

        system.create(&mut driver, 300, 80, 1.0);
        assert!(*screen.pixels.borrow() == repainted(&driver, count.get()));
        system.lose(&mut driver);
    }
}

#[test]
fn a_timer_that_is_always_due_does_not_spin_without_a_surface() {
    let mut system = FakeLoop::new();
    let runs = Rc::new(Cell::new(0));
    let ran = Rc::clone(&runs);
    let mut driver = system.start(
        move || {
            let handle = timer::every(Duration::ZERO, move || ran.set(ran.get() + 1));
            Owner::on_cleanup(move || drop(handle));
            panel()
        },
        |_| {},
    );
    system.pass(&mut driver, 10 * DEFAULT_PERIOD);
    assert!((5..=20).contains(&runs.get()), "ran {} times", runs.get());
}

#[test]
fn a_caret_blinks_with_pauses_where_a_frame_takes_longer_than_a_blink() {
    let mut system = FakeLoop::new();
    let value = RwSignal::new(String::from("slow"));
    let mut driver = system.start(move || text_input(value).autofocus(), |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    system.frame_time = 600 * MS;
    let screen = Rc::clone(&system.screen);
    let before = screen.redraws.get();
    system.pass(&mut driver, 11_300 * MS);
    assert_eq!(screen.redraws.get() - before, 10);
}

#[test]
fn a_press_ends_when_its_surface_goes_away() {
    let mut system = FakeLoop::new();
    let count = RwSignal::new(0);
    let shown = count.clone();
    let mut driver = system.start(move || counter(shown), |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    let position = Point { x: 5.0, y: 5.0 };
    let button = PointerButton::Primary;
    let down = InputEvent::pointer_down(position, button);
    system.send(&mut driver, BackendEvent::Input(vec![down]));
    system.lose(&mut driver);
    system.create(&mut driver, 120, 80, 1.0);
    let up = InputEvent::pointer_up(position, button);
    system.send(&mut driver, BackendEvent::Input(vec![up]));
    assert_eq!(count.get(), 0);
    system.send(&mut driver, click());
    assert_eq!(count.get(), 1);
}

#[test]
fn the_next_surface_learns_the_cursor_again() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let mut driver = system.start(|| counter(RwSignal::new(0)), |_| {});
    let cursors = || {
        let requests = screen.requests.take();
        requests
            .iter()
            .filter(|text| text.contains("Pointer)"))
            .count()
    };
    system.create(&mut driver, 120, 80, 1.0);
    system.send(&mut driver, click());
    assert_eq!(cursors(), 1);
    system.lose(&mut driver);
    system.send(&mut driver, click());
    assert_eq!(cursors(), 0);
    system.create(&mut driver, 120, 80, 1.0);
    system.send(&mut driver, click());
    assert_eq!(cursors(), 1);
}

#[test]
fn each_surface_is_asked_once_to_keep_the_screen_on() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let wanted = RwSignal::new(true);
    let follows = wanted.clone();
    let mut driver = system.start(
        move || {
            let awake = Cell::new(None);
            RenderEffect::new(move || awake.set(follows.get().then(window::inhibit_idle)));
            panel()
        },
        |_| {},
    );
    let asked = || {
        let mut requests = screen.requests.take();
        requests.retain(|text| text.starts_with("InhibitIdle"));
        requests
    };
    system.create(&mut driver, 120, 80, 1.0);
    system.send(&mut driver, click());
    assert_eq!(asked(), ["InhibitIdle(true)"]);
    system.lose(&mut driver);
    assert_eq!(asked(), ["InhibitIdle(false)"], "nobody sees the app");
    system.create(&mut driver, 120, 80, 1.0);
    assert_eq!(asked(), ["InhibitIdle(true)"], "the app still asks");
    wanted.set(false);
    system.send(&mut driver, click());
    assert_eq!(asked(), ["InhibitIdle(false)"]);
}

#[test]
fn a_link_opens_only_while_the_app_is_in_sight() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let mut driver = system.start(panel, |_| {});
    let answers = Rc::new(RefCell::new(Vec::new()));
    let open = |driver: &mut Driver| {
        let answers = Rc::clone(&answers);
        driver.app.configure(|_| {
            window::open_url("https://example.com", move |opened| {
                answers.borrow_mut().push(opened);
            });
        });
    };
    open(&mut driver);
    system.settle(&mut driver);
    assert_eq!(answers.take(), [Err(OpenUrlError::Unavailable)]);
    system.create(&mut driver, 120, 80, 1.0);
    screen.requests.take();
    open(&mut driver);
    system.settle(&mut driver);
    assert_eq!(screen.requests.take(), ["OpenUrl(UrlRequest)"]);
    assert_eq!(answers.take(), [], "the window has yet to answer");
}

#[test]
fn a_finger_feels_only_what_happens_while_the_app_is_in_sight() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let mut driver = system.start(panel, |_| {});
    driver.app.configure(|_| window::haptic(Haptic::Tick));
    system.settle(&mut driver);
    system.create(&mut driver, 120, 80, 1.0);
    let felt = || {
        let mut requests = screen.requests.take();
        requests.retain(|text| text.starts_with("Haptic"));
        requests
    };
    assert_eq!(felt(), [""; 0], "it is not made up for later");
    driver.app.configure(|_| {
        window::haptic(Haptic::Tick);
        window::haptic(Haptic::Confirm);
    });
    system.settle(&mut driver);
    system.settle(&mut driver);
    assert_eq!(felt(), ["Haptic(Confirm)"]);
}

#[test]
fn a_link_that_the_window_declines_is_unavailable_and_so_is_the_next_one() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    screen.declines.set(true);
    let mut driver = system.start(panel, |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    let answers = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&answers);
    driver.app.configure(|_| {
        window::open_url("https://a.example", move |first| {
            window::open_url("https://b.example", move |second| {
                heard.borrow_mut().extend([first, second]);
            });
        });
    });
    screen.requests.take();
    system.settle(&mut driver);
    assert_eq!(answers.take(), [Err(OpenUrlError::Unavailable); 2]);
    assert_eq!(screen.requests.take(), ["OpenUrl(UrlRequest)"; 2]);
}

#[test]
fn a_lost_connection_ends_the_run_with_an_error_after_one_cleanup() {
    for shown in [true, false] {
        let mut system = FakeLoop::new();
        let cleanups = Rc::new(Cell::new(0));
        let cleaned = Rc::clone(&cleanups);
        let mut driver = system.start(
            move || {
                Owner::on_cleanup(move || cleaned.set(cleaned.get() + 1));
                panel()
            },
            |_| {},
        );
        system.create(&mut driver, 120, 80, 1.0);
        if !shown {
            system.lose(&mut driver);
        }
        system.screen.requests.take();
        let presents = system.screen.presents.borrow().len();
        driver.app.configure(|_| window::set_title("Pending"));
        driver.request_redraws();
        let lost = BackendEvent::ConnectionLost(PlatformError::Disconnected);
        system.send(&mut driver, lost);
        assert!(driver.closing());
        assert!(system.screen.requests.borrow().is_empty());
        assert_eq!(system.screen.presents.borrow().len(), presents);
        assert_eq!(cleanups.get(), 0);
        let ended = driver.finish();
        assert_eq!(cleanups.get(), 1);
        assert!(matches!(ended, Err(PlatformError::Disconnected)));
    }
}

/// Starts an app without a surface and returns the log its deadlines keep.
fn idle() -> (FakeLoop, Driver, Rc<RefCell<Vec<u32>>>) {
    let system = FakeLoop::new();
    let driver = system.start(panel, |_| {});
    (system, driver, Rc::default())
}

/// Adds a deadline `after` from now that logs `name`.
fn log_at(
    system: &FakeLoop,
    driver: &mut Driver,
    log: &Rc<RefCell<Vec<u32>>>,
    after: Duration,
    name: u32,
) -> super::DeadlineId {
    let log = Rc::clone(log);
    let at = system.clock.now() + after;
    driver.add_deadline(at, Box::new(move |_| log.borrow_mut().push(name)))
}

#[test]
fn a_deadline_runs_once_and_not_before_its_instant() {
    for surface in [false, true] {
        let (mut system, mut driver, log) = idle();
        if surface {
            system.create(&mut driver, 120, 80, 1.0);
        }
        let presents = system.screen.presents.borrow().len();
        log_at(&system, &mut driver, &log, 50 * MS, 1);
        let due = system.clock.now() + 50 * MS;
        assert_eq!(system.settle(&mut driver), Some(due));
        system.clock.advance(50 * MS - Duration::from_nanos(1));
        assert_eq!(system.settle(&mut driver), Some(due));
        assert!(log.borrow().is_empty());
        assert_eq!(system.sleep(&mut driver, Some(due)), None);
        assert_eq!(*log.borrow(), [1]);
        system.pass(&mut driver, 500 * MS);
        assert_eq!(*log.borrow(), [1]);
        assert_eq!(system.screen.presents.borrow().len(), presents);
    }
}

#[test]
fn a_cancelled_deadline_never_runs() {
    let (mut system, mut driver, log) = idle();
    let first = log_at(&system, &mut driver, &log, 10 * MS, 1);
    let second = log_at(&system, &mut driver, &log, 10 * MS, 2);
    driver.cancel_deadline(first);
    system.pass(&mut driver, 100 * MS);
    assert_eq!(*log.borrow(), [2]);
    driver.cancel_deadline(second);
    log_at(&system, &mut driver, &log, 10 * MS, 3);
    system.pass(&mut driver, 100 * MS);
    assert_eq!(*log.borrow(), [2, 3]);
}

#[test]
fn deadlines_due_together_run_in_the_order_of_their_instants() {
    let (mut system, mut driver, log) = idle();
    for (after, name) in [(30, 3), (10, 1), (20, 2), (30, 4)] {
        log_at(&system, &mut driver, &log, after * MS, name);
    }
    system.clock.advance(100 * MS);
    system.settle(&mut driver);
    assert_eq!(*log.borrow(), [1, 2, 3, 4]);
}

#[test]
fn a_deadline_that_changes_the_app_gets_a_frame() {
    let mut system = FakeLoop::new();
    let count = RwSignal::new(0);
    let shown = count.clone();
    let mut driver = system.start(move || counter(shown), |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    let at = system.clock.now() + 5 * MS;
    driver.add_deadline(at, Box::new(move |_| count.set(4)));
    system.pass(&mut driver, 10 * MS);
    assert_eq!(system.screen.presents.borrow().len(), 2);
    assert!(*system.screen.pixels.borrow() == repainted(&driver, 4));
}

#[test]
fn a_wake_from_another_thread_ends_a_sleep_without_an_end() {
    let (mut system, mut driver, _) = idle();
    assert_eq!(system.settle(&mut driver), None);
    let waker = system.waker.clone();
    let (asleep, sleeps) = mpsc::channel();
    system.asleep = Some(asleep);
    let thread = std::thread::spawn(move || {
        sleeps.recv().expect("the loop goes to sleep");
        waker.wake();
    });
    assert_eq!(system.sleep(&mut driver, None), None);
    assert_eq!(system.wakes, 1, "the wake ended the sleep");
    thread.join().expect("the thread only wakes");
}

#[test]
fn a_wake_before_the_sleep_ends_it_at_once() {
    let (mut system, mut driver, log) = idle();
    log_at(&system, &mut driver, &log, 50 * MS, 1);
    let until = system.settle(&mut driver);
    let asleep = system.clock.now();
    system.waker.wake();
    assert_eq!(system.sleep(&mut driver, until), until);
    assert_eq!(system.clock.now(), asleep, "no time passed");
    assert!(log.borrow().is_empty());
}

/// One thing that happens to a window.
#[derive(Clone, Copy, Debug)]
enum Step {
    Click,
    Set(u32),
    Create(u32, u32, bool),
    Resize(u32, u32, bool),
    Lose,
    Redraw,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => Just(Step::Click),
        3 => (0..12u32).prop_map(Step::Set),
        2 => (1..200u32, 1..90u32, any::<bool>()).prop_map(|(w, h, hi)| Step::Create(w, h, hi)),
        1 => (0..200u32, 0..90u32, any::<bool>()).prop_map(|(w, h, hi)| Step::Resize(w, h, hi)),
        2 => Just(Step::Lose),
        1 => Just(Step::Redraw),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_surface_that_comes_and_goes_shows_what_a_full_repaint_shows(
        steps in prop::collection::vec(step(), 1..24),
    ) {
        let scale = |high: bool| if high { 2.0 } else { 1.0 };
        let mut system = FakeLoop::new();
        let count = RwSignal::new(0);
        let shown = count.clone();
        let mut driver = system.start(move || counter(shown), |_| {});
        let (mut open, mut empty) = (false, false);
        for step in steps {
            let presents = system.screen.presents.borrow().len();
            match step {
                Step::Click => system.send(&mut driver, click()),
                Step::Set(value) => {
                    count.set(value);
                    system.settle(&mut driver);
                }
                Step::Create(width, height, high) if !open => {
                    system.create(&mut driver, width, height, scale(high));
                    (open, empty) = (true, false);
                    let presents = system.screen.presents.borrow();
                    prop_assert_eq!(presents.last(), Some(&whole(width, height)));
                }
                Step::Resize(width, height, high) if open => {
                    empty = width == 0 || height == 0;
                    system.send(&mut driver, BackendEvent::Configured {
                        size: (width, height),
                        scale: scale(high),
                        maximized: false,
                    });
                }
                Step::Lose if open => {
                    system.lose(&mut driver);
                    open = false;
                }
                Step::Redraw => system.send(&mut driver, BackendEvent::Redraw(None)),
                Step::Create(..) | Step::Resize(..) | Step::Lose => {}
            }
            if !open {
                prop_assert_eq!(system.screen.presents.borrow().len(), presents);
            } else if !empty {
                let pixels = system.screen.pixels.borrow().clone();
                prop_assert!(pixels == repainted(&driver, count.get()));
            }
        }
    }
}

/// Starts the app `build` makes, without a surface.
fn started<E: IntoElement + 'static>(build: impl FnOnce() -> E + 'static) -> (FakeLoop, Driver) {
    let system = FakeLoop::new();
    let driver = system.start(build, |_| {});
    (system, driver)
}

#[test]
fn a_surface_starts_with_the_focus_the_window_has_after_the_setup() {
    for setup_takes_focus in [true, false] {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut system = FakeLoop::new();
        let screen = Rc::clone(&system.screen);
        screen.focused.set(!setup_takes_focus);
        let mut driver = system.start(
            {
                let heard = Rc::clone(&heard);
                move || {
                    RenderEffect::new(move || heard.borrow_mut().push(window::focused()));
                    panel()
                }
            },
            move |_| screen.focused.set(setup_takes_focus),
        );
        system.create(&mut driver, 120, 80, 1.0);
        assert_eq!(heard.borrow().last(), Some(&setup_takes_focus));
        system.lose(&mut driver);
        system.screen.focused.set(true);
        system.create(&mut driver, 120, 80, 1.0);
        assert_eq!(heard.borrow().last(), Some(&true));
    }
}

#[test]
fn a_new_scale_reaches_the_app_as_one_change_before_its_commands() {
    let states = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&states);
    let (mut system, mut driver) = started(move || {
        RenderEffect::new(move || {
            let state = (window::position(), window::scale(), window::maximized());
            heard.borrow_mut().push(state);
        });
        panel().on_press(window::toggle_maximize)
    });
    system.create(&mut driver, 120, 80, 1.0);
    driver.app.configure(|_| window::toggle_maximize());
    states.take();
    system.screen.requests.take();
    let position = Some(Point { x: 7.0, y: 9.0 });
    system.send(
        &mut driver,
        BackendEvent::Rescaled {
            size: (240, 160),
            scale: 2.0,
            maximized: true,
            position,
        },
    );
    assert_eq!(
        *system.screen.requests.borrow(),
        ["Command(ToggleMaximize)"]
    );
    assert!(
        !driver.panes[0].geometry.maximized,
        "the command came after the change"
    );
    assert_eq!(driver.panes[0].geometry.position, position);
    assert_eq!(states.borrow().len(), 1, "{:?}", states.borrow());
}

#[test]
fn a_window_can_be_minimized_and_asked_for_its_menu() {
    let (mut system, mut driver) = started(panel);
    system.create(&mut driver, 120, 80, 1.0);
    system.screen.requests.take();
    driver.app.configure(|app| {
        app.set_capabilities([window::Capability::Minimize, window::Capability::WindowMenu]);
        window::minimize();
        window::show_menu();
    });
    driver.settle(driver.root());
    assert_eq!(
        *system.screen.requests.borrow(),
        [
            "Command(Minimize)",
            "Command(ShowMenu(Point { x: 0.0, y: 0.0 }))",
        ]
    );
}

#[test]
fn a_window_that_may_no_longer_be_resized_tells_the_app() {
    let (mut system, mut driver) = started(panel);
    system.create(&mut driver, 120, 80, 1.0);
    system.screen.requests.take();
    driver.app.configure(|_| {
        assert!(window::resizable());
        window::set_resizable(false);
        window::set_size(Size::new(60.0, 40.0));
    });
    driver.settle(driver.root());
    driver.app.configure(|_| assert!(!window::resizable()));
    assert_eq!(
        *system.screen.requests.borrow(),
        [
            "Command(SetResizable(false))",
            "Command(SetSize(Size { width: 60.0, height: 40.0 }))",
        ]
    );
}

#[cfg(all(
    unix,
    not(any(target_os = "android", target_os = "ios", target_os = "macos"))
))]
#[test]
fn the_first_build_knows_the_languages_of_the_environment() {
    if std::env::var_os("SMUDGE_TEST_LANGUAGES").is_none() {
        let name = "driver::tests::the_first_build_knows_the_languages_of_the_environment";
        let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", name])
            .env("SMUDGE_TEST_LANGUAGES", "1")
            .env("LC_ALL", "ar_EG.UTF-8")
            .env_remove("LANGUAGE")
            .output()
            .expect("the test runs again");
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let mut system = FakeLoop::new();
    let built = Rc::new(RefCell::new(None));
    let noted = Rc::clone(&built);
    let options = WindowOptions::default().languages(["en", "ar"]);
    let mut driver = system.start_with(
        options,
        move || {
            noted.replace(Some((window::locale().languages, window::language())));
            panel()
        },
        |_| {},
    );
    system.create(&mut driver, 120, 80, 1.0);
    let (person, shown) = built.take().expect("the view was built");
    assert_eq!(person, ["ar-EG"]);
    assert_eq!(shown.as_deref(), Some("ar"));
}

#[test]
fn the_first_build_reads_the_language_and_the_direction_that_the_options_lead_to() {
    let mut system = FakeLoop::new();
    let built = Rc::new(RefCell::new(None));
    let noted = Rc::clone(&built);
    let options = WindowOptions::default().languages(["ar"]);
    let mut driver = system.start_with(
        options,
        move || {
            noted.replace(Some((window::language(), window::writing_direction())));
            panel()
        },
        |_| {},
    );
    system.create(&mut driver, 120, 80, 1.0);
    let arabic = (Some(String::from("ar")), WritingDirection::RightToLeft);
    assert_eq!(built.take(), Some(arabic));
}

#[test]
fn a_window_reads_the_title_it_opens_with() {
    let mut system = FakeLoop::new();
    let title = Rc::new(RefCell::new(String::new()));
    let seen = Rc::clone(&title);
    let options = WindowOptions::from(WindowAttributes::new().title("Colors"));
    let mut driver = system.start_with(
        options,
        move || {
            RenderEffect::new(move || *seen.borrow_mut() = window::title());
            panel()
        },
        |_| {},
    );
    system.create(&mut driver, 120, 80, 1.0);
    assert_eq!(*title.borrow(), "Colors");
}

#[test]
fn a_title_the_build_sets_replaces_the_one_the_window_opens_with() {
    let mut system = FakeLoop::new();
    let options = WindowOptions::from(WindowAttributes::new().title("Notes"));
    let opened = Rc::new(RefCell::new(String::new()));
    let seen = Rc::clone(&opened);
    let build = move || {
        *seen.borrow_mut() = window::title();
        window::set_title("Draft");
        panel()
    };
    let mut driver = system.start_with(options, build, |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    driver
        .app
        .configure(|_| assert_eq!(window::title(), "Draft"));
    assert_eq!(*opened.borrow(), "Notes");
    let requests = system.screen.requests.take();
    assert!(requests.contains(&String::from("Title(\"Draft\")")));
}

#[test]
fn an_event_the_driver_never_sees_still_runs_the_commands_before_it() {
    let (mut system, mut driver) = started(panel);
    system.create(&mut driver, 120, 80, 1.0);
    driver.app.configure(|_| window::close());
    driver.settle(driver.root());
    assert!(driver.closing());
}

#[test]
fn a_close_command_ends_the_run_with_or_without_a_surface() {
    for surface in [true, false] {
        let (mut system, mut driver) = started(|| {
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .on_press(window::close)
        });
        system.create(&mut driver, 120, 80, 1.0);
        if !surface {
            system.lose(&mut driver);
        }
        system.send(&mut driver, click());
        assert!(driver.closing());
        driver.finish().expect("a close is no error");
    }
}

#[test]
fn work_that_ends_without_a_surface_can_close_the_app() {
    let (hand_over, sender) = mpsc::channel();
    let (mut system, mut driver) = started(move || {
        let messages = channel(|()| window::close());
        hand_over.send(messages).expect("the test waits for it");
        panel()
    });
    let sender = sender.recv().expect("the app was built");
    let sent = std::thread::spawn(move || sender.send(()).is_ok());
    system.sleep(&mut driver, None);
    assert!(driver.closing());
    assert!(sent.join().expect("the thread only sends"));
}

#[test]
fn a_message_that_missed_its_last_frame_is_delivered_without_a_surface() {
    let (hand_over, sender) = mpsc::channel();
    let heard = Rc::new(Cell::new(false));
    let hears = Rc::clone(&heard);
    let (mut system, mut driver) = started(move || {
        let messages = channel(move |()| hears.set(true));
        hand_over.send(messages).expect("the test waits for it");
        panel()
    });
    system.create(&mut driver, 120, 80, 1.0);
    let sender = sender.recv().expect("the app was built");
    sender.send(()).expect("the app is alive");
    driver.service(PlatformEvent::Wake);
    assert!(!heard.get());
    system.lose(&mut driver);
    assert!(heard.get());
}

#[test]
fn a_message_from_another_thread_shows_in_a_frame() {
    let (hand_over, sender) = mpsc::channel();
    let count = RwSignal::new(0);
    let shown = count.clone();
    let (mut system, mut driver) = started(move || {
        let set = shown.clone();
        let messages = channel(move |value: u32| set.set(value));
        hand_over.send(messages).expect("the test waits for it");
        counter(shown)
    });
    system.create(&mut driver, 120, 80, 1.0);
    let sender = sender.recv().expect("the app was built");
    let sent = std::thread::spawn(move || sender.send(5).is_ok());
    system.sleep(&mut driver, None);
    assert!(sent.join().expect("the thread only sends"));
    assert_eq!(system.screen.presents.borrow().len(), 2);
    assert!(*system.screen.pixels.borrow() == repainted(&driver, 5));
}

#[test]
fn a_deadline_can_close_the_app() {
    let (mut system, mut driver) = started(panel);
    let at = system.clock.now() + 5 * MS;
    driver.add_deadline(at, Box::new(|app| app.configure(|_| window::close())));
    system.pass(&mut driver, 10 * MS);
    assert!(driver.closing());
}

#[test]
fn an_empty_first_surface_lays_the_app_out_when_it_gets_its_size() {
    let count = RwSignal::new(1);
    let shown = count.clone();
    let (mut system, mut driver) = started(move || counter(shown));
    system.create(&mut driver, 0, 0, 1.0);
    assert_eq!(driver.app.surface_size(), (0, 0));
    assert!(system.screen.presents.borrow().is_empty());
    system.send(
        &mut driver,
        BackendEvent::Configured {
            size: (120, 80),
            scale: 1.0,
            maximized: false,
        },
    );
    assert_eq!(*system.screen.presents.borrow(), [whole(120, 80)]);
    assert!(*system.screen.pixels.borrow() == repainted(&driver, 1));
}

#[test]
fn every_surface_shows_the_latest_title_and_icon() {
    let (mut system, mut driver) = started(panel);
    let screen = Rc::clone(&system.screen);
    let titles = || {
        let requests = screen.requests.take();
        let named = |text: &String| text.starts_with("Title") || text.starts_with("Icon");
        requests.into_iter().filter(named).collect::<Vec<_>>()
    };
    system.create(&mut driver, 120, 80, 1.0);
    titles();
    driver.app.configure(|_| {
        window::set_title("One");
        window::set_icon(Image::from_straight_rgba(1, 1, vec![255; 4]).ok());
    });
    system.settle(&mut driver);
    let first = titles();
    assert_eq!(first.len(), 2);
    assert!(first.contains(&String::from("Title(\"One\")")));

    system.lose(&mut driver);
    system.create(&mut driver, 120, 80, 1.0);
    let mut again = titles();
    again.sort();
    let mut sorted = first.clone();
    sorted.sort();
    assert_eq!(again, sorted);

    system.lose(&mut driver);
    driver.app.configure(|_| {
        window::set_title("Two");
        window::set_icon(None);
    });
    system.settle(&mut driver);
    assert!(titles().is_empty());
    system.create(&mut driver, 120, 80, 1.0);
    assert_eq!(titles(), ["Title(\"Two\")", "Icon(None)"]);
}

#[test]
fn the_pointer_and_dragged_files_leave_with_the_surface() {
    for pointer in [Pointer::MOUSE, Pointer::pen(PointerId(9))] {
        let dragged = Rc::new(Cell::new(false));
        let drags = Rc::clone(&dragged);
        let build = move || {
            let drags = Rc::clone(&drags);
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .background(Color::rgb(30, 30, 200))
                .hover(|style| style.background(Color::rgb(200, 30, 30)))
                .on_file_hover(move |files| drags.set(files.is_some()))
        };
        let (mut system, mut driver) = started(build);
        system.create(&mut driver, 40, 30, 1.0);
        let position = Point { x: 5.0, y: 5.0 };
        let files = vec![DroppedFile::from_path("notes.txt")];
        system.send(
            &mut driver,
            BackendEvent::Input(vec![
                InputEvent::PointerMoved { position, pointer },
                InputEvent::PointerMoved {
                    position,
                    pointer: Pointer::touch(PointerId(1)),
                },
                InputEvent::FileHovered { files, position },
            ]),
        );
        assert!(dragged.get());
        assert_eq!(system.screen.pixels.borrow()[0], 0x00c8_1e1e);
        system.lose(&mut driver);
        assert!(!dragged.get());
        system.create(&mut driver, 40, 30, 1.0);
        assert_eq!(system.screen.pixels.borrow()[0], 0x001e_1ec8);
    }
}

#[test]
fn the_next_surface_learns_the_input_method_state_again() {
    TextSystem::bundled_only().install();
    let (mut system, mut driver) = started(|| {
        text_input(RwSignal::new(String::new()))
            .password(true)
            .width(px(100.0))
            .height(px(30.0))
    });
    let screen = Rc::clone(&system.screen);
    let asked = || {
        let requests = screen.requests.take();
        let ime = |text: &String| text.starts_with("Ime");
        requests.into_iter().filter(ime).collect::<Vec<_>>()
    };
    system.create(&mut driver, 120, 80, 1.0);
    system.send(&mut driver, click());
    let first = asked();
    for part in ["ImePurpose(Password)", "ImeAllowed(true)", "ImeArea("] {
        assert!(first.iter().any(|text| text.starts_with(part)), "{first:?}");
    }
    assert!(!driver.panes[0].drops_composition());

    system.lose(&mut driver);
    assert!(
        driver.panes[0].drops_composition(),
        "no input method is attached"
    );
    system.send(&mut driver, click());
    assert!(asked().is_empty());
    system.create(&mut driver, 120, 80, 1.0);
    let again = asked();
    for part in ["ImePurpose(Password)", "ImeAllowed(true)", "ImeArea("] {
        assert!(again.iter().any(|text| text.starts_with(part)), "{again:?}");
    }
}

#[test]
fn a_surface_nothing_can_present_to_ends_the_run_with_the_error() {
    let (mut system, mut driver) = started(panel);
    system.create(&mut driver, 120, 80, 1.0);
    system.lose(&mut driver);
    let presents = system.screen.presents.borrow().len();
    system.screen.refuses.set(true);
    system.create(&mut driver, 120, 80, 1.0);
    assert!(driver.closing());
    assert_eq!(system.screen.presents.borrow().len(), presents);
    assert!(matches!(driver.finish(), Err(PlatformError::Backend(_))));
}

#[test]
fn a_spring_follows_the_clock_while_there_is_no_surface() {
    let count = RwSignal::new(false);
    let on = count.clone();
    let (mut system, mut driver) = started(move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(move || {
                ColorValue::from(match on.get() {
                    true => Color::rgb(200, 30, 30),
                    false => Color::rgb(30, 30, 200),
                })
            })
            .transition(Spring::SNAPPY)
    });
    system.create(&mut driver, 40, 30, 1.0);
    count.set(true);
    system.settle(&mut driver);
    assert_ne!(system.screen.pixels.borrow()[0], 0x00c8_1e1e);
    system.lose(&mut driver);
    let presents = system.screen.presents.borrow().len();
    system.pass(&mut driver, Duration::from_secs(5));
    assert_eq!(system.screen.presents.borrow().len(), presents);
    system.create(&mut driver, 40, 30, 1.0);
    assert_eq!(system.screen.pixels.borrow()[0], 0x00c8_1e1e);
}

#[cfg(feature = "gpu")]
#[test]
fn the_stats_name_no_adapter_once_the_cpu_presents() {
    let mut system = FakeLoop::new();
    let stats = PresentStatsHandle::new();
    stats.set_adapter(Some(crate::AdapterSummary {
        name: String::from("old"),
        backend: "vulkan",
        device_type: "discrete-gpu",
    }));
    let mut driver = system.start_with(
        crate::WindowOptions {
            stats: Some(stats.clone()),
            ..crate::WindowOptions::default()
        },
        panel,
        |_| {},
    );
    system.create(&mut driver, 120, 80, 1.0);
    assert!(stats.adapter().is_none());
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
fn a_held_first_frame_waits_for_the_report_or_the_end_of_the_hold() {
    use crate::color_scheme::Appearance;

    for reported in [true, false] {
        let (mut system, mut driver) = started(panel);
        let screen = Rc::clone(&system.screen);
        let shows = || {
            let requests = screen.requests.borrow();
            requests.iter().filter(|text| *text == "Show").count()
        };
        system.hold = Some(100 * MS);
        system.create(&mut driver, 120, 80, 1.0);
        system.pass(&mut driver, 99 * MS);
        assert_eq!((shows(), screen.presents.borrow().len()), (0, 0));
        if reported {
            let report = PlatformEvent::AppearanceChanged(Appearance::default());
            system.waker.post(report);
            system.settle(&mut driver);
        } else {
            system.pass(&mut driver, MS);
        }
        assert_eq!((shows(), screen.presents.borrow().len()), (1, 1));
        system.pass(&mut driver, 200 * MS);
        assert_eq!((shows(), screen.presents.borrow().len()), (1, 1));

        system.lose(&mut driver);
        system.create(&mut driver, 120, 80, 1.0);
        system.lose(&mut driver);
        system.pass(&mut driver, 200 * MS);
        assert_eq!((shows(), screen.presents.borrow().len()), (1, 1));
    }
}

#[test]
#[cfg(feature = "_devtools")]
fn the_first_focus_wakes_the_window_and_not_the_app() {
    let system = FakeLoop::new();
    system.screen.focused.set(false);
    let woken = Rc::new(Cell::new(0));
    let wakes = Rc::clone(&woken);
    let build = || panel().width(move || px(if window::focused() { 20.0 } else { 10.0 }));
    let driver = system.start_open(WindowOptions::default(), (120, 80), build, move |app| {
        app.set_wake_callback(move || wakes.set(wakes.get() + 1));
    });
    assert!(driver.is_ok());
    assert_eq!(woken.get(), 0);
}

/// Appends its name to a log when it is dropped.
struct Logged(&'static str, Rc<RefCell<Vec<&'static str>>>);

impl Drop for Logged {
    fn drop(&mut self) {
        self.1.borrow_mut().push(self.0);
    }
}

#[test]
fn a_window_that_cannot_present_goes_after_the_app() {
    let system = FakeLoop::new();
    system.screen.refuses.set(true);
    let log = Rc::new(RefCell::new(Vec::new()));
    let hook = Logged("hook", Rc::clone(&log));
    let options = WindowOptions {
        on_frame: Some(Rc::new(move |_, _| {
            let _ = &hook;
        })),
        ..WindowOptions::default()
    };
    let state = Logged("app", Rc::clone(&log));
    let build = move || {
        Owner::on_cleanup(move || drop(state));
        panel()
    };
    let result = system.start_open(options, (120, 80), build, |_| {});
    assert!(result.is_err());
    assert_eq!(*log.borrow(), ["app", "hook"]);
}

#[test]
#[cfg(feature = "_devtools")]
fn a_presenter_that_reads_no_areas_gets_them_only_while_the_devtools_show() {
    use smudge_core::input::{Key, KeyEvent, Modifiers};

    let mut system = FakeLoop::new();
    let count = RwSignal::new(0);
    let shown = count.clone();
    system.screen.whole.set(true);
    let mut driver = system.start(move || counter(shown), |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    system.settle(&mut driver);
    let screen = Rc::clone(&system.screen);
    let last = || screen.presents.borrow().last().cloned();
    screen.presents.borrow_mut().clear();
    count.set(1);
    system.settle(&mut driver);
    assert_eq!(last(), Some(whole(120, 80)));
    let command = Modifiers {
        shift: true,
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        alt: false,
    };
    let toggle = InputEvent::Key(KeyEvent {
        key: Key::Character(String::from("d")),
        pressed: true,
        repeat: false,
        modifiers: command,
        text: None,
    });
    system.send(&mut driver, BackendEvent::Input(vec![toggle]));
    system.settle(&mut driver);
    screen.presents.borrow_mut().clear();
    count.set(2);
    system.settle(&mut driver);
    let presents = screen.presents.borrow();
    let mut changed = presents.iter().filter(|damage| !damage.is_empty());
    let areas = changed.next().expect("the bar has grown");
    assert_ne!(*areas, whole(120, 80));
}

/// Spawns a task that counts its polls and wakes itself, without end.
fn restless(polls: &Rc<Cell<u32>>) {
    let polls = Rc::clone(polls);
    task::spawn(async move {
        loop {
            polls.set(polls.get() + 1);
            task::yield_now().await;
        }
    })
    .detach();
}

#[test]
fn a_task_opens_a_window_for_an_app_that_has_none() {
    let mut system = FakeLoop::new();
    let screen = Rc::clone(&system.screen);
    let opened = Rc::new(RefCell::new(None));
    let handle = Rc::clone(&opened);
    let mut driver = system.start(panel, move |_| {
        task::spawn(async move {
            task::sleep(100 * MS).await;
            let attributes = WindowAttributes::new().size(Size::new(40.0, 30.0));
            handle.replace(Some(window::open(attributes, panel)));
        })
        .detach();
    });
    system.pass(&mut driver, 99 * MS);
    assert!(opened.borrow().is_none());
    system.pass(&mut driver, MS);
    let window = opened.take().expect("the task went on");
    let shown = system.screen_of(window.id());
    assert_eq!(shown.presents.borrow().len(), 1);
    assert!(screen.presents.borrow().is_empty(), "the first has none");
    assert_eq!(system.settle(&mut driver), None, "the loop sleeps");
}

#[test]
fn a_task_goes_on_while_the_window_is_hidden() {
    let ended = Rc::new(Cell::new(false));
    let end = Rc::clone(&ended);
    let (mut system, mut driver) = started(move || {
        task::spawn(async move {
            task::sleep(50 * MS).await;
            let ran = task::spawn_blocking(|| 1).await;
            end.set(ran == 1);
        })
        .detach();
        panel()
    });
    system.lose(&mut driver);
    let presents = system.screen.presents.borrow().len();
    system.pass(&mut driver, 50 * MS);
    if !ended.get() {
        system.sleep(&mut driver, None);
    }
    assert!(ended.get());
    assert_eq!(system.screen.presents.borrow().len(), presents);
}

#[test]
fn a_task_that_waits_keeps_nothing_awake_and_a_wake_draws_nothing() {
    let waker = std::sync::Arc::new(std::sync::Mutex::new(None::<std::task::Waker>));
    let polls = Rc::new(Cell::new(0));
    let (kept, polled) = (std::sync::Arc::clone(&waker), Rc::clone(&polls));
    let (mut system, mut driver) = started(move || {
        task::spawn(std::future::poll_fn(move |context| {
            polled.set(polled.get() + 1);
            *kept.lock().expect("no thread panicked") = Some(context.waker().clone());
            std::task::Poll::Pending
        }))
        .detach();
        panel()
    });
    assert_eq!(system.settle(&mut driver), None);
    let (presents, redraws) = (
        system.screen.presents.borrow().len(),
        system.screen.redraws.get(),
    );
    let before = polls.get();
    std::thread::spawn(move || {
        waker
            .lock()
            .expect("no thread panicked")
            .take()
            .map(std::task::Waker::wake)
    })
    .join()
    .expect("a wake does not panic");
    assert_eq!(system.sleep(&mut driver, None), None);
    assert_eq!(polls.get(), before + 1);
    assert_eq!(system.screen.presents.borrow().len(), presents);
    assert_eq!(system.screen.redraws.get(), redraws);
}

#[test]
fn a_task_that_wakes_itself_costs_a_turn_per_frame_with_any_number_of_windows() {
    for windows in 0..=2 {
        let mut system = FakeLoop::new();
        let polls = [Rc::new(Cell::new(0)), Rc::new(Cell::new(0))];
        let shown = RwSignal::new(0u32);
        let (first, second) = (Rc::clone(&polls[0]), Rc::clone(&polls[1]));
        let view = shown.clone();
        let mut driver = system.start(
            move || counter(view),
            move |_| {
                restless(&first);
                restless(&second);
            },
        );
        if windows > 0 {
            system.create(&mut driver, 120, 80, 1.0);
        }
        if windows > 1 {
            let view = shown.clone();
            driver.app.configure(|_| {
                window::open(WindowAttributes::new(), move || counter(view));
            });
        }
        system.settle(&mut driver);
        let before = polls[0].get();
        shown.set(1);
        system.settle(&mut driver);
        assert_eq!(
            polls[0].get(),
            before + 1,
            "one turn with {windows} windows"
        );
        assert_eq!(polls[1].get(), polls[0].get());
        assert_eq!(driver.app.stats().tasks_polled, 2);
        system.pass(&mut driver, 10 * DEFAULT_PERIOD);
        let ran = polls[0].get() - before;
        assert!((5..=20).contains(&ran), "ran {ran} times");
    }
}

#[test]
fn a_task_can_wait_for_one_frame_after_the_other() {
    let frames = Rc::new(Cell::new(0));
    let ran = Rc::clone(&frames);
    let mut system = FakeLoop::new();
    let mut driver = system.start(panel, move |_| {
        task::spawn(async move {
            for _ in 0..3 {
                task::next_frame().await;
                ran.set(ran.get() + 1);
            }
        })
        .detach();
    });
    system.pass(&mut driver, 100 * MS);
    assert_eq!(frames.get(), 0, "no window, no frame");
    assert_eq!(system.settle(&mut driver), None, "the loop sleeps");
    system.create(&mut driver, 120, 80, 1.0);
    for _ in 0..3 {
        system.settle(&mut driver);
    }
    assert_eq!(frames.get(), 3);
    assert_eq!(system.settle(&mut driver), None);
}
