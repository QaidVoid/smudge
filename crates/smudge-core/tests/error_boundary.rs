//! Parts of the view that recover from a panic inside them.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::channel::channel;
use smudge_core::element::{AnyElement, IntoElement, Reset, catch_error, for_each, show};
use smudge_core::geometry::Point;
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::task::{sleep, spawn};
use smudge_core::timer;
use smudge_core::widget::panel;
use smudge_test::Harness;

const MS: Duration = Duration::from_millis(1);

/// What happened around a boundary.
#[derive(Clone, Default)]
struct Seen {
    builds: Rc<Cell<u32>>,
    gone: Rc<Cell<u32>>,
    /// The message each fallback was built for.
    failures: Rc<RefCell<Vec<String>>>,
    reset: Rc<RefCell<Option<Reset>>>,
    /// The presses of the button beside the boundary.
    beside: Rc<Cell<u32>>,
}

impl Seen {
    fn failures(&self) -> Vec<String> {
        self.failures.borrow().clone()
    }

    fn reset(&self) {
        self.reset
            .borrow()
            .as_ref()
            .expect("a fallback showed")
            .reset();
    }
}

/// A row of a boundary around `view` and a button, each 20 by 20.
fn mounted(view: impl Fn() -> AnyElement + 'static) -> (Harness, Seen) {
    let seen = Seen::default();
    let (inside, failed, pressed) = (seen.clone(), seen.clone(), Rc::clone(&seen.beside));
    let harness = Harness::new(40.0, 20.0, 1.0, move || {
        panel()
            .child(catch_error(
                move || {
                    inside.builds.set(inside.builds.get() + 1);
                    let gone = Rc::clone(&inside.gone);
                    Owner::on_cleanup(move || gone.set(gone.get() + 1));
                    view()
                },
                move |failure, reset| {
                    let message = failure.message().unwrap_or("none").to_owned();
                    failed.failures.borrow_mut().push(message);
                    failed.reset.replace(Some(reset));
                    panel().width(px(20.0)).height(px(20.0))
                },
            ))
            .child(
                panel()
                    .width(px(20.0))
                    .height(px(20.0))
                    .on_press(move || pressed.set(pressed.get() + 1)),
            )
    });
    (harness, seen)
}

/// Checks that the boundary fell back for `message` once, that the button
/// beside it works and that a reset builds the view one more time.
fn recovers(harness: &mut Harness, seen: &Seen, message: &str) {
    assert_eq!(seen.failures(), [message]);
    assert_eq!((seen.builds.get(), seen.gone.get()), (1, 1));
    harness.click(Point { x: 30.0, y: 10.0 });
    assert_eq!(seen.beside.get(), 1);
    seen.reset();
    seen.reset();
    harness.frame();
    harness.frame();
    assert_eq!((seen.builds.get(), seen.gone.get()), (2, 1));
    seen.reset();
    harness.frame();
    assert_eq!(seen.builds.get(), 2, "a healthy view stays");
    assert_eq!(seen.failures().len(), 1);
}

#[test]
fn a_panic_in_a_handler_leaves_the_rest_running() {
    let (mut harness, seen) = mounted(|| {
        panel()
            .width(px(20.0))
            .height(px(20.0))
            .on_press(|| panic!("in a {}", "handler"))
            .into_any()
    });
    harness.frame();
    harness.click(Point { x: 10.0, y: 10.0 });
    harness.frame();
    recovers(&mut harness, &seen, "in a handler");
}

#[test]
fn a_panic_in_an_effect_a_binding_or_a_memo_is_caught() {
    type Fails = fn(RwSignal<bool>) -> AnyElement;
    let fails: [Fails; 3] = [
        |on| {
            RenderEffect::new(move || assert!(!on.get(), "it is on"));
            panel().into_any()
        },
        |on| {
            let width = move || {
                assert!(!on.get(), "it is on");
                px(20.0)
            };
            panel().width(width).into_any()
        },
        |on| {
            let memo = Memo::new(move || {
                assert!(!on.get(), "it is on");
                1
            });
            RenderEffect::new(move || memo.with(|_| ()));
            panel().into_any()
        },
    ];
    for fail in fails {
        let on = RwSignal::new(false);
        let shared = on.clone();
        let (mut harness, seen) = mounted(move || fail(shared.clone()));
        harness.frame();
        on.set(true);
        harness.frame();
        on.set(false);
        harness.frame();
        recovers(&mut harness, &seen, "it is on");
    }
}

