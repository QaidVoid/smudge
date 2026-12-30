//! Unit tests for timers.
//!
//! The tests run the app on a virtual clock and advance it by hand, so a
//! timer fires at exactly the moment the test chooses and nothing sleeps.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use web_time::Instant;

use crate::app::{App, AppConfig, RepaintMode};
use crate::geometry::{Color, Size};
use crate::reactive::{Owner, prelude::*, signal_local};
use crate::timer::{self, VirtualClock, every};
use crate::widget::panel;

/// The settings for a small app, shared by the tests.
fn config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 40.0,
            height: 20.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// An app on a virtual clock that starts at `start`, whose build closure
/// runs `schedule` before it returns the root panel.
fn timed(start: Instant, schedule: impl FnOnce()) -> (App, VirtualClock) {
    let clock = VirtualClock::new(start);
    let app = App::with_clock(config(), clock.clone().into(), || {
        schedule();
        panel()
    });
    (app, clock)
}

#[test]
fn after_fires_once_when_the_time_passes() {
    let start = Instant::now();
    let (fired, set_fired) = signal_local(0u32);
    let (mut app, clock) = timed(start, || {
        timer::after(Duration::from_secs(1), move || {
            set_fired.update(|count| *count += 1)
        });
    });

    clock.advance(Duration::from_secs(1) - Duration::from_nanos(1));
    app.frame();
    assert_eq!(fired.get(), 0, "the timer is not due yet");

    clock.advance(Duration::from_nanos(1));
    app.frame();
    assert_eq!(fired.get(), 1, "the timer fired when its time came");

    clock.advance(Duration::from_secs(10));
    app.frame();
    assert_eq!(fired.get(), 1, "a one-shot never fires again");
}

#[test]
fn every_fires_each_period_until_its_handle_drops() {
    let start = Instant::now();
    let (ticks, set_ticks) = signal_local(0u32);
    let handle = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (mut app, clock) = timed(start, {
        let handle = std::rc::Rc::clone(&handle);
        move || {
            *handle.borrow_mut() = Some(timer::every(Duration::from_millis(250), move || {
                set_ticks.update(|count| *count += 1)
            }));
        }
    });

    clock.advance(Duration::from_millis(250));
    app.frame();
    assert_eq!(ticks.get(), 1, "one period has passed");

    // Falling behind fires once per frame, not once per missed period.
    clock.advance(Duration::from_millis(5_000));
    app.frame();
    assert_eq!(ticks.get(), 2);

    handle.borrow_mut().take();
    clock.advance(Duration::from_millis(250));
    app.frame();
    assert_eq!(ticks.get(), 2, "dropping the handle canceled the timer");
}

#[test]
fn cleaning_the_owner_up_cancels_its_timers() {
    let start = Instant::now();
    let (ticks, set_ticks) = signal_local(0u32);
    let (mut app, clock) = timed(start, || {});

    let holder: Owner = app.root().child();
    let handle = holder.with(|| {
        timer::every(Duration::from_millis(100), move || {
            set_ticks.update(|count| *count += 1)
        })
    });

    clock.advance(Duration::from_millis(100));
    app.frame();
    assert_eq!(ticks.get(), 1);

    // The handle is still alive, but cleaning the owner up stops the timer
    // and takes it out of the deadline at once.
    holder.cleanup();
    assert_eq!(app.next_deadline(), None, "a dead timer wakes nothing");
    clock.advance(Duration::from_millis(100));
    app.frame();
    assert_eq!(ticks.get(), 1, "the timer died with its owner");
    drop(handle);
}

