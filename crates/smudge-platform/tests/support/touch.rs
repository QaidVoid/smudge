//! Fingers on the surfaces of a desktop shell, on a compositor that a check
//! scripts.

use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use smudge_core::element::Element;
use smudge_core::geometry::{Point, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::WindowAttributes;
use smudge_platform::run_with;
use smudge_widgets::{ScrollAxis, ScrollExt, ScrollView, button, scroll};
use wayland_server::protocol::wl_seat::Capability;
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::protocol::wl_touch::WlTouch;

use crate::keys::skip_to;
use crate::layers::{
    PLAIN, WIDE, assert_says, exit, listen_for, offer, said, settle, shown, start_with, strip,
};
use crate::linux::Check;
use crate::locks::{self, cover_on, covered};
use crate::popups::{close_menu, grab, grabs};
use crate::scripted::{Desk, Offer, Scripted};
use crate::server::Client;
use crate::toplevels::asked;
use crate::widgets::first_row;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "each_finger_stays_with_the_surface_it_went_down_on",
        each_finger_stays_with_the_surface_it_went_down_on,
    ),
    (
        "a_finger_scrolls_a_strip_and_flings_it",
        a_finger_scrolls_a_strip_and_flings_it,
    ),
    (
        "a_finger_scrolls_a_list_of_buttons_and_presses_none",
        a_finger_scrolls_a_list_of_buttons_and_presses_none,
    ),
    ("two_fingers_zoom", two_fingers_zoom),
    (
        "pinches_and_swipes_on_a_touchpad_are_gestures",
        pinches_and_swipes_on_a_touchpad_are_gestures,
    ),
    (
        "a_gesture_ends_when_its_touchpad_is_taken_away",
        a_gesture_ends_when_its_touchpad_is_taken_away,
    ),
    (
        "a_finger_reaches_an_ordinary_window",
        a_finger_reaches_an_ordinary_window,
    ),
    (
        "a_finger_is_where_it_is_at_every_scale",
        a_finger_is_where_it_is_at_every_scale,
    ),
    (
        "fingers_that_the_compositor_takes_do_nothing_more",
        fingers_that_the_compositor_takes_do_nothing_more,
    ),
    (
        "a_menu_opens_on_the_finger_that_asked_for_it",
        a_menu_opens_on_the_finger_that_asked_for_it,
    ),
    (
        "a_finger_that_is_gone_is_no_press",
        a_finger_that_is_gone_is_no_press,
    ),
    (
        "a_menu_names_the_seat_of_its_finger",
        a_menu_names_the_seat_of_its_finger,
    ),
    (
        "a_finger_elsewhere_closes_the_menu",
        a_finger_elsewhere_closes_the_menu,
    ),
    (
        "a_finger_that_ends_on_its_menu_stays_with_the_strip",
        a_finger_that_ends_on_its_menu_stays_with_the_strip,
    ),
    (
        "a_finger_works_the_menus_of_the_widgets",
        a_finger_works_the_menus_of_the_widgets,
    ),
    (
        "a_finger_outlives_the_menu_it_is_on",
        a_finger_outlives_the_menu_it_is_on,
    ),
    (
        "a_tap_gives_a_program_its_token",
        a_tap_gives_a_program_its_token,
    ),
    (
        "a_finger_moves_and_resizes_a_window",
        a_finger_moves_and_resizes_a_window,
    ),
    (
        "a_finger_works_the_frame_that_the_app_draws",
        a_finger_works_the_frame_that_the_app_draws,
    ),
    (
        "a_window_asks_for_the_front_with_its_finger",
        a_window_asks_for_the_front_with_its_finger,
    ),
    (
        "a_finger_behind_the_lock_is_let_go",
        a_finger_behind_the_lock_is_let_go,
    ),
    (
        "a_finger_works_on_what_locks_the_session",
        a_finger_works_on_what_locks_the_session,
    ),
    (
        "a_gesture_ends_with_the_lock_and_works_on_it",
        a_gesture_ends_with_the_lock_and_works_on_it,
    ),
];

/// The popups that the strip opens.
const MENU: &str = "open menu root below 10 4 40 20 100 60 grab";
const MORE: &str = "open more menu after 0 0 100 20 80 40 grab";

/// Longer than a finger rests before that is a long press.
const RESTED: Duration = Duration::from_millis(700);

/// Starts the client `name`, once its seats have touch screens.
fn start(compositor: &Scripted, name: &str) -> Client {
    let mut client = start_with(compositor, name, |_| {});
    let screens = compositor.with(|desk| desk.screens());
    for at in 0..screens {
        shown(compositor, at);
    }
    settle(compositor, &mut client);
    equip(compositor, true);
    settle(compositor, &mut client);
    client
}