#[test]
fn a_panic_in_a_task_a_timer_or_a_channel_is_caught() {
    let work: [fn(); 3] = [
        || {
            spawn(async {
                sleep(5 * MS).await;
                panic!("later");
            })
            .detach();
        },
        || timer::after(5 * MS, || panic!("later")),
        || {
            let sender = channel(|()| panic!("later"));
            timer::after(5 * MS, move || drop(sender.send(())));
        },
    ];
    for start in work {
        let (mut harness, seen) = mounted(move || {
            start();
            panel().into_any()
        });
        harness.frame();
        harness.frame();
        assert!(seen.failures().is_empty());
        harness.advance(5 * MS);
        harness.frame();
        harness.frame();
        recovers(&mut harness, &seen, "later");
    }
}

#[test]
fn a_view_that_cannot_be_built_shows_the_fallback_in_the_first_frame() {
    let (mut harness, seen) = mounted(|| panic!("no view"));
    harness.frame();
    assert_eq!(seen.failures(), ["no view"]);
    assert_eq!(seen.gone.get(), 1);
    seen.reset();
    harness.frame();
    assert_eq!(seen.failures(), ["no view", "no view"]);
    assert_eq!((seen.builds.get(), seen.gone.get()), (2, 2));
}

#[test]
fn a_view_that_fails_while_it_mounts_leaves_nothing_behind() {
    let (mut harness, seen) = mounted(|| {
        let broken = panel().height(|| panic!("no height"));
        panel()
            .width(px(20.0))
            .height(px(20.0))
            .child(broken)
            .into_any()
    });
    harness.frame();
    assert_eq!(seen.failures(), ["no height"]);
    harness.click(Point { x: 30.0, y: 10.0 });
    assert_eq!(seen.beside.get(), 1, "the button is next to the fallback");
}

#[test]
fn an_effect_that_failed_runs_no_more() {
    let on = RwSignal::new(false);
    let runs = Rc::new(Cell::new(0));
    let (read, counted) = (on.clone(), Rc::clone(&runs));
    let (mut harness, seen) = mounted(move || {
        let (read, counted) = (read.clone(), Rc::clone(&counted));
        let memo = Memo::new(move || {
            counted.set(counted.get() + 1);
            assert!(!read.get(), "it is on");
        });
        RenderEffect::new(move || memo.with(|()| ()));
        panel().into_any()
    });
    harness.frame();
    on.set(true);
    harness.frame();
    assert_eq!((runs.get(), seen.failures().len()), (2, 1));
}

#[test]
fn a_panic_while_a_later_part_of_the_view_builds_is_caught() {
    let on = RwSignal::new(false);
    let read = on.clone();
    let (mut harness, seen) = mounted(move || {
        let (some, more) = (read.clone(), read.clone());
        panel()
            .child(show(
                move || some.get(),
                || -> AnyElement { panic!("a part") },
            ))
            .child(for_each(
                move || vec![1; usize::from(more.get())],
                |row| *row,
                |_| -> AnyElement { panic!("a row") },
            ))
            .into_any()
    });
    harness.frame();
    on.set(true);
    harness.frame();
    on.set(false);
    harness.frame();
    recovers(&mut harness, &seen, "a part");
}

#[test]
fn the_closest_boundary_takes_a_panic_and_the_next_one_that_of_its_fallback() {
    let outer = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&outer);
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        catch_error(
            || {
                catch_error(
                    || {
                        panel()
                            .width(px(20.0))
                            .height(px(20.0))
                            .on_press(|| panic!("inner"))
                    },
                    |failure, _| {
                        let message = format!("after {}", failure.message().unwrap_or_default());
                        panel()
                            .width(px(20.0))
                            .height(px(20.0))
                            .on_press(move || panic!("{message}"))
                    },
                )
            },
            move |failure, _| {
                let message = failure.message().unwrap_or_default().to_owned();
                log.borrow_mut().push(message);
                panel()
            },
        )
    });
    harness.frame();
    let middle = Point { x: 10.0, y: 10.0 };
    harness.click(middle);
    harness.frame();
    assert!(outer.borrow().is_empty());
    harness.click(middle);
    harness.frame();
    assert_eq!(*outer.borrow(), ["after inner"]);
}

#[test]
fn a_panic_outside_every_boundary_reaches_the_caller() {
    let on = RwSignal::new(false);
    let read = on.clone();
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        RenderEffect::new(move || assert!(!read.get(), "it is on"));
        panel()
            .width(px(20.0))
            .height(px(20.0))
            .on_press(|| panic!("a press"))
            .child(catch_error(panel, |_, _| panel()))
    });
    harness.frame();
    let message = |result: std::thread::Result<()>| {
        let payload = result.expect_err("it panics");
        payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
    };
    let click = || harness.click(Point { x: 10.0, y: 10.0 });
    let pressed = catch_unwind(AssertUnwindSafe(click));
    assert_eq!(message(pressed).as_deref(), Some("a press"));
    on.set(true);
    let drawn = catch_unwind(AssertUnwindSafe(|| drop(harness.frame())));
    assert_eq!(message(drawn).as_deref(), Some("it is on"));
}
