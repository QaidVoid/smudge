//! Locks of a session, on a compositor that a check scripts and on a real one
//! without a screen. No check reaches the session of whoever runs it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Write;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::wayland::lock::{self, LockState};
use crate::wayland::wayland_client::Connection;
use smudge_core::element::{Element, Placement};
use smudge_core::geometry::{Color, Rect, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Capability, Output, PopupPlace, SurfaceRole, WindowAttributes, WindowHandle,
};
use smudge_platform::{RendererChoice, RunUntil, WindowOptions, run_with};
use smudge_text::{TextInputExt, text_input};
use wayland_server::Resource;
use wayland_server::protocol::wl_keyboard::{KeyState, WlKeyboard};
use wayland_server::protocol::wl_pointer::ButtonState;
use wayland_server::protocol::wl_surface::WlSurface;

use crate::data::{self, FILES};
use crate::keys::{FAST, KEYMAP, QUIET, send_keymap, skip_to};
use crate::layers::{
    PLAIN, WIDE, answers_a_new_size_with_its_own_picture, exit, hidden, listen_for, offer, said,
    settle, shown, strip,
};
use crate::linux::{Check, busy_ticks, this};
use crate::scripted::{Desk, Offer, Scripted, Surface};
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};
use crate::toplevels::{corner, frame, gone, start_native};
use crate::wayland;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_lock_covers_each_monitor_in_the_order_the_protocol_asks_for",
        a_lock_covers_each_monitor_in_the_order_the_protocol_asks_for,
    ),
    (
        "a_cover_has_the_exact_size_at_every_scale",
        a_cover_has_the_exact_size_at_every_scale,
    ),
    (
        "a_size_that_is_told_twice_waits_for_its_picture",
        a_size_that_is_told_twice_waits_for_its_picture,
    ),
    (
        "a_cover_has_the_exact_size_where_only_whole_scales_are_known",
        a_cover_has_the_exact_size_where_only_whole_scales_are_known,
    ),
    (
        "monitors_come_and_go_while_the_session_is_locked",
        monitors_come_and_go_while_the_session_is_locked,
    ),
    (
        "a_monitor_that_comes_after_the_lock_stays_open",
        a_monitor_that_comes_after_the_lock_stays_open,
    ),
    (
        "a_lock_that_another_program_holds_is_refused",
        a_lock_that_another_program_holds_is_refused,
    ),
    (
        "a_lock_that_the_compositor_ends_is_given_back",
        a_lock_that_the_compositor_ends_is_given_back,
    ),
    (
        "who_comes_back_before_the_end_of_the_lock_is_heard_after_it",
        who_comes_back_before_the_end_of_the_lock_is_heard_after_it,
    ),
    (
        "a_lock_in_answer_to_the_end_of_another_holds_the_run",
        a_lock_in_answer_to_the_end_of_another_holds_the_run,
    ),
    ("only_unlock_unlocks", only_unlock_unlocks),
    (
        "input_right_behind_the_answer_finds_the_session_locked",
        input_right_behind_the_answer_finds_the_session_locked,
    ),
    (
        "a_run_without_windows_ends_after_the_lock_whatever_opens",
        a_run_without_windows_ends_after_the_lock_whatever_opens,
    ),
    (
        "a_first_window_that_never_showed_keeps_the_lock_alive",
        a_first_window_that_never_showed_keeps_the_lock_alive,
    ),
    (
        "a_run_goes_on_until_the_session_is_unlocked",
        a_run_goes_on_until_the_session_is_unlocked,
    ),
    (
        "a_run_ends_once_the_compositor_read_the_unlock",
        a_run_ends_once_the_compositor_read_the_unlock,
    ),
    (
        "a_run_gives_up_a_compositor_that_does_not_read",
        a_run_gives_up_a_compositor_that_does_not_read,
    ),
    (
        "a_run_that_quits_too_early_waits_for_the_answer",
        a_run_that_quits_too_early_waits_for_the_answer,
    ),
    (
        "each_unlock_waits_for_the_compositor",
        each_unlock_waits_for_the_compositor,
    ),
    (
        "no_end_of_the_app_unlocks_the_session",
        no_end_of_the_app_unlocks_the_session,
    ),
    (
        "a_broken_first_window_ends_the_run_after_the_lock",
        a_broken_first_window_ends_the_run_after_the_lock,
    ),
    (
        "nothing_from_before_the_lock_reaches_it",
        nothing_from_before_the_lock_reaches_it,
    ),
    (
        "a_key_that_was_held_before_the_lock_is_let_go",
        a_key_that_was_held_before_the_lock_is_let_go,
    ),
    (
        "a_pointer_that_leaves_right_behind_the_answer_hovers_nothing",
        a_pointer_that_leaves_right_behind_the_answer_hovers_nothing,
    ),
    (
        "a_press_right_before_the_lock_opens_no_menu",
        a_press_right_before_the_lock_opens_no_menu,
    ),
    (
        "a_menu_in_answer_to_the_lock_does_not_open",
        a_menu_in_answer_to_the_lock_does_not_open,
    ),
    (
        "a_drag_from_before_the_lock_drops_nowhere",
        a_drag_from_before_the_lock_drops_nowhere,
    ),
    (
        "no_command_but_quit_counts_on_a_cover",
        no_command_but_quit_counts_on_a_cover,
    ),
    (
        "a_window_that_comes_back_behind_the_lock_hears_nothing",
        a_window_that_comes_back_behind_the_lock_hears_nothing,
    ),
    (
        "a_press_from_before_the_lock_is_worth_nothing_after_it",
        a_press_from_before_the_lock_is_worth_nothing_after_it,
    ),
    (
        "a_press_on_a_cover_does_nothing_behind_it",
        a_press_on_a_cover_does_nothing_behind_it,
    ),
    (
        "what_is_composed_in_a_window_ends_with_the_lock",
        what_is_composed_in_a_window_ends_with_the_lock,
    ),
    (
        "a_cover_keeps_the_focus_when_the_lock_comes",
        a_cover_keeps_the_focus_when_the_lock_comes,
    ),
    (
        "an_input_method_hears_nothing_of_a_password_on_the_lock",
        an_input_method_hears_nothing_of_a_password_on_the_lock,
    ),
    (
        "a_menu_inside_a_window_closes_with_the_lock",
        a_menu_inside_a_window_closes_with_the_lock,
    ),
    (
        "a_cover_that_breaks_is_built_again",
        a_cover_that_breaks_is_built_again,
    ),
    (
        "a_cover_has_no_popups_and_shows_nothing_behind_it",
        a_cover_has_no_popups_and_shows_nothing_behind_it,
    ),
    (
        "a_compositor_without_locks_says_so",
        a_compositor_without_locks_says_so,
    ),
    (
        "an_app_with_an_ordinary_first_window_locks_the_session",
        an_app_with_an_ordinary_first_window_locks_the_session,
    ),
    (
        "a_locked_session_shows_only_the_lock",
        a_locked_session_shows_only_the_lock,
    ),
    (
        "an_animated_lock_follows_a_monitor_that_changes_its_size",
        an_animated_lock_follows_a_monitor_that_changes_its_size,
    ),
    (
        "a_killed_lock_leaves_the_session_locked_until_the_next_one",
        a_killed_lock_leaves_the_session_locked_until_the_next_one,
    ),
];

/// The color of a cover, in the order of the bytes of a picture.
const COVER: [u8; 3] = [40, 90, 200];

const A: u32 = 30;
const Q: u32 = 16;

/// Starts the client `name` on `compositor`, and waits until it listens.
pub(crate) fn start(compositor: &Scripted, name: &str) -> Client {
    let mut client = Client::start(compositor.client(&this(name)));
    settle(compositor, &mut client);
    client
}

/// Starts a client that locks the session of `compositor`, which grants that.
fn start_locked(compositor: &Scripted) -> Client {
    let mut client = start(compositor, "locker");
    lock_with(&mut client);
    client
}

pub(crate) fn lock_with(client: &mut Client) {
    client.say("lock");
    skip_to(client, "lock: Ok(())");
    skip_to(client, "Locked");
}

