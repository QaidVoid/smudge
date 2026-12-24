use std::cell::RefCell;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::element::{Element, IntoElement, Placement, show};
use smudge_core::geometry::{Color, Rect};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::style::{Direction, Edges, Length, Overflow, px};
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;
use smudge_text::label;
use smudge_widgets::{Toast, Toasts, column, modal, scroll, toast_host_at};

use super::{HostedView, hosted_view};
use crate::bridge::{BRIDGES, END_VIEW, MEASURE, VIEW, bridge};
use crate::host::Host;
use crate::motion::Motion;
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
    /// How high the content before the view is.
    above: RwSignal<Length>,
    width: RwSignal<Length>,
    height: RwSignal<Length>,
    room: RwSignal<Length>,
    opacity: RwSignal<f32>,
    /// What the card around the view does with what does not fit.
    card: RwSignal<Overflow>,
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
                let (height, room) = (RwSignal::new(px(20.0)), RwSignal::new(Length::Auto));
                let (width, above) = (RwSignal::new(px(50.0)), RwSignal::new(px(0.0)));
                let before = above.clone();
                let card = RwSignal::new(Overflow::Visible);
                let cuts = card.clone();
                let (shows, fades, slot) = (shown.clone(), opacity.clone(), view.clone());
                let (high, least, wide) = (height.clone(), room.clone(), width.clone());
                kept.replace(Some(App {
                    owner,
                    scope: Some(scope),
                    view: Some(view),
                    shown,
                    above,
                    width,
                    height,
                    room,
                    opacity,
                    card,
                }));
                panel()
                    .direction(Direction::Column)
                    .opacity(move || fades.get())
                    .child(panel().height(move || before.get()).shrink(0.0))
                    .child(
                        panel()
                            .direction(Direction::Column)
                            .shrink(0.0)
                            .overflow(move || cuts.get())
                            .child(show(
                                move || shows.get(),
                                move || {
                                    let (high, least) = (high.clone(), least.clone());
                                    let wide = wide.clone();
                                    hosted_view(&slot)
                                        .width(move || wide.get())
                                        .height(move || high.get())
                                        .min_height(move || least.get())
                                },
                            )),
                    )
            };
            run::run(WindowOptions::default().languages(["en", "ar"]), build)
                .expect("the options are sound");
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
        records.chunks(9).map(<[i32]>::to_vec).collect()
    }

    /// The widths at which the app wants to know how high its view is.
    fn asked(&mut self) -> Vec<i32> {
        let wishes = self.records().into_iter();
        let asked = wishes.filter(|record| record[0] == MEASURE);
        asked.map(|record| record[1]).collect()
    }

    /// The kind and the number of the view in each wish of the app.
    fn wishes(&mut self) -> Vec<(i32, i32)> {
        let wishes = self.records().into_iter();
        let views = wishes.filter(|record| [VIEW, END_VIEW].contains(&record[0]));
        views.map(|record| (record[0], record[2])).collect()
    }

    /// The first three numbers of each wish of the app.
    fn records(&mut self) -> Vec<[i32; 3]> {
        let mut records = Vec::new();
        while self.host.bridge().1 > 0 {
            let record = BRIDGES.with(|bridges| bridges.taken.borrow().clone());
            records.push([0, 4, 8].map(|at| {
                let part = record[at..at + 4].try_into().expect("four bytes");
                i32::from_ne_bytes(part)
            }));
        }
        records
    }
}

#[test]
fn an_element_that_goes_and_comes_back_keeps_its_view() {
    let mut phone = Phone::new();
    let [(VIEW, number)] = phone.wishes()[..] else {
        panic!("Java hears of one view");
    };
    let place = vec![wire::PLACE, number, 0, 0, 100, 40, 1, 0, 0];
    assert_eq!(phone.places(), std::slice::from_ref(&place));
    phone.change(|app| app.shown.set(false));
    assert!(phone.places().is_empty());
    phone.change(|app| app.shown.set(true));
    assert_eq!(phone.places(), [place]);
    assert!(phone.wishes().is_empty());
}

