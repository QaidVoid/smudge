use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::reactive::Owner;
use smudge_platform::notify::{Channel, Importance, Notification, NotifyError, Schedule};

use super::{cancel, channels, on_tap, schedule, send};
use crate::bridge::Reply;
use crate::bridge::tests::{Phone, Wish, numbers};

const JAVA: &str = include_str!("../java/dev/smudge/Notifications.java");
const RUST: &str = include_str!("notify.rs");

type Heard = Rc<RefCell<Vec<Result<(), NotifyError>>>>;

fn ear(heard: &Heard) -> impl FnOnce(Result<(), NotifyError>) + 'static {
    let heard = Rc::clone(heard);
    move |answer| heard.borrow_mut().push(answer)
}

fn note() -> Notification {
    Notification::new("daily", "Zeit f\u{fc}r dich", "")
}

fn daily(hour: u8, minute: u8) -> Schedule {
    Schedule::Daily { hour, minute }
}

/// Returns the calls that Java got, without the news of the handler itself.
fn calls(phone: &mut Phone) -> Vec<Wish> {
    let mut wishes = phone.wishes();
    wishes.retain(|wish| wish.call != 0);
    wishes
}

/// Returns `texts` as Java reads them.
fn texts(texts: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for text in texts {
        bytes.extend(u32::try_from(text.len()).expect("short").to_be_bytes());
        bytes.extend(text.as_bytes());
    }
    bytes
}

#[test]
fn java_gets_every_part_of_a_request() {
    let mut phone = Phone::new();
    phone.app(|| {
        channels(&[
            Channel::new("a", "One").importance(Importance::Quiet),
            Channel::new("b", "Two"),
            Channel::new("c", "Three").importance(Importance::Urgent),
        ]);
        send(note().channel("a"), |_| {});
        schedule(note(), daily(23, 59), |_| {});
        cancel("daily");
    });
    let calls = calls(&mut phone);
    let names: Vec<_> = calls.iter().map(|call| call.text.as_str()).collect();
    assert_eq!(names, ["channels", "send", "schedule", "cancel"]);
    let declared = [
        [&[0][..], &texts(&["a", "One"])].concat(),
        [&[1][..], &texts(&["b", "Two"])].concat(),
        [&[2][..], &texts(&["c", "Three"])].concat(),
    ];
    assert_eq!(calls[0].message, declared.concat());
    let title = "Zeit f\u{fc}r dich";
    let sent = texts(&["daily", "a", title, ""]);
    assert_eq!(calls[1].message, [&[1][..], &sent].concat());
    let scheduled = texts(&["daily", "", title, ""]);
    assert_eq!(calls[2].message, [&[23, 59, 0][..], &scheduled].concat());
    assert_eq!(calls[3].message, b"daily");
}

#[test]
fn each_answer_of_java_has_its_error() {
    let java = numbers(JAVA, "static final int ");
    for (name, answer) in [
        ("POSTED", Ok(())),
        ("NOT_ALLOWED", Err(NotifyError::NotAllowed)),
        ("CHANNEL_OFF", Err(NotifyError::ChannelOff)),
        ("UNKNOWN_CHANNEL", Err(NotifyError::UnknownChannel)),
        ("UNDECLARED", Err(NotifyError::Undeclared)),
    ] {
        let mut phone = Phone::new();
        let heard = Heard::default();
        phone.app(|| schedule(note(), daily(9, 0), ear(&heard)));
        let call = calls(&mut phone).remove(0).call;
        assert_eq!(*heard.borrow(), []);
        let code = u8::try_from(java[name]).expect("a byte");
        phone.host.replied(call, Reply::Ok(vec![code]));
        assert_eq!(*heard.borrow(), [answer], "{name}");
    }
    for reply in [Reply::Failed(String::from("it threw")), Reply::Cancelled] {
        let mut phone = Phone::new();
        let heard = Heard::default();
        phone.app(|| send(note(), ear(&heard)));
        let call = calls(&mut phone).remove(0).call;
        phone.host.replied(call, reply);
        assert_eq!(*heard.borrow(), [Err(NotifyError::Unavailable)]);
    }
}

#[test]
fn a_time_that_no_day_has_is_not_scheduled() {
    for (hour, minute) in [(24, 0), (0, 60), (255, 255)] {
        let mut phone = Phone::new();
        let heard = Heard::default();
        phone.app(|| schedule(note(), daily(hour, minute), ear(&heard)));
        for call in calls(&mut phone) {
            assert_ne!(call.text, "schedule");
            phone.host.replied(call.call, Reply::Ok(vec![0]));
        }
        assert_eq!(*heard.borrow(), [Err(NotifyError::NoSuchTime)]);
    }
}

#[test]
fn a_schedule_goes_on_when_the_scope_that_made_it_is_gone() {
    let mut phone = Phone::new();
    let heard = Heard::default();
    phone.app(|| {
        let page = Owner::current().expect("the app has a scope").child();
        page.with(|| schedule(note(), daily(9, 0), ear(&heard)));
    });
    let calls = calls(&mut phone);
    assert_eq!(calls.len(), 1);
    phone.host.replied(calls[0].call, Reply::Ok(vec![0]));
    assert_eq!(*heard.borrow(), [], "nobody is there to hear it");
}

#[test]
fn a_tap_waits_for_someone_who_listens_and_arrives_once() {
    let mut phone = Phone::new();
    phone.app(|| cancel("other"));
    let handler = phone.wishes()[0].handler;
    phone.host.event(handler, b"first");
    phone.host.event(handler, b"second");
    let taps = Rc::new(RefCell::new(Vec::new()));
    let listen = |name: &'static str| {
        let taps = Rc::clone(&taps);
        move |id: &str| taps.borrow_mut().push(format!("{name} {id}"))
    };
    let page = phone.app(|| {
        let page = Owner::current().expect("the app has a scope").child();
        page.with(|| on_tap(listen("page")));
        page
    });
    phone.host.frame(1, 1_000_000_000);
    assert_eq!(*taps.borrow(), ["page first", "page second"]);
    phone.host.event(handler, b"third");
    drop(page);
    phone.host.event(handler, b"fourth");
    assert_eq!(taps.borrow().len(), 3, "the page is gone");
    phone.app(|| on_tap(listen("root")));
    phone.host.frame(1, 2_000_000_000);
    assert_eq!(taps.borrow()[2..], ["page third", "root fourth"]);
}

#[test]
fn java_and_rust_agree_on_every_answer() {
    let java = numbers(JAVA, "static final int ");
    let rust = numbers(RUST, "const ");
    assert_eq!(java.len(), 5, "an answer was added");
    assert_eq!(java, rust);
}

#[test]
fn a_request_without_an_app_is_answered_at_once() {
    let heard = Heard::default();
    send(note(), ear(&heard));
    schedule(note(), daily(9, 0), ear(&heard));
    assert_eq!(*heard.borrow(), [Err(NotifyError::Unavailable); 2]);
}
