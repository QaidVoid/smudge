use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::channel::channel;
use smudge_core::reactive::Owner;
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{Click, Clicks, MAX_WAITING, NotifyError, PATIENCE, answer};

fn click(name: &str) -> Click {
    Click::new(name)
}

#[test]
fn a_server_that_never_answers_is_not_waited_for() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let kept = Rc::new(RefCell::new(None));
    let (ear, way) = (Rc::clone(&heard), Rc::clone(&kept));
    let mut app = Harness::new(10.0, 10.0, 1.0, move || {
        *way.borrow_mut() = answer(move |result| ear.borrow_mut().push(result));
        panel()
    });
    app.advance(PATIENCE / 2);
    assert!(heard.borrow().is_empty());
    app.advance(PATIENCE);
    assert_eq!(*heard.borrow(), [Err(NotifyError::Unavailable)]);
    let late = kept.take().expect("an app asked");
    late(Ok(()));
    app.advance(Duration::from_millis(16));
    assert_eq!(heard.borrow().len(), 1, "a late answer changes nothing");
}

#[test]
fn clicks_wait_for_a_listener_whose_scope_lives() {
    let clicks = Clicks::default();
    for name in 0..=MAX_WAITING {
        clicks.come(click(&name.to_string()));
    }
    let clicks = Rc::new(clicks);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (own, ear) = (Rc::clone(&clicks), Rc::clone(&heard));
    let scope = Rc::new(RefCell::new(None));
    let keep = Rc::clone(&scope);
    let mut app = Harness::new(10.0, 10.0, 1.0, move || {
        let page = Owner::current().expect("the app has a scope").child();
        page.with(|| {
            own.listen(channel(move |click: Click| ear.borrow_mut().push(click)));
        });
        *keep.borrow_mut() = Some(page);
        panel()
    });
    app.settle();
    let names: Vec<_> = heard
        .take()
        .into_iter()
        .map(|own| own.notification)
        .collect();
    let expected: Vec<_> = (0..MAX_WAITING).map(|name| name.to_string()).collect();
    assert_eq!(names, expected);

    scope.take();
    clicks.come(click("late"));
    let again = Rc::clone(&heard);
    let mut next = Harness::new(10.0, 10.0, 1.0, move || {
        clicks.listen(channel(move |click| again.borrow_mut().push(click)));
        panel()
    });
    next.settle();
    assert_eq!(*heard.borrow(), [click("late")]);
}
