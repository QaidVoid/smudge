use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use smudge_core::reactive::{Get, Owner, ReadSignal, RenderEffect};
use smudge_core::window;
use smudge_platform::permissions::{Permission, PermissionState};

use super::{
    ANSWERED, DECLARED, ENDED, EXPLAIN, GRANTED, LOOKED, NOTED, POLICY, SETTINGS, STAYS,
    open_settings, request, state,
};
use crate::bridge::Reply;
use crate::bridge::tests::{Phone, numbers};

const JAVA: &str = include_str!("../java/dev/smudge/Permissions.java");
const RUST: &str = include_str!("permissions.rs");

const CAMERA: &str = "android.permission.CAMERA";
const SOUND: &str = "android.permission.RECORD_AUDIO";

const AGAIN: PermissionState = PermissionState::Denied {
    can_ask_again: true,
};
const FOR_GOOD: PermissionState = PermissionState::Denied {
    can_ask_again: false,
};

type Heard = Rc<RefCell<Vec<PermissionState>>>;

/// A phone whose activity knows what each permission stands at, and leaves the
/// dialogs to the test.
struct Android {
    phone: Phone,
    handler: i32,
    /// What Java would tell of each name. A name that is not here is in the
    /// manifest and was never asked for.
    facts: BTreeMap<&'static str, u8>,
    /// The number and the names of every dialog so far.
    dialogs: Vec<(i32, String)>,
    /// The method that throws.
    fails: Option<&'static str>,
    settings: usize,
}

impl Android {
    fn new() -> Android {
        Android {
            phone: Phone::new(),
            handler: 0,
            facts: BTreeMap::new(),
            dialogs: Vec::new(),
            fails: None,
            settings: 0,
        }
    }

    /// Runs code of the app, and then everything that it asks Java for.
    fn app<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let result = self.phone.app(run);
        self.serve();
        result
    }

    fn serve(&mut self) {
        loop {
            let wishes = self.phone.wishes();
            if wishes.is_empty() {
                return;
            }
            for wish in wishes {
                self.handler = wish.handler;
                if wish.call == 0 {
                    continue;
                }
                let (number, names) = wish.message.split_at(4);
                let number = i32::from_be_bytes(number.try_into().expect("four bytes"));
                let names = String::from_utf8(names.to_vec()).expect("plain text");
                if self.fails == Some(wish.text.as_str()) {
                    let reply = Reply::Failed(String::from("it threw"));
                    self.phone.host.replied(wish.call, reply);
                    continue;
                }
                match wish.text.as_str() {
                    "look" => self.tell(number, LOOKED, &names),
                    "ask" => self.dialogs.push((number, names)),
                    _ => self.settings += 1,
                }
                self.phone.host.replied(wish.call, Reply::Ok(Vec::new()));
            }
        }
    }

    fn tell(&mut self, number: i32, kind: u8, names: &str) {
        let facts = self.facts.get(names).copied().unwrap_or(DECLARED);
        let mut event = number.to_be_bytes().to_vec();
        event.extend([kind, facts]);
        event.extend(names.as_bytes());
        self.phone.host.event(self.handler, &event);
    }

    /// Ends the last dialog, after which Android tells these facts.
    fn ends(&mut self, kind: u8, name: &'static str, facts: u8) {
        self.facts.insert(name, facts);
        let (number, names) = self.dialogs.last().cloned().expect("a dialog is open");
        assert_eq!(names, name);
        self.tell(number, kind, &names);
        self.serve();
    }

    fn asks(&mut self, permission: Permission) -> Heard {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        self.app(|| request(permission, move |answer| ear.borrow_mut().push(answer)));
        heard
    }

    fn follows(&mut self, permission: Permission) -> ReadSignal<PermissionState> {
        self.app(|| state(permission))
    }

    /// Sends the app to the background and back, where it draws a frame.
    fn returns(&mut self) {
        self.phone.host.paused(1, true);
        self.serve();
        self.phone.host.paused(1, false);
        self.serve();
        self.phone.host.frame(1, 0);
    }

    fn names(&self) -> Vec<&str> {
        self.dialogs
            .iter()
            .map(|(_, names)| names.as_str())
            .collect()
    }
}

#[test]
fn a_request_that_no_dialog_can_change_is_answered_without_one() {
    for (facts, answer) in [
        (DECLARED | GRANTED, PermissionState::Granted),
        (DECLARED | GRANTED | POLICY, PermissionState::Granted),
        (DECLARED | POLICY, PermissionState::Restricted),
        (DECLARED | SETTINGS, FOR_GOOD),
        (GRANTED, FOR_GOOD),
        (0, FOR_GOOD),
    ] {
        let mut android = Android::new();
        android.facts.insert(CAMERA, facts);
        let heard = android.asks(Permission::Camera);
        assert_eq!(*heard.borrow(), [answer]);
        assert_eq!(android.names(), [""; 0]);
        assert_eq!(android.follows(Permission::Camera).get(), answer);
    }
}

