//! Tasks as an app sees them: turns, clocks, owners and cancellation.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::channel::channel;
use smudge_core::element::show;
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{Owner, RwSignal, prelude::*, provide_context, use_context};
use smudge_core::style::px;
use smudge_core::task::{TaskHandle, next_frame, sleep, spawn, spawn_blocking, yield_now};
use smudge_core::timer::VirtualClock;
use smudge_core::widget::panel;
use smudge_core::window::{Output, OutputId};
use smudge_test::Harness;
use smudge_test::allocations::{CountingAllocator, allocations};
use web_time::Instant;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const MS: Duration = Duration::from_millis(1);

type Log = Rc<RefCell<Vec<usize>>>;

/// An app on a clock of the test, which counts how often it asks for a turn.
fn app(setup: impl FnOnce()) -> (App, VirtualClock, Arc<AtomicUsize>) {
    let clock = VirtualClock::new(Instant::now());
    let config = AppConfig {
        viewport: Size::new(20.0, 20.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::with_clock(config, clock.clone().into(), panel);
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&asked);
    app.set_remote_waker(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    app.configure(|_| setup());
    (app, clock, asked)
}

/// Runs a turn with whatever is due, as an event loop would.
fn turn(app: &mut App) -> (u32, u32) {
    app.run_tasks();
    (app.stats().tasks_polled, app.stats().tasks_deferred)
}

#[test]
fn a_sleep_and_a_channel_resolve_on_the_clock_of_the_app() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        let start = smudge_core::timer::now();
        let arrived = Rc::new(Cell::new(0));
        let sender = channel({
            let arrived = Rc::clone(&arrived);
            move |value: u32| arrived.set(value)
        });
        spawn(async move {
            sleep(40 * MS).await;
            log.borrow_mut()
                .push((smudge_core::timer::now() - start, 0));
            sender.send(7).expect("the app lives");
            while arrived.get() == 0 {
                sleep(5 * MS).await;
            }
            log.borrow_mut()
                .push((smudge_core::timer::now() - start, arrived.get()));
        })
        .detach();
        panel()
    });
    harness.frame();
    harness.advance(39 * MS);
    assert!(seen.borrow().is_empty());
    harness.advance(MS);
    assert_eq!(*seen.borrow(), [(40 * MS, 0)]);
    harness.advance(5 * MS);
    assert_eq!(*seen.borrow(), [(40 * MS, 0), (45 * MS, 7)]);
    assert_eq!(harness.app().next_deadline(), None);
}

/// Counts its drops and never ends.
struct Guarded {
    drops: Rc<Cell<u32>>,
    waker: Arc<std::sync::Mutex<Option<Waker>>>,
}

impl Future for Guarded {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        *self.waker.lock().expect("no thread panicked") = Some(context.waker().clone());
        Poll::Pending
    }
}