#[test]
fn a_view_is_mirrored_with_the_app_around_it() {
    let mut phone = Phone::new();
    let mut speak = |languages: &str| {
        phone.host.locale(languages, languages, true, None);
        phone.frame();
        phone.places()[0][2..].to_vec()
    };
    assert_eq!(speak("en-US"), [0, 0, 100, 40, 1, 0, 0]);
    assert_eq!(speak("ar-EG"), [100, 0, 200, 40, 1, 0, 1]);
    assert_eq!(speak("en-US"), [0, 0, 100, 40, 1, 0, 0]);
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

#[test]
fn a_view_without_a_height_gets_the_one_it_asks_for_and_keeps_its_room() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    let says = |phone: &mut Phone, pixels| {
        phone.host.view_height(number, 100, pixels);
        let asks = phone.host.requests() & wire::FRAME != 0;
        phone.frame();
        let height = phone.places()[0][5];
        (asks, height)
    };
    assert_eq!(says(&mut phone, 60).1, 40, "a height of the app counts");
    phone.change(|app| app.height.set(Length::Auto));
    assert_eq!(phone.places()[0][2..], [0, 0, 100, 60, 1, 100, 0]);
    assert_eq!(says(&mut phone, 90), (true, 90));
    assert_eq!(says(&mut phone, 90), (false, 90));
    assert_eq!(says(&mut phone, 91), (true, 92), "no row is cut off");
    phone.change(|app| app.room.set(px(50.0)));
    assert_eq!(says(&mut phone, 20), (true, 100));
    assert_eq!(says(&mut phone, 130), (true, 130));
    assert_eq!(says(&mut phone, -1).1, 100);
    phone.change(|app| drop(app.scope.take()));
    phone.host.view_height(number, 100, 70);
}

#[test]
fn an_element_without_a_height_asks_once_at_each_width_even_where_nothing_changes_on_screen() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| app.shown.set(false));
    phone.change(|app| app.height.set(Length::Auto));
    assert!(phone.asked().is_empty());
    phone.change(|app| app.shown.set(true));
    assert_eq!(phone.asked(), [100]);
    phone.change(|app| app.room.set(px(5.0)));
    assert!(phone.asked().is_empty());

    phone.host.view_height(number, 100, 60);
    phone.frame();
    phone.change(|app| app.width.set(px(80.0)));
    assert_eq!(phone.asked(), [160]);
    assert_eq!(phone.places()[0][4..6], [160, 60], "it waits as it was");
    phone.host.view_height(number, 100, 70);
    phone.frame();
    assert_eq!(phone.places()[0][5], 60, "that was for another width");
    phone.host.view_height(number, 160, 30);
    phone.frame();
    assert_eq!(phone.places()[0][5], 30);
    phone.change(|app| app.width.set(px(50.0)));
    assert_eq!(phone.asked(), [100]);
    assert_eq!(phone.places()[0][5], 70);
}

#[test]
fn an_element_right_after_the_part_in_sight_asks_for_its_height() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| app.shown.set(false));
    phone.change(|app| {
        app.height.set(Length::Auto);
        app.above.set(px(50.0));
    });
    phone.change(|app| app.shown.set(true));
    assert_eq!(phone.asked(), [100]);
    phone.host.view_height(number, 100, 60);
    phone.change(|app| app.above.set(px(40.0)));
    assert_eq!(phone.places()[0][2..], [0, 80, 100, 140, 1, 100, 0]);
}

#[test]
fn an_element_alone_in_a_card_that_cuts_asks_for_its_height() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| app.width.set(px(60.0)));
    assert!(phone.asked().is_empty(), "the layout knows it");
    phone.change(|app| app.shown.set(false));
    phone.change(|app| {
        app.width.set(px(50.0));
        app.height.set(Length::Auto);
        app.card.set(Overflow::Clip);
    });
    phone.change(|app| app.shown.set(true));
    assert_eq!(phone.asked(), [100]);
    phone.host.view_height(number, 100, 60);
    phone.frame();
    assert_eq!(phone.places()[0][2..], [0, 0, 100, 60, 1, 100, 0]);
    phone.host.view_height(number, 100, 0);
    phone.frame();
    phone.change(|app| app.width.set(px(80.0)));
    assert_eq!(phone.asked(), [160]);
}

