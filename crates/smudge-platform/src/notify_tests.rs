use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::reactive::Owner;
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{Notification, NotifyError, Schedule, schedule};

type Heard = Rc<RefCell<Vec<Result<(), NotifyError>>>>;

/// Makes a request that no desktop takes. One to post would reach the desktop of
/// whoever runs this.
fn ask(heard: &Heard) {
    let heard = Rc::clone(heard);
    let note = Notification::new("id", "Title", "Body").channel("other");
    let when = Schedule::Daily { hour: 9, minute: 0 };
    schedule(note, when, move |answer| heard.borrow_mut().push(answer));
}

#[test]
fn a_request_is_answered_later_and_only_while_its_scope_lives() {
    let heard = Heard::default();
    let ears = Rc::clone(&heard);
    let mut harness = Harness::new(10.0, 10.0, 1.0, move || {
        ask(&ears);
        let gone = Owner::current().expect("the app has a scope").child();
        gone.with(|| ask(&ears));
        drop(gone);
        assert_eq!(ears.borrow().len(), 0, "a handler is over first");
        panel()
    });
    harness.advance(Duration::from_millis(16));
    harness.advance(Duration::from_millis(16));
    assert_eq!(*heard.borrow(), [Err(NotifyError::Unsupported)]);
}

#[test]
fn a_request_without_an_app_is_answered_at_once() {
    let heard = Heard::default();
    ask(&heard);
    assert_eq!(*heard.borrow(), [Err(NotifyError::Unsupported)]);
}

#[test]
fn no_text_of_a_notification_reaches_a_log() {
    let note = Notification::new("pulse", "Your pulse", "92");
    let note = note.action("open", "Your pulse");
    assert_eq!(format!("{note:?}"), "Notification");
    assert_eq!(format!("{:?}", note.actions), "[Action]");
}