#[test]
fn what_android_knew_before_and_after_the_dialog_tells_the_answer() {
    let cancelled = PermissionState::Cancelled;
    for (before, after, answer, then) in [
        (
            0,
            GRANTED,
            PermissionState::Granted,
            PermissionState::Granted,
        ),
        (0, EXPLAIN, AGAIN, AGAIN),
        (EXPLAIN, 0, FOR_GOOD, FOR_GOOD),
        (0, NOTED, FOR_GOOD, FOR_GOOD),
        (0, 0, cancelled, AGAIN),
        (EXPLAIN, EXPLAIN, cancelled, AGAIN),
        (EXPLAIN, EXPLAIN | NOTED, cancelled, AGAIN),
        (STAYS, STAYS, FOR_GOOD, FOR_GOOD),
        (EXPLAIN | STAYS, EXPLAIN | STAYS, AGAIN, AGAIN),
    ] {
        let mut android = Android::new();
        android.facts.insert(CAMERA, DECLARED | before);
        let state = android.follows(Permission::Camera);
        assert_eq!(state.get(), AGAIN);
        let heard = android.asks(Permission::Camera);
        assert_eq!(*heard.borrow(), []);
        android.ends(ANSWERED, CAMERA, DECLARED | after);
        assert_eq!(*heard.borrow(), [answer], "from {before} to {after}");
        assert_eq!(state.get(), then, "from {before} to {after}");
        assert_eq!(android.names(), [CAMERA]);
    }
}

#[test]
fn a_request_that_ends_without_an_answer_is_cancelled_and_can_come_again() {
    let mut android = Android::new();
    let state = android.follows(Permission::Camera);
    let heard = android.asks(Permission::Camera);
    android.ends(ENDED, CAMERA, DECLARED);
    assert_eq!(*heard.borrow(), [PermissionState::Cancelled]);
    assert_eq!(state.get(), AGAIN);
    android.asks(Permission::Camera);
    assert_eq!(android.names(), [CAMERA, CAMERA]);
}

#[test]
fn a_last_no_holds_through_a_pause_and_not_through_the_background() {
    let mut android = Android::new();
    let state = android.follows(Permission::Camera);
    android.asks(Permission::Camera);
    android.ends(ANSWERED, CAMERA, DECLARED | NOTED);
    android.facts.insert(CAMERA, DECLARED);
    android.returns();
    assert_eq!(state.get(), FOR_GOOD, "each dialog pauses the app");
    android.phone.host.paused(1, true);
    android.phone.host.stopped(1);
    android.phone.host.started(1);
    android.returns();
    assert_eq!(state.get(), AGAIN);

    android.asks(Permission::Camera);
    android.ends(ANSWERED, CAMERA, DECLARED | NOTED);
    assert_eq!(state.get(), FOR_GOOD);
    android.facts.insert(CAMERA, DECLARED);
    android.app(open_settings);
    android.returns();
    assert_eq!(state.get(), AGAIN, "the settings can lie beside the app");
}

#[test]
fn a_call_that_java_fails_ends_the_request_and_the_next_one_goes_on() {
    for method in ["look", "ask"] {
        let mut android = Android::new();
        android.fails = Some(method);
        let heard = android.asks(Permission::Camera);
        assert_eq!(*heard.borrow(), [PermissionState::Cancelled], "{method}");
        android.fails = None;
        android.asks(Permission::Microphone);
        assert_eq!(android.names(), [SOUND]);
    }
}

#[test]
fn a_request_without_an_app_is_cancelled_at_once() {
    let mut phone = Phone::new();
    let ask = || {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        request(Permission::Camera, move |answer| {
            ear.borrow_mut().push(answer)
        });
        heard.take()
    };
    assert_eq!(ask(), [PermissionState::Cancelled]);
    phone.app(window::close);
    assert_eq!(ask(), [PermissionState::Cancelled]);
}

#[test]
fn two_requests_in_one_handler_show_two_dialogs_in_order() {
    let mut android = Android::new();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let ears = Rc::clone(&heard);
    android.app(|| {
        for permission in [Permission::Camera, Permission::Microphone] {
            let ear = Rc::clone(&ears);
            let name = permission.clone();
            request(permission, move |answer| {
                ear.borrow_mut().push((name, answer));
            });
        }
    });
    assert_eq!(android.names(), [CAMERA], "Android shows one at a time");
    android.ends(ANSWERED, CAMERA, DECLARED | GRANTED);
    assert_eq!(android.names(), [CAMERA, SOUND]);
    let (first, _) = android.dialogs[0];
    android.tell(first, ENDED, CAMERA);
    assert_eq!(
        heard.borrow().len(),
        1,
        "a second answer to the first dialog"
    );
    android.ends(ANSWERED, SOUND, DECLARED | EXPLAIN);
    assert_eq!(
        *heard.borrow(),
        [
            (Permission::Camera, PermissionState::Granted),
            (Permission::Microphone, AGAIN),
        ]
    );
}