/// Lets each seat have a touch screen or none, and waits until the client knows.
pub(crate) fn equip(compositor: &Scripted, touches: bool) {
    let count = compositor.with(move |desk| {
        let mut devices = Capability::Pointer | Capability::Keyboard;
        devices.set(Capability::Touch, touches);
        desk.equip(devices);
        desk.keyboards()
    });
    compositor.wait("the client ignores its touch screens", move |desk| {
        let there = desk.touches();
        (there == if touches { count } else { 0 }).then_some(())
    });
}

/// Puts the finger `id` down with `serial` at a place on a surface.
pub(crate) fn down(serial: u32, id: i32, x: f64, y: f64) -> impl Fn(&WlTouch, &WlSurface) {
    move |touch, surface| touch.down(serial, serial, surface, id, x, y)
}

/// Moves the finger `id` at a time in milliseconds.
fn drag(time: u32, id: i32, x: f64, y: f64) -> impl Fn(&WlTouch, &WlSurface) {
    move |touch, _| touch.motion(time, id, x, y)
}

fn up(serial: u32, id: i32) -> impl Fn(&WlTouch, &WlSurface) {
    move |touch, _| touch.up(serial, serial, id)
}

/// Taps on the surface numbered `on` at `x`, with `serial` and the next one.
fn tap(desk: &mut Desk, on: usize, x: f64, serial: u32) {
    desk.touch(on, down(serial, 0, x, 5.0));
    desk.touch(on, up(serial + 1, 0));
}

fn each_finger_stays_with_the_surface_it_went_down_on() -> Result<(), String> {
    for seat in [9, 5, 1] {
        let offer = Offer {
            seat,
            ..offer(&[PLAIN, WIDE])
        };
        let compositor = Scripted::start(&format!("fingers-{seat}"), offer);
        let mut client = start(&compositor, "listens");
        let names = crate::layers::strips(&compositor, 2);
        compositor.with(move |desk| {
            desk.touch(0, down(1, 4, 5.0, 6.0));
            desk.touch(1, down(2, 0, 7.5, 8.0));
            if seat >= 6 {
                desk.touch(1, |touch, _| {
                    touch.shape(0, 3.0, 2.0);
                    touch.orientation(0, 45.0);
                });
            }
            desk.touch(0, drag(3, 4, 9.0, 700.0));
            desk.touch(1, up(4, 0));
            desk.touch(0, drag(5, 9, 1.0, 1.0));
            desk.touch(0, up(6, 9));
            desk.touch(0, up(7, 4));
            desk.touch(0, down(8, 0, 1.0, 1.0));
            desk.touch(0, down(9, 0, 2.0, 2.0));
        });
        let heard = said(&compositor, &mut client);
        let [one, other] = names[..] else {
            panic!("{names:?}");
        };
        let wanted = [
            format!("{one} down 5 6"),
            format!("{other} down 7.5 8"),
            format!("{other} up 7.5 8"),
            format!("{one} up 9 700"),
            format!("{one} down 1 1"),
            format!("{one} cancelled"),
            format!("{one} down 2 2"),
        ];
        assert_eq!(heard, wanted, "seat {seat}");
        assert!(client.finish());
    }
    Ok(())
}

/// The times say how fast the finger was, although its events come together. They
/// start over at zero on the way.
fn a_finger_scrolls_a_strip_and_flings_it() -> Result<(), String> {
    let compositor = Scripted::start("fling", offer(&[PLAIN]));
    let mut client = start(&compositor, "wide-strip");
    let time = |after: u32| (u32::MAX - 50).wrapping_add(after);
    compositor.with(move |desk| {
        desk.touch(0, move |touch, surface| {
            touch.down(1, time(0), surface, 0, 300.0, 5.0);
        });
        for step in 1..=10_u32 {
            let x = 300.0 - 20.0 * f64::from(step);
            desk.touch(0, drag(time(10 * step), 0, x, 5.0));
        }
    });
    settle(&compositor, &mut client);
    client.say("where");
    let place = |client: &Client| {
        let (_, line) = client.until(|line| line.starts_with("at "));
        let line = line.expect("the client answers");
        line[3..].parse::<f32>().expect("a number")
    };
    let dragged = place(&client);
    assert!((150.0..=200.0).contains(&dragged), "{dragged}");
    compositor.with(move |desk| {
        desk.touch(0, move |touch, _| touch.up(2, time(105), 0));
    });
    settle(&compositor, &mut client);
    thread::sleep(Duration::from_millis(1200));
    client.say("where");
    let flung = place(&client) - dragged;
    let far = "2000 pixels in a second come to a stop after about 650";
    assert!((500.0..800.0).contains(&flung), "{flung}, but {far}");
    assert!(client.finish());
    Ok(())
}

