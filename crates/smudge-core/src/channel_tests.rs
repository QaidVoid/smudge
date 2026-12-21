//! Unit tests for channels.
//!
//! The tests cover the bookkeeping the public API cannot observe from the
//! outside: the misuse case with no application, and a receiver whose owner
//! is not the application's root.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use crate::app::{App, AppConfig, RepaintMode};
use crate::channel::{self, Closed};
use crate::geometry::{Color, Size};
use crate::reactive::{prelude::*, provide_context, signal_local};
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

/// Sets a flag when dropped, so a test can see that a handler is gone.
struct Canary(Rc<Cell<bool>>);

impl Drop for Canary {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[cfg(not(debug_assertions))]
#[test]
fn a_channel_with_no_app_delivers_nothing() {
    let sender = channel::channel(|_: u32| panic!("nothing delivers without an app"));
    let Closed { value } = sender.send(1).expect_err("the sender is closed");
    assert_eq!(value, 1);

    // An owner with no app above it is no app either.
    let owner = crate::reactive::Owner::new();
    let sender = owner.with(|| channel::channel(|_: u32| panic!("nothing delivers")));
    assert!(sender.send(2).is_err(), "the sender is closed");
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "no application owner is current")]
fn a_channel_with_no_app_asserts_in_debug_builds() {
    let _sender = channel::channel(|_: u32| {});
}

#[test]
fn cleaning_the_owner_up_closes_its_channel_and_drops_its_handler() {
    let (received, set_received) = signal_local(0u32);
    let dropped = Rc::new(Cell::new(false));
    let mut app = App::new(config(), panel);
    let holder = Rc::new(RefCell::new(None));
    let child = app.root().child();
    let canary = Canary(Rc::clone(&dropped));
    *holder.borrow_mut() = Some(child.with(|| {
        channel::channel(move |value: u32| {
            let _alive = &canary;
            set_received.set(value);
        })
    }));

    let sender = holder
        .borrow()
        .clone()
        .expect("the owner stored its sender");
    sender.send(1).unwrap();
    assert!(app.needs_frame(), "a queued value asks for a frame");
    app.frame();
    assert_eq!(received.get(), 1);
    assert!(!dropped.get(), "the handler lives while its channel does");

    child.cleanup();
    assert!(dropped.get(), "the handler died with its owner");
    assert!(!app.needs_frame(), "a closed channel asks for no frame");
    let Closed { value } = sender.send(2).expect_err("the channel closed");
    assert_eq!(value, 2, "the value comes back");
    app.frame();
    assert_eq!(received.get(), 1, "nothing more is delivered");
}

#[test]
fn the_handler_runs_inside_the_owner_that_created_the_channel() {
    let (received, set_received) = signal_local(0u32);
    let mut app = App::new(config(), panel);
    let child = app.root().child();
    let sender = child.with(|| {
        provide_context(2u32);
        channel::channel(move |value: u32| {
            let add = crate::reactive::use_context::<u32>().unwrap_or(0);
            set_received.set(value + add);
        })
    });

    sender.send(40).unwrap();
    app.frame();
    assert_eq!(
        received.get(),
        42,
        "the handler read the context of its own owner"
    );
}

#[test]
fn dropping_every_sender_frees_the_handler_once_its_values_are_delivered() {
    let (received, set_received) = signal_local(0u32);
    let dropped = Rc::new(Cell::new(false));
    let mut app = App::new(config(), panel);
    let child = app.root().child();
    let canary = Canary(Rc::clone(&dropped));
    let sender = child.with(|| {
        channel::channel(move |value: u32| {
            let _alive = &canary;
            set_received.set(value);
        })
    });
    let clone = sender.clone();
    drop(sender);
    clone.send(5).unwrap();
    drop(clone);
    assert!(!dropped.get(), "a value still waits for the handler");

    app.frame();
    assert_eq!(received.get(), 5, "the value sent before the drop arrives");
    assert!(
        dropped.get(),
        "with no sender left the handler is freed while its owner lives on"
    );
    assert!(!app.needs_frame());
}

