use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::reactive::{Owner, provide_context, use_context};
use smudge_core::widget::panel;
use smudge_core::window;
use smudge_platform::WindowOptions;

use super::{CALL, CLOSE, HANDLER, LARGEST, REFUSED, Reply, bridge, publish};
use crate::host::Host;
use crate::{run, wire};

const HANDLERS: &str = include_str!("../java/dev/smudge/Handlers.java");
const RUST: &str = include_str!("bridge.rs");

/// Longer than any test waits that passes.
const LONG: Duration = Duration::from_secs(5);

/// What Java fetched.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wish {
    pub(crate) kind: i32,
    pub(crate) handler: i32,
    pub(crate) call: i32,
    pub(crate) text: String,
    pub(crate) message: Vec<u8>,
}

/// The phone, whose Java side fetches what the app asks for and leaves the
/// answers to the test.
pub(crate) struct Phone {
    pub(crate) host: Host,
    scope: Rc<RefCell<Option<Owner>>>,
}

type Heard = Rc<RefCell<Vec<Reply>>>;

impl Phone {
    pub(crate) fn new() -> Phone {
        let scope = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&scope);
        let main = move || {
            let kept = Rc::clone(&kept);
            let build = move || {
                kept.replace(Owner::current());
                panel()
            };
            run::run(WindowOptions::default(), build).expect("the options are sound");
        };
        let mut phone = Phone {
            host: Host::new(main, |_| {}).expect("a pair of sockets"),
            scope,
        };
        phone.show(1);
        phone
    }

    pub(crate) fn show(&mut self, view: i32) {
        self.host.create(view, 200, 100, 2.0);
        self.host.started(view);
        self.host.frame(view, 0);
    }

    /// Runs code of the app, and answers the call from Java that it ran in.
    pub(crate) fn app<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let scope = self.scope.borrow().clone();
        let result = scope.expect("the app runs").with(run);
        self.host.woke();
        result
    }

    /// Makes a call in the scope of the app, and returns what it hears.
    fn asks(&mut self, class: &str, method: &str, message: &[u8]) -> Heard {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        self.app(|| {
            bridge(class).call(method, message, move |reply| ear.borrow_mut().push(reply));
        });
        heard
    }

    /// Fetches everything that Java shall do.
    pub(crate) fn wishes(&mut self) -> Vec<Wish> {
        let mut wishes = Vec::new();
        let asked = self.host.requests() & wire::BRIDGE != 0;
        while self.host.bridge().1 > 0 {
            let record = super::BRIDGES.with(|bridges| bridges.taken.borrow().clone());
            let (numbers, rest) = record.split_at(16);
            let mut numbers = numbers
                .chunks(4)
                .map(|part| i32::from_ne_bytes(part.try_into().expect("four bytes")));
            let mut next = || numbers.next().expect("four numbers");
            let (kind, handler, call, length) = (next(), next(), next(), next());
            let (text, message) = rest.split_at(usize::try_from(length).expect("a length"));
            wishes.push(Wish {
                kind,
                handler,
                call,
                text: String::from_utf8(text.to_vec()).expect("plain text"),
                message: message.to_vec(),
            });
        }
        assert_eq!(asked, !wishes.is_empty(), "the header says what waits");
        wishes
    }

    /// Fetches everything, of which one is a call.
    fn call(&mut self) -> Wish {
        let mut calls = self.wishes();
        calls.retain(|wish| wish.kind == CALL);
        assert_eq!(calls.len(), 1);
        calls.remove(0)
    }
}

#[test]
fn a_call_waits_for_java_and_its_reply_reaches_the_scope_that_asked() {
    let mut phone = Phone::new();
    let heard = Rc::new(RefCell::new(None));
    let ear = Rc::clone(&heard);
    let page = phone.app(|| {
        let page = Owner::new();
        page.with(|| {
            provide_context(7_u32);
            bridge("a.Torch").call("turn", &[1, 2], move |reply| {
                ear.replace(Some((use_context::<u32>(), reply)));
            });
        });
        page
    });
    let wishes = phone.wishes();
    let [created, called] = wishes.as_slice() else {
        panic!("a handler and a call");
    };
    assert_eq!((created.kind, created.text.as_str()), (HANDLER, "a.Torch"));
    assert_eq!((called.kind, called.text.as_str()), (CALL, "turn"));
    assert_eq!(called.handler, created.handler);
    assert_eq!(called.message, [1, 2]);

    phone.host.replied(called.call, Reply::Ok(vec![3]));
    assert_eq!(heard.take(), Some((Some(7), Reply::Ok(vec![3]))));
    drop(page);
}