/// Every finger goes down on a button. A slow one stops before it lifts, so the list
/// stays where it is then.
fn a_finger_scrolls_a_list_of_buttons_and_presses_none() -> Result<(), String> {
    let compositor = Scripted::start("button-list", offer(&[PLAIN]));
    let mut client = start(&compositor, "button-list");
    let mut place = |heard: &mut Vec<String>| {
        settle(&compositor, &mut client);
        client.say("where");
        let (before, line) = client.until(|line| line.starts_with("at "));
        heard.extend(before.into_iter().filter(|line| line.contains("pressed")));
        let line = line.expect("the client answers");
        line[3..].parse::<f32>().expect("a number")
    };
    let mut clock = 0;
    let swipes = [
        ("slow", 1, 40, 0.0, 200.0),
        ("fast", 1, 5, 0.0, 200.0),
        ("slanted", 1, 20, 50.0, 200.0),
        ("short", 1, 6, 0.0, 12.0),
        ("two fingers", 2, 20, 0.0, 200.0),
    ];
    for (name, fingers, steps, slant, way) in swipes {
        let mut heard = Vec::new();
        let before = place(&mut heard);
        let from = clock;
        clock += 5000;
        compositor.with(move |desk| {
            let x = |id: i32| 60.0 + 100.0 * f64::from(id);
            for id in 0..fingers {
                desk.touch(0, down(from, id, x(id), 260.0));
            }
            for step in 1..=steps {
                let part = f64::from(step) / f64::from(steps);
                for id in 0..fingers {
                    let to = (x(id) + slant * part, 260.0 - way * part);
                    desk.touch(0, drag(from + 10 * step, id, to.0, to.1));
                }
            }
            let rest = if name == "slow" { 500 } else { 0 };
            for id in 0..fingers {
                desk.touch(0, up(from + 10 * steps + rest, id));
            }
        });
        let after = place(&mut heard);
        assert!(after > before, "{name}: {before} to {after}");
        thread::sleep(Duration::from_millis(1500));
        let rested = place(&mut heard);
        if name == "slow" {
            assert_eq!(after, rested, "a finger that stopped flings nothing");
        }
        assert_eq!(heard, [""; 0], "{name}");
    }
    compositor.with(move |desk| tap(desk, 0, 60.0, clock));
    skip_to(&client, "pressed");
    assert!(client.finish());
    Ok(())
}

fn two_fingers_zoom() -> Result<(), String> {
    let compositor = Scripted::start("zoom", offer(&[PLAIN]));
    let mut client = start(&compositor, "zooms");
    compositor.with(|desk| {
        desk.touch(0, down(1, 0, 100.0, 10.0));
        desk.touch(0, down(2, 1, 200.0, 10.0));
        desk.touch(0, drag(3, 1, 300.0, 10.0));
        desk.touch(0, up(4, 0));
        desk.touch(0, up(5, 1));
    });
    let heard = said(&compositor, &mut client);
    assert_eq!(
        heard,
        ["Started 1 by 0 0", "Changed 2 by 50 0", "Ended 1 by 0 0"]
    );
    assert!(client.finish());
    Ok(())
}

/// A pinch can move as well. Its scale counts from its start, and one of zero is
/// no number to divide by.
fn pinches_and_swipes_on_a_touchpad_are_gestures() -> Result<(), String> {
    let compositor = Scripted::start("touchpad", offer(&[PLAIN]));
    let mut client = start(&compositor, "zooms");
    compositor.with(|desk| {
        desk.point(0, |pointer, surface| pointer.enter(1, surface, 9.0, 5.0));
        desk.pinch(0, |pinch, surface| {
            pinch.begin(2, 2, surface, 2);
            pinch.update(3, 4.0, 0.0, 1.5, 0.0);
            pinch.update(4, 0.0, 0.0, 3.0, 90.0);
            pinch.end(5, 5, 0);
            pinch.update(6, 1.0, 1.0, 1.0, 0.0);
            pinch.begin(7, 7, surface, 2);
            pinch.update(8, 0.0, 0.0, 0.0, 0.0);
            pinch.update(9, 0.0, 0.0, 0.5, 0.0);
            pinch.end(10, 10, 0);
        });
        desk.swipe(0, |swipe, surface| {
            swipe.begin(11, 11, surface, 3);
            swipe.update(12, 5.0, -3.0);
            swipe.end(13, 13, 1);
        });
    });
    let heard = said(&compositor, &mut client);
    let wanted = [
        "Started 1 by 0 0",
        "Changed 1 by 4 0",
        "Changed 1.5 by 0 0",
        "Changed 2 by 0 0",
        "Ended 1 by 0 0",
        "Started 1 by 0 0",
        "Changed 0.01 by 0 0",
        "Changed 50 by 0 0",
        "Ended 1 by 0 0",
        "Started 1 by 0 0",
        "Changed 1 by 5 -3",
        "Cancelled 1 by 0 0",
    ];
    assert_eq!(heard, wanted);
    assert!(client.finish());
    Ok(())
}

