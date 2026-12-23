//! Views of Android in a list, with content of the app beside, below and above
//! them. `check/Hosted.java` of the app knows the places and the colors, and
//! says what to change.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge::android::bridge::{bridge, hosted_view};
use smudge::core::element::Placement;
use smudge::core::style::{Edges, Length};
use smudge::core::timer;
use smudge::prelude::*;
use smudge::widgets::{menu, menu_item, toast_host_at};

const MARK: Color = Color::rgb(0, 200, 10);
const ABOVE: Color = Color::rgb(200, 0, 200);
const DIALOG: Color = Color::rgb(40, 90, 220);

fn at(left: f32, top: f32) -> Element<Panel> {
    panel().absolute().inset(Edges {
        left: px(left),
        top: px(top),
        right: Length::Auto,
        bottom: Length::Auto,
    })
}

fn slot(content: impl IntoElement + 'static) -> Element<Panel> {
    let mark = panel().width(px(20.0)).height(pct(100.0)).background(MARK);
    row()
        .height(px(160.0))
        .shrink(0.0)
        .child(mark)
        .child(content)
}

/// Shows two views, and does what the events of their handler say.
pub fn scene() -> impl IntoElement + 'static {
    let views = bridge("dev.smudge.echo.Views");
    let (plain, surface) = (views.view("plain"), views.view("surface"));
    let plain = Rc::new(RefCell::new(Some(plain)));
    let kept = Rc::clone(&plain);
    let (there, faded) = (RwSignal::new(true), RwSignal::new(false));
    let (beats, open) = (RwSignal::new(false), RwSignal::new(false));
    let failing = RwSignal::new(false);
    let fails = failing.clone();
    let bad = ["measure", "layout", "draw"].map(|name| views.view(name));
    let toasts = Toasts::new();
    let (shown, fades, beating) = (there.clone(), faded.clone(), beats.clone());
    let (dialog, told) = (open.clone(), toasts.clone());
    views.on_event(move |command| match command {
        b"away" => there.set(false),
        b"back" => there.set(true),
        b"fade" => faded.set(true),
        b"whole" => faded.set(false),
        b"beat" => beats.set(true),
        b"rest" => beats.set(false),
        b"bad" => failing.set(true),
        b"dialog" => open.set(true),
        b"closed" => open.set(false),
        b"toast" => (0..4).for_each(|at| told.show(format!("Saved page {at} of this app"))),
        b"drop" => {
            there.set(false);
            kept.take();
        }
        _ => {}
    });
    let first = show(
        move || shown.get(),
        move || {
            let view = plain
                .borrow()
                .clone()
                .expect("only the last event drops it");
            hosted_view(&view).width(px(260.0)).height(pct(100.0))
        },
    );
    let list = column()
        .child(slot(first).opacity(move || if fades.get() { 0.5 } else { 1.0 }))
        .child(panel().height(px(20.0)).shrink(0.0))
        .child(slot(
            hosted_view(&surface).width(px(260.0)).height(pct(100.0)),
        ))
        .child(panel().height(px(900.0)).shrink(0.0));
    let items = || {
        (0..4)
            .map(|at| menu_item(format!("Item {at}"), || {}))
            .collect()
    };
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(Color::rgb(30, 30, 30))
        .child(
            at(20.0, 100.0)
                .width(px(300.0))
                .height(px(300.3))
                .child(scroll(list).width(pct(100.0)).height(pct(100.0))),
        )
        .child(
            at(280.0, 80.0)
                .width(px(20.0))
                .height(px(400.0))
                .background(ABOVE),
        )
        .child(at(60.0, 60.0).child(menu("Menu", items)))
        .child(show(move || beating.get(), beat))
        .child(show(
            move || fails.get(),
            move || {
                let slots = bad
                    .iter()
                    .map(|view| hosted_view(view).width(px(40.0)).height(px(20.0)));
                at(20.0, 560.0).child(row().children(slots))
            },
        ))
        .child(modal(dialog, || {
            panel()
                .width(px(120.0))
                .height(px(400.0))
                .background(DIALOG)
        }))
        .child(toast_host_at(&toasts, Placement::TopLeft))
}

/// A square over the first view that changes its color all the time.
fn beat() -> impl IntoElement + 'static {
    let on = RwSignal::new(false);
    let turns = on.clone();
    timer::every(Duration::from_millis(30), move || {
        turns.update(|on| *on = !*on);
    })
    .detach();
    let color = move || Color::rgb(0, 0, if on.get() { 255 } else { 100 }).into();
    at(250.0, 120.0)
        .width(px(20.0))
        .height(px(20.0))
        .background(color)
}