#[test]
fn a_height_that_comes_back_to_a_fixed_width_is_not_that_of_another() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| app.height.set(Length::Auto));
    phone.host.view_height(number, 100, 60);
    phone.change(|app| app.height.set(px(20.0)));
    phone.change(|app| app.width.set(px(80.0)));
    assert_eq!(phone.asked(), [100]);
    phone.change(|app| app.height.set(Length::Auto));
    assert_eq!(phone.asked(), [160]);
}

#[test]
fn a_width_between_two_pixels_finds_its_height_again() {
    let mut phone = Phone::new();
    let number = phone.wishes()[0].1;
    phone.change(|app| app.height.set(Length::Auto));
    assert_eq!(phone.asked(), [100]);
    for (width, whole) in [(33.3, 66), (33.5, 68), (33.3, 66)] {
        phone.change(|app| app.width.set(px(width)));
        assert_eq!(phone.asked(), [whole]);
        phone.host.view_height(number, whole, 2 * whole);
        phone.frame();
        assert_eq!(phone.places()[0][4..6], [whole, 2 * whole]);
    }
}

/// A finger on the phone, in physical pixels.
fn finger(host: &mut Host, action: i32, y: f32) -> bool {
    host.motion(
        1,
        Motion {
            action,
            which: if action == wire::MOVED { -1 } else { 0 },
            buttons: 0,
            who: &[0, 1],
            times: &[0],
            axes: &[100.0, y, 1.0, 0.0, 0.0],
        },
    );
    host.requests() & wire::PANS != 0
}

/// Opens an app of 100 by 100 logical pixels. A finger scrolls its list, which
/// starts with a view 60 high if `hosts` says so, and a bar lies above the
/// rows from 30 to 40. A strip at the right that takes a mouse alone is above
/// the view too, as a scrollbar is. Returns how far the list is scrolled and
/// how often the bar was pressed.
fn list(hosts: bool) -> (Host, Rc<RefCell<f32>>, Rc<RefCell<i32>>) {
    let (offset, presses) = <(Rc<RefCell<f32>>, Rc<RefCell<i32>>)>::default();
    let (scrolled, pressed) = (Rc::clone(&offset), Rc::clone(&presses));
    let main = move || {
        let (scrolled, pressed) = (Rc::clone(&scrolled), Rc::clone(&pressed));
        let build = move || {
            let row = if hosts {
                let view = bridge("com.example.Maps").view("city");
                panel().child(hosted_view(&view).width(px(100.0)).height(px(60.0)))
            } else {
                panel().width(px(100.0)).height(px(60.0))
            };
            let bar = panel()
                .absolute()
                .inset(Edges {
                    left: px(0.0),
                    top: px(30.0),
                    right: px(0.0),
                    bottom: Length::Auto,
                })
                .height(px(10.0))
                .on_press(move || *pressed.borrow_mut() += 1);
            let area = panel()
                .width(px(100.0))
                .height(px(50.0))
                .overflow(Overflow::Clip)
                .on_pan(
                    || Rect::new(0.0, -100.0, 0.0, 100.0),
                    move |step| *scrolled.borrow_mut() += step.y,
                )
                .child(row);
            let strip = panel()
                .absolute()
                .inset(Edges {
                    left: Length::Auto,
                    top: px(0.0),
                    right: px(0.0),
                    bottom: Length::Auto,
                })
                .width(px(8.0))
                .height(px(30.0))
                .on_press(|| {})
                .passes_fingers();
            panel().child(area).child(bar).child(strip)
        };
        run::run(WindowOptions::default(), build).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 200, 200, 2.0);
    host.started(1);
    host.frame(1, 0);
    (host, offset, presses)
}

#[test]
fn a_finger_reaches_a_view_through_a_scrollbar_and_a_mouse_does_not() {
    let (mut host, ..) = list(true);
    let number = host.view_at(1, 100.0, 40.0, true);
    finger(&mut host, wire::DOWN, 90.0);
    finger(&mut host, wire::UP, 90.0);
    for _ in 0..2 {
        assert_eq!(host.view_at(1, 196.0, 40.0, false), 0);
        assert_eq!(host.view_at(1, 196.0, 40.0, true), number);
    }
}