#[test]
fn requests_for_one_permission_share_the_dialog() {
    let mut android = Android::new();
    let first = android.asks(Permission::Camera);
    let other = android.asks(Permission::Microphone);
    let second = android.asks(Permission::other(CAMERA));
    android.ends(ANSWERED, CAMERA, DECLARED | EXPLAIN);
    assert_eq!(*first.borrow(), [AGAIN]);
    assert_eq!(*second.borrow(), [AGAIN]);
    assert_eq!(*other.borrow(), []);
    assert_eq!(android.names(), [CAMERA, SOUND]);
}

#[test]
fn the_place_shares_its_dialog_with_the_rough_place_and_not_with_the_exact_one() {
    const PLACE: &str =
        "android.permission.ACCESS_COARSE_LOCATION\0android.permission.ACCESS_FINE_LOCATION";
    let mut android = Android::new();
    let any = android.asks(Permission::Location);
    let rough = android.asks(Permission::other(
        "android.permission.ACCESS_COARSE_LOCATION",
    ));
    let exact = android.asks(Permission::other("android.permission.ACCESS_FINE_LOCATION"));
    android.ends(ANSWERED, PLACE, DECLARED | EXPLAIN);
    assert_eq!((any.take(), rough.take()), (vec![AGAIN], vec![AGAIN]));
    assert_eq!(*exact.borrow(), []);
    assert_eq!(android.names().len(), 2);
}

#[test]
fn a_change_in_the_settings_arrives_once_when_the_app_is_back() {
    let mut android = Android::new();
    let state = android.follows(Permission::Camera);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let ear = Rc::clone(&seen);
    android.app(|| RenderEffect::new(move || ear.borrow_mut().push(state.get())));
    android.returns();
    android.facts.insert(CAMERA, DECLARED | GRANTED);
    android.returns();
    android.returns();
    android.facts.insert(CAMERA, DECLARED);
    android.returns();
    assert_eq!(*seen.borrow(), [AGAIN, PermissionState::Granted, AGAIN]);
}

#[test]
fn an_activity_that_goes_before_the_dialog_opens_cancels_every_request() {
    let mut android = Android::new();
    let heard = Heard::default();
    let ears = Rc::clone(&heard);
    android.phone.app(|| {
        for permission in [Permission::Camera, Permission::Microphone] {
            let ear = Rc::clone(&ears);
            request(permission, move |answer| ear.borrow_mut().push(answer));
        }
    });
    for _ in 0..2 {
        for wish in android.phone.wishes() {
            if wish.call != 0 {
                android.phone.host.replied(wish.call, Reply::Cancelled);
            }
        }
    }
    assert_eq!(*heard.borrow(), [PermissionState::Cancelled; 2]);
}

#[test]
fn a_new_activity_loses_and_repeats_no_answer() {
    let mut android = Android::new();
    let heard = android.asks(Permission::Camera);
    android.phone.host.create(2, 200, 100, 2.0);
    android.phone.host.destroyed(1, false);
    android.phone.host.started(2);
    android.serve();
    assert_eq!(*heard.borrow(), []);
    android.ends(ANSWERED, CAMERA, DECLARED | GRANTED);
    android.ends(ENDED, CAMERA, DECLARED | GRANTED);
    assert_eq!(*heard.borrow(), [PermissionState::Granted]);
}

#[test]
fn a_scope_that_is_gone_hears_nothing_and_the_next_request_goes_on() {
    let mut android = Android::new();
    let heard = Heard::default();
    let ears = Rc::clone(&heard);
    let page = android.app(|| {
        let page = Owner::new();
        page.with(|| {
            for permission in [Permission::Camera, Permission::Location] {
                let ear = Rc::clone(&ears);
                request(permission, move |answer| ear.borrow_mut().push(answer));
            }
        });
        page
    });
    drop(ears);
    let next = android.asks(Permission::Microphone);
    android.app(|| drop(page));
    assert_eq!(Rc::strong_count(&heard), 1, "the closures went as well");
    android.ends(ANSWERED, CAMERA, DECLARED | GRANTED);
    assert_eq!(android.names(), [CAMERA, SOUND]);
    android.ends(ANSWERED, SOUND, DECLARED | GRANTED);
    assert_eq!(*heard.borrow(), []);
    assert_eq!(*next.borrow(), [PermissionState::Granted]);
}

#[test]
fn an_answer_can_ask_for_the_next_permission() {
    let mut android = Android::new();
    let heard = Heard::default();
    let ear = Rc::clone(&heard);
    android.app(|| {
        request(Permission::Camera, move |_| {
            request(Permission::Microphone, move |answer| {
                ear.borrow_mut().push(answer);
            });
        });
    });
    android.ends(ANSWERED, CAMERA, DECLARED | GRANTED);
    android.ends(ANSWERED, SOUND, DECLARED | GRANTED);
    assert_eq!(*heard.borrow(), [PermissionState::Granted]);
}

#[test]
fn the_settings_open_once_for_each_wish() {
    let mut android = Android::new();
    android.app(open_settings);
    assert_eq!(android.settings, 1);
}

#[test]
fn java_and_rust_agree_on_every_number() {
    let rust = numbers(RUST, "const ");
    assert_eq!(rust.len(), 10, "a constant was added, or one is not read");
    assert_eq!(numbers(JAVA, "static final int "), rust);
}
