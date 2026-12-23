//! Calls between the app and its own Java code.
//!
//! [`bridge`] names a Java class that implements `dev.smudge.SmudgeHandler`.
//! [`Bridge::call`] calls it with the activity at hand and brings the answer
//! back to the scope that asked. The handler sends events to that scope with
//! its `SmudgeSender`, and data that a thread of the app wants to
//! [`Receiver`]s. A handler can also make views of Android's own, which
//! [`hosted_view`] shows between the elements of the app.
//!
//! # Threads
//!
//! Every method of a handler runs on Android's UI thread, which is also the
//! thread of the app. A handler that works for long there stops the whole app.
//! It can answer, send events and publish from any thread.
//!
//! A call runs after the event that made it is handled, and its reply comes
//! after the call is over. Replies and events arrive in the order they were
//! sent, over all handlers. What goes to a receiver takes another way and never
//! wakes the user interface.
//!
//! # Lifetimes
//!
//! - There is one handler for each class. [`bridge`] with the same class twice
//!   returns two names of the same handler.
//! - A handler lives until the app ends. Dropping the last [`Bridge`] of a class
//!   ends nothing, so its calls are still answered and its topics still arrive.
//! - When the activity goes while a call runs, the call is [`Reply::Cancelled`],
//!   unless the handler answered before. What it answers later is ignored. The
//!   handler gets the next activity with another `onCreate`.
//! - When two windows show the app in turn, the handler follows the one that
//!   shows it. For the handler, and for a call that runs, that is the same as a
//!   new activity.
//! - When the app ends, its receivers end first and then its scopes. The calls
//!   that they make while they are cleaned up still reach the handlers, before
//!   `onDestroy`.
//! - A [`Bridge`] belongs to the run of the app that made it. Android can open
//!   the app again in the same process, and then a bridge that was kept from the
//!   last run fails each call, hears no event, and returns receivers that have
//!   ended. While no app runs, it drops the calls.
//!
//! # Mistakes
//!
//! A class that is missing or no handler, and an exception in a handler, make
//! the call [`Reply::Failed`] with the names of the class and the method. A
//! handler that lets go of its `SmudgeReply` without an answer fails the call as
//! well, once Java has collected that object. Android's log says each reason
//! once, under the tag `smudge`. No message ever goes there.
//!
//! # Examples
//!
//! ```no_run
//! use smudge_android::bridge::{Reply, bridge};
//! use smudge_core::element::IntoElement;
//! use smudge_core::reactive::{RwSignal, prelude::*};
//! use smudge_core::widget::panel;
//!
//! fn torch(on: RwSignal<bool>) -> impl IntoElement {
//!     panel().on_press(move || {
//!         let on = on.clone();
//!         bridge("com.example.Torch").call("turn", &[1], move |reply| {
//!             on.set(matches!(reply, Reply::Ok(_)));
//!         });
//!     })
//! }
//! ```

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

use smudge_core::reactive::{Owner, WeakOwner};

pub use hosted::{HostedSlot, HostedView, hosted_view};
pub use receiver::Receiver;
pub(crate) use receiver::publish;

mod hosted;
mod receiver;

/// Hold the handler of the class that the text names.
const HANDLER: i32 = 1;
/// Call the method that the text names, and answer through `replied`.
const CALL: i32 = 2;
/// Fail a call for the reason in the text, which names the class and the method.
const REFUSED: i32 = 3;
/// Let every handler go, because the app has ended.
const CLOSE: i32 = 4;
/// Know the view that the text names, which has the number of the call. The
/// handler makes it when it shows first.
const VIEW: i32 = 5;
/// Let the view go that has the number of the call.
const END_VIEW: i32 = 6;
/// Java says how high the view with the number of the call is at a width in
/// pixels, which takes the place of the handler's number.
const MEASURE: i32 = 7;

/// The longest message in bytes, in either direction.
const LARGEST: usize = 1048576;

thread_local! {
    static BRIDGES: Rc<Bridges> = Rc::default();
}

/// Names the handler of the Java class `class`, and creates it if this is the
/// first use of the class.
///
/// `class` is the full name, such as `com.example.Torch`. The class and its
/// constructor without arguments are public. Nothing goes wrong here when there
/// is no such class. Each call to it fails instead, with a text that says why.
///
/// # Panics
///
/// Debug builds panic on a thread that is not the one of the app, and while no
/// app runs, because nothing would ever make the calls. Release builds return a
/// bridge there that drops each call, hears no event and returns receivers that
/// have ended.
pub fn bridge(class: &str) -> Bridge {
    let bridges = BRIDGES.with(Rc::clone);
    let runs = bridges.run.get() != Run::Over;
    debug_assert!(runs, "bridge() ran where no app runs");
    let known = bridges.handlers.borrow().get(class).copied();
    let handler = match known {
        Some(handler) => handler,
        None if runs => bridges.hold(class),
        None => 0,
    };
    Bridge {
        handler,
        class: Rc::from(class),
        bridges,
    }
}

