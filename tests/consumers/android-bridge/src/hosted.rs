//! Views of Android in a list, with content of the app beside, below and above
//! them. `check/Hosted.java` of the app knows the places and the colors, and
//! says what to change.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge::android::bridge::{Bridge, HostedView, bridge, hosted_view};
use smudge::core::element::Placement;
use smudge::core::style::{Edges, Length};
use smudge::core::timer;
use smudge::core::window::keyboard_inset;
use smudge::prelude::*;
use smudge::widgets::{Toast, menu, menu_item, toast_host_at, virtual_list_keyed};

const EVEN: Color = Color::rgb(0x30, 0x60, 0xf0);
const ODD: Color = Color::rgb(0xf0, 0xa0, 0x30);
const MARK: Color = Color::rgb(0, 200, 10);
const ABOVE: Color = Color::rgb(200, 0, 200);
const BELOW: Color = Color::rgb(200, 100, 0);
const PRESSED: Color = Color::rgb(0, 220, 220);
const PLAIN: Color = Color::rgb(90, 90, 90);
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

/// Shows the view `name` in this size.
pub fn sized(name: &str, width: f32, height: f32) -> impl IntoElement + 'static {
    hosted_view(&bridge("dev.smudge.echo.Views").view(name))
        .width(px(width))
        .height(px(height))
        .shrink(0.0)
}

/// Shows four views or a list of them, and does what the events of their handler say.
pub fn scene() -> impl IntoElement + 'static {
    let views = bridge("dev.smudge.echo.Views");
    let (plain, surface) = (views.view("plain"), views.view("surface"));
    let plain = Rc::new(RefCell::new(Some(plain)));
    let kept = Rc::clone(&plain);
    let late = hosted_view(&views.view("late"))
        .width(px(260.0))
        .min_height(px(30.0));
    let foot = panel()
        .absolute()
        .inset(move || Edges {
            left: px(20.0),
            top: Length::Auto,
            right: Length::Auto,
            bottom: px(keyboard_inset() + 40.0),
        })
        .child(
            hosted_view(&views.view("foot"))
                .width(px(260.0))
                .height(px(20.0)),
        );
    let field = || {
        text_input(RwSignal::new(String::new()))
            .width(px(110.0))
            .height(px(36.0))
            .background(ABOVE)
    };
    let (writable, pushed) = (RwSignal::new(true), RwSignal::new(false));
    let (writes_here, pushes) = (writable.clone(), pushed.clone());
    let below = panel().height(px(10.0)).background(BELOW);
    let (there, faded) = (RwSignal::new(true), RwSignal::new(false));
    let (beats, open) = (RwSignal::new(false), RwSignal::new(false));
    let (pressed, fielded) = (RwSignal::new(false), RwSignal::new(false));
    let (presses, press, writes) = (pressed.clone(), pressed.clone(), fielded.clone());
    let (dialogs, toasted, chosen) = (pressed.clone(), pressed.clone(), pressed.clone());
    let (swing, written) = (views.clone(), views.view("field"));
    let (failing, swinging) = (RwSignal::new(false), RwSignal::new(false));
    let (fails, swings) = (failing.clone(), swinging.clone());
    let bad = ["measure", "layout", "draw", "touch"].map(|name| views.view(name));
    let listed = RwSignal::new(false);
    let lists = listed.clone();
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
        b"unpressed" => pressed.set(false),
        b"field" => fielded.set(true),
        b"unwritten" => writable.set(false),
        b"written" => writable.set(true),
        b"push" => pushed.set(true),
        b"pull" => pushed.set(false),
        b"swing" => swinging.set(true),
        b"still" => swinging.set(false),
        b"dialog" => open.set(true),
        b"rows" => listed.set(true),
        b"closed" => open.set(false),
        b"toast" => (0..4).for_each(|at| {
            let press = toasted.clone();
            let text = format!("Saved page {at} of this app");
            told.show_toast(Toast::new(text).on_press(move || press.set(true)));
        }),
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
        .child(
            panel()
                .height(move || px(if pushes.get() { 40.0 } else { 0.0 }))
                .shrink(0.0),
        )
        .child(
            slot(first)
                .opacity(move || if fades.get() { 0.5 } else { 1.0 })
                .on_press(move || press.set(true)),
        )
        .child(panel().height(px(20.0)).shrink(0.0))
        .child(slot(
            hosted_view(&surface).width(px(260.0)).height(pct(100.0)),
        ))
        .child(panel().height(px(900.0)).shrink(0.0));
    let items = move || {
        let item = |at| {
            let press = chosen.clone();
            menu_item(format!("Item {at}"), move || press.set(true))
        };
        (0..4).map(item).collect()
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
        .child(at(20.0, 420.0).child(column().child(late).child(below)))
        .child(foot)
        .child(at(160.0, 56.0).child(show(move || writes_here.get(), field)))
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
        .child(show(
            move || swings.get(),
            move || at(320.0, 420.0).child(hosted_view(&swing.view("swing")).width(px(20.0))),
        ))
        .child(show(
            move || writes.get(),
            move || at(302.0, 480.0).child(hosted_view(&written).width(px(96.0)).height(px(48.0))),
        ))
        .child(
            at(330.0, 60.0)
                .width(px(20.0))
                .height(px(20.0))
                .background(move || if presses.get() { PRESSED } else { ABOVE }.into()),
        )
        .child(modal(dialog, move || {
            let press = dialogs.clone();
            panel()
                .width(px(120.0))
                .height(px(600.0))
                .background(DIALOG)
                .on_press(move || press.set(true))
        }))
        .child(show(move || lists.get(), move || rows(&views)))
        .child(toast_host_at(&toasts, Placement::TopLeft))
}

/// A list over the whole window that mounts only the rows in sight. Each row
/// has a view and, beside it, the same color drawn by the app.
fn rows(views: &Bridge) -> Element<Panel> {
    colored(views, 200, "row", 1)
}

/// A list of colored rows, one in `every` of them with a view of this `kind`.
/// `check/Step.java` flings it and compares the views with the colors beside
/// them. A row without a view is gray.
pub fn list(kind: &'static str, every: usize) -> impl IntoElement + 'static {
    colored(&bridge("dev.smudge.echo.Views"), 1000, kind, every)
}

fn colored(views: &Bridge, count: usize, kind: &str, every: usize) -> Element<Panel> {
    let named = |row: usize| {
        let view = (row % every == 0).then(|| views.view(&format!("{kind} {row}")));
        (row, view)
    };
    let rows: Rc<[(usize, Option<HostedView>)]> = (0..count).map(named).collect();
    let list = virtual_list_keyed(
        move || Rc::clone(&rows),
        |(row, _)| *row,
        70.0,
        |(number, view)| {
            let color = if number % 2 == 0 { EVEN } else { ODD };
            let content = view.as_ref().map(hosted_view);
            let color = if content.is_some() { color } else { PLAIN };
            let mark = panel().width(px(20.0)).height(pct(100.0)).background(color);
            row()
                .height(px(61.0 + 10.0 * (number % 3) as f32))
                .shrink(0.0)
                .child(mark)
                .children(content.map(|view| view.width(px(260.0)).height(pct(100.0))))
        },
    );
    at(0.0, 0.0)
        .width(pct(100.0))
        .height(pct(100.0))
        .background(Color::rgb(30, 30, 30))
        .child(
            at(20.0, 100.0)
                .width(px(300.0))
                .height(px(500.3))
                .child(list.width(pct(100.0)).height(pct(100.0))),
        )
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
