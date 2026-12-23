use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::reactive::{Owner, prelude::*};
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{Permission, PermissionState, request, state};

#[test]
fn a_request_is_granted_later_and_only_in_a_scope_that_is_still_there() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let ears = Rc::clone(&heard);
    let mut harness = Harness::new(10.0, 10.0, 1.0, move || {
        for stays in [true, false] {
            let ear = Rc::clone(&ears);
            let page = Owner::new();
            page.with(|| {
                request(Permission::Camera, move |answer| {
                    ear.borrow_mut().push((stays, answer));
                });
            });
            if stays {
                Owner::on_cleanup(move || drop(page));
            }
        }
        assert_eq!(*ears.borrow(), [], "a handler is over first");
        assert_eq!(state(Permission::Camera).get(), PermissionState::Granted);
        panel()
    });
    harness.advance(Duration::from_millis(16));
    assert_eq!(*heard.borrow(), [(true, PermissionState::Granted)]);
}

#[test]
fn a_request_without_an_app_is_answered_at_once() {
    let heard = Rc::new(RefCell::new(None));
    let ear = Rc::clone(&heard);
    request(Permission::Camera, move |answer| {
        ear.replace(Some(answer));
    });
    assert_eq!(heard.take(), Some(PermissionState::Granted));
}