#[test]
fn an_answer_that_java_accepted_reaches_a_call_after_its_activity_went() {
    let mut phone = Phone::new();
    let heard = phone.asks("a.Slow", "wait", &[]);
    let call = phone.call().call;
    phone.host.destroyed(1, false);
    assert_eq!(*heard.borrow(), []);
    phone.host.replied(call, Reply::Ok(vec![1]));
    phone.host.replied(call, Reply::Cancelled);
    phone.show(2);
    assert_eq!(*heard.borrow(), [Reply::Ok(vec![1])]);
}

#[test]
fn the_first_answer_counts() {
    let mut phone = Phone::new();
    let heard = phone.asks("a.Twice", "ask", &[]);
    let call = phone.call().call;
    phone.host.replied(call, Reply::Failed(String::from("no")));
    phone.host.replied(call, Reply::Ok(Vec::new()));
    assert_eq!(*heard.borrow(), [Reply::Failed(String::from("no"))]);
}

#[test]
fn a_reply_can_make_the_next_call() {
    let mut phone = Phone::new();
    let heard = Heard::default();
    let ear = Rc::clone(&heard);
    phone.app(|| {
        let steps = bridge("a.Steps");
        steps.clone().call("one", &[], move |_| {
            steps.call("two", &[], move |reply| ear.borrow_mut().push(reply));
        });
    });
    let first = phone.call();
    phone.host.replied(first.call, Reply::Ok(Vec::new()));
    let second = phone.call();
    assert_eq!(second.text, "two");
    phone.host.replied(second.call, Reply::Ok(vec![2]));
    assert_eq!(*heard.borrow(), [Reply::Ok(vec![2])]);
}

#[test]
fn a_scope_that_is_gone_hears_nothing_and_its_last_call_is_made() {
    let mut phone = Phone::new();
    let count = Rc::new(Cell::new(0));
    let heard = Rc::clone(&count);
    let page = phone.app(|| {
        let page = Owner::new();
        page.with(|| {
            let camera = bridge("a.Camera");
            let (events, replies) = (Rc::clone(&heard), heard);
            camera.on_event(move |_| events.set(events.get() + 1));
            camera.call("open", &[], move |_| replies.set(replies.get() + 10));
            Owner::on_cleanup(move || camera.call("stop", &[], |_| {}));
        });
        page
    });
    let open = phone.call();
    phone.host.event(open.handler, &[]);
    assert_eq!(count.get(), 1);

    phone.app(|| drop(page));
    assert_eq!(
        Rc::strong_count(&count),
        1,
        "the closures went with the scope"
    );
    let stop = phone.call();
    assert_eq!(stop.text, "stop");
    phone.host.event(open.handler, &[]);
    phone.host.replied(open.call, Reply::Ok(Vec::new()));
    phone.host.replied(stop.call, Reply::Ok(Vec::new()));
    assert_eq!(count.get(), 1);
}

#[test]
fn two_bridges_to_one_class_share_the_handler_and_hear_its_events_in_order() {
    let mut phone = Phone::new();
    let heard = Rc::new(RefCell::new(Vec::new()));
    phone.app(|| {
        for ear in 1..=2 {
            let heard = Rc::clone(&heard);
            bridge("a.Shared").on_event(move |event| heard.borrow_mut().push((ear, event[0])));
        }
        let other = Rc::clone(&heard);
        bridge("a.Other").on_event(move |_| other.borrow_mut().push((3, 0)));
    });
    let handlers = phone.wishes();
    assert_eq!(handlers.len(), 2, "one handler for each class");
    phone.host.event(handlers[0].handler, &[4]);
    phone.host.event(handlers[0].handler, &[5]);
    assert_eq!(*heard.borrow(), [(1, 4), (2, 4), (1, 5), (2, 5)]);
}