#[test]
fn a_detached_timer_releases_its_capture_when_the_app_drops() {
    let start = Instant::now();
    // The slot only ever holds a weak reference, so the closure's capture is
    // the one strong reference the test watches.
    let witness: Rc<RefCell<Option<std::rc::Weak<Cell<u32>>>>> = Rc::new(RefCell::new(None));
    let (mut app, clock) = timed(start, {
        let witness = Rc::clone(&witness);
        move || {
            *witness.borrow_mut() = None;
        }
    });

    app.configure(|_| {
        let capture = Rc::new(Cell::new(0u32));
        *witness.borrow_mut() = Some(Rc::downgrade(&capture));
        every(Duration::from_millis(100), move || {
            capture.set(capture.get() + 1);
        })
        .detach();
    });

    clock.advance(Duration::from_millis(100));
    app.frame();
    assert_eq!(
        witness.borrow().as_ref().unwrap().upgrade().unwrap().get(),
        1,
        "the detached timer fired"
    );

    // The app owns the root owner the timer belongs to, so dropping it
    // cleans the owner up and drops the book, and the timer entry and its
    // captures go with it. A handle that leaked its strong reference would
    // keep the capture alive here.
    drop(app);
    assert!(
        witness.borrow().as_ref().unwrap().upgrade().is_none(),
        "the app drop released the timer's capture"
    );
}

#[test]
fn now_reads_the_app_clock() {
    let start = Instant::now();
    let (seen, set_seen) = signal_local(None);
    let (mut app, clock) = timed(start, || {
        timer::after(Duration::from_secs(1), move || {
            set_seen.set(Some(timer::now()));
        });
    });

    clock.advance(Duration::from_secs(1));
    app.frame();
    assert_eq!(
        seen.get(),
        Some(start + Duration::from_secs(1)),
        "a callback reads the app's clock, not the system clock"
    );
    assert_eq!(app.now(), start + Duration::from_secs(1));
}

#[test]
fn next_deadline_reports_the_soonest_timer() {
    let start = Instant::now();
    let (mut app, clock) = timed(start, || {
        timer::after(Duration::from_secs(2), || {});
        timer::after(Duration::from_secs(1), || {});
    });

    assert_eq!(
        app.next_deadline(),
        Some(start + Duration::from_secs(1)),
        "the soonest timer is the deadline"
    );

    clock.advance(Duration::from_secs(1));
    app.frame();
    assert_eq!(
        app.next_deadline(),
        Some(start + Duration::from_secs(2)),
        "the fired one-shot is gone"
    );
    clock.advance(Duration::from_secs(1));
    app.frame();
    assert_eq!(app.next_deadline(), None, "no timers, no deadline");
}

#[test]
fn a_timer_with_no_app_is_inert() {
    // No owner on this thread: the closure is dropped and the handle is
    // inert, and neither the call nor the drop panics.
    let handle = timer::every(Duration::from_millis(1), || panic!("never runs"));
    drop(handle);
    timer::after(Duration::from_millis(1), || panic!("never runs"));
}

#[test]
fn due_timers_run_between_frames_and_wake_only_when_they_write() {
    let start = Instant::now();
    let (fired, set_fired) = signal_local(false);
    let (mut app, clock) = timed(start, move || {
        timer::after(Duration::from_millis(10), || {});
        timer::after(Duration::from_millis(20), move || set_fired.set(true));
    });
    let watched = fired.clone();
    let _watch = app
        .root()
        .with(|| crate::reactive::RenderEffect::new(move || watched.get()));
    let wakes = std::rc::Rc::new(Cell::new(0u32));
    app.set_wake_callback({
        let wakes = std::rc::Rc::clone(&wakes);
        move || wakes.set(wakes.get() + 1)
    });
    app.frame();

    clock.advance(Duration::from_millis(10));
    app.run_due_timers();
    assert_eq!(
        wakes.get(),
        0,
        "a timer that writes nothing asks for no frame"
    );
    assert_eq!(app.next_deadline(), Some(start + Duration::from_millis(20)));

    clock.advance(Duration::from_millis(10));
    app.run_due_timers();
    assert!(fired.get(), "the timer ran without a frame");
    assert_eq!(wakes.get(), 1, "its write asks for the frame that shows it");
}

#[test]
fn a_blink_rests_for_its_period_after_a_slow_frame() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let runs = Rc::new(Cell::new(0));
    let ran = Rc::clone(&runs);
    let (mut app, clock) = timed(start, move || {
        timer::every_after(ms(100), ms(100), move || ran.set(ran.get() + 1)).detach();
    });
    app.frame();
    app.run_due_timers();
    clock.advance(ms(100));
    app.run_due_timers();
    assert_eq!(runs.get(), 1);

    app.frame();
    clock.advance(ms(250));
    app.run_due_timers();
    assert_eq!(runs.get(), 1, "the slow frame took the whole period");
    assert_eq!(app.next_deadline(), Some(start + ms(450)));
    clock.advance(ms(100));
    app.run_due_timers();
    assert_eq!(runs.get(), 2);

    app.frame();
    clock.advance(ms(20));
    app.run_due_timers();
    assert_eq!(app.next_deadline(), Some(start + ms(550)), "a quick frame");
}