#[test]
fn a_finger_is_on_a_view_only_where_the_app_shows_it() {
    let (mut host, ..) = list(true);
    let number = host.view_at(1, 100.0, 40.0, true);
    assert_ne!(number, 0);
    assert_eq!(host.view_at(1, 100.0, 90.0, true), number);
    assert_eq!(host.view_at(1, 100.0, 70.0, true), 0, "the bar is above it");
    assert_eq!(
        host.view_at(1, 100.0, 110.0, true),
        0,
        "the list cuts it off"
    );
    assert_eq!(host.view_at(2, 100.0, 40.0, true), 0, "no such window");
    let (mut host, ..) = list(false);
    assert_eq!(host.view_at(1, 100.0, 40.0, true), 0);
}

#[test]
fn a_finger_that_moves_only_as_it_is_lifted_is_told_to_have_scrolled() {
    let (mut host, offset, _) = list(true);
    assert!(!finger(&mut host, wire::HANDED, 90.0));
    assert!(finger(&mut host, wire::UP, 20.0));
    assert!(*offset.borrow() > 0.0);
    host.destroyed(1, true);
}

#[test]
fn a_finger_that_came_down_on_a_view_scrolls_the_list_without_a_loss() {
    let (mut host, offset, presses) = list(true);
    assert!(!finger(&mut host, wire::HANDED, 90.0));
    assert!(!finger(&mut host, wire::MOVED, 84.0));
    assert!(finger(&mut host, wire::MOVED, 40.0), "the list has it now");
    assert!(finger(&mut host, wire::MOVED, 20.0));
    assert!(finger(&mut host, wire::UP, 20.0));
    let viewed = *offset.borrow();
    host.destroyed(1, true);

    let (mut host, offset, _) = list(false);
    for (action, y) in [(wire::DOWN, 90.0), (wire::MOVED, 84.0), (wire::MOVED, 40.0)] {
        assert!(
            !finger(&mut host, action, y),
            "an app without views is told nothing"
        );
    }
    finger(&mut host, wire::MOVED, 20.0);
    assert_eq!(*offset.borrow(), viewed);
    assert_eq!(*presses.borrow(), 0);
}

#[test]
fn an_app_without_a_view_draws_and_scrolls_as_if_there_were_none_to_have() {
    let places = |host: &Host| {
        let ints = host.integers();
        ints[wire::INTS] - ints[wire::BITMAPS]
    };
    for hosts in [false, true] {
        let (mut host, offset, _) = list(hosts);
        let mut asked = host.requests();
        assert_eq!(places(&host) > 0, hosts);
        let down = if hosts { wire::HANDED } else { wire::DOWN };
        for (action, y) in [(down, 90.0), (wire::MOVED, 40.0), (wire::UP, 20.0)] {
            finger(&mut host, action, y);
            asked |= host.requests();
            host.frame(1, 0);
            asked |= host.requests();
            assert_eq!(places(&host) > 0, hosts);
        }
        assert!(*offset.borrow() > 0.0);
        let of_views = wire::PANS | wire::BRIDGE;
        assert_eq!(asked & of_views, if hosts { of_views } else { 0 });
        host.destroyed(1, true);
    }
}

#[test]
fn a_view_that_claims_its_finger_keeps_the_list_still() {
    let (mut host, offset, _) = list(true);
    finger(&mut host, wire::HANDED, 90.0);
    finger(&mut host, wire::CANCEL, 90.0);
    assert!(!finger(&mut host, wire::MOVED, 20.0));
    assert_eq!(*offset.borrow(), 0.0);
}