/// Returns the names of the monitors that have a picture of the lock, once each
/// that is covered has one and there are `count`.
pub(crate) fn covered(compositor: &Scripted, count: usize) -> Vec<&'static str> {
    compositor.wait("another number of covers", move |desk| {
        let shown = desk.covers().filter(|one| one.picture.is_some());
        let mut names: Vec<_> = shown.map(screen).collect();
        names.sort_unstable();
        (names.len() == count && desk.covers().count() == count).then_some(names)
    })
}

fn screen(surface: &Surface) -> &'static str {
    surface.cover.as_ref().expect("it covers a monitor").screen
}

/// Returns the requests that the client sent to end the lock numbered `at`.
fn ends(compositor: &Scripted, at: usize) -> Vec<&'static str> {
    compositor.with(move |desk| desk.locks[at].requests.clone())
}

/// Does what [`ends`] does once the compositor has read everything that the
/// client sent, because the client has ended the lock or itself.
fn ended(compositor: &Scripted, at: usize) -> Vec<&'static str> {
    compositor.wait("the lock goes on", move |desk| {
        desk.locks[at]
            .is_over()
            .then(|| desk.locks[at].requests.clone())
    })
}

/// Returns the number of the surface that covers the monitor `name`.
pub(crate) fn cover_on(desk: &Desk, name: &str) -> usize {
    let covers = |one: &Surface| {
        let cover = one.cover.as_ref();
        one.alive && cover.is_some_and(|cover| cover.screen == name)
    };
    desk.surfaces.iter().position(covers).expect("a cover")
}