/// One Java handler, as [`bridge`] names it.
#[derive(Clone)]
pub struct Bridge {
    /// The number of the handler, which no other run of the app gives again, or
    /// zero for none.
    handler: i32,
    class: Rc<str>,
    bridges: Rc<Bridges>,
}

impl Bridge {
    /// Calls `onCall` of the handler with a copy of `message`, and `on_reply`
    /// once with what became of it.
    ///
    /// The handler runs after the event that the app handles now. `on_reply`
    /// runs later in the scope that made the call, and goes away with that
    /// scope. The handler is called even then, so a scope can still tell it to
    /// stop while the scope itself is cleaned up.
    ///
    /// A message of more than 1 MiB is not sent, and the call is
    /// [`Reply::Failed`]. So is a call through a bridge from an earlier run of
    /// the app. While no app runs, this drops `on_reply` and does nothing.
    pub fn call(&self, method: &str, message: &[u8], on_reply: impl FnOnce(Reply) + 'static) {
        let bridges = &self.bridges;
        if bridges.run.get() == Run::Over {
            return;
        }
        let number = bridges.next();
        if let Some((owner, _)) = Owner::app_scope() {
            let call = Call {
                number,
                owner: owner.downgrade(),
                done: Box::new(on_reply),
            };
            bridges.calls.borrow_mut().push(call);
        }
        let refused = if !self.is_held() {
            "was called through a bridge from an app that has ended"
        } else if message.len() > LARGEST {
            "got a message of more than 1 MiB"
        } else {
            return bridges.ask(CALL, self.handler, number, method, message);
        };
        let class = &self.class;
        let text = format!("{class}, asked for {method}, {refused}");
        bridges.ask(REFUSED, self.handler, number, &text, &[]);
    }

    /// Whether the handler is one of the app that runs now.
    fn is_held(&self) -> bool {
        let handlers = self.bridges.handlers.borrow();
        handlers.values().any(|handler| *handler == self.handler)
    }

    /// Calls `on_event` with each event that the handler sends from now on, in
    /// the scope that is current now and until that scope is gone.
    ///
    /// Every handler of events that is registered for the class gets each event.
    /// An event that comes while there is none is lost. A bridge from an earlier
    /// run of the app hears nothing.
    ///
    /// # Panics
    ///
    /// Debug builds panic outside an application, because no scope could ever
    /// end `on_event`. Release builds drop it.
    pub fn on_event(&self, on_event: impl Fn(&[u8]) + 'static) {
        let Some((owner, _)) = Owner::app_scope() else {
            debug_assert!(false, "on_event() ran where no application is current");
            return;
        };
        if self.is_held() {
            self.bridges.listeners.borrow_mut().push(Listener {
                handler: self.handler,
                owner: owner.downgrade(),
                run: Rc::new(on_event),
            });
        }
    }

    /// Returns a receiver for what the handler publishes under `topic` from now
    /// on.
    ///
    /// It holds `capacity` messages that nobody has received, at least one. A
    /// message that comes when it is full replaces the oldest one, because the
    /// newest picture of a camera matters more than one that is late already.
    /// [`Receiver::dropped`] shows the gap.
    ///
    /// A topic has one receiver. A new one ends the one before it, and what
    /// comes meanwhile reaches one of the two. The receiver has ended already
    /// when no app runs, when the app ends, and when the bridge is from an
    /// earlier run of the app.
    pub fn receiver(&self, topic: &str, capacity: usize) -> Receiver {
        if self.bridges.run.get() == Run::Open && self.is_held() {
            Receiver::open(self.handler, topic, capacity)
        } else {
            Receiver::over()
        }
    }
}

impl fmt::Debug for Bridge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Bridge")
    }
}

/// What became of a [`Bridge::call`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reply {
    /// The handler answered with these bytes.
    Ok(Vec<u8>),
    /// The handler said that it failed, or it could not be called. The text
    /// says why. It is meant for the author of the app, and not for the person
    /// who uses it, unless the handler wrote it for them.
    Failed(String),
    /// There was no activity to call the handler with, or it went away before
    /// the handler answered.
    ///
    /// Do not call again from here. Until an activity comes, that call is
    /// cancelled as well, and the two keep the phone busy. Call again when
    /// [`activity`](smudge_core::window::activity) says that the app is active,
    /// for example in an effect that reads it.
    Cancelled,
}

/// A call that has no answer yet.
struct Call {
    number: i32,
    /// The scope that asked.
    owner: WeakOwner,
    done: Box<dyn FnOnce(Reply)>,
}

impl Call {
    fn answer(self, reply: Reply) {
        let Call { owner, done, .. } = self;
        owner.with(|| done(reply));
    }
}

/// Who hears the events of a handler.
struct Listener {
    handler: i32,
    owner: WeakOwner,
    run: Rc<Hear>,
}

type Hear = dyn Fn(&[u8]);

/// Whether an app runs on this thread.
#[derive(Clone, Copy, Default, PartialEq)]
enum Run {
    /// None does.
    #[default]
    Over,
    Open,
    /// It is being cleaned up. It can still make calls, and receives nothing.
    Ending,
}