/// An app with a view between two buttons, and with one in a dialog.
fn between(open: &RwSignal<bool>) -> Host {
    let open = open.clone();
    let main = move || {
        let open = open.clone();
        let build = move || {
            let maps = bridge("com.example.Maps");
            let view = |name| {
                hosted_view(&maps.view(name))
                    .width(px(50.0))
                    .height(px(20.0))
            };
            let button = || panel().focusable().width(px(50.0)).height(px(20.0));
            let over = maps.view("over");
            panel()
                .child(button())
                .child(view("city"))
                .child(button())
                .child(modal(open.clone(), move || {
                    panel().child(hosted_view(&over).width(px(50.0)).height(px(20.0)))
                }))
        };
        run::run(WindowOptions::default(), build).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.frame(1, 0);
    host
}

/// The hosted view that has the focus of the app, as Java reads it.
fn holder(host: &Host) -> i32 {
    host.integers()[wire::HOLDER]
}

/// Presses Tab, and returns the view that has the focus after it.
fn tab(host: &mut Host, back: bool) -> i32 {
    /// Android's number for the key.
    const TAB: i32 = 61;
    for action in [0, wire::KEY_UP] {
        host.key(1, 0, action, TAB, i32::from(back), 0);
    }
    holder(host)
}

#[test]
fn tab_stops_at_the_element_of_a_view_between_what_is_beside_it() {
    let mut host = between(&RwSignal::new(false));
    assert_eq!(tab(&mut host, false), 0);
    let view = tab(&mut host, false);
    assert_ne!(view, 0);
    assert_eq!(tab(&mut host, false), 0);
    assert_eq!(tab(&mut host, true), view);
    assert_eq!(tab(&mut host, true), 0);
}

#[test]
fn a_view_that_took_the_focus_has_it_in_the_app_unless_a_dialog_hides_it() {
    let open = RwSignal::new(false);
    let mut host = between(&open);
    tab(&mut host, false);
    let view = tab(&mut host, false);
    tab(&mut host, false);
    host.holds(1, view);
    assert_eq!(holder(&host), view);
    assert_eq!(tab(&mut host, false), 0, "it goes on from there");
    open.set(true);
    host.woke();
    host.frame(1, 0);
    host.holds(1, view);
    assert_ne!(holder(&host), view);
}

/// Opens an app that is 100 by 50 logical pixels, and draws it.
fn small<E: IntoElement + 'static>(build: impl Fn() -> E + Clone + 'static) -> Host {
    let main = move || {
        run::run(WindowOptions::default(), build.clone()).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.frame(1, 0);
    host
}

/// How the last picture draws its views.
fn drawn(host: &Host) -> Vec<i32> {
    let ints = host.integers();
    let records = &ints[ints[wire::BITMAPS] as usize..ints[wire::INTS] as usize];
    let places = records
        .chunks(9)
        .take_while(|record| record[0] == wire::PLACE);
    places.map(|record| record[6]).collect()
}

#[test]
fn a_dialog_with_nothing_to_focus_takes_the_keyboard_from_the_view_behind_it() {
    let open = RwSignal::new(false);
    let opens = open.clone();
    let mut host = small(move || {
        let view = bridge("com.example.Maps").view("city");
        let note = || panel().width(px(10.0)).height(px(10.0));
        panel()
            .child(hosted_view(&view).width(px(50.0)).height(px(20.0)))
            .child(modal(opens.clone(), note))
    });
    tab(&mut host, false);
    let mut turn = |to| {
        open.set(to);
        host.woke();
        for time in 0..100 {
            host.frame(1, time * 16_000_000);
        }
        (host.integers()[wire::STOP] != 0, drawn(&host))
    };
    assert_eq!(turn(false), (true, vec![1]));
    assert_eq!(turn(true), (false, vec![wire::COVERED]));
    assert_eq!(turn(false), (true, vec![1]));
}

#[test]
fn a_view_that_shows_behind_a_dialog_is_not_reached_through_an_element_in_it() {
    let open = RwSignal::new(false);
    let opens = open.clone();
    let mut host = small(move || {
        let view = bridge("com.example.Maps").view("city");
        let place = |view: &HostedView| hosted_view(view).width(px(50.0)).height(px(20.0));
        let behind = place(&view);
        panel()
            .child(behind)
            .child(modal(opens.clone(), move || panel().child(place(&view))))
    });
    open.set(true);
    host.woke();
    for time in 0..100 {
        host.frame(1, time * 16_000_000);
    }
    assert_eq!(drawn(&host), [wire::COVERED]);
}

#[test]
fn a_view_of_which_only_a_shared_row_of_pixels_shows_is_not_reached() {
    let above = RwSignal::new(px(0.0));
    let height = above.clone();
    let mut host = small(move || {
        let view = bridge("com.example.Maps").view("city");
        let height = height.clone();
        let list = panel()
            .direction(Direction::Column)
            .height(px(21.0))
            .overflow(Overflow::Clip)
            .child(panel().height(move || height.get()).shrink(0.0))
            .child(hosted_view(&view).height(px(20.0)).shrink(0.0));
        panel().direction(Direction::Column).child(list)
    });
    host.resized(1, 200, 100, 2.625);
    host.frame(1, 1);
    tab(&mut host, false);
    let number = holder(&host);
    assert_eq!(drawn(&host), [1]);
    above.set(px(21.0));
    host.woke();
    host.frame(1, 2);
    assert_eq!(drawn(&host), [wire::COVERED]);
    assert_eq!(holder(&host), number, "it keeps the keyboard");
}

#[test]
fn a_view_in_two_elements_has_the_focus_only_in_the_one_that_shows_it() {
    let mut host = small(|| {
        let view = bridge("com.example.Maps").view("city");
        let place = |view| hosted_view(view).width(px(50.0)).height(px(10.0));
        panel()
            .direction(Direction::Column)
            .child(place(&view))
            .child(place(&view))
    });
    let shown = tab(&mut host, false);
    let first = host.integers()[wire::STOP];
    assert_ne!(shown, 0);
    assert_eq!(tab(&mut host, false), 0);
    let second = host.integers()[wire::STOP];
    assert!(second != 0 && second != first);
    host.holds(1, shown);
    assert_eq!(host.integers()[wire::STOP], first);
}

#[test]
fn a_view_that_takes_the_focus_scrolls_nothing_and_tab_does() {
    let offset = RwSignal::new(0.0);
    let scrolled = offset.clone();
    let mut host = small(move || {
        let view = bridge("com.example.Maps").view("city");
        let (shift, scrolls) = (scrolled.clone(), scrolled.clone());
        panel()
            .direction(Direction::Column)
            .height(px(50.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || smudge_core::geometry::Point {
                x: 0.0,
                y: shift.get(),
            })
            .on_reveal(move |to| scrolls.set(to.y))
            .child(hosted_view(&view).height(px(40.0)).shrink(0.0))
            .child(panel().height(px(100.0)).shrink(0.0))
    });
    offset.set(30.0);
    host.woke();
    host.frame(1, 1);
    let number = host.view_at(1, 20.0, 10.0, true);
    assert_ne!(number, 0);
    host.holds(1, number);
    host.frame(1, 2);
    assert_eq!((holder(&host), offset.get()), (number, 30.0));
    host.holds(1, 0);
    tab(&mut host, false);
    host.frame(1, 3);
    assert_eq!((holder(&host), offset.get()), (number, 0.0));
}

#[test]
fn a_tap_where_a_view_does_not_show_goes_to_what_is_around_it() {
    let presses = <Rc<RefCell<i32>>>::default();
    let pressed = Rc::clone(&presses);
    let main = move || {
        let pressed = Rc::clone(&pressed);
        let build = move || {
            let view = bridge("com.example.Maps").view("city");
            let view = hosted_view(&view).width(px(80.0)).height(px(40.0));
            panel()
                .on_press(move || *pressed.borrow_mut() += 1)
                .child(view)
        };
        run::run(WindowOptions::default(), build).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.frame(1, 0);
    finger(&mut host, wire::DOWN, 20.0);
    finger(&mut host, wire::UP, 20.0);
    assert_eq!(presses.take(), 1);
}

/// What the app of [`banner`] can put over its view.
struct Above {
    dialog: RwSignal<bool>,
    menu: RwSignal<bool>,
    toasts: Toasts,
}

/// Opens an app of 200 by 200 logical pixels with a scrolled list of text around
/// a view that hides when something covers it, in a card with a border. Returns
/// what can lie over the view.
fn banner() -> (Host, Rc<Above>) {
    let kept = Rc::new(RefCell::new(None));
    let given = Rc::clone(&kept);
    let main = move || {
        let given = Rc::clone(&given);
        let build = move || {
            let above = Rc::new(Above {
                dialog: RwSignal::new(false),
                menu: RwSignal::new(false),
                toasts: Toasts::new(),
            });
            given.replace(Some(Rc::clone(&above)));
            let view = bridge("com.example.Ads").view("banner").hide_when_covered();
            let lines = |count| {
                let lines = (0..count).map(|line| label(format!("Line {line}")).into_any());
                lines.fold(column().shrink(0.0), Element::child)
            };
            let card = column()
                .shrink(0.0)
                .background(Color::rgb(240, 240, 240))
                .border(2.0)
                .border_color(Color::rgb(0, 0, 0))
                .child(hosted_view(&view).height(px(50.0)).shrink(0.0));
            let list = scroll(column().child(lines(1)).child(card).child(lines(40)));
            let dialog = modal(above.dialog.clone(), || {
                panel()
                    .width(px(20.0))
                    .height(px(20.0))
                    .background(Color::rgb(255, 255, 255))
            });
            panel()
                .direction(Direction::Column)
                .width(px(200.0))
                .height(px(200.0))
                .child(panel().height(px(20.0)).shrink(0.0).overlay(
                    above.menu.clone(),
                    Placement::Below,
                    || {
                        panel()
                            .width(px(60.0))
                            .height(px(90.0))
                            .background(Color::rgb(255, 255, 255))
                    },
                ))
                .child(list.grow(1.0))
                .child(dialog)
                .child(toast_host_at(&above.toasts, Placement::TopLeft))
        };
        run::run(WindowOptions::default(), build).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 400, 400, 2.0);
    host.started(1);
    host.frame(1, 0);
    let above = kept.take().expect("the app was built");
    (host, above)
}

/// Whether the last picture shows the only view.
fn shows(host: &Host) -> bool {
    let ints = host.integers();
    let at = ints[wire::BITMAPS] as usize;
    assert_eq!(ints[at], wire::PLACE);
    ints[at + 6] != 0
}

/// Runs the app for a time in which everything comes to rest, and returns the
/// different answers of [`shows`] on the way.
fn answers(host: &mut Host) -> Vec<bool> {
    let end = Instant::now() + Duration::from_millis(600);
    let mut answers = Vec::new();
    while Instant::now() < end {
        host.woke();
        host.frame(1, 0);
        answers.push(shows(host));
        thread::sleep(Duration::from_millis(5));
    }
    answers.dedup();
    answers
}

#[test]
fn a_view_in_a_scrolled_list_of_text_hides_neither_for_it_nor_for_its_bar() {
    let (mut host, _) = banner();
    assert_eq!(answers(&mut host), [true]);
    let top = |host: &Host| {
        let ints = host.integers();
        ints[ints[wire::BITMAPS] as usize + 3]
    };
    let before = top(&host);
    finger(&mut host, wire::DOWN, 300.0);
    finger(&mut host, wire::MOVED, 270.0);
    finger(&mut host, wire::MOVED, 250.0);
    assert_eq!(answers(&mut host), [true]);
    assert!(top(&host) < before, "the list scrolled");
    finger(&mut host, wire::UP, 250.0);
    assert_eq!(answers(&mut host), [true]);
}

#[test]
fn a_view_hides_once_for_what_opens_above_it_and_comes_back_once() {
    let (mut host, above) = banner();
    assert_eq!(answers(&mut host), [true]);
    let number = host.view_at(1, 100.0, 180.0, true);
    assert_ne!(number, 0);
    for open in [&above.dialog, &above.menu] {
        open.set(true);
        let hides = answers(&mut host);
        assert!(matches!(hides[..], [false] | [true, false]), "{hides:?}");
        open.set(false);
        let comes = answers(&mut host);
        assert!(matches!(comes[..], [true] | [false, true]), "{comes:?}");
    }
    assert_eq!(host.view_at(1, 390.0, 180.0, true), number);
    let toast = Toast::new("Saved").duration(Duration::from_millis(300));
    above.toasts.show_toast(toast);
    host.woke();
    host.frame(1, 0);
    assert_eq!(host.view_at(1, 390.0, 180.0, true), 0, "also beside it");
    assert_eq!(answers(&mut host), [false, true]);
    assert_eq!(host.view_at(1, 390.0, 180.0, true), number);
}