#[test]
fn a_live_sender_keeps_the_handler() {
    let dropped = Rc::new(Cell::new(false));
    let mut app = App::new(config(), panel);
    let child = app.root().child();
    let canary = Canary(Rc::clone(&dropped));
    let sender = child.with(|| {
        channel::channel(move |_: u32| {
            let _alive = &canary;
        })
    });
    app.frame();
    app.frame();
    assert!(!dropped.get(), "an idle channel with a sender stays open");
    sender.send(1).unwrap();
}

#[test]
fn a_channel_opened_in_a_binding_rerun_belongs_to_the_binding_owner() {
    let (trigger, set_trigger) = signal_local(0u32);
    let (received, set_received) = signal_local(0u32);
    let holder: Rc<RefCell<Option<channel::UiSender<u32>>>> = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&holder);
    let mut app = App::new(config(), move || {
        let slot = Rc::clone(&slot);
        crate::reactive::RenderEffect::new(move || {
            if trigger.get() > 0 {
                let set_received = set_received.clone();
                slot.replace(Some(channel::channel(move |value: u32| {
                    set_received.set(value);
                })));
            }
        });
        panel()
    });
    app.frame();
    set_trigger.set(1);
    app.frame();

    let sender = holder.borrow().clone().expect("the rerun opened a channel");
    sender.send(8).unwrap();
    app.frame();
    assert_eq!(received.get(), 8);

    drop(app);
    assert!(
        sender.send(9).is_err(),
        "the channel closed with the owner the binding was created under"
    );
}

#[derive(Debug)]
enum ShutdownMessage {
    Work(CancelOnDrop),
    Cancel(usize),
    RejectWork,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DropResult {
    Busy(usize),
    Poisoned(usize),
    Closed(usize),
    Unexpected(usize),
}

#[derive(Debug)]
struct CancelOnDrop {
    sender: channel::UiSender<ShutdownMessage>,
    attempts: Arc<Mutex<Vec<DropResult>>>,
    id: usize,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        let closed = match self.sender.shared.queue.try_lock() {
            Err(TryLockError::WouldBlock) => DropResult::Busy(self.id),
            Err(TryLockError::Poisoned(_)) => DropResult::Poisoned(self.id),
            Ok(queue) => {
                drop(queue);
                match self.sender.send(ShutdownMessage::Cancel(self.id)) {
                    Err(Closed {
                        value: ShutdownMessage::Cancel(id),
                    }) if id == self.id => DropResult::Closed(id),
                    _ => DropResult::Unexpected(self.id),
                }
            }
        };
        self.attempts
            .lock()
            .expect("record a discarded value")
            .push(closed);
    }
}

fn queue_discarded_values(
    sender: &channel::UiSender<ShutdownMessage>,
) -> Arc<Mutex<Vec<DropResult>>> {
    let attempts = Arc::new(Mutex::new(Vec::new()));
    for id in [1, 2] {
        sender
            .send(ShutdownMessage::Work(CancelOnDrop {
                sender: sender.clone(),
                attempts: attempts.clone(),
                id,
            }))
            .unwrap();
    }
    attempts
}

fn assert_closed_without_waking(
    app: &App,
    sender: &channel::UiSender<ShutdownMessage>,
    attempts: &Mutex<Vec<DropResult>>,
    woken: &AtomicUsize,
    before: usize,
) {
    let mut outcomes = attempts.lock().unwrap().clone();
    outcomes.sort_unstable();
    assert_eq!(
        outcomes,
        [DropResult::Closed(1), DropResult::Closed(2)],
        "discard once each and reject reentrant sends without holding the lock"
    );
    for id in 3..6 {
        assert!(matches!(
            sender.send(ShutdownMessage::Cancel(id)),
            Err(Closed { value: ShutdownMessage::Cancel(returned) }) if returned == id
        ));
    }
    assert!(!sender.shared.queue.is_poisoned());
    assert_eq!(woken.load(Ordering::Relaxed), before);
    assert!(!app.needs_frame());
}

#[test]
fn owner_cleanup_discards_queued_values_before_their_cancellation_sends_return_closed() {
    let mut app = App::new(config(), panel);
    app.frame();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count_wakes = wakes.clone();
    app.set_remote_waker(move || {
        count_wakes.fetch_add(1, Ordering::Relaxed);
    });
    let child = app.root().child();
    let sender = child.with(|| {
        channel::channel(|value| match value {
            ShutdownMessage::Work(work) => panic!("discarded work {} was delivered", work.id),
            _ => panic!("the closed channel delivered a value"),
        })
    });
    let attempts = queue_discarded_values(&sender);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(app.needs_frame());
    child.cleanup();
    assert_closed_without_waking(&app, &sender, &attempts, &wakes, 1);
    app.frame();
}

