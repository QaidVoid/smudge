//! Data that loads into the view, and requests of which the newest counts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::show;
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::task::{Resource, ResourceState, latest, loading, resource, sleep};
use smudge_core::widget::panel;
use smudge_test::Harness;

const MS: Duration = Duration::from_millis(1);

type Loads = Rc<RefCell<Vec<u32>>>;
type Slot<T> = Rc<RefCell<Option<T>>>;

/// Loads take `source` milliseconds, return ten times that, and fail for an
/// odd source.
fn mounted(source: &RwSignal<u32>) -> (Harness, Resource<u32, String>, Loads) {
    let loads = Loads::default();
    let made: Slot<Resource<u32, String>> = Slot::default();
    let (source, started, keep) = (source.clone(), Rc::clone(&loads), Rc::clone(&made));
    let harness = Harness::new(20.0, 20.0, 1.0, move || {
        let data = resource(
            move || source.get(),
            move |source| {
                started.borrow_mut().push(source);
                async move {
                    sleep(source * MS).await;
                    match source % 2 {
                        0 => Ok(source * 10),
                        _ => Err(format!("{source} is odd")),
                    }
                }
            },
        );
        keep.replace(Some(data));
        panel()
    });
    let data = made.take().expect("the build ran");
    (harness, data, loads)
}

#[test]
fn a_new_source_replaces_the_load_that_runs() {
    let source = RwSignal::new(100);
    let (mut harness, data, loads) = mounted(&source);
    harness.frame();
    assert_eq!(
        (data.state(), data.latest()),
        (ResourceState::Loading, None)
    );
    harness.advance(50 * MS);
    source.set(20);
    harness.frame();
    harness.frame();
    harness.advance(20 * MS);
    assert_eq!(data.state(), ResourceState::Ready);
    assert_eq!(data.latest(), Some(200));
    harness.advance(200 * MS);
    assert_eq!(data.latest(), Some(200), "the first load never ends");
    assert_eq!(*loads.borrow(), [100, 20]);
}

#[test]
fn a_failed_load_keeps_the_value_and_the_next_one_clears_the_error() {
    let source = RwSignal::new(10);
    let (mut harness, data, loads) = mounted(&source);
    harness.frame();
    harness.advance(10 * MS);
    assert_eq!(data.latest(), Some(100));

    source.set(11);
    harness.frame();
    assert_eq!(data.state(), ResourceState::Refreshing);
    harness.frame();
    harness.advance(11 * MS);
    assert_eq!(data.state(), ResourceState::Failed);
    assert_eq!(data.latest(), Some(100));
    assert_eq!(data.error().as_deref(), Some("11 is odd"));

    data.refetch();
    harness.frame();
    assert_eq!(data.state(), ResourceState::Refreshing);
    assert!(data.error().is_some(), "it stays until the load ends");
    source.set(12);
    harness.frame();
    harness.frame();
    harness.advance(12 * MS);
    assert_eq!((data.latest(), data.error()), (Some(120), None));
    assert_eq!(data.state(), ResourceState::Ready);
    assert_eq!(*loads.borrow(), [10, 11, 11, 12]);
}

#[test]
fn asking_again_loads_the_same_source() {
    let source = RwSignal::new(10);
    let (mut harness, data, loads) = mounted(&source);
    harness.frame();
    harness.advance(10 * MS);
    data.refetch();
    harness.frame();
    harness.frame();
    harness.advance(10 * MS);
    assert_eq!(data.state(), ResourceState::Ready);
    assert_eq!(*loads.borrow(), [10, 10]);
}

#[test]
fn signals_that_a_load_reads_start_no_load() {
    let runs = Rc::new(RefCell::new(0));
    let read = RwSignal::new(1);
    let (counted, input) = (Rc::clone(&runs), read.clone());
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        let _data = resource(
            || (),
            move |()| {
                *counted.borrow_mut() += 1;
                let value = input.get();
                async move { Ok::<_, ()>(value) }
            },
        );
        panel()
    });
    harness.frame();
    harness.settle();
    read.set(2);
    harness.frame();
    harness.frame();
    assert_eq!(*runs.borrow(), 1);
}

#[test]
fn the_fallback_shows_until_the_first_load_ends_and_never_again() {
    let source = RwSignal::new(11);
    let builds: Rc<RefCell<HashMap<&str, u32>>> = Rc::default();
    let (from, counted) = (source.clone(), Rc::clone(&builds));
    let made: Slot<Resource<u32, ()>> = Slot::default();
    let keep = Rc::clone(&made);
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        let data = resource(
            move || from.get(),
            |source| async move {
                sleep(source * MS).await;
                if source % 2 == 0 { Ok(source) } else { Err(()) }
            },
        );
        keep.replace(Some(data.clone()));
        let (first, then) = (Rc::clone(&counted), counted);
        panel().child(loading(
            &data,
            move || {
                *first.borrow_mut().entry("fallback").or_default() += 1;
                panel()
            },
            move || {
                *then.borrow_mut().entry("view").or_default() += 1;
                panel()
            },
        ))
    });
    let data = made.take().expect("the build ran");
    let built = |name| builds.borrow().get(name).copied().unwrap_or(0);
    harness.frame();
    assert_eq!((built("fallback"), built("view")), (1, 0));
    harness.advance(11 * MS);
    assert_eq!(data.state(), ResourceState::Failed);
    assert_eq!((built("fallback"), built("view")), (1, 1));
    for next in [12, 14] {
        source.set(next);
        harness.frame();
        assert_eq!(data.state(), ResourceState::Refreshing);
        harness.frame();
        harness.advance(next * MS);
        assert_eq!(data.latest(), Some(next));
    }
    assert_eq!((built("fallback"), built("view")), (1, 1));
}

#[test]
fn only_the_newest_request_runs_once_the_input_rests() {
    let asked = Loads::default();
    let shown = RwSignal::new(true);
    let input = RwSignal::new(1u32);
    let made = Slot::default();
    let (keep, log) = (Rc::clone(&made), Rc::clone(&asked));
    let (visible, typed) = (shown.clone(), input.clone());
    let mut harness = Harness::new(20.0, 20.0, 1.0, move || {
        panel().child(show(
            move || visible.get(),
            move || {
                let log = Rc::clone(&log);
                let found = latest(100 * MS, move |input: u32| {
                    log.borrow_mut().push(input);
                    async move {
                        sleep(50 * MS).await;
                        input * 10
                    }
                });
                keep.replace(Some(found.clone()));
                let typed = typed.clone();
                RenderEffect::new(move || found.run(typed.get()));
                panel()
            },
        ))
    });
    harness.frame();
    let found = made.take().expect("the view was built");
    harness.frame();
    harness.advance(99 * MS);
    input.set(2);
    harness.frame();
    harness.frame();
    harness.advance(99 * MS);
    assert!(asked.borrow().is_empty());
    harness.advance(MS);
    assert_eq!(*asked.borrow(), [2]);

    input.set(3);
    harness.frame();
    harness.frame();
    harness.advance(60 * MS);
    assert_eq!(found.value(), None, "the older one was cancelled");
    harness.advance(40 * MS);
    harness.advance(50 * MS);
    assert_eq!(found.value(), Some(30));

    input.set(4);
    harness.frame();
    shown.set(false);
    harness.frame();
    harness.advance(200 * MS);
    found.run(5);
    harness.advance(200 * MS);
    harness.advance(200 * MS);
    assert_eq!(*asked.borrow(), [2, 3], "they end with the view");
}