impl Drop for Guarded {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

#[test]
fn a_task_ends_with_its_owner_and_a_late_wake_asks_for_nothing() {
    let (mut app, _clock, asked) = app(|| {});
    let drops = Rc::new(Cell::new(0));
    let waker = Arc::default();
    let mut owner = None;
    app.configure(|_| owner = Some(Owner::new()));
    let owner = owner.expect("the setup ran");
    let handle = owner.with(|| {
        spawn(Guarded {
            drops: Rc::clone(&drops),
            waker: Arc::clone(&waker),
        })
    });
    assert_eq!(turn(&mut app), (1, 0));
    let late = waker
        .lock()
        .expect("no thread panicked")
        .clone()
        .expect("it was polled");
    let before = asked.load(Ordering::SeqCst);
    assert!(!handle.is_finished());

    owner.cleanup();
    assert_eq!(drops.get(), 1);
    assert!(handle.is_finished());
    std::thread::spawn(move || late.wake())
        .join()
        .expect("a wake does not panic");
    assert_eq!(asked.load(Ordering::SeqCst), before);
    assert_eq!(app.next_task_step(), None);
    drop((handle, app));
    assert_eq!(drops.get(), 1);
}

#[test]
fn a_wake_after_the_end_leaves_the_task_in_the_same_place_alone() {
    let (mut app, _clock, _) = app(|| {});
    let (drops, waker) = (Rc::new(Cell::new(0)), Arc::default());
    let guarded = || Guarded {
        drops: Rc::clone(&drops),
        waker: Arc::clone(&waker),
    };
    let mut first = None;
    app.configure(|_| first = Some(spawn(guarded())));
    turn(&mut app);
    let late = waker
        .lock()
        .expect("no thread panicked")
        .take()
        .expect("it was polled");
    drop(first);
    let mut second = None;
    app.configure(|_| second = Some(spawn(guarded())));
    turn(&mut app);
    late.wake();
    assert_eq!(app.next_task_step(), None);
    assert_eq!(drops.get(), 1);
}

#[test]
fn a_dropped_handle_cancels_and_a_detached_one_does_not() {
    let (drops, waker) = (Rc::new(Cell::new(0)), Arc::default());
    let ran = Rc::new(Cell::new(0));
    let (mut app, clock, _) = app(|| {
        drop(spawn(Guarded {
            drops: Rc::clone(&drops),
            waker: Arc::clone(&waker),
        }));
        let ran = Rc::clone(&ran);
        spawn(async move {
            sleep(MS).await;
            ran.set(ran.get() + 1);
        })
        .detach();
    });
    assert_eq!(drops.get(), 1);
    turn(&mut app);
    clock.advance(MS);
    turn(&mut app);
    assert_eq!(ran.get(), 1);
}

#[test]
fn a_task_that_cancels_itself_drops_once_after_its_poll() {
    let drops = Rc::new(Cell::new(0));
    let (mut app, ..) = app(|| {
        let own = Rc::new(RefCell::new(None::<TaskHandle>));
        let handle = Rc::clone(&own);
        let guard = Guarded {
            drops: Rc::clone(&drops),
            waker: Arc::default(),
        };
        let counted = Rc::clone(&drops);
        let task = spawn(async move {
            drop(handle.take());
            assert_eq!(counted.get(), 0, "the future still runs");
            guard.await;
        });
        own.replace(Some(task));
    });
    assert_eq!(turn(&mut app), (1, 0));
    assert_eq!(drops.get(), 1);
    assert_eq!(app.next_task_step(), None);
}

/// Spawns a task that logs `name` and wakes itself, without end.
fn restless(name: usize, log: &Log) {
    let log = Rc::clone(log);
    spawn(async move {
        loop {
            log.borrow_mut().push(name);
            yield_now().await;
        }
    })
    .detach();
}

#[test]
fn tasks_that_wake_themselves_take_turns_and_wait_for_the_time_of_a_frame() {
    let log = Log::default();
    let (mut app, clock, asked) = app(|| {
        restless(1, &log);
        restless(2, &log);
    });
    let asked_at_first = asked.load(Ordering::SeqCst);
    assert_eq!(asked_at_first, 1, "two spawns ask for one turn");
    assert_eq!(app.next_task_step(), Some(clock.now()));
    for _ in 0..3 {
        assert_eq!(turn(&mut app), (2, 0));
    }
    assert_eq!(*log.borrow(), [1, 2, 1, 2, 1, 2]);
    assert_eq!(asked.load(Ordering::SeqCst), asked_at_first);
    let next = app.next_task_step().expect("both are ready");
    assert!(next >= clock.now() + 16 * MS && next <= clock.now() + 17 * MS);
}

#[test]
fn a_task_that_another_wakes_runs_in_the_next_turn_at_once() {
    let log = Log::default();
    let (mut app, clock, _) = app(|| {
        let waiting = Rc::new(RefCell::new(None::<Waker>));
        let (first, second) = (Rc::clone(&log), Rc::clone(&log));
        let wakes = Rc::clone(&waiting);
        spawn(async move {
            let mut polled = false;
            poll_fn(|context| {
                waiting.replace(Some(context.waker().clone()));
                match std::mem::replace(&mut polled, true) {
                    true => Poll::Ready(()),
                    false => Poll::Pending,
                }
            })
            .await;
            first.borrow_mut().push(1);
        })
        .detach();
        spawn(async move {
            wakes.take().expect("the first was polled").wake();
            second.borrow_mut().push(2);
        })
        .detach();
    });
    assert_eq!(turn(&mut app), (2, 0));
    assert_eq!(*log.borrow(), [2]);
    assert_eq!(app.next_task_step(), Some(clock.now()));
    assert_eq!(turn(&mut app), (1, 0));
    assert_eq!(*log.borrow(), [2, 1]);
}

#[test]
fn a_step_stops_at_its_limit_and_the_next_goes_on_before_what_was_woken_later() {
    let log = Log::default();
    let (mut app, clock, _) = app(|| {
        for name in 0..200 {
            let log = Rc::clone(&log);
            spawn(async move {
                log.borrow_mut().push(name);
                if name == 0 {
                    spawn(async move { log.borrow_mut().push(200) }).detach();
                }
            })
            .detach();
        }
    });
    assert_eq!(turn(&mut app), (64, 136));
    assert_eq!(app.next_task_step(), Some(clock.now()), "a turn is due");
    let late = Rc::clone(&log);
    app.configure(|_| spawn(async move { late.borrow_mut().push(201) }).detach());
    assert_eq!(turn(&mut app), (64, 74));
    assert_eq!(turn(&mut app), (64, 10));
    assert_eq!(turn(&mut app), (10, 0));
    assert_eq!(*log.borrow(), (0..=201).collect::<Vec<_>>());
    assert_eq!(app.next_task_step(), None);
}

#[test]
fn a_step_stops_after_a_quarter_of_a_frame() {
    let polls = Rc::new(Cell::new(0));
    let (mut app, clock, _) = app(|| {});
    let id = OutputId::unique();
    let mut output = Output::new(id);
    output.refresh_rate = Some(120.0);
    app.set_outputs(vec![output]);
    app.set_output(Some(id));
    let spawn_slow = |app: &mut App, cost: Duration| {
        app.configure(|_| {
            for _ in 0..8 {
                let (clock, polls) = (clock.clone(), Rc::clone(&polls));
                spawn(async move {
                    clock.advance(cost);
                    polls.set(polls.get() + 1);
                })
                .detach();
            }
        });
    };
    spawn_slow(&mut app, MS);
    assert_eq!(turn(&mut app), (3, 5), "a quarter of 8.3 ms");
    while app.next_task_step().is_some() {
        turn(&mut app);
    }
    spawn_slow(&mut app, 50 * MS);
    assert_eq!(turn(&mut app), (1, 7), "one is always polled");
}

#[test]
fn a_task_runs_under_the_owner_that_spawned_it() {
    let seen = Rc::new(Cell::new(0));
    let mounted = RwSignal::new(true);
    let (log, shows) = (Rc::clone(&seen), mounted.clone());
    let made = Rc::new(RefCell::new(None));
    let signal = Rc::clone(&made);
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        panel().child(show(
            move || shows.get(),
            move || {
                provide_context(5u32);
                let (log, signal) = (Rc::clone(&log), Rc::clone(&signal));
                spawn(async move {
                    yield_now().await;
                    log.set(use_context::<u32>().unwrap_or(0));
                    signal.replace(Some(RwSignal::new(1)));
                })
                .detach();
                panel()
            },
        ))
    });
    for _ in 0..3 {
        harness.frame();
    }
    assert_eq!(seen.get(), 5);
    let signal = made.take().expect("the task made a signal");
    assert!(signal.write_revision().is_some());
    mounted.set(false);
    harness.frame();
    assert!(signal.write_revision().is_none(), "it went with the owner");
}