#[test]
fn an_effect_rerun_creates_its_timer_under_the_effect_owner() {
    let start = Instant::now();
    let (fired, set_fired) = signal_local(0u32);
    let (armed, set_armed) = signal_local(false);
    let (mut app, clock) = timed(start, || {});

    let holder: Owner = app.root().child();
    let _effect = holder.with(|| {
        crate::reactive::RenderEffect::new(move || {
            if armed.get() {
                let set_fired = set_fired.clone();
                timer::after(Duration::from_secs(1), move || {
                    set_fired.update(|count| *count += 1)
                });
            }
        })
    });

    set_armed.set(true);
    app.frame();
    clock.advance(Duration::from_secs(1));
    app.frame();
    assert_eq!(fired.get(), 1, "a rerun with no owner current made a timer");

    set_armed.set(false);
    set_armed.set(true);
    app.frame();
    holder.cleanup();
    assert_eq!(
        app.next_deadline(),
        None,
        "the timer belongs to the owner the effect was created under"
    );
}

#[test]
fn an_effect_rerun_reads_the_time_of_the_effect_owners_clock() {
    let start = Instant::now() + Duration::from_secs(10_000);
    let read = std::rc::Rc::new(std::cell::Cell::new(None));
    let (armed, set_armed) = signal_local(false);
    let (mut app, _clock) = timed(start, || {});

    let holder: Owner = app.root().child();
    let _effect = holder.with(|| {
        let read = std::rc::Rc::clone(&read);
        crate::reactive::RenderEffect::new(move || {
            if armed.get() {
                read.set(Some(timer::now()));
            }
        })
    });

    set_armed.set(true);
    app.frame();

    assert_eq!(
        read.get(),
        Some(start),
        "a rerun with no owner current reads the app's clock, not the system time"
    );
}

#[test]
fn a_timer_too_far_off_for_the_clock_never_fires() {
    let start = Instant::now();
    let (fired, set_fired) = signal_local(0u32);
    let (mut app, clock) = timed(start, || {
        timer::after(Duration::MAX, move || set_fired.update(|count| *count += 1));
    });
    app.frame();
    clock.advance(Duration::from_secs(60 * 60 * 24 * 365));
    app.frame();
    assert_eq!(fired.get(), 0);
}

#[test]
fn a_cancellable_one_shot_drops_its_deadline_and_never_repeats() {
    let (mut app, clock) = timed(Instant::now(), || {});
    let calls = Rc::new(Cell::new(0));
    let schedule = || {
        let calls = Rc::clone(&calls);
        app.root().with(|| {
            timer::after_cancellable(Duration::from_millis(20), move || {
                calls.set(calls.get() + 1)
            })
        })
    };
    let cancel = schedule();
    assert!(app.next_deadline().is_some());
    drop(cancel);
    assert_eq!(app.next_deadline(), None);
    let _fire = schedule();
    clock.advance(Duration::from_millis(19));
    app.frame();
    assert_eq!(calls.get(), 0);
    clock.advance(Duration::from_millis(1));
    app.frame();
    assert_eq!(calls.get(), 1);
    clock.advance(Duration::from_secs(1));
    app.frame();
    assert_eq!(calls.get(), 1);
    assert_eq!(app.next_deadline(), None);
}