fn a_gesture_ends_when_its_touchpad_is_taken_away() -> Result<(), String> {
    let compositor = Scripted::start("no-touchpad", offer(&[PLAIN]));
    let mut client = start(&compositor, "zooms");
    for leaves in [true, false] {
        compositor.with(move |desk| {
            desk.point(0, |pointer, surface| pointer.enter(1, surface, 9.0, 5.0));
            desk.pinch(0, |pinch, surface| pinch.begin(2, 2, surface, 2));
            if leaves {
                desk.point(0, |pointer, surface| pointer.leave(3, surface));
            } else {
                desk.equip(Capability::Keyboard);
            }
            desk.pinch(0, |pinch, _| pinch.end(4, 4, 0));
        });
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, ["Started 1 by 0 0", "Cancelled 1 by 0 0"]);
    }
    assert!(client.finish());
    Ok(())
}

/// The person closes the window while a finger is on it.
fn a_finger_reaches_an_ordinary_window() -> Result<(), String> {
    let compositor = Scripted::start("finger-window", offer(&[PLAIN]));
    let mut client = start(&compositor, "opens");
    client.say("open plain");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.touch(1, down(1, 0, 20.0, 150.0));
        desk.ask_to_close(1);
    });
    assert_says(&client, &["plain down 20 150", "plain Closed"]);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.touch(1, drag(2, 0, 25.0, 150.0));
        desk.touch(1, up(3, 0));
        desk.touch(0, down(4, 0, 30.0, 5.0));
    });
    let heard = said(&compositor, &mut client);
    assert_eq!(heard, ["strip down 30 5"]);
    assert!(client.finish());
    Ok(())
}

fn a_finger_is_where_it_is_at_every_scale() -> Result<(), String> {
    let compositor = Scripted::start("touch-scale", offer(&[PLAIN]));
    let mut client = start(&compositor, "listens");
    compositor.with(|desk| desk.rescale(0, 180));
    settle(&compositor, &mut client);
    compositor.with(|desk| tap(desk, 0, 33.0, 1));
    let heard = said(&compositor, &mut client);
    assert_eq!(heard, ["PLAIN-1 down 33 5", "PLAIN-1 up 33 5"]);
    assert!(client.finish());
    Ok(())
}

/// The compositor takes the fingers itself, such as to move a window, or their
/// screen or their seat goes.
fn fingers_that_the_compositor_takes_do_nothing_more() -> Result<(), String> {
    for takes in ["cancels", "unequips", "unplugs"] {
        let seats = if takes == "unplugs" { 2 } else { 1 };
        let offer = Offer {
            seats,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start(takes, offer);
        let mut client = start(&compositor, "listens");
        compositor.with(|desk| desk.touch_with(0, 0, down(1, 0, 5.0, 5.0)));
        assert_says(&client, &["PLAIN-1 down 5 5"]);
        match takes {
            "cancels" => compositor.with(|desk| {
                desk.touch_with(0, 0, |touch, _| touch.cancel());
                desk.touch_with(0, 0, drag(2, 0, 9.0, 5.0));
                desk.touch_with(0, 0, up(3, 0));
            }),
            "unequips" => equip(&compositor, false),
            _ => compositor.with(Desk::unplug_seat),
        }
        assert_says(&client, &["PLAIN-1 cancelled"]);
        thread::sleep(RESTED);
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, [""; 0], "it {takes}");
        if takes == "unequips" {
            equip(&compositor, true);
        }
        compositor.with(|desk| tap(desk, 0, 7.0, 10));
        let heard = said(&compositor, &mut client);
        let tapped = ["PLAIN-1 down 7 5", "PLAIN-1 up 7 5"];
        assert_eq!(heard, tapped, "after it {takes}");
        assert!(client.finish());
    }
    Ok(())
}