fn a_lock_covers_each_monitor_in_the_order_the_protocol_asks_for() -> Result<(), String> {
    let compositor = Scripted::start("lock", offer(&[PLAIN, WIDE]));
    let mut client = start_locked(&compositor);
    assert_eq!(covered(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    settle(&compositor, &mut client);
    let (traces, sizes) = compositor.with(|desk| {
        let traces: Vec<_> = desk.covers().map(|one| one.trace.clone()).collect();
        let pictures = desk.covers().filter_map(|one| one.picture.as_ref());
        let sizes: Vec<_> = pictures.map(|one| (one.size, one.shows)).collect();
        (traces, sizes)
    });
    let trace = [
        "get_lock_surface PLAIN-1",
        "ack_configure",
        "frame",
        "attach 800 600",
        "commit",
    ];
    assert_eq!(traces[0], trace);
    let plain = ((800, 600), Some((800, 600)));
    assert_eq!(sizes, [plain, ((1920, 1080), Some((1280, 720)))]);

    client.say("unlock");
    skip_to(&client, "unlock: Ok(())");
    skip_to(&client, "Unlocking");
    skip_to(&client, "Unlocked");
    covered(&compositor, 0);
    assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);
    lock_with(&mut client);
    covered(&compositor, 2);
    client.say("unlock");
    skip_to(&client, "Unlocked");
    assert!(client.finish());
    Ok(())
}

/// Returns what the monitor "PLAIN-1" shows once its cover answered `size`.
fn answered(compositor: &Scripted, size: (i32, i32)) -> ((i32, i32), Option<(i32, i32)>, i32) {
    compositor.wait("the cover has another size", move |desk| {
        let mut covers = desk.covers();
        let one = covers.find(|one| screen(one) == "PLAIN-1")?;
        let cover = one.cover.as_ref()?;
        let shown = one.picture.as_ref()?;
        (cover.answered == Some(size)).then_some((shown.size, shown.shows, shown.scale))
    })
}

fn a_cover_has_the_exact_size_at_every_scale() -> Result<(), String> {
    let compositor = Scripted::start("exact", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    let shows = Some((800, 600));
    assert_eq!(answered(&compositor, (800, 600)), ((800, 600), shows, 1));
    for (scale, pixels) in [(240, (1600, 1200)), (180, (1200, 900))] {
        compositor.with(move |desk| desk.rescale(cover_on(desk, "PLAIN-1"), scale));
        compositor.wait("another scale", move |desk| {
            let one = desk.covers().next()?;
            (one.picture.as_ref()?.size == pixels).then_some(())
        });
        assert_eq!(answered(&compositor, (800, 600)), (pixels, shows, 1));
    }

    compositor.with(|desk| desk.holds_frames = true);
    client.say("blink");
    settle(&compositor, &mut client);
    client.say("blink");
    compositor.with(|desk| {
        let at = cover_on(desk, "PLAIN-1");
        desk.resize(at, (900, 700));
        desk.resize(at, (1024, 768));
    });
    settle(&compositor, &mut client);
    client.say("blink");
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.holds_frames = false);
    let larger = ((1536, 1152), Some((1024, 768)), 1);
    assert_eq!(answered(&compositor, (1024, 768)), larger);

    compositor.with(|desk| desk.resize(cover_on(desk, "PLAIN-1"), (0, 0)));
    settle(&compositor, &mut client);
    client.say("blink");
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.resize(cover_on(desk, "PLAIN-1"), (800, 600)));
    let smaller = ((1200, 900), Some((800, 600)), 1);
    assert_eq!(answered(&compositor, (800, 600)), smaller);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_size_that_is_told_twice_waits_for_its_picture() -> Result<(), String> {
    let compositor = Scripted::start("twice", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    let at = compositor.with(|desk| cover_on(desk, "PLAIN-1"));
    answers_a_new_size_with_its_own_picture(&compositor, &mut client, at, (900, 700));
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_cover_has_the_exact_size_where_only_whole_scales_are_known() -> Result<(), String> {
    let offer = Offer {
        fractions: false,
        surfaces: 6,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("whole", offer);
    let mut client = start_locked(&compositor);
    assert_eq!(answered(&compositor, (800, 600)), ((800, 600), None, 1));
    compositor.with(|desk| desk.rescale(cover_on(desk, "PLAIN-1"), 240));
    compositor.wait("another scale", |desk| {
        let one = desk.covers().next()?;
        (one.picture.as_ref()?.scale == 2).then_some(())
    });
    assert_eq!(answered(&compositor, (800, 600)), ((1600, 1200), None, 2));
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn monitors_come_and_go_while_the_session_is_locked() -> Result<(), String> {
    let compositor = Scripted::start("hotplug", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "locker");
    client.say("lock");
    skip_to(&client, "Locking");
    assert_eq!(covered(&compositor, 1), ["PLAIN-1"]);
    compositor.with(|desk| desk.plug(WIDE));
    assert_eq!(covered(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    compositor.with(|desk| desk.unplug("PLAIN-1"));
    assert_eq!(covered(&compositor, 1), ["WIDE-1"]);

    compositor.with(|desk| desk.grant(0));
    skip_to(&client, "Locked");
    compositor.with(|desk| desk.plug(PLAIN));
    assert_eq!(covered(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    compositor.with(|desk| {
        desk.unplug("PLAIN-1");
        desk.unplug("WIDE-1");
    });
    covered(&compositor, 0);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.plug(WIDE));
    assert_eq!(covered(&compositor, 1), ["WIDE-1"]);
    assert_eq!(ends(&compositor, 0), [""; 0]);
    client.say("unlock");
    skip_to(&client, "Unlocked");
    assert!(client.finish());
    Ok(())
}

fn a_monitor_that_comes_after_the_lock_stays_open() -> Result<(), String> {
    for how in ["Unlocked", "Refused", "Ended"] {
        let compositor = Scripted::start(how, offer(&[PLAIN]));
        compositor.with(|desk| desk.holds_locks = true);
        let mut client = start(&compositor, "locker");
        client.say("lock");
        covered(&compositor, 1);
        compositor.with(move |desk| {
            if how != "Refused" {
                desk.grant(0);
            }
        });
        if how == "Unlocked" {
            skip_to(&client, "Locked");
            client.say("unlock");
        } else {
            compositor.with(|desk| desk.end_lock(0));
        }
        skip_to(&client, how);
        covered(&compositor, 0);
        let surfaces = compositor.with(|desk| {
            desk.plug(WIDE);
            desk.surfaces.len()
        });
        settle(&compositor, &mut client);
        assert_eq!(compositor.with(|desk| desk.surfaces.len()), surfaces);
        assert!(client.finish());
    }
    Ok(())
}

fn a_lock_that_another_program_holds_is_refused() -> Result<(), String> {
    let compositor = Scripted::start("refused", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "locker");
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(|desk| desk.end_lock(0));
    skip_to(&client, "cleaned up while Refused");
    covered(&compositor, 0);
    assert_eq!(ended(&compositor, 0), ["destroy"]);
    compositor.with(|desk| desk.holds_locks = false);
    lock_with(&mut client);
    covered(&compositor, 1);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_lock_that_the_compositor_ends_is_given_back() -> Result<(), String> {
    let compositor = Scripted::start("ended", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    compositor.with(|desk| desk.end_lock(0));
    skip_to(&client, "cleaned up while Ended");
    covered(&compositor, 0);
    assert_eq!(ended(&compositor, 0), ["unlock_and_destroy"]);
    client.say("unlock");
    skip_to(&client, "unlock: Err(NotLocked)");
    assert!(client.finish());

    let compositor = Scripted::start("at-once", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "locker");
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(|desk| {
        desk.grant(0);
        desk.end_lock(0);
    });
    skip_to(&client, "Ended");
    assert_eq!(ended(&compositor, 0), ["unlock_and_destroy"]);
    assert!(client.finish());
    Ok(())
}

fn who_comes_back_before_the_end_of_the_lock_is_heard_after_it() -> Result<(), String> {
    let compositor = Scripted::start("back", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "last-locker");
    lock_with(&mut client);
    covered(&compositor, 1);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.end_lock(0);
        desk.type_at(0, key(Q, KeyState::Pressed));
    });
    let mut heard = Vec::new();
    for _ in 0..2 {
        let (_, line) = client.until(|line| line.starts_with("root "));
        heard.extend(line);
    }
    heard.sort_unstable();
    let types = "root types q while Ended";
    assert_eq!(heard, ["root focused true", types]);
    assert!(client.finish());
    Ok(())
}

fn a_lock_in_answer_to_the_end_of_another_holds_the_run() -> Result<(), String> {
    let compositor = Scripted::start("insists", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    client.say("insist");
    client.say("leave");
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.end_lock(0));
    skip_to(&client, "Locked");
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    assert!(!client.has_ended(), "it leaves the session locked");
    client.say("unlock");
    skip_to(&client, "ended");
    assert_eq!(ends(&compositor, 1), ["unlock_and_destroy"]);
    Ok(())
}

fn only_unlock_unlocks() -> Result<(), String> {
    let compositor = Scripted::start("only", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "locker");
    client.say("unlock");
    skip_to(&client, "unlock: Err(NotLocked)");
    client.say("lock");
    covered(&compositor, 1);
    client.say("unlock");
    skip_to(&client, "unlock: Err(NotLocked)");
    client.say("lock");
    skip_to(&client, "lock: Err(AlreadyLocked)");
    compositor.with(|desk| {
        desk.grant(0);
        desk.plug(WIDE);
    });
    skip_to(&client, "Locked");
    covered(&compositor, 2);
    for attempt in ["lock", "close PLAIN-1", "move PLAIN-1", "end"] {
        client.say(attempt);
        settle(&compositor, &mut client);
        assert_eq!(covered(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
        assert_eq!(ends(&compositor, 0), [""; 0], "after {attempt}");
    }
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 2);
    client.say("unlock");
    skip_to(&client, "Unlocked");
    assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);
    assert!(client.finish());
    Ok(())
}

fn a_run_goes_on_until_the_session_is_unlocked() -> Result<(), String> {
    for (name, end) in [
        ("locker", "leave"),
        ("first-locker", "close root"),
        ("last-locker", "close root"),
        ("first-locker", "unplug"),
        ("last-locker", "unplug"),
    ] {
        let compositor = Scripted::start("goes-on", offer(&[PLAIN]));
        let mut client = start(&compositor, name);
        lock_with(&mut client);
        covered(&compositor, 1);
        if end == "unplug" {
            compositor.with(|desk| desk.unplug("PLAIN-1"));
            covered(&compositor, 0);
        } else {
            client.say(end);
        }
        settle(&compositor, &mut client);
        assert!(!client.has_ended(), "{name} ends after {end}");
        assert_eq!(ends(&compositor, 0), [""; 0], "{name} after {end}");
        if end == "unplug" {
            compositor.with(|desk| desk.plug(WIDE));
        }
        covered(&compositor, 1);
        client.say("unlock");
        skip_to(&client, "ended");
        assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);
    }

    let compositor = Scripted::start("stays", offer(&[PLAIN]));
    let mut client = start(&compositor, "hidden-locker");
    lock_with(&mut client);
    covered(&compositor, 1);
    client.say("move root");
    client.say("unlock");
    skip_to(&client, "Unlocked");
    settle(&compositor, &mut client);
    assert!(!client.has_ended(), "a cover is no window of the app");
    assert!(client.finish());
    Ok(())
}

fn a_run_without_windows_ends_after_the_lock_whatever_opens() -> Result<(), String> {
    let compositor = Scripted::start("reopens", offer(&[PLAIN]));
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    lock_with(&mut client);
    covered(&compositor, 1);
    client.say("close root");
    settle(&compositor, &mut client);
    client.say("open");
    compositor.wait("no other window", |desk| {
        let mut each = desk.surfaces.iter().skip(1);
        let window = each.find(|one| one.role.is_some())?;
        window.picture.as_ref().map(|_| ())
    });
    settle(&compositor, &mut client);
    assert!(!client.has_ended(), "it ends while the session is locked");
    client.say("unlock");
    skip_to(&client, "ended");
    Ok(())
}

/// Keeps `compositor` from reading anything until the result is dropped.
fn stop(compositor: &Scripted) -> Sender<()> {
    let (stopped, waits) = channel();
    let (go, goes) = channel::<()>();
    compositor.start_task(move |_| {
        let _ = stopped.send(());
        let _ = goes.recv();
    });
    waits.recv().expect("the compositor runs");
    go
}

fn a_run_ends_once_the_compositor_read_the_unlock() -> Result<(), String> {
    let compositor = Scripted::start("reads", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    let stopped = stop(&compositor);
    client.say("unlock and leave");
    skip_to(&client, "Unlocking");
    thread::sleep(Duration::from_millis(300));
    assert!(!client.has_ended(), "it does not wait");
    drop(stopped);
    skip_to(&client, "ended");
    assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);
    Ok(())
}

fn a_run_that_quits_too_early_waits_for_the_answer() -> Result<(), String> {
    for granted in [false, true] {
        let compositor = Scripted::start("early", offer(&[PLAIN]));
        compositor.with(|desk| desk.holds_locks = true);
        let mut client = start(&compositor, "locker");
        client.say("lock");
        covered(&compositor, 1);
        client.say("leave");
        thread::sleep(QUIET);
        settle(&compositor, &mut client);
        if granted {
            compositor.with(|desk| desk.grant(0));
            skip_to(&client, "Locked");
            settle(&compositor, &mut client);
        }
        compositor.with(|desk| desk.end_lock(0));
        skip_to(&client, if granted { "Ended" } else { "Refused" });
        skip_to(&client, "ended");
    }
    Ok(())
}

fn each_unlock_waits_for_the_compositor() -> Result<(), String> {
    let compositor = Scripted::start("again", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    let stopped = stop(&compositor);
    client.say("unlock");
    skip_to(&client, "Unlocking");
    thread::sleep(Duration::from_millis(1500));
    let process = format!("/proc/{}", client.id());
    let before = busy_ticks(&process);
    thread::sleep(Duration::from_secs(2));
    let ticks = busy_ticks(&process) - before;
    assert!(
        ticks < 20,
        "it does not sleep: {ticks} ticks in two seconds"
    );
    drop(stopped);
    skip_to(&client, "Unlocked");

    lock_with(&mut client);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    let stopped = stop(&compositor);
    client.say("unlock and leave");
    skip_to(&client, "Unlocking");
    thread::sleep(Duration::from_millis(300));
    assert!(!client.has_ended(), "it does not wait");
    drop(stopped);
    skip_to(&client, "ended");
    Ok(())
}

fn a_run_gives_up_a_compositor_that_does_not_read() -> Result<(), String> {
    let compositor = Scripted::start("stuck", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    let stopped = stop(&compositor);
    let asked = Instant::now();
    client.say("unlock and leave");
    skip_to(&client, "Unlocking");
    skip_to(&client, "ended");
    assert!(asked.elapsed() >= Duration::from_secs(1), "too early");
    drop(stopped);
    Ok(())
}

fn no_end_of_the_app_unlocks_the_session() -> Result<(), String> {
    for how in ["task", "handler", "view", "exit", "error", "kill"] {
        let compositor = Scripted::start(how, offer(&[PLAIN]));
        let mut client = start_locked(&compositor);
        covered(&compositor, 1);
        match how {
            "task" => client.say("panic"),
            "exit" => client.say("exit"),
            "error" => compositor.with(|desk| {
                let at = cover_on(desk, "PLAIN-1");
                desk.surfaces[at]
                    .object
                    .post_error(0u32, "a check wants it");
            }),
            "kill" => {}
            _ => {
                client.say("break");
                settle(&compositor, &mut client);
                compositor.with(move |desk| {
                    if how == "view" {
                        return desk.plug(WIDE);
                    }
                    let at = cover_on(desk, "PLAIN-1");
                    desk.point(at, |pointer, surface| pointer.enter(20, surface, 9.0, 5.0));
                    desk.point(at, |pointer, _| {
                        pointer.button(21, 0, 0x110, ButtonState::Pressed);
                    });
                });
            }
        }
        if how == "kill" {
            drop(client);
        } else {
            let ended = wait_for(|| client.has_ended().then_some(()));
            assert!(ended.is_some(), "it goes on after {how}");
            assert!(!client.finish(), "{how} is a failure");
        }
        assert_eq!(ended(&compositor, 0), [""; 0], "after {how}");
    }

    let compositor = Scripted::start("lost", offer(&[PLAIN]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    drop(compositor);
    let (before, found) = client.until(|line| line == "cleaned up while Locked");
    assert!(found.is_some(), "another state in {before:#?}");
    let ended = wait_for(|| client.has_ended().then_some(()));
    assert!(ended.is_some(), "it runs without a compositor");
    Ok(())
}

fn a_broken_first_window_ends_the_run_after_the_lock() -> Result<(), String> {
    let compositor = Scripted::start("first", offer(&[PLAIN]));
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    lock_with(&mut client);
    covered(&compositor, 1);
    compositor.with(|desk| desk.resize(0, (30_000, 30_000)));
    compositor.wait("the window is there still", |desk| {
        (!desk.surfaces[0].alive).then_some(())
    });
    settle(&compositor, &mut client);
    assert!(!client.has_ended(), "it ends while the session is locked");
    assert_eq!(ends(&compositor, 0), [""; 0]);
    covered(&compositor, 1);
    client.say("unlock");
    let (before, error) = client.until(|line| line.contains("too large"));
    assert!(error.is_some(), "no error after {before:#?}");
    assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);
    Ok(())
}

pub(crate) fn key(code: u32, state: KeyState) -> impl Fn(&WlKeyboard, &WlSurface) {
    move |keyboard, _| keyboard.key(30, 0, code, state)
}

/// Gives the keyboard to a surface while the key `held` is down.
pub(crate) fn enter(held: u32) -> impl Fn(&WlKeyboard, &WlSurface) {
    move |keyboard, surface| {
        keyboard.enter(1, surface, held.to_ne_bytes().to_vec());
        keyboard.modifiers(1, 0, 0, 0, 0);
    }
}

fn a_first_window_that_never_showed_keeps_the_lock_alive() -> Result<(), String> {
    let compositor = Scripted::start("early", offer(&[PLAIN]));
    compositor.with(|desk| desk.silent = true);
    let mut client = Client::start(compositor.client(&this("early-locker")));
    compositor.wait("no window", |desk| {
        desk.surfaces.first()?.role.as_ref().map(|_| ())
    });
    compositor.with(|desk| {
        desk.silent = false;
        desk.resize(0, (30_000, 30_000));
    });
    skip_to(&client, "Locked");
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    assert!(!client.has_ended(), "it ends while the session is locked");
    client.say("unlock");
    let (before, error) = client.until(|line| line.contains("too large"));
    assert!(error.is_some(), "no error after {before:#?}");
    assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);
    Ok(())
}

fn input_right_behind_the_answer_finds_the_session_locked() -> Result<(), String> {
    let compositor = Scripted::start("behind", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "locker");
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(|desk| {
        let at = cover_on(desk, "PLAIN-1");
        desk.type_at(at, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(at, key(A, KeyState::Pressed));
        desk.grant(0);
        desk.type_at(at, key(Q, KeyState::Pressed));
    });
    let mut typed = Vec::new();
    for _ in 0..2 {
        let (_, line) = client.until(|line| line.contains(" types "));
        typed.extend(line);
    }
    let one = "PLAIN-1 types a while Locking";
    assert_eq!(typed, [one, "PLAIN-1 types q while Locked"]);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn nothing_from_before_the_lock_reaches_it() -> Result<(), String> {
    nothing_from_before_reaches("root", 0);
    nothing_from_before_reaches("window", 1);
    Ok(())
}

/// Checks that the window `name`, which is the surface numbered `at`, lets go of
/// everything as the lock comes, and hears of nobody until it is over.
fn nothing_from_before_reaches(name: &str, at: usize) {
    use KeyState::{Pressed, Released};
    let compositor = Scripted::start("before", offer(&[PLAIN]));
    compositor.with(|desk| desk.change_rate(FAST));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    if at > 0 {
        client.say("window");
        shown(&compositor, at);
    }
    settle(&compositor, &mut client);
    compositor.with(move |desk| {
        desk.holds_locks = true;
        desk.type_at(at, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.point(at, |pointer, surface| pointer.enter(20, surface, 9.0, 5.0));
        desk.point(at, |pointer, _| {
            pointer.button(21, 0, 0x110, ButtonState::Pressed);
        });
        desk.type_at(at, key(A, Pressed));
    });
    let says = |what: &str| format!("{name} {what}");
    skip_to(&client, &says("down"));
    skip_to(&client, &says("types a while Unlocked"));
    skip_to(&client, &says("repeats a"));
    compositor.wait("no menu", |desk| {
        let mut popups = desk.popups();
        popups.any(|one| one.picture.is_some()).then_some(())
    });
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(move |desk| {
        desk.grant(0);
        desk.type_at(at, key(Q, Pressed));
    });
    let (before, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {before:#?}");
    let menu = String::from("menu is Closed");
    for ended in [menu, says("cancelled"), says("focused false")] {
        assert!(before.contains(&ended), "{before:#?}");
    }
    compositor.with(move |desk| {
        desk.point(at, |pointer, _| pointer.motion(0, 12.0, 5.0));
        desk.point(at, |pointer, surface| {
            pointer.leave(22, surface);
            pointer.enter(23, surface, 14.0, 5.0);
        });
        desk.type_at(at, key(Q, Released));
    });
    thread::sleep(QUIET);
    let heard = |client: &mut Client| -> Vec<String> {
        let does = ["types", "repeats", "down", "moved"];
        let input = |line: &String| does.iter().any(|one| line.contains(one));
        let said = said(&compositor, client);
        said.into_iter().filter(input).collect()
    };
    assert_eq!(heard(&mut client), [""; 0]);
    compositor.with(move |desk| {
        let cover = cover_on(desk, "PLAIN-1");
        desk.type_at(at, |keyboard, surface| keyboard.leave(2, surface));
        desk.type_at(cover, enter(A));
        desk.type_at(cover, key(A, Released));
        desk.type_at(cover, key(Q, Pressed));
        desk.type_at(cover, key(Q, Released));
    });
    assert_eq!(heard(&mut client), ["PLAIN-1 types q while Locked"]);

    client.say("unlock");
    skip_to(&client, "Unlocked");
    compositor.with(move |desk| {
        desk.type_at(at, enter(Q));
        desk.type_at(at, key(Q, Released));
        desk.type_at(at, key(A, Pressed));
        desk.type_at(at, key(A, Released));
    });
    assert_eq!(heard(&mut client), [says("types a while Unlocked")]);
    assert!(client.finish());
}

fn a_key_that_was_held_before_the_lock_is_let_go() -> Result<(), String> {
    let compositor = Scripted::start("held", offer(&[PLAIN]));
    compositor.with(|desk| desk.change_rate(FAST));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(0, key(A, KeyState::Pressed));
    });
    skip_to(&client, "root repeats a");
    lock_with(&mut client);
    client.say("unlock");
    skip_to(&client, "Unlocked");
    thread::sleep(QUIET);
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    assert!(client.finish());
    Ok(())
}

/// Presses the surface numbered `at`.
fn press(desk: &mut Desk, at: usize) {
    desk.point(at, |pointer, surface| pointer.enter(20, surface, 9.0, 5.0));
    desk.point(at, |pointer, _| {
        pointer.button(21, 0, 0x110, ButtonState::Pressed);
    });
}

fn a_pointer_that_leaves_right_behind_the_answer_hovers_nothing() -> Result<(), String> {
    let compositor = Scripted::start("hovers", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("lock");
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        press(desk, 0);
        desk.grant(0);
        desk.point(0, |pointer, surface| pointer.leave(22, surface));
    });
    let (heard, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {heard:#?}");
    for ended in ["root cancelled", "root hovered false"] {
        assert!(heard.iter().any(|line| line == ended), "{heard:#?}");
    }
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_press_right_before_the_lock_opens_no_menu() -> Result<(), String> {
    let compositor = Scripted::start("late", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("later");
    client.say("lock");
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        press(desk, 0);
        desk.grant(0);
    });
    skip_to(&client, "root down");
    skip_to(&client, "menu is Failed(Refused)");
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.popups().count()), 0);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_menu_in_answer_to_the_lock_does_not_open() -> Result<(), String> {
    let two = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("answers", two);
    compositor.with(|desk| desk.holds_locks = true);
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("later");
    client.say("lock");
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        press(desk, 0);
        desk.grant(0);
    });
    skip_to(&client, "root cancelled");
    skip_to(&client, "Locked");
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.popups().count()), 0);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

/// Files that somebody drags stay out of the windows behind the lock, whether they
/// fall before it or after.
fn a_drag_from_before_the_lock_drops_nowhere() -> Result<(), String> {
    for falls_first in [false, true] {
        let compositor = data::compositor("drags", 1);
        compositor.with(|desk| desk.holds_locks = true);
        let mut client = start(&compositor, "last-locker");
        shown(&compositor, 0);
        client.say("lock");
        covered(&compositor, 1);
        compositor.with(|desk| desk.drag(0, &[FILES], (9.0, 5.0)));
        skip_to(&client, "root hears of files");
        let mut list = data::pipe(&compositor);
        if falls_first {
            compositor.with(Desk::let_go);
            settle(&compositor, &mut client);
        }
        compositor.with(move |desk| {
            desk.grant(0);
            if !falls_first {
                desk.let_go();
            }
        });
        let (before, locked) = client.until(|line| line == "Locked");
        assert!(locked.is_some(), "no lock after {before:#?}");
        let nothing = String::from("root hears of nothing");
        assert!(before.contains(&nothing), "{before:#?}");
        list.write_all(b"file:///tmp/a.txt\r\n")
            .expect("the app reads");
        drop(list);
        thread::sleep(QUIET);
        assert_eq!(said(&compositor, &mut client), [""; 0]);
        let told = data::said_of_drags(&compositor);
        assert!(
            !told.iter().any(|one| one.starts_with("finish")),
            "{told:?}"
        );

        client.say("unlock");
        skip_to(&client, "Unlocked");
        compositor.with(|desk| {
            desk.drag(0, &[FILES], (9.0, 5.0));
            desk.let_go();
        });
        let mut list = data::pipe(&compositor);
        list.write_all(b"file:///tmp/a.txt\r\n")
            .expect("the app reads");
        drop(list);
        skip_to(&client, "root gets 1 files");
        assert!(client.finish());
    }
    Ok(())
}

fn no_command_but_quit_counts_on_a_cover() -> Result<(), String> {
    let compositor = Scripted::start("commands", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "locker");
    client.say("unruly");
    client.say("lock");
    let (before, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {before:#?}");
    covered(&compositor, 2);
    settle(&compositor, &mut client);
    let asked = |desk: &mut Desk| {
        let traces = desk.covers().flat_map(|one| one.trace.clone());
        let frame = |one: &String| ["frame", "commit"].contains(&one.as_str());
        traces.filter(|one| !frame(one)).collect::<Vec<_>>()
    };
    let opened = [
        "get_lock_surface PLAIN-1",
        "ack_configure",
        "attach 800 600",
        "get_lock_surface WIDE-1",
        "ack_configure",
        "attach 1920 1080",
    ];
    assert_eq!(compositor.with(asked), opened);
    client.say("commands PLAIN-1");
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    assert_eq!(compositor.with(asked), opened);
    let takes_clicks = |one: &Surface| one.clickable.is_none();
    assert!(compositor.with(move |desk| desk.covers().all(takes_clicks)));
    let looks: Vec<_> = before
        .iter()
        .filter(|line| line.contains(" looks "))
        .collect();
    let plain = "PLAIN-1 looks resizable true, fullscreen false, maximized false";
    let wide = "WIDE-1 looks resizable true, fullscreen false, maximized false";
    assert_eq!(looks, [plain, wide]);
    client.say("quit PLAIN-1");
    settle(&compositor, &mut client);
    client.say("unlock");
    skip_to(&client, "ended");
    Ok(())
}

fn a_window_that_comes_back_behind_the_lock_hears_nothing() -> Result<(), String> {
    let compositor = Scripted::start("comes-back", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("window");
    shown(&compositor, 1);
    lock_with(&mut client);
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    client.say("hide window");
    gone(&compositor, 1);
    client.say("show window");
    shown(&compositor, 3);
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    let types = |desk: &mut Desk| {
        desk.type_at(3, enter(Q));
        desk.type_at(3, key(A, KeyState::Pressed));
        desk.type_at(3, key(A, KeyState::Released));
    };
    compositor.with(types);
    let heard = said(&compositor, &mut client);
    assert!(
        !heard.iter().any(|line| line.starts_with("window ")),
        "{heard:#?}"
    );
    compositor.with(|desk| desk.type_at(3, |keyboard, surface| keyboard.leave(2, surface)));
    client.say("unlock");
    skip_to(&client, "Unlocked");
    compositor.with(types);
    let mut heard = said(&compositor, &mut client);
    heard.sort_unstable();
    let types = "window types a while Unlocked";
    assert_eq!(heard, ["window focused true", types]);
    assert!(client.finish());
    Ok(())
}

fn a_press_from_before_the_lock_is_worth_nothing_after_it() -> Result<(), String> {
    let compositor = Scripted::start("worth", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("later");
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(|desk| desk.holds_frames = true);
    for width in [700, 600] {
        compositor.with(move |desk| desk.resize(0, (width, 32)));
        settle(&compositor, &mut client);
    }
    compositor.with(|desk| {
        press(desk, 0);
        desk.grant(0);
    });
    skip_to(&client, "root down");
    skip_to(&client, "Locked");
    client.say("unlock");
    skip_to(&client, "Unlocked");
    client.say("grab root");
    settle(&compositor, &mut client);
    let grabs = compositor.with(|desk| {
        let popups = desk.popups().filter_map(|one| one.popup.as_ref());
        popups.map(|popup| popup.grab).collect::<Vec<_>>()
    });
    assert_eq!(grabs, [None], "a menu opened on a press of before");
    assert!(client.finish());
    Ok(())
}

fn a_press_on_a_cover_does_nothing_behind_it() -> Result<(), String> {
    let compositor = Scripted::start("under", offer(&[PLAIN]));
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("window");
    shown(&compositor, 1);
    client.say("later");
    lock_with(&mut client);
    covered(&compositor, 1);
    compositor.with(|desk| press(desk, cover_on(desk, "PLAIN-1")));
    skip_to(&client, "PLAIN-1 down");
    skip_to(&client, "menu is Failed(Refused)");
    settle(&compositor, &mut client);
    let trace = compositor.with(|desk| {
        assert_eq!(desk.popups().count(), 0);
        assert!(desk.tokens.is_empty(), "the window asks for the front");
        desk.surfaces[1].trace.clone()
    });
    assert!(
        !trace.iter().any(|one| one.starts_with("move")),
        "{trace:#?}"
    );
    client.say("unlock");
    skip_to(&client, "Unlocked");
    compositor.with(|desk| press(desk, 0));
    compositor.wait("no menu after the lock", |desk| {
        (desk.popups().count() == 1).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn what_is_composed_in_a_window_ends_with_the_lock() -> Result<(), String> {
    let offer = Offer {
        text_inputs: true,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("composed", offer);
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = start(&compositor, "last-locker");
    client.say("write");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    let pixels = |desk: &mut Desk| {
        let picture = desk.surfaces[1].picture.as_ref();
        picture.expect("the window shows").pixels.clone()
    };
    let plain = compositor.with(pixels);
    compositor.with(|desk| {
        let surface = desk.surfaces[1].object.clone();
        desk.text_inputs[0].enter(&surface);
    });
    settle(&compositor, &mut client);
    let known = compositor.with(|desk| desk.text_inputs[0].commits.len() as u32);
    assert_eq!(known, 1);
    compositor.with(move |desk| {
        let object = &desk.text_inputs[0].object;
        object.preedit_string(Some("composed".into()), 0, 0);
        object.done(known);
    });
    settle(&compositor, &mut client);
    assert_ne!(compositor.with(pixels), plain);
    let known = compositor.with(|desk| desk.text_inputs[0].commits.len() as u32);
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(move |desk| {
        desk.grant(0);
        let object = &desk.text_inputs[0].object;
        object.commit_string(Some("x".into()));
        object.done(known);
    });
    skip_to(&client, "Locked");
    let heard = said(&compositor, &mut client);
    assert_eq!(heard, [""; 0]);
    compositor.with(move |desk| {
        assert!(pixels(desk) == plain, "the composed text stays");
        let last = desk.text_inputs[0].commits.last();
        assert_eq!(last.expect("a commit"), &["disable"]);
    });
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_cover_keeps_the_focus_when_the_lock_comes() -> Result<(), String> {
    let compositor = Scripted::start("focus", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "locker");
    client.say("lock");
    covered(&compositor, 1);
    compositor.with(|desk| {
        desk.type_at(cover_on(desk, "PLAIN-1"), |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.grant(0);
    });
    skip_to(&client, "PLAIN-1 focused true");
    let (heard, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {heard:#?}");
    assert_eq!(heard, [""; 0]);
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn an_input_method_hears_nothing_of_a_password_on_the_lock() -> Result<(), String> {
    let offer = Offer {
        text_inputs: true,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("password", offer);
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor, "secret-locker");
    lock_with(&mut client);
    covered(&compositor, 1);
    compositor.with(|desk| {
        let at = cover_on(desk, "PLAIN-1");
        let surface = desk.surfaces[at].object.clone();
        desk.text_inputs[0].enter(&surface);
        desk.type_at(at, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(at, key(Q, KeyState::Pressed));
        desk.type_at(at, key(Q, KeyState::Released));
    });
    skip_to(&client, "a password of 1");
    settle(&compositor, &mut client);
    let commits = compositor.with(|desk| desk.text_inputs[0].commits.clone());
    assert_eq!(commits, [[""; 0]; 0], "it is on for a password");
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_menu_inside_a_window_closes_with_the_lock() -> Result<(), String> {
    let compositor = Scripted::start("inside", offer(&[PLAIN]));
    let mut client = start(&compositor, "last-locker");
    shown(&compositor, 0);
    client.say("menu");
    skip_to(&client, "inside true");
    client.say("lock");
    skip_to(&client, "inside false");
    client.say("unlock");
    skip_to(&client, "Unlocked");
    assert!(client.finish());
    Ok(())
}

fn a_cover_that_breaks_is_built_again() -> Result<(), String> {
    let compositor = Scripted::start("breaks", offer(&[PLAIN, WIDE]));
    let mut client = start_locked(&compositor);
    covered(&compositor, 2);
    settle(&compositor, &mut client);
    let first = compositor.with(|desk| {
        let at = cover_on(desk, "PLAIN-1");
        desk.resize(at, (30_000, 30_000));
        at
    });
    let broke = Instant::now();
    compositor.wait("no other cover", move |desk| {
        let mut later = desk.surfaces.iter().skip(first + 1);
        later
            .find(|one| {
                let cover = one.cover.as_ref();
                cover.is_some_and(|cover| cover.screen == "PLAIN-1") && one.picture.is_some()
            })
            .map(|_| ())
    });
    assert!(broke.elapsed() >= Duration::from_secs(1), "without a pause");
    assert_eq!(covered(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    assert_eq!(ends(&compositor, 0), [""; 0]);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_cover_has_no_popups_and_shows_nothing_behind_it() -> Result<(), String> {
    let compositor = Scripted::start("behind", offer(&[PLAIN]));
    let mut client = start(&compositor, "clear-locker");
    lock_with(&mut client);
    covered(&compositor, 1);
    client.say("popup PLAIN-1");
    skip_to(&client, "popup is Failed(Refused)");
    let (opaque, pixels) = compositor.with(|desk| {
        let one = desk.covers().next().expect("a cover");
        let picture = one.picture.as_ref().expect("it shows");
        (picture.opaque, picture.pixels.clone())
    });
    assert!(opaque);
    let (pixels, _) = pixels.as_chunks::<4>();
    assert!(pixels.iter().all(|pixel| pixel[3] == 255));
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

fn a_compositor_without_locks_says_so() -> Result<(), String> {
    for locks in [true, false] {
        let offer = Offer {
            locks,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start("support", offer);
        let mut client = start(&compositor, "locker");
        client.say("support");
        skip_to(&client, &format!("locks: {locks}"));
        if !locks {
            client.say("lock");
            skip_to(&client, "lock: Err(Unsupported)");
        }
        assert!(client.finish());
    }
    Ok(())
}

fn an_app_with_an_ordinary_first_window_locks_the_session() -> Result<(), String> {
    for layers in [true, false] {
        let bare = Offer {
            layers,
            decorations: false,
            ..offer(&[PLAIN, WIDE])
        };
        let compositor = Scripted::start("window-locks", bare);
        send_keymap(&compositor, KEYMAP);
        let mut client = start_native(&compositor, "window-locker");
        assert_eq!(corner(&compositor, 0), [0, 255, 0], "the app draws a frame");
        lock_with(&mut client);
        assert_eq!(covered(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
        client.say("commands PLAIN-1");
        settle(&compositor, &mut client);
        covers_look(&compositor, [(800, 600), (1280, 720)]);
        compositor.with(|desk| desk.resize(cover_on(desk, "PLAIN-1"), (900, 700)));
        covers_look(&compositor, [(900, 700), (1280, 720)]);
        compositor.with(|desk| {
            let at = cover_on(desk, "PLAIN-1");
            desk.type_at(at, enter(Q));
            desk.type_at(at, key(A, KeyState::Pressed));
        });
        skip_to(&client, "PLAIN-1 types a while Locked");
        client.say("close root");
        settle(&compositor, &mut client);
        assert!(!client.has_ended(), "it ends while the session is locked");
        assert_eq!(ends(&compositor, 0), [""; 0]);
        covered(&compositor, 2);
        client.say("unlock");
        skip_to(&client, "ended");
        assert_eq!(ends(&compositor, 0), ["unlock_and_destroy"]);

        let compositor = Scripted::start(
            "window-stays",
            Offer {
                layers,
                ..offer(&[PLAIN])
            },
        );
        let mut client = start_native(&compositor, "hidden-window-locker");
        lock_with(&mut client);
        covered(&compositor, 1);
        client.say("unlock");
        skip_to(&client, "Unlocked");
        settle(&compositor, &mut client);
        assert!(!client.has_ended(), "a cover is no window of the app");
        assert!(client.finish());
    }

    let offer = Offer {
        locks: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("window-cannot", offer);
    let mut client = start_native(&compositor, "window-locker");
    shown(&compositor, 0);
    client.say("lock");
    skip_to(&client, "lock: Err(Unsupported)");
    settle(&compositor, &mut client);
    assert!(compositor.with(|desk| desk.surfaces[0].alive));
    assert!(client.finish());
    Ok(())
}

/// Waits until the covers have these sizes, and nothing but their own color.
fn covers_look(compositor: &Scripted, sizes: [(i32, i32); 2]) {
    compositor.wait("other covers", move |desk| {
        let pictures: Vec<_> = desk
            .covers()
            .filter_map(|one| one.picture.as_ref())
            .collect();
        let shows = pictures.iter().map(|one| one.shows);
        let plain = pictures.iter().all(|one| {
            let (pixels, _) = one.pixels.as_chunks::<4>();
            pixels.iter().all(|pixel| pixel[..3] == COVER)
        });
        (plain && shows.eq(sizes.map(Some))).then_some(())
    });
}

/// What the compositor needs for a lock.
const NEEDS: &[(&str, u32)] = &[
    ("zwlr_layer_shell_v1", 4),
    ("ext_session_lock_manager_v1", 1),
];

/// Waits until every pixel of `count` monitors has the color of a cover.
fn wait_for_covers(session: &Wayland, count: usize) {
    let shows = wait_for(|| {
        let pictures = session.pictures();
        let covered = |one: &Picture| {
            let mut pixels = one.pixels.iter();
            pixels.all(|pixel| *pixel == COVER)
        };
        (pictures.len() == count && pictures.iter().all(covered)).then_some(())
    });
    assert!(shows.is_some(), "something else shows");
}

/// Returns whether any monitor shows the white strip of the desktop.
fn shows_desktop(session: &Wayland) -> bool {
    let pictures = session.pictures();
    let white = |pixel: &[u8; 3]| *pixel == [255; 3];
    pictures.iter().any(|one| one.pixels.iter().any(white))
}

/// Shows a white strip on each monitor of `session`.
fn desktop(session: &Wayland) -> Client {
    let desktop = Client::start(session.client(&this("launcher")));
    let shows = wait_for(|| {
        let pictures = session.pictures();
        let white = |pixel: &[u8; 3]| *pixel == [255; 3];
        let each = |one: &Picture| one.pixels.iter().any(white);
        pictures.iter().all(each).then_some(())
    });
    assert!(shows.is_some(), "no desktop shows");
    desktop
}

fn a_locked_session_shows_only_the_lock() -> Result<(), String> {
    let session = Wayland::start("locked", NEEDS)?;
    let desktop = desktop(&session);
    let mut locker = Client::start(session.client(&this("locker")));
    lock_with(&mut locker);
    wait_for_covers(&session, 2);
    session.key(Q, true);
    session.key(Q, false);
    let (before, typed) = locker.until(|line| line.ends_with(" types q while Locked"));
    assert!(typed.is_some(), "no key in {before:#?}");

    let mut second = Client::start(session.client(&this("locker")));
    second.say("lock");
    skip_to(&second, "Refused");
    assert!(second.finish());
    wait_for_covers(&session, 2);

    session.turn_on(1);
    wait_for_covers(&session, 1);
    session.turn_on(2);
    wait_for_covers(&session, 2);

    locker.say("unlock and leave");
    skip_to(&locker, "ended");
    let shows = wait_for(|| shows_desktop(&session).then_some(()));
    assert!(shows.is_some(), "the desktop does not come back");
    assert!(desktop.finish());
    Ok(())
}

fn an_animated_lock_follows_a_monitor_that_changes_its_size() -> Result<(), String> {
    let session = Wayland::start("changes", NEEDS)?;
    let mut locker = Client::start(session.client(&this("locker")));
    lock_with(&mut locker);
    wait_for_covers(&session, 2);
    for round in 0..25 {
        for size in [(1000, 700), (1000, 700), (900, 640), (900, 640)] {
            locker.say("blink");
            session.arrange(size, 1.0);
            assert!(!locker.has_ended(), "it died in round {round}");
        }
    }
    wait_for_covers(&session, 2);
    locker.say("unlock and leave");
    skip_to(&locker, "ended");
    Ok(())
}

fn a_killed_lock_leaves_the_session_locked_until_the_next_one() -> Result<(), String> {
    let session = Wayland::start("killed", NEEDS)?;
    let desktop = desktop(&session);
    let mut locker = Client::start(session.client(&this("locker")));
    lock_with(&mut locker);
    wait_for_covers(&session, 2);
    drop(locker);
    let gone = wait_for(|| {
        let pictures = session.pictures();
        let covered = |one: &Picture| one.pixels.contains(&COVER);
        (!pictures.iter().any(covered)).then_some(())
    });
    assert!(gone.is_some(), "the picture of a dead program stays");
    assert!(!shows_desktop(&session), "a crash shows the desktop");

    let mut next = Client::start(session.client(&this("locker")));
    lock_with(&mut next);
    wait_for_covers(&session, 2);
    next.say("unlock and leave");
    skip_to(&next, "ended");
    let shows = wait_for(|| shows_desktop(&session).then_some(()));
    assert!(shows.is_some(), "the desktop does not come back");
    assert!(desktop.finish());
    Ok(())
}

/// Sends what is still waiting when the process ends, as an app may that has
/// protocols of its own. So a request that the run left behind arrives too.
struct Late(Connection);

impl Drop for Late {
    fn drop(&mut self) {
        let _ = self.0.flush();
    }
}

thread_local! {
    /// The scopes of the windows, by the name of the window.
    static SCOPES: RefCell<HashMap<String, Owner>> = RefCell::default();
    /// The connection, which stays open until the process ends.
    static LATE: RefCell<Option<Late>> = const { RefCell::new(None) };
    /// Whether the next cover that is built or pressed panics.
    static BREAKS: Cell<bool> = const { Cell::new(false) };
    /// The password that somebody types on the covers, if they ask for one.
    static PASSWORD: RefCell<Option<RwSignal<String>>> = const { RefCell::new(None) };
    /// The color of the covers, unless they have none.
    static COLOR: RefCell<Option<RwSignal<Color>>> = const { RefCell::new(None) };
    /// Whether the menu inside the first window is open.
    static MENU: RefCell<Option<RwSignal<bool>>> = const { RefCell::new(None) };
    /// Opens a menu in the next frame of the first window, once a check wants that.
    static LATER: RefCell<Option<RwSignal<bool>>> = const { RefCell::new(None) };
    /// The ordinary window, if it is open.
    static WINDOW: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
    /// Whether each cover runs the [`commands`] while it is built.
    static UNRULY: Cell<bool> = const { Cell::new(false) };
    /// The scope of the code that locked the session.
    static LOCKED_BY: RefCell<Option<Owner>> = const { RefCell::new(None) };
}

pub(crate) fn note(name: &str) {
    let scope = Owner::current().expect("a build has a scope");
    SCOPES.with_borrow_mut(|all| all.insert(name.to_owned(), scope));
}

pub(crate) fn within<T>(name: &str, act: impl FnOnce() -> T) -> T {
    let scope = SCOPES.with_borrow(|all| all[name].clone());
    scope.with(act)
}

/// A panel that fills the window `name` and says what it hears.
fn hears(name: &str) -> Element<Panel> {
    note(name);
    let (shows, mut before) = (name.to_owned(), window::focused());
    RenderEffect::new(move || {
        let focused = window::focused();
        if std::mem::replace(&mut before, focused) != focused {
            println!("{shows} focused {focused}");
        }
    });
    let (down, cancelled, types) = (name.to_owned(), name.to_owned(), name.to_owned());
    let (moved, hovered, dropped) = (name.to_owned(), name.to_owned(), name.to_owned());
    let (pinched, entered) = (name.to_owned(), name.to_owned());
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .on_pointer_down(move |_| {
            assert!(!BREAKS.get(), "no press of {down}");
            println!("{down} down");
            match LATER.with_borrow(Clone::clone) {
                Some(later) if down == "root" => later.set(true),
                Some(_) => {
                    within("root", || popup("menu", true));
                    within("window", window::start_move);
                    WINDOW.with_borrow(|window| window.as_ref().expect("a window").focus());
                }
                None if down == "root" || down == "window" => popup("menu", true),
                None => {}
            }
        })
        .on_hover(move |hovered| println!("{entered} hovered {hovered}"))
        .on_pointer_move(move |_| println!("{moved} moved"))
        .on_pointer_cancel(move || {
            println!("{cancelled} cancelled");
            if LATER.with_borrow(Option::is_some) {
                within("root", || popup("menu", true));
            }
        })
        .on_gesture(move |step| println!("{pinched} pinch {:?}", step.phase))
        .on_file_hover(move |files| {
            let what = if files.is_some() { "files" } else { "nothing" };
            println!("{hovered} hears of {what}");
        })
        .on_file_drop(move |files, _| println!("{dropped} gets {} files", files.len()))
        .focusable()
        .autofocus()
        .on_key(move |event| {
            if let Key::Character(key) = &event.key
                && event.pressed
            {
                if event.repeat {
                    println!("{types} repeats {key}");
                } else {
                    println!("{types} types {key} while {:?}", lock::state());
                }
            }
            Handled::No
        })
}

/// Opens a popup called `name` beside the running window, and says when it ends.
fn popup(name: &'static str, grab: bool) {
    let place = PopupPlace::new(Rect::new(0.0, 0.0, 20.0, 20.0)).grab(grab);
    let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place));
    let build = || panel().width(px(60.0)).height(px(40.0));
    let popup: WindowHandle = window::open(attributes, build);
    within("app", || {
        RenderEffect::new(move || {
            if popup.state().is_over() {
                println!("{name} is {:?}", popup.state());
            }
        });
    });
}

/// Runs every command for the window of the code that calls this.
fn commands() {
    let small = Size::new(100.0, 80.0);
    let other = window::outputs().last().expect("a monitor").id;
    window::set_size(small);
    window::set_min_size(Some(small));
    window::set_max_size(Some(small));
    window::set_fullscreen(true);
    window::set_resizable(false);
    window::toggle_maximize();
    window::minimize();
    window::start_move();
    window::show_menu();
    window::request_attention();
    window::set_output(other);
    window::update_layer(|layer| layer.namespace("other"));
    window::set_input_region(Some(Vec::new()));
    window::set_visible(false);
    window::close();
}

fn cover(output: Output) -> Element<Panel> {
    let name = output.name.unwrap_or_default();
    assert!(!BREAKS.get(), "no cover for {name}");
    println!("covers {name}");
    if UNRULY.get() {
        commands();
        let shows = name.clone();
        RenderEffect::new(move || {
            let (resizable, fullscreen) = (window::resizable(), window::fullscreen());
            let maximized = window::maximized();
            println!(
                "{shows} looks resizable {resizable}, fullscreen {fullscreen}, \
                 maximized {maximized}"
            );
        });
    }
    Owner::on_cleanup(|| println!("cleaned up while {:?}", lock::state()));
    let color = COLOR.with_borrow(Clone::clone);
    if let Some(password) = PASSWORD.with_borrow(Clone::clone) {
        let field = text_input(password).password(|| true).autofocus();
        return panel().child(field.width(px(280.0)));
    }
    let cover = hears(&name);
    match color {
        Some(color) => cover.background(move || color.get().into()),
        None => cover,
    }
}

fn follow(line: &str) -> bool {
    match line.split_once(' ').unwrap_or((line, "")) {
        ("lock", _) => {
            let scope = Owner::root();
            println!("lock: {:?}", scope.with(|| lock::lock(cover)));
            LOCKED_BY.set(Some(scope));
        }
        ("unlock", then) => {
            println!("unlock: {:?}", lock::unlock());
            if then == "and leave" {
                window::quit();
            }
        }
        ("leave", _) => window::quit(),
        ("quit", name) => within(name, window::quit),
        ("support", _) => println!("locks: {}", window::supports(Capability::SessionLock)),
        ("close", name) => within(name, window::close),
        ("move", name) => within(name, || {
            let other = window::outputs().last().expect("a monitor").id;
            window::set_output(other);
        }),
        ("end", _) => {
            let scope = LOCKED_BY.take().expect("a lock");
            scope.cleanup();
        }
        ("open", _) => within("app", || {
            window::open(strip(), panel);
        }),
        ("insist", _) => {
            RenderEffect::new(|| {
                if lock::state() == LockState::Ended {
                    println!("again: {:?}", lock::lock(cover));
                }
            });
        }
        ("window", _) => within("app", || {
            let size = Size::new(300.0, 200.0);
            let attributes = WindowAttributes::new().size(size);
            WINDOW.set(Some(window::open(attributes, || hears("window"))));
        }),
        ("write", _) => within("app", || {
            let size = Size::new(300.0, 200.0);
            window::open(WindowAttributes::new().size(size), || {
                let text = RwSignal::new(String::new());
                let written = text.clone();
                RenderEffect::new(move || match written.get().as_str() {
                    "" => {}
                    written => println!("wrote {written}"),
                });
                panel().child(text_input(text).autofocus().width(px(280.0)))
            });
        }),
        ("later", _) => within("root", || {
            let later = RwSignal::new(false);
            LATER.set(Some(later.clone()));
            RenderEffect::new(move || {
                if later.get() {
                    within("root", || popup("menu", true));
                }
            });
        }),
        ("token", name) => within(name, || {
            wayland::request_token(None, |token| println!("token: {token:?}"));
        }),
        ("grab", name) => within(name, || popup("menu", true)),
        ("popup", name) => within(name, || popup("popup", false)),
        ("blink", _) => COLOR.with_borrow(|color| {
            let color = color.as_ref().expect("a color");
            color.update(|color| *color = Color::rgb(color.r ^ 1, color.g, color.b));
        }),
        ("menu", _) => MENU.with_borrow(|open| open.as_ref().expect("a menu").set(true)),
        ("panic", _) => panic!("the lock screen breaks"),
        ("break", _) => BREAKS.set(true),
        ("hide", name) => within(name, || window::set_visible(false)),
        ("show", name) => within(name, || window::set_visible(true)),
        ("unruly", _) => UNRULY.set(true),
        ("commands", name) => within(name, commands),
        ("exit", _) => std::process::exit(3),
        _ => return false,
    }
    true
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let run_until = match name {
        "locker" | "clear-locker" | "secret-locker" | "early-locker" => RunUntil::Quit,
        "first-locker" | "window-locker" => RunUntil::FirstWindowCloses,
        "last-locker" | "hidden-locker" | "hidden-window-locker" => RunUntil::LastWindowCloses,
        _ => return None,
    };
    let options = if matches!(name, "first-locker" | "last-locker" | "early-locker") {
        strip().into()
    } else if let "window-locker" | "hidden-window-locker" = name {
        let window = WindowAttributes::new().size(Size::new(300.0, 200.0));
        WindowOptions {
            client_frame: Some(Rc::new(frame)),
            ..window.visible(name == "window-locker").into()
        }
    } else {
        hidden(RendererChoice::Cpu)
    };
    let options = WindowOptions {
        run_until,
        ..options
    };
    let (clear, asks) = (name == "clear-locker", name == "secret-locker");
    let early = name == "early-locker";
    let build = move || {
        note("app");
        if early {
            println!("lock: {:?}", lock::lock(cover));
        }
        LATE.set(wayland::connection().map(Late));
        RenderEffect::new(|| println!("{:?}", lock::state()));
        let menu = RwSignal::new(false);
        MENU.set(Some(menu.clone()));
        let open = menu.clone();
        RenderEffect::new(move || println!("inside {}", open.get()));
        hears("root").overlay(menu, Placement::Below, || {
            panel().width(px(9.0)).height(px(9.0))
        })
    };
    Some(exit(run_with(options, build, move |app| {
        if clear {
            let sheet = ":root { --window: #20202040; }";
            app.add_stylesheet(Stylesheet::parse("clear", sheet));
        } else {
            let [blue, green, red] = COVER;
            let color = RwSignal::new(Color::rgb(red, green, blue));
            COLOR.set(Some(color));
        }
        if asks {
            let password = RwSignal::new(String::new());
            PASSWORD.set(Some(password.clone()));
            RenderEffect::new(move || {
                println!("a password of {}", password.get().len());
            });
        }
        listen_for(follow);
    })))
}