#[test]
fn repeating_timer_stops_when_its_callback_releases_the_owner() {
    let (mut app, clock) = timed(Instant::now(), || {});
    let owner = app.root().child();
    let last = Rc::new(Cell::new(Some(owner.clone())));
    let cleaned = Rc::new(Cell::new(0));
    let runs = Rc::new(Cell::new(0));
    let period = Duration::from_millis(1);
    let _timer = owner.with(|| {
        let cleaned = Rc::clone(&cleaned);
        Owner::on_cleanup(move || cleaned.set(cleaned.get() + 1));
        let runs = Rc::clone(&runs);
        let last = Rc::clone(&last);
        every(period, move || {
            timer::after(period, || {});
            drop(last.take());
            runs.set(runs.get() + 1);
        })
    });
    clock.advance(period);
    app.run_due_timers();
    assert_eq!(cleaned.get(), 0);
    last.set(Some(owner));
    clock.advance(period);
    app.run_due_timers();
    assert_eq!(cleaned.get(), 1);
    assert_eq!(app.next_deadline(), None);
    clock.advance(period);
    app.run_due_timers();
    assert_eq!(runs.get(), 2);
}

#[test]
fn retiring_a_nested_timer_can_schedule_work_on_a_live_owner() {
    let (mut app, clock) = timed(Instant::now(), || {});
    let root = app.root().clone();
    let retired = Owner::root();
    let fired = Rc::new(Cell::new(false));
    retired.with(|| {
        let root = root.clone();
        let fired = Rc::clone(&fired);
        Owner::on_cleanup(move || {
            root.with(|| timer::after(Duration::ZERO, move || fired.set(true)));
        });
    });
    root.with(|| {
        let mut retired = Some(retired);
        timer::after(Duration::ZERO, move || {
            let owner = retired.take().unwrap();
            Owner::new().with(|| timer::after(Duration::ZERO, move || owner.cleanup()));
        });
    });
    clock.advance(Duration::from_millis(1));
    app.run_due_timers();
    assert!(!fired.get());
    app.run_due_timers();
    assert!(fired.get());
}

#[test]
fn unwinding_a_timer_restores_the_caller_before_releasing_the_callback() {
    let (mut app, _) = timed(Instant::now(), || {});
    let timer_owner = app.root().child();
    let caller = app.root().child();
    caller.with(|| crate::reactive::provide_context(42_u32));
    let observed = Rc::new(Cell::new(None));
    let capture = Owner::root();
    capture.with(|| {
        let observed = Rc::clone(&observed);
        Owner::on_cleanup(move || observed.set(crate::reactive::use_context::<u32>()));
    });
    timer_owner.with(|| {
        timer::after(Duration::ZERO, move || {
            let _ = &capture;
            panic!("timer interrupted");
        });
    });

    let result = caller
        .with(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.run_due_timers())));
    assert!(result.is_err());
    assert_eq!(observed.get(), Some(42));
}

#[test]
fn a_timer_dispatched_from_an_effect_registers_under_the_timer_owner() {
    let (mut caller, _) = timed(Instant::now(), || {});
    let (callee, _) = timed(Instant::now(), || {});
    caller.frame();
    let last = callee.root().child();
    let sender = Rc::new(RefCell::new(None));
    last.with(|| {
        let mut held = Some(last.clone());
        let sender = Rc::clone(&sender);
        timer::after(Duration::ZERO, move || {
            sender.replace(Some(crate::channel::channel(|_: u32| {})));
            drop(held.take());
        });
    });
    drop(last);
    let callee = RefCell::new(callee);
    caller.root().with(|| {
        crate::reactive::RenderEffect::new(move || callee.borrow_mut().run_due_timers());
    });
    assert_eq!(
        sender.borrow().as_ref().unwrap().send(7).unwrap_err().value,
        7
    );
    assert!(!caller.needs_frame());
}

#[test]
fn a_signal_read_only_in_a_timer_callback_reruns_the_effect_that_fired_it() {
    let (mut caller, _) = timed(Instant::now(), || {});
    let (callee, _) = timed(Instant::now(), || {});
    caller.frame();
    let (value, set_value) = signal_local(1);
    let seen = Rc::new(Cell::new(0));
    callee.root().with(|| {
        let seen = Rc::clone(&seen);
        timer::after(Duration::ZERO, move || seen.set(value.get()));
    });
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    let callee = RefCell::new(callee);
    caller.root().with(|| {
        crate::reactive::RenderEffect::new(move || {
            count.set(count.get() + 1);
            callee.borrow_mut().run_due_timers();
        });
    });
    assert_eq!((seen.get(), runs.get()), (1, 1));
    set_value.set(2);
    crate::reactive::flush();
    assert_eq!((seen.get(), runs.get()), (1, 2));
}