#[test]
fn a_bridge_that_is_dropped_ends_neither_its_call_nor_its_topic() {
    let mut phone = Phone::new();
    let heard = phone.asks("a.Dropped", "ask", &[]);
    let mut samples = phone.app(|| bridge("a.Dropped").receiver("samples", 2));
    let call = phone.call();
    publish(call.handler, "samples", || Some(vec![1]));
    phone.host.replied(call.call, Reply::Ok(Vec::new()));
    assert_eq!(samples.recv(Duration::ZERO), Ok(vec![1]));
    assert_eq!(heard.borrow().len(), 1);
}

#[test]
fn a_new_activity_keeps_the_handler_its_events_and_its_topics() {
    let mut phone = Phone::new();
    let events = Rc::new(Cell::new(0));
    let heard = Rc::clone(&events);
    let mut samples = phone.app(|| {
        let camera = bridge("a.Kept");
        camera.on_event(move |_| heard.set(heard.get() + 1));
        camera.receiver("samples", 2)
    });
    let handler = phone.wishes()[0].handler;
    phone.host.create(2, 200, 100, 2.0);
    phone.host.destroyed(1, false);
    assert_eq!(phone.wishes(), [], "Java keeps the handler as well");

    phone.host.event(handler, &[]);
    publish(handler, "samples", || Some(vec![1]));
    assert_eq!(events.get(), 1);
    assert_eq!(samples.recv(Duration::ZERO), Ok(vec![1]));
}

#[test]
fn a_topic_brings_no_call_to_the_app() {
    let mut phone = Phone::new();
    let mut samples = phone.app(|| bridge("a.Quiet").receiver("samples", 2));
    let handler = phone.wishes()[0].handler;
    phone.host.woke();
    let before = phone.host.requests();
    publish(handler, "samples", || Some(vec![1]));
    assert!(!phone.host.is_woken(), "nothing wakes the app");
    assert_eq!(phone.host.requests(), before);
    assert_eq!(samples.recv(Duration::ZERO), Ok(vec![1]));
}

#[test]
fn a_message_that_is_too_long_never_reaches_the_handler() {
    let mut phone = Phone::new();
    phone.asks("a.Long", "take", &vec![0; LARGEST]);
    assert_eq!(phone.call().message.len(), LARGEST);
    phone.asks("a.Long", "take", &vec![0; LARGEST + 1]);
    let wishes = phone.wishes();
    let [refused] = wishes.as_slice() else {
        panic!("one wish");
    };
    assert_eq!(refused.kind, REFUSED);
    let reason = "a.Long, asked for take, got a message of more than 1 MiB";
    assert_eq!(refused.text, reason);
    assert!(refused.message.is_empty());
}

/// Ends the app as it does itself, or as its activity does.
fn end(phone: &mut Phone, by_itself: bool) {
    if by_itself {
        phone.app(window::close);
    } else {
        phone.host.destroyed(1, true);
    }
}

#[test]
fn an_app_that_ends_lets_its_handlers_go_after_its_last_call() {
    for by_itself in [true, false] {
        let mut phone = Phone::new();
        let mut samples = phone.app(|| {
            let camera = bridge("a.Last");
            let last = camera.clone();
            Owner::on_cleanup(move || last.call("stop", &[], |_| {}));
            camera.receiver("samples", 2)
        });
        let old = phone.wishes()[0].handler;
        publish(old, "samples", || Some(vec![1]));
        end(&mut phone, by_itself);
        let kinds: Vec<i32> = phone.wishes().iter().map(|wish| wish.kind).collect();
        assert_eq!(kinds, [CALL, CLOSE]);
        assert_eq!(samples.recv(LONG), Ok(vec![1]));
        assert_eq!(samples.recv(LONG), Err(RecvTimeoutError::Disconnected));

        phone.host.destroyed(1, true);
        phone.show(2);
        phone.app(|| bridge("a.Last"));
        let wishes = phone.wishes();
        assert_eq!(wishes.len(), 1);
        assert_ne!(wishes[0].handler, old, "the next app has one of its own");
        phone.app(window::close);
        phone.wishes();
    }
}

