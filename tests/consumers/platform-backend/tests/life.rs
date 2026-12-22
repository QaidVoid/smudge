//! One app lives through everything that a window from another crate can tell
//! it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::thread;

use consumer_platform_backend::{BAR, Loop};
use smudge_core::channel as messages;
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::{self, Activity};
use smudge_platform::backend::ExternalEvent;

#[test]
fn an_app_lives_through_a_pause_a_stop_a_wake_and_a_close() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (hand, senders) = channel();
    let log = Rc::clone(&heard);
    let count = RwSignal::new(1);
    let received = count.clone();
    let mut run = Loop::start(
        move || {
            RenderEffect::new(move || log.borrow_mut().push(window::activity()));
            let width = move || px(10.0 * count.get() as f32);
            panel().child(panel().width(width).height(px(20.0)).background(BAR))
        },
        move |_| {
            let show = messages::channel(move |count| received.set(count));
            let _ = hand.send((show, messages::channel(|()| window::close())));
        },
    );
    let (show, close) = senders.recv().expect("the app was set up");
    assert_eq!(run.settle(), None);

    run.open(100, 50, 1.0);
    assert_eq!(run.shown()[0].bars, [10.0]);
    run.send(ExternalEvent::Configured {
        size: (300, 150),
        scale: 3.0,
    });
    let configured = run.shown();
    assert_eq!((configured[0].size, configured[0].scale), ((300, 150), 3.0));

    run.send(ExternalEvent::Paused(true));
    let sent = thread::spawn(move || show.send(2).is_ok());
    run.sleep();
    assert!(sent.join().expect("the thread ends"));
    run.settle();
    assert_eq!(run.shown()[0].bars, [20.0], "a paused app draws a change");

    run.lose();
    run.open(300, 150, 3.0);
    run.send(ExternalEvent::Paused(false));
    assert_eq!(run.shown()[0].bars, [20.0]);
    let life = [
        Activity::Active,
        Activity::Paused,
        Activity::Stopped,
        Activity::Paused,
        Activity::Active,
    ];
    assert_eq!(heard.take(), life);

    run.lose();
    let sent = thread::spawn(move || close.send(()).is_ok());
    run.sleep();
    assert!(sent.join().expect("the thread ends"));
    assert!(run.driver.closing());
    run.driver.finish().expect("nothing failed");
}