fn a_menu_opens_on_the_finger_that_asked_for_it() -> Result<(), String> {
    let compositor = Scripted::start("finger-serials", offer(&[PLAIN]));
    let mut client = start(&compositor, "menus");
    for (at, on) in ["down", "drag", "up", "long", "long later"]
        .into_iter()
        .enumerate()
    {
        let serial = 21 + 10 * at as u32;
        client.say(&format!("on {on} {MENU}"));
        settle(&compositor, &mut client);
        compositor.with(move |desk| desk.touch(0, down(serial, 0, 20.0, 5.0)));
        if !on.starts_with("long") {
            compositor.with(move |desk| {
                desk.touch(0, drag(serial + 1, 0, 23.0, 5.0));
                desk.touch(0, up(serial + 2, 0));
            });
        }
        assert_eq!(grab(&compositor), Some((0, serial)), "on {on}");
        compositor.with(move |desk| desk.touch(0, up(serial + 3, 0)));
        close_menu(&compositor, &mut client);
    }
    assert!(client.finish());
    Ok(())
}

/// A menu that a timer opens after the finger has none of its serial.
fn a_finger_that_is_gone_is_no_press() -> Result<(), String> {
    type End = fn(&WlTouch, &WlSurface);
    let ends: [End; 2] = [|touch, _| touch.up(2, 2, 0), |touch, _| touch.cancel()];
    for (at, end) in ends.into_iter().enumerate() {
        let compositor = Scripted::start(&format!("no-finger-{at}"), offer(&[PLAIN]));
        let mut client = start(&compositor, "menus");
        compositor.with(move |desk| {
            desk.touch(0, down(1, 0, 20.0, 5.0));
            desk.touch(0, end);
        });
        settle(&compositor, &mut client);
        client.say(MENU);
        assert_eq!(grab(&compositor), None);
        assert!(client.finish());
    }
    Ok(())
}

fn a_menu_names_the_seat_of_its_finger() -> Result<(), String> {
    let offer = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("finger-seat", offer);
    let mut client = start(&compositor, "menus");
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.touch_with(1, 0, down(21, 0, 20.0, 5.0));
        desk.touch_with(0, 0, down(22, 0, 600.0, 5.0));
        desk.touch_with(1, 0, up(23, 0));
    });
    assert_eq!(grab(&compositor), Some((1, 21)));
    assert!(client.finish());
    Ok(())
}

fn a_finger_elsewhere_closes_the_menu() -> Result<(), String> {
    let compositor = Scripted::start("finger-outside", offer(&[PLAIN]));
    let mut client = start(&compositor, "menus");
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| tap(desk, 0, 20.0, 21));
    shown(&compositor, 1);
    client.say(&format!("on up {MORE}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| tap(desk, 1, 20.0, 31));
    shown(&compositor, 2);
    assert_eq!(grabs(&compositor), [Some((0, 21)), Some((0, 31))]);
    compositor.with(|desk| desk.touch(1, down(41, 0, 60.0, 40.0)));
    skip_to(&client, "more is Closed");
    settle(&compositor, &mut client);
    assert_eq!(grabs(&compositor).len(), 1, "the finger is on the menu");
    compositor.with(|desk| tap(desk, 0, 600.0, 51));
    skip_to(&client, "menu is Closed");
    assert!(client.finish());
    Ok(())
}

/// The compositor tells where the finger is on the strip, wherever it goes.
fn a_finger_that_ends_on_its_menu_stays_with_the_strip() -> Result<(), String> {
    let compositor = Scripted::start("finger-menu", offer(&[PLAIN]));
    let mut client = start(&compositor, "menus");
    client.say(&format!("on down {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.touch(0, down(21, 0, 20.0, 5.0)));
    shown(&compositor, 1);
    compositor.with(|desk| {
        desk.touch(0, drag(22, 0, 40.0, 50.0));
        desk.touch(0, up(23, 0));
    });
    let heard = said(&compositor, &mut client);
    assert!(
        !heard.iter().any(|line| line.starts_with("menu down")),
        "{heard:?}"
    );
    assert_eq!(grabs(&compositor), [Some((0, 21))], "it stays open");
    compositor.with(|desk| tap(desk, 1, 30.0, 31));
    skip_to(&client, "menu down, open menu");
    assert!(client.finish());
    Ok(())
}

/// A tap chooses, and so does a finger that goes down on the button and moves over
/// the menu, although it stays with the strip.
fn a_finger_works_the_menus_of_the_widgets() -> Result<(), String> {
    let compositor = Scripted::start("finger-widgets", offer(&[PLAIN]));
    let mut client = start(&compositor, "widgets");
    compositor.with(|desk| tap(desk, 0, 10.0, 21));
    let (x, y, row) = first_row(&compositor, 1, 2);
    assert_eq!(grabs(&compositor), [Some((0, 21))]);
    compositor.with(move |desk| {
        desk.touch(1, down(31, 0, x, y + row));
        desk.touch(1, up(32, 0));
    });
    skip_to(&client, "chose Open");
    settle(&compositor, &mut client);
    assert_eq!(grabs(&compositor), []);
    compositor.with(|desk| {
        desk.puts = (60, 32);
        desk.touch(0, down(41, 0, 70.0, 10.0));
    });
    shown(&compositor, 2);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.touch(0, drag(42, 0, 100.0, 32.0 + 45.0)));
    skip_to(&client, "over 1");
    assert!(client.finish());
    Ok(())
}

/// The next finger has the number of the one whose surface is gone.
fn a_finger_outlives_the_menu_it_is_on() -> Result<(), String> {
    let compositor = Scripted::start("finger-gone", offer(&[PLAIN]));
    let mut client = start(&compositor, "menus");
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| tap(desk, 0, 20.0, 21));
    shown(&compositor, 1);
    client.say("on down close menu");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.touch(1, down(31, 0, 20.0, 5.0));
        desk.touch(1, down(32, 1, 30.0, 5.0));
        desk.touch(1, drag(33, 0, 60.0, 5.0));
    });
    skip_to(&client, "menu is Closed");
    settle(&compositor, &mut client);
    client.say("open other root below 60 4 90 20 70 60 grab");
    assert_eq!(grab(&compositor), None, "its finger is on no window");
    client.say("close other");
    settle(&compositor, &mut client);
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| tap(desk, 0, 20.0, 41));
    assert_eq!(grab(&compositor), Some((0, 41)));
    assert!(client.finish());
    Ok(())
}