/// The handlers of the app that runs on this thread, and what the app and Java
/// owe each other.
#[derive(Default)]
pub(crate) struct Bridges {
    run: Cell<Run>,
    /// Asks Java for a call, unless one runs.
    wake: RefCell<Option<Box<dyn Fn()>>>,
    /// The number of each class.
    handlers: RefCell<BTreeMap<String, i32>>,
    /// The last number of a call.
    last: Cell<i32>,
    calls: RefCell<Vec<Call>>,
    listeners: RefCell<Vec<Listener>>,
    views: RefCell<Vec<hosted::Held>>,
    /// What Java shall do. Each is a record of four integers, which are what to
    /// do, the number of the handler, the number of the call or zero and the
    /// length of the text, and then the text and the message.
    waiting: RefCell<VecDeque<Vec<u8>>>,
    /// The record that Java reads.
    taken: RefCell<Vec<u8>>,
}

impl Bridges {
    /// Returns the bridges of this thread, whose wishes the caller carries out.
    /// `wake` asks Java for a call, unless one runs.
    pub(crate) fn host(wake: impl Fn() + 'static) -> Rc<Bridges> {
        let bridges = BRIDGES.with(Rc::clone);
        bridges.wake.replace(Some(Box::new(wake)));
        bridges
    }

    /// Starts to take calls, because an app starts.
    pub(crate) fn open(&self) {
        self.run.set(Run::Open);
    }

    /// Asks Java to hold a handler of `class`, and returns its number.
    fn hold(&self, class: &str) -> i32 {
        static LAST: AtomicI32 = AtomicI32::new(0);
        let handler = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        let mut handlers = self.handlers.borrow_mut();
        handlers.insert(String::from(class), handler);
        self.ask(HANDLER, handler, 0, class, &[]);
        handler
    }

    fn next(&self) -> i32 {
        self.last.set(self.last.get().wrapping_add(1).max(1));
        self.last.get()
    }

    fn ask(&self, kind: i32, handler: i32, call: i32, text: &str, message: &[u8]) {
        let length = i32::try_from(text.len()).unwrap_or(i32::MAX);
        let mut record = Vec::with_capacity(16 + text.len() + message.len());
        for part in [kind, handler, call, length] {
            record.extend(part.to_ne_bytes());
        }
        record.extend(text.as_bytes());
        record.extend(message);
        self.waiting.borrow_mut().push_back(record);
        if let Some(wake) = &*self.wake.borrow() {
            wake();
        }
    }

    /// Lets go of the closures whose scope is gone, and returns whether there
    /// were any.
    pub(crate) fn sweep(&self) -> bool {
        let is_gone = |owner: &WeakOwner| owner.with(|| ()).is_none();
        let mut calls = self.calls.borrow_mut();
        let silent: Vec<_> = calls.extract_if(.., |call| is_gone(&call.owner)).collect();
        drop(calls);
        let mut listeners = self.listeners.borrow_mut();
        let deaf: Vec<_> = listeners
            .extract_if(.., |listener| is_gone(&listener.owner))
            .collect();
        drop(listeners);
        !silent.is_empty() || !deaf.is_empty()
    }

    /// Returns whether Java has something to fetch.
    pub(crate) fn wait(&self) -> bool {
        !self.waiting.borrow().is_empty()
    }

    /// Takes the next wish. Returns the memory of its record, which stays until
    /// the next call and is empty after the last one.
    pub(crate) fn take(&self) -> (*const u8, usize) {
        let wish = self.waiting.borrow_mut().pop_front();
        let mut taken = self.taken.borrow_mut();
        *taken = wish.unwrap_or_default();
        (taken.as_ptr(), taken.len())
    }

    /// Answers the call with this number, unless it has its answer.
    pub(crate) fn replied(&self, call: i32, reply: Reply) {
        let mut calls = self.calls.borrow_mut();
        if let Some(place) = calls.iter().position(|one| one.number == call) {
            let call = calls.remove(place);
            drop(calls);
            call.answer(reply);
        }
    }

    /// Hands an event to everyone who listens to this handler.
    pub(crate) fn event(&self, handler: i32, message: &[u8]) {
        let listeners = self.listeners.borrow();
        let ears: Vec<_> = listeners
            .iter()
            .filter(|listener| listener.handler == handler)
            .map(|listener| (listener.owner.clone(), Rc::clone(&listener.run)))
            .collect();
        drop(listeners);
        for (owner, run) in ears {
            owner.with(|| run(message));
        }
    }

    /// Ends the receivers, because the app is about to be cleaned up and can wait
    /// for the threads that they hold up.
    pub(crate) fn end(&self) {
        self.run.set(Run::Ending);
        let handlers: Vec<i32> = self.handlers.borrow().values().copied().collect();
        receiver::end_all(&handlers);
    }

    /// Lets go of the handlers, because the app has ended. Calls that it made at
    /// the end are still made, also those that the closures make as they go.
    pub(crate) fn close(&self) {
        drop((self.calls.take(), self.listeners.take()));
        self.views.take();
        self.run.set(Run::Over);
        if !self.handlers.take().is_empty() {
            self.ask(CLOSE, 0, 0, "", &[]);
        }
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
pub(crate) mod tests;