#[test]
fn the_next_frame_is_asked_for_and_over_when_its_task_goes_on() {
    let width = RwSignal::new(10.0f32);
    let shown = width.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let mut harness = Harness::new(100.0, 20.0, 1.0, move || {
        let measured = RwSignal::new(0.0);
        let reported = measured.clone();
        spawn(async move {
            sleep(MS).await;
            width.set(30.0);
            next_frame().await;
            log.borrow_mut().push(measured.get());
            next_frame().await;
            log.borrow_mut().push(measured.get());
        })
        .detach();
        panel().child(
            panel()
                .width(move || px(shown.get()))
                .height(px(5.0))
                .on_layout(move |rect| reported.set(rect.width())),
        )
    });
    harness.settle();
    assert!(!harness.woken(), "the app sleeps");
    harness.advance(MS);
    assert!(seen.borrow().is_empty());
    assert!(harness.app().next_task_step().is_some(), "the frame ran");
    harness.app().run_tasks();
    assert_eq!(*seen.borrow(), [30.0]);
    assert!(harness.woken(), "the second wait asks for a frame");
    harness.settle();
    harness.app().run_tasks();
    assert_eq!(*seen.borrow(), [30.0, 30.0]);
    assert!(!harness.woken());
}

#[test]
fn wakes_from_many_threads_queue_a_task_once() {
    let waker = Arc::default();
    let (mut app, _clock, asked) = app(|| {
        spawn(Guarded {
            drops: Rc::default(),
            waker: Arc::clone(&waker),
        })
        .detach();
    });
    turn(&mut app);
    let waker = waker
        .lock()
        .expect("no thread panicked")
        .clone()
        .expect("it was polled");
    let before = asked.load(Ordering::SeqCst);
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let waker = waker.clone();
            std::thread::spawn(move || (0..100).for_each(|_| waker.wake_by_ref()))
        })
        .collect();
    for thread in threads {
        thread.join().expect("a wake does not panic");
    }
    assert_eq!(asked.load(Ordering::SeqCst), before + 1);
    assert_eq!(turn(&mut app), (1, 0));
    assert_eq!(app.next_task_step(), None);
}