/// The mouse that moves meanwhile gets nothing from the finger.
fn a_tap_gives_a_program_its_token() -> Result<(), String> {
    let compositor = Scripted::start("finger-token", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "launcher");
    for (number, on) in ["up", "long"].into_iter().enumerate() {
        let serial = 21 + 10 * number as u32;
        client.say(&format!("on {on} asks"));
        settle(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.touch(1, down(serial, 0, 9.0, 5.0));
            if on == "up" {
                desk.touch(1, up(serial + 1, 0));
            }
        });
        let wanted = format!("{on}: Ok(\"token {number}\")");
        assert_eq!(client.line().as_deref(), Some(wanted.as_str()));
        let told = compositor.with(move |desk| {
            desk.touch(1, up(serial + 2, 0));
            let token = &desk.tokens[number];
            (token.press, token.surface)
        });
        assert_eq!(told, (Some((0, serial)), Some(1)), "on {on}");
    }
    client.say("on move asks");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.touch(1, down(41, 0, 9.0, 5.0));
        desk.point(0, |pointer, surface| pointer.enter(42, surface, 9.0, 5.0));
    });
    let answer = client.line();
    assert_eq!(answer.as_deref(), Some("move: Err(NoPress)"));
    assert!(client.finish());
    Ok(())
}

/// The compositor takes the finger each time. A move and a resize let go of the
/// press before that, and the menu leaves it to the compositor.
fn a_finger_moves_and_resizes_a_window() -> Result<(), String> {
    let compositor = Scripted::start("finger-moves", offer(&[PLAIN]));
    let mut client = start(&compositor, "opens");
    client.say("open plain");
    shown(&compositor, 1);
    let deeds = [
        ("down", "move plain", "move", "move 0 21"),
        ("drag", "move plain", "move", "move 0 31"),
        ("long", "move plain", "move", "move 0 41"),
        (
            "down",
            "resize plain se",
            "resize",
            "resize 0 51 BottomRight",
        ),
        ("long", "resize plain n", "resize", "resize 0 61 Top"),
        (
            "down",
            "menu plain",
            "show_window_menu",
            "show_window_menu 0 71 20 150",
        ),
    ];
    for (at, (on, line, what, wanted)) in deeds.into_iter().enumerate() {
        let serial = 21 + 10 * at as u32;
        client.say(&format!("on {on} {line}"));
        said(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.touch(1, down(serial, 0, 20.0, 150.0));
            if on == "drag" {
                desk.touch(1, drag(serial + 1, 0, 23.0, 150.0));
            }
        });
        assert_eq!(asked(&compositor, 1, what), wanted, "{line} on {on}");
        compositor.with(|desk| {
            desk.touch(1, |touch, _| touch.cancel());
            desk.surfaces[1].trace.clear();
        });
        said(&compositor, &mut client);
        thread::sleep(RESTED);
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, [""; 0], "{line} on {on}");
        compositor.with(move |desk| {
            desk.touch(1, down(serial + 5, 0, 30.0, 150.0));
            desk.touch(1, up(serial + 6, 0));
        });
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, ["plain down 30 150", "plain clicked"]);
    }
    assert!(client.finish());
    Ok(())
}