#[test]
fn handler_unwinding_discards_queued_values_with_the_queue_unlocked() {
    let mut app = App::new(config(), panel);
    app.frame();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count_wakes = wakes.clone();
    app.set_remote_waker(move || {
        count_wakes.fetch_add(1, Ordering::Relaxed);
    });
    let child = app.root().child();
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let recorded = delivered.clone();
    let sender = child.with(|| {
        channel::channel(move |value| match value {
            ShutdownMessage::Cancel(id) => recorded.borrow_mut().push(id),
            ShutdownMessage::Work(work) => panic!("discarded work {} was delivered", work.id),
            ShutdownMessage::RejectWork => panic!("handler rejected work"),
        })
    });
    for id in [10, 11, 12] {
        sender.send(ShutdownMessage::Cancel(id)).unwrap();
    }
    app.frame();
    assert_eq!(&*delivered.borrow(), &[10, 11, 12]);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);

    sender.send(ShutdownMessage::RejectWork).unwrap();
    let attempts = queue_discarded_values(&sender);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.frame();
    }))
    .expect_err("the handler panic propagates");
    assert_eq!(
        unwound.downcast_ref::<&'static str>(),
        Some(&"handler rejected work")
    );
    assert_eq!(&*delivered.borrow(), &[10, 11, 12]);
    assert_closed_without_waking(&app, &sender, &attempts, &wakes, 2);
    child.cleanup();
    assert_eq!(
        attempts.lock().unwrap().len(),
        2,
        "cleanup never drops a value again"
    );
}

#[test]
fn only_live_receivers_keep_an_owner_cleanup() {
    let mut app = App::new(config(), panel);
    let owner = app.root().child();
    let data = owner.data();
    let delivered = Rc::new(Cell::new(0));
    let idle = owner.with(|| channel::channel(|_: ()| {}));
    let active = owner.with(|| {
        let count = delivered.clone();
        channel::channel(move |_: ()| {
            let next = count.clone();
            channel::channel(move |_: ()| next.set(next.get() + 1))
                .send(())
                .unwrap();
        })
    });
    let live = data.state.borrow().cleanups.len();
    for expected in 1..=8 {
        active.send(()).unwrap();
        app.frame();
        assert_eq!(delivered.get(), expected);
        assert_eq!(data.state.borrow().cleanups.len(), live);
    }
    active.send(()).unwrap();
    owner.cleanup();
    assert!(idle.send(()).is_err());
    assert!(active.send(()).is_err());
    assert!(!app.needs_frame());
}

#[test]
fn retiring_a_one_shot_keeps_the_cleanup_order_around_a_live_channel() {
    use crate::reactive::Owner;

    let mut app = App::new(config(), panel);
    let owner = app.root().child();
    let live = Rc::new(RefCell::new(None));
    let sent = Rc::new(RefCell::new(Vec::new()));
    let send_on_cleanup = |id| {
        let (live, sent) = (Rc::clone(&live), Rc::clone(&sent));
        Owner::on_cleanup(move || {
            let sender: channel::UiSender<()> = live.borrow().clone().unwrap();
            sent.borrow_mut().push((id, sender.send(()).is_ok()));
        });
    };
    owner.with(|| {
        channel::channel(|_: ()| {}).send(()).unwrap();
        send_on_cleanup("before");
        live.replace(Some(channel::channel(|_: ()| {})));
        send_on_cleanup("after");
    });
    app.frame();
    owner.cleanup();
    assert_eq!(*sent.borrow(), [("before", true), ("after", false)]);
}

#[test]
fn dropping_the_last_sender_of_an_empty_channel_asks_for_no_frame() {
    let mut app = App::new(config(), panel);
    app.frame();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&wakes);
    app.set_remote_waker(move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let sender = app.root().with(|| channel::channel(|_: ()| {}));
    let last = sender.clone();
    drop(sender);
    drop(last);
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    assert!(!app.needs_frame());
}