#[test]
fn blocking_work_wakes_its_task_from_another_thread() {
    let woken = Arc::new(AtomicBool::new(false));
    let sum = Rc::new(Cell::new(0));
    let (mut app, ..) = app(|| {
        let sum = Rc::clone(&sum);
        spawn(async move { sum.set(spawn_blocking(|| (1..=10).sum::<u32>()).await) }).detach();
    });
    let flag = Arc::clone(&woken);
    app.set_remote_waker(move || flag.store(true, Ordering::SeqCst));
    turn(&mut app);
    let patience = Instant::now() + Duration::from_secs(20);
    while sum.get() == 0 {
        assert!(Instant::now() < patience, "the result never came");
        if woken.swap(false, Ordering::SeqCst) {
            turn(&mut app);
        }
        std::thread::sleep(MS);
    }
    assert_eq!(sum.get(), 55);
}

#[test]
fn a_panic_ends_its_task_and_leaves_the_others() {
    let log = Log::default();
    let (mut app, ..) = app(|| {
        spawn(async { panic!("the task fails") }).detach();
        let log = Rc::clone(&log);
        spawn(async move { log.borrow_mut().push(1) }).detach();
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.run_tasks()));
    assert!(result.is_err());
    assert!(app.next_task_step().is_some());
    assert_eq!(turn(&mut app), (1, 0));
    assert_eq!(*log.borrow(), [1]);
}

#[test]
fn turns_allocate_nothing_without_a_task_and_with_one_that_waits() {
    let (mut app, clock, _) = app(|| {});
    app.frame();
    let turns = |app: &mut App| {
        let before = allocations();
        for _ in 0..10 {
            clock.advance(MS);
            assert!(!app.run_tasks());
            assert_eq!(app.next_task_step(), None);
        }
        allocations() - before
    };
    assert_eq!(turns(&mut app), 0);
    app.configure(|_| spawn(sleep(Duration::from_secs(60))).detach());
    turn(&mut app);
    assert_eq!(turns(&mut app), 0);
}
