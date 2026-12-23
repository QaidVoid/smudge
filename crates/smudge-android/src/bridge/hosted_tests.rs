use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::element::show;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;

use super::{HostedView, hosted_view};
use crate::bridge::{BRIDGES, END_VIEW, VIEW, bridge};
use crate::host::Host;
use crate::{run, wire};

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The phone, whose app shows one view while a signal says so.
struct Phone {
    host: Host,
    app: Rc<RefCell<Option<App>>>,
}

/// What the test changes in the app.
struct App {
    owner: Owner,
    /// The scope that made the view.
    scope: Option<Owner>,
    view: Option<HostedView>,
    shown: RwSignal<bool>,
    opacity: RwSignal<f32>,
}

impl Phone {
    fn new() -> Phone {
        LOG.take();
        let app = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&app);
        let main = move || {
            let kept = Rc::clone(&kept);
            let build = move || {
                let owner = Owner::current().expect("the app has a scope");
                let scope = owner.child();
                let view = scope.with(|| bridge("com.example.Maps").view("city"));
                let (shown, opacity) = (RwSignal::new(true), RwSignal::new(1.0));
                let (shows, fades, slot) = (shown.clone(), opacity.clone(), view.clone());
                kept.replace(Some(App {
                    owner,
                    scope: Some(scope),
                    view: Some(view),
                    shown,
                    opacity,
                }));
                panel().opacity(move || fades.get()).child(show(
                    move || shows.get(),
                    move || hosted_view(&slot).width(px(50.0)).height(px(20.0)),
                ))
            };
            run::run(WindowOptions::default(), build).expect("the options are sound");
        };
        let log = |line: &str| LOG.with_borrow_mut(|log| log.push(String::from(line)));
        let mut host = Host::new(main, log).expect("a pair of sockets");
        host.create(1, 200, 100, 2.0);
        host.started(1);
        let mut phone = Phone { host, app };
        phone.frame();
        phone
    }

    fn frame(&mut self) {
        self.host.frame(1, 0);
    }

    /// Changes something, and draws it.
    fn change(&mut self, change: impl FnOnce(&mut App)) {
        let mut app = self.app.borrow_mut();
        let app_now = app.as_mut().expect("the app runs");
        let owner = app_now.owner.clone();
        owner.with(|| change(app_now));
        drop(app);
        self.host.woke();
        self.frame();
    }

    /// The places of the last picture.
    fn places(&self) -> Vec<Vec<i32>> {
        let ints = self.host.integers();
        let records = &ints[ints[wire::BITMAPS] as usize..ints[wire::INTS] as usize];
        records.chunks(7).map(<[i32]>::to_vec).collect()
    }

    /// The kind and the number of the view in each wish of the app.
    fn wishes(&mut self) -> Vec<(i32, i32)> {
        let mut wishes = Vec::new();
        while self.host.bridge().1 > 0 {
            let record = BRIDGES.with(|bridges| bridges.taken.borrow().clone());
            let number = |at: usize| {
                let part = record[at..at + 4].try_into().expect("four bytes");
                i32::from_ne_bytes(part)
            };
            wishes.push((number(0), number(8)));
        }
        wishes.retain(|(kind, _)| [VIEW, END_VIEW].contains(kind));
        wishes
    }
}

#[test]
fn an_element_that_goes_and_comes_back_keeps_its_view() {
    let mut phone = Phone::new();
    let [(VIEW, number)] = phone.wishes()[..] else {
        panic!("Java hears of one view");
    };
    let place = vec![wire::PLACE, number, 0, 0, 100, 40, 1];
    assert_eq!(phone.places(), std::slice::from_ref(&place));
    phone.change(|app| app.shown.set(false));
    assert!(phone.places().is_empty());
    phone.change(|app| app.shown.set(true));
    assert_eq!(phone.places(), [place]);
    assert!(phone.wishes().is_empty());
}

#[test]
fn a_view_ends_once_when_its_last_name_is_dropped() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| app.view = None);
    assert!(phone.wishes().is_empty(), "the element still has it");
    phone.host.destroyed(1, true);
    assert!(phone.wishes().is_empty(), "the end of the app says it all");

    let mut phone = Phone::new();
    let other = phone.wishes()[0].1;
    assert_ne!(number, other);
    phone.change(|app| {
        let spare = bridge("com.example.Maps").view("lake");
        drop(spare.clone());
        app.view = Some(spare);
    });
    let spare = phone.wishes()[0].1;
    phone.change(|app| app.view = None);
    assert_eq!(phone.wishes(), [(END_VIEW, spare)]);
    phone.change(|_| {});
    assert!(phone.wishes().is_empty());
}

#[test]
fn a_view_whose_scope_is_gone_shows_nothing_and_harms_nothing() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| drop(app.scope.take()));
    assert_eq!(phone.wishes(), [(END_VIEW, number)]);
    phone.change(|app| app.shown.set(false));
    phone.change(|app| app.shown.set(true));
    assert!(phone.places().is_empty());
    assert!(phone.wishes().is_empty());
}

#[test]
fn a_view_that_fades_in_is_back_at_the_end_and_the_log_says_why_it_was_away() {
    let mut phone = Phone::new();
    let draws = |phone: &Phone| phone.places()[0][6];
    let mut seen = Vec::new();
    for opacity in [0.3, 0.8, 1.0] {
        phone.change(|app| app.opacity.set(opacity));
        seen.push(draws(&phone));
    }
    assert_eq!(seen, [0, 0, 1]);
    let log = LOG.take();
    assert_eq!(log.len(), usize::from(cfg!(debug_assertions)), "{log:?}");
}