#[test]
fn a_cleanup_can_wait_for_the_thread_that_receives() {
    for by_itself in [true, false] {
        let mut phone = Phone::new();
        let (end_seen, seen) = mpsc::channel();
        phone.app(move || {
            let mut samples = bridge("a.Joined").receiver("samples", 2);
            let worker = thread::spawn(move || samples.recv(LONG));
            Owner::on_cleanup(move || {
                let late = bridge("a.Joined").receiver("more", 2).recv(LONG);
                let end = worker.join().expect("the worker ends");
                end_seen.send((end, late)).expect("the test listens");
            });
        });
        let started = Instant::now();
        end(&mut phone, by_itself);
        assert!(started.elapsed() < LONG / 4, "nothing waited for long");
        let ended = Err(RecvTimeoutError::Disconnected);
        assert_eq!(seen.try_recv(), Ok((ended.clone(), ended)));
    }
}

#[test]
fn a_bridge_from_an_earlier_app_fails_its_calls_and_hears_nothing() {
    let mut phone = Phone::new();
    let old = phone.app(|| bridge("a.Old"));
    let handler = phone.wishes()[0].handler;
    phone.app(window::close);
    phone.wishes();

    let kept = Rc::new(());
    let caught = Rc::clone(&kept);
    old.call("early", &[], move |_| drop(caught));
    assert_eq!(Rc::strong_count(&kept), 1, "no app runs");
    phone.host.destroyed(1, true);
    phone.show(2);
    assert_eq!(phone.wishes(), []);

    let count = Rc::new(Cell::new(0));
    let heard = Rc::clone(&count);
    let mut samples = phone.app(|| {
        old.call("late", &[], |_| {});
        old.on_event(move |_| heard.set(1));
        old.receiver("samples", 2)
    });
    let wishes = phone.wishes();
    let [refused] = wishes.as_slice() else {
        panic!("one wish");
    };
    assert_eq!(refused.kind, REFUSED);
    assert!(refused.text.starts_with("a.Old, asked for late, "));
    phone.host.event(handler, &[]);
    publish(handler, "samples", || panic!("nobody receives this"));
    assert_eq!(count.get(), 0);
    assert_eq!(samples.recv(LONG), Err(RecvTimeoutError::Disconnected));
}

/// Tells a handler as it is dropped.
struct Tells(&'static str);

impl Drop for Tells {
    fn drop(&mut self) {
        bridge(self.0).call("dropped", &[], |_| {});
    }
}

#[test]
fn a_call_from_a_closure_that_goes_with_the_app_leaves_nothing_to_the_next_app() {
    let mut phone = Phone::new();
    phone.app(|| {
        let (known, new) = (Tells("a.Tells"), Tells("a.New"));
        bridge("a.Tells").call("wait", &[], move |_| drop((known, new)));
    });
    phone.wishes();
    phone.app(window::close);
    let kinds: Vec<i32> = phone.wishes().iter().map(|wish| wish.kind).collect();
    assert_eq!(kinds, [CALL, HANDLER, CALL, CLOSE]);

    phone.host.destroyed(1, true);
    phone.show(2);
    phone.app(|| bridge("a.New"));
    let kinds: Vec<i32> = phone.wishes().iter().map(|wish| wish.kind).collect();
    assert_eq!(kinds, [HANDLER]);
}

#[test]
fn a_call_that_no_event_brought_wakes_the_app() {
    let mut phone = Phone::new();
    phone.app(|| {});
    assert!(!phone.host.is_woken());
    let scope = phone.scope.borrow().clone().expect("the app runs");
    scope.with(|| bridge("a.Alone").call("ask", &[], |_| {}));
    assert!(phone.host.is_woken());
}

#[test]
fn an_app_without_a_handler_leaves_java_nothing_to_do() {
    let mut phone = Phone::new();
    phone.app(window::close);
    assert_eq!(phone.wishes(), []);
}

/// Returns the numbers that `source` names on lines that start with `prefix`.
pub(crate) fn numbers(source: &'static str, prefix: &str) -> BTreeMap<&'static str, i32> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix))
        .filter_map(|line| line.trim_end_matches(';').split_once(" = "))
        .filter_map(|(name, value)| Some((name.split(':').next()?, value.parse().ok()?)))
        .collect()
}

#[test]
fn java_and_rust_agree_on_every_kind_and_the_longest_message() {
    let rust = numbers(RUST, "const ");
    assert_eq!(rust.len(), 7, "a constant was added, or one is not read");
    assert_eq!(numbers(HANDLERS, "static final int "), rust);
}