fn a_finger_works_the_frame_that_the_app_draws() -> Result<(), String> {
    let bare = Offer {
        decorations: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("finger-frame", bare);
    let mut client = start(&compositor, "opens-usual");
    client.say("open plain");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    let deeds = [
        ((60.0, 16.0), Some(100.0), "move", "move 0 21"),
        (
            (60.0, 16.0),
            None,
            "show_window_menu",
            "show_window_menu 0 31 60 16",
        ),
        ((299.0, 100.0), None, "resize", "resize 0 41 Right"),
        ((299.0, 199.0), None, "resize", "resize 0 51 BottomRight"),
    ];
    for (number, ((x, y), to, what, wanted)) in deeds.into_iter().enumerate() {
        let serial = 21 + 10 * number as u32;
        compositor.with(move |desk| {
            desk.touch(1, down(serial, 0, x, y));
            if let Some(to) = to {
                desk.touch(1, drag(serial + 1, 0, to, y));
            }
        });
        assert_eq!(asked(&compositor, 1, what), wanted);
        compositor.with(|desk| {
            desk.touch(1, |touch, _| touch.cancel());
            desk.surfaces[1].trace.clear();
        });
    }
    assert!(client.finish());
    Ok(())
}

fn a_window_asks_for_the_front_with_its_finger() -> Result<(), String> {
    let compositor = Scripted::start("finger-front", offer(&[PLAIN]));
    let mut client = start(&compositor, "opens");
    client.say("open plain");
    shown(&compositor, 1);
    for (number, on) in ["up", "long"].into_iter().enumerate() {
        let serial = 21 + 10 * number as u32;
        client.say(&format!("on {on} focus plain"));
        settle(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.touch(0, down(serial, 0, 9.0, 5.0));
            if on == "up" {
                desk.touch(0, up(serial + 1, 0));
            }
        });
        let front = (format!("token {number}"), Some(1));
        compositor.wait("no window asks for the front", move |desk| {
            desk.fronts.contains(&front).then_some(())
        });
        let told = compositor.with(move |desk| {
            desk.touch(0, up(serial + 2, 0));
            let token = &desk.tokens[number];
            (token.press, token.surface)
        });
        assert_eq!(told, (Some((0, serial)), Some(0)), "on {on}");
    }
    assert!(client.finish());
    Ok(())
}

/// Asks the compositor for a lock from the client `last-locker`, which waits for
/// the answer then.
fn asks_for_the_lock(compositor: &Scripted) -> Client {
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = locks::start(compositor, "last-locker");
    shown(compositor, 0);
    equip(compositor, true);
    client.say("lock");
    covered(compositor, 1);
    settle(compositor, &mut client);
    client
}

/// The finger stays down until the lock is over. One that goes down there meanwhile
/// is no press either.
fn a_finger_behind_the_lock_is_let_go() -> Result<(), String> {
    let compositor = Scripted::start("behind-lock", offer(&[PLAIN]));
    let mut client = asks_for_the_lock(&compositor);
    compositor.with(|desk| {
        desk.touch(0, down(21, 0, 9.0, 5.0));
        desk.grant(0);
        desk.touch(0, drag(22, 0, 30.0, 5.0));
    });
    let (before, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {before:#?}");
    for heard in ["root down", "root cancelled"] {
        assert!(before.iter().any(|line| line == heard), "{before:#?}");
    }
    let refused = "token: Err(NoPress)";
    compositor.with(|desk| desk.touch(0, down(31, 1, 9.0, 5.0)));
    settle(&compositor, &mut client);
    client.say("token root");
    let (heard, answer) = client.until(|line| line.starts_with("token"));
    assert_eq!(answer.as_deref(), Some(refused), "a finger behind the lock");
    let root = |line: &String| line.starts_with("root");
    assert!(!heard.iter().any(root), "{heard:#?}");
    compositor.with(|desk| desk.touch(0, up(32, 1)));
    client.say("unlock");
    skip_to(&client, "Unlocked");
    client.say("token root");
    let (_, answer) = client.until(|line| line.starts_with("token"));
    assert_eq!(answer.as_deref(), Some(refused), "a finger from before it");
    assert!(client.finish());
    Ok(())
}

/// The finger goes down right before the compositor answers, or right behind that.
fn a_finger_works_on_what_locks_the_session() -> Result<(), String> {
    for early in [true, false] {
        let compositor = Scripted::start("on-lock", offer(&[PLAIN]));
        let mut client = asks_for_the_lock(&compositor);
        let cover = compositor.with(move |desk| {
            let cover = cover_on(desk, "PLAIN-1");
            if !early {
                desk.grant(0);
            }
            desk.touch(cover, down(21, 0, 9.0, 50.0));
            if early {
                desk.grant(0);
            }
            desk.touch(cover, drag(22, 0, 12.0, 50.0));
            cover
        });
        let (mut heard, locked) = client.until(|line| line == "Locked");
        assert!(locked.is_some(), "no lock after {heard:#?}");
        heard.extend(said(&compositor, &mut client));
        heard.retain(|line| line.starts_with("PLAIN-1") && !line.contains("focused"));
        assert_eq!(heard, ["PLAIN-1 down", "PLAIN-1 moved"], "early: {early}");
        client.say("token PLAIN-1");
        skip_to(&client, "token: Ok(\"token 0\")");
        let told = compositor.with(|desk| (desk.tokens[0].press, desk.tokens[0].surface));
        assert_eq!(told, (Some((0, 21)), Some(cover)));
        compositor.with(move |desk| desk.touch(cover, up(23, 0)));
        client.say("unlock");
        assert!(client.finish());
    }
    Ok(())
}

fn a_gesture_ends_with_the_lock_and_works_on_it() -> Result<(), String> {
    let compositor = Scripted::start("pinched-lock", offer(&[PLAIN]));
    let mut client = asks_for_the_lock(&compositor);
    compositor.with(|desk| {
        let cover = cover_on(desk, "PLAIN-1");
        desk.point(0, |pointer, surface| pointer.enter(1, surface, 9.0, 5.0));
        desk.pinch(0, |pinch, surface| pinch.begin(2, 2, surface, 2));
        desk.grant(0);
        desk.pinch(0, |pinch, _| {
            pinch.update(3, 0.0, 0.0, 2.0, 0.0);
            pinch.end(4, 4, 0);
        });
        desk.point(0, |pointer, surface| pointer.leave(5, surface));
        desk.point(cover, |pointer, surface| {
            pointer.enter(6, surface, 9.0, 50.0)
        });
        desk.pinch(cover, |pinch, surface| {
            pinch.begin(7, 7, surface, 2);
            pinch.end(8, 8, 0);
        });
    });
    let (mut heard, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {heard:#?}");
    heard.extend(said(&compositor, &mut client));
    heard.retain(|line| line.contains(" pinch "));
    let wanted = [
        "root pinch Started",
        "root pinch Cancelled",
        "PLAIN-1 pinch Started",
        "PLAIN-1 pinch Ended",
    ];
    assert_eq!(heard, wanted);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

/// A strip that is much wider than its monitor and scrolls to `offset`.
fn scrolls(offset: RwSignal<f32>) -> Element<ScrollView> {
    scroll(panel().width(px(9000.0)).height(px(20.0)))
        .axis(ScrollAxis::Horizontal)
        .horizontal_offset(offset)
        .width(pct(100.0))
        .height(pct(100.0))
}

/// A list of buttons, which tell when they are pressed, and scrolls to `offset`.
fn button_list(offset: RwSignal<f32>) -> Element<ScrollView> {
    let rows = (0..200).map(|_| {
        let row = button("A row").width(pct(100.0)).height(px(40.0));
        row.on_press(|| println!("pressed"))
    });
    let list = rows.fold(panel().column().width(pct(100.0)), |list, row| {
        list.child(row)
    });
    scroll(list)
        .offset(offset)
        .width(pct(100.0))
        .height(pct(100.0))
}

/// A strip that tells how two fingers zoom it.
fn zooms() -> Element<Panel> {
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .on_gesture(|step| {
            let Point { x, y } = step.delta;
            println!("{:?} {} by {x} {y}", step.phase, step.scale);
        })
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let ended = match name {
        "wide-strip" | "button-list" | "button-window" => {
            let offset = RwSignal::new(0.0);
            let place = offset.clone();
            let tells = move |line: &str| {
                let asks = line == "where";
                if asks {
                    println!("at {}", place.get());
                }
                asks
            };
            if name == "wide-strip" {
                run_with(strip(), move || scrolls(offset), |_| listen_for(tells))
            } else {
                let tall = if name == "button-list" {
                    strip().size(Size::new(0.0, 300.0))
                } else {
                    WindowAttributes::new().size(Size::new(300.0, 400.0))
                };
                run_with(tall, move || button_list(offset), |_| listen_for(tells))
            }
        }
        "zooms" => run_with(strip(), zooms, |_| listen_for(|_| false)),
        _ => return None,
    };
    Some(exit(ended))
}
