//! What a keyboard types into the surfaces of a desktop shell, on a compositor
//! that a check scripts, and on a real one beside an ordinary window.

use std::fs::File;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use crate::wayland::{self, wayland_client};
use smudge_core::element::Element;
use smudge_core::geometry::{Point, Size};
use smudge_core::input::{Handled, Key, KeyEvent};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Direction, pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, KeyboardInteractivity, LayerAttributes, ShellLayer, WindowAttributes,
};
use smudge_platform::{RendererChoice, run_with};
use smudge_text::text_input;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::{self, WlSurface as WlOwnSurface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_server::protocol::wl_keyboard::{KeyState, KeymapFormat, WlKeyboard};
use wayland_server::protocol::wl_pointer::{Axis, ButtonState};
use wayland_server::protocol::wl_seat::Capability;
use wayland_server::protocol::wl_surface::WlSurface;

use crate::layers::{
    PLAIN, WIDE, assert_says, enter as point_at, exit, hidden, listen, offer, press, said, settle,
    shown, start_with, strips, strips_on_each_monitor, wakes,
};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Offer, Rate, Scripted, Surface};
use crate::server::{BACKEND, Client, Wayland, wait_for};

/// A keymap with an English and a Russian layout.
pub(crate) const KEYMAP: &str = include_str!("keymap.xkb");

/// The keys that make a character together.
const COMPOSE: &str = include_str!("compose");

const ESCAPE: u32 = 1;
const Q: u32 = 16;
const E: u32 = 18;
pub(crate) const A: u32 = 30;
const QUOTE: u32 = 40;
const SHIFT: u32 = 42;
const F12: u32 = 88;
/// A key that no keymap of these tests names.
const NAMELESS: u32 = 600;
const MENU: u32 = 127;

/// The bits of the modifiers in every keymap.
const SHIFTED: u32 = 1;
const CAPS: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
const NUM: u32 = 1 << 4;
const META: u32 = 1 << 6;
const ALT_GR: u32 = 1 << 7;

/// How many bytes a keymap may have.
const MOST: u32 = 1 << 20;

/// How many keys wait for the first frame of a surface.
const WAITING: usize = 256;

/// How long the check waits for a repeat that must not come, which is many
/// times the gap between two.
pub(crate) const QUIET: Duration = Duration::from_millis(400);

pub(crate) const FAST: Rate = Rate {
    delay: 100,
    each_second: 25,
};

/// The checks of this module by their names.
pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_keyboard_types_into_the_strip_that_has_it",
        a_keyboard_types_into_the_strip_that_has_it,
    ),
    (
        "dead_keys_and_compose_make_one_character",
        dead_keys_and_compose_make_one_character,
    ),
    (
        "the_first_keys_make_a_character_with_any_compose_file",
        the_first_keys_make_a_character_with_any_compose_file,
    ),
    (
        "without_a_compose_file_only_the_dead_keys_are_lost",
        without_a_compose_file_only_the_dead_keys_are_lost,
    ),
    (
        "a_held_key_repeats_until_something_ends_it",
        a_held_key_repeats_until_something_ends_it,
    ),
    (
        "a_release_counts_before_a_repeat_that_is_late",
        a_release_counts_before_a_repeat_that_is_late,
    ),
    (
        "keys_that_come_before_the_first_frame_are_typed",
        keys_that_come_before_the_first_frame_are_typed,
    ),
    (
        "a_key_that_was_down_before_types_nothing",
        a_key_that_was_down_before_types_nothing,
    ),
    (
        "a_key_stays_the_same_when_the_keymap_changes_below_it",
        a_key_stays_the_same_when_the_keymap_changes_below_it,
    ),
    (
        "a_broken_keymap_gives_no_keys_and_one_report",
        a_broken_keymap_gives_no_keys_and_one_report,
    ),
    (
        "two_keyboards_type_into_the_same_strip",
        two_keyboards_type_into_the_same_strip,
    ),
    ("old_seats_have_keys_too", old_seats_have_keys_too),
    (
        "a_text_field_takes_what_is_typed_and_only_its_caret_blinks",
        a_text_field_takes_what_is_typed_and_only_its_caret_blinks,
    ),
    (
        "a_surface_of_the_apps_own_code_keeps_its_input",
        a_surface_of_the_apps_own_code_keeps_its_input,
    ),
    (
        "the_old_devices_of_a_seat_do_nothing_more",
        the_old_devices_of_a_seat_do_nothing_more,
    ),
    (
        "a_key_before_the_end_of_its_surface_is_typed",
        a_key_before_the_end_of_its_surface_is_typed,
    ),
    (
        "what_waits_for_the_first_frame_takes_the_keyboard_from_nobody",
        what_waits_for_the_first_frame_takes_the_keyboard_from_nobody,
    ),
    (
        "shift_of_a_keyboard_that_left_ends_with_the_first_frame",
        shift_of_a_keyboard_that_left_ends_with_the_first_frame,
    ),
    (
        "a_mouse_that_waits_is_over_the_first_frame",
        a_mouse_that_waits_is_over_the_first_frame,
    ),
    (
        "only_so_much_waits_for_the_first_frame",
        only_so_much_waits_for_the_first_frame,
    ),
    (
        "shift_ends_when_nobody_holds_it_there_anymore",
        shift_ends_when_nobody_holds_it_there_anymore,
    ),
    (
        "no_repeat_wakes_the_app_once_its_window_is_gone",
        no_repeat_wakes_the_app_once_its_window_is_gone,
    ),
    ("a_keymap_reads_no_other_file", a_keymap_reads_no_other_file),
    (
        "the_same_keys_mean_the_same_in_x11_windows_with_and_without_winit",
        the_same_keys_mean_the_same_in_x11_windows_with_and_without_winit,
    ),
    (
        "the_same_keys_mean_the_same_in_a_strip_and_in_a_window",
        the_same_keys_mean_the_same_in_a_strip_and_in_a_window,
    ),
    (
        "an_overlay_takes_the_keyboard_and_closes_with_escape",
        an_overlay_takes_the_keyboard_and_closes_with_escape,
    ),
];

/// Starts the client "types" on `compositor`, whose keyboard has [`KEYMAP`], and
/// waits until it has asked for the keyboard.
fn start_typing(compositor: &Scripted) -> Client {
    let compose = compositor.write("compose", COMPOSE.as_bytes());
    start_typing_with(compositor, |command| {
        command.env("XCOMPOSEFILE", compose);
    })
}

/// Does what [`start_typing`] does, with a command that `prepare` changes.
fn start_typing_with(compositor: &Scripted, prepare: impl FnOnce(&mut Command)) -> Client {
    send_keymap(compositor, KEYMAP);
    let client = start_with(compositor, "types", prepare);
    shown(compositor, 0);
    compositor.wait("nobody asks for the keyboard", |desk| {
        (desk.keyboards() > 0).then_some(())
    });
    skip_to(&client, "PLAIN-1 focused false");
    client
}

/// Tells every keyboard of `compositor` the keymap `text`.
pub(crate) fn send_keymap(compositor: &Scripted, text: &str) {
    let size = text.len() as u32 + 1;
    send_file(
        compositor,
        format!("{text}\0").as_bytes(),
        size,
        KeymapFormat::XkbV1,
    );
}

/// Tells every keyboard of `compositor` a keymap of `size` bytes in a file that
/// has `bytes`.
fn send_file(compositor: &Scripted, bytes: &[u8], size: u32, format: KeymapFormat) {
    let path = compositor.write("keymap", bytes);
    let file = File::open(path).expect("it was written");
    compositor.with(move |desk| desk.change_keymap(file, size, format));
}

pub(crate) fn enter(held: &[u32]) -> impl Fn(&WlKeyboard, &WlSurface) {
    let held: Vec<u8> = held.iter().flat_map(|key| key.to_ne_bytes()).collect();
    move |keyboard, surface| {
        keyboard.enter(1, surface, held.clone());
        keyboard.modifiers(1, 0, 0, 0, 0);
    }
}

pub(crate) fn leave(keyboard: &WlKeyboard, surface: &WlSurface) {
    keyboard.leave(1, surface);
}

pub(crate) fn down(key: u32) -> impl Fn(&WlKeyboard, &WlSurface) {
    move |keyboard, _| keyboard.key(1, 0, key, KeyState::Pressed)
}

pub(crate) fn up(key: u32) -> impl Fn(&WlKeyboard, &WlSurface) {
    move |keyboard, _| keyboard.key(1, 0, key, KeyState::Released)
}

fn modifiers(pressed: u32, layout: u32) -> impl Fn(&WlKeyboard, &WlSurface) {
    move |keyboard, _| keyboard.modifiers(1, pressed, 0, 0, layout)
}

/// Gives the keyboard to the strip numbered 0, which says so.
fn focus(compositor: &Scripted, client: &Client) {
    compositor.with(|desk| desk.type_at(0, enter(&[])));
    assert_says(client, &["PLAIN-1 focused true"]);
}

fn a_keyboard_types_into_the_strip_that_has_it() -> Result<(), String> {
    let compositor = Scripted::start("types", offer(&[PLAIN, WIDE]));
    let client = start_typing(&compositor);
    assert_eq!(strips(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    skip_to(&client, "WIDE-1 focused false");
    focus(&compositor, &client);
    compositor.with(|desk| {
        desk.type_at(0, down(A));
        desk.type_at(0, up(A));
        desk.type_at(0, down(SHIFT));
        desk.type_at(0, modifiers(SHIFTED, 0));
        desk.type_at(0, down(A));
        desk.type_at(0, modifiers(CONTROL, 1));
        desk.type_at(0, up(A));
    });
    assert_says(
        &client,
        &[
            "PLAIN-1 left down 'a' \"a\"",
            "PLAIN-1 left up 'a' \"a\"",
            "PLAIN-1 left down Other",
            "PLAIN-1 left down shift 'A' \"A\"",
            "PLAIN-1 left up control 'ф' \"ф\"",
        ],
    );

    compositor.with(|desk| {
        desk.point(0, point_at(1, 150.0, 5.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        desk.point(0, press(0x110, ButtonState::Released));
        desk.type_at(0, leave);
    });
    assert_says(&client, &["PLAIN-1 focused false"]);
    compositor.with(|desk| desk.type_at(1, enter(&[])));
    assert_says(&client, &["WIDE-1 focused true"]);
    compositor.with(|desk| {
        desk.type_at(1, down(A));
        desk.type_at(1, leave);
    });
    assert_says(
        &client,
        &["WIDE-1 left down 'a' \"a\"", "WIDE-1 focused false"],
    );
    focus(&compositor, &client);
    compositor.with(|desk| desk.type_at(0, down(A)));
    assert_says(&client, &["PLAIN-1 right down 'a' \"a\""]);
    assert!(client.finish());
    Ok(())
}

/// Presses and releases each of `keys` with the strip numbered 0, and checks
/// what `client` says of the presses alone.
fn assert_types(compositor: &Scripted, client: &mut Client, keys: &[u32], lines: &[&str]) {
    for key in keys.iter().copied() {
        compositor.with(move |desk| {
            desk.type_at(0, down(key));
            desk.type_at(0, up(key));
        });
    }
    let said = said(compositor, client);
    let presses = said.iter().filter_map(|line| line.split_once(" down "));
    let presses: Vec<_> = presses.map(|(_, what)| what).collect();
    assert_eq!(presses, lines);
}

fn dead_keys_and_compose_make_one_character() -> Result<(), String> {
    let compositor = Scripted::start("composes", offer(&[PLAIN]));
    let mut client = start_typing(&compositor);
    focus(&compositor, &client);
    for (keys, lines) in [
        (&[QUOTE, E][..], &["Other", "'é' \"é\""][..]),
        (&[QUOTE, QUOTE], &["Other", "'´' \"´\""]),
        (&[QUOTE, A, A], &["Other", "Other", "'a' \"a\""]),
        (&[MENU, A, E], &["Other", "Other", "'æ' \"æ\""]),
        (&[MENU, Q, Q], &["Other", "Other", "'two q' \"two q\""]),
        (&[MENU, E], &["Other", "'€' \"€\""]),
    ] {
        assert_types(&compositor, &mut client, keys, lines);
    }
    assert_types(&compositor, &mut client, &[QUOTE], &["Other"]);
    compositor.with(|desk| desk.type_at(0, leave));
    assert_says(&client, &["PLAIN-1 focused false"]);
    focus(&compositor, &client);
    assert_types(&compositor, &mut client, &[E], &["'e' \"e\""]);
    assert!(client.finish());
    Ok(())
}

/// The file of a language begins with dead keys and the like, and one of the person's
/// own with any key.
fn the_first_keys_make_a_character_with_any_compose_file() -> Result<(), String> {
    for (is_own, rule, keys) in [
        (false, "<dead_acute> <e> : \"é\"", [QUOTE, E]),
        (true, "<a> <e> : \"é\"", [A, E]),
    ] {
        let compositor = Scripted::start("composes-first", offer(&[PLAIN]));
        let file = compositor.write("Compose", rule.as_bytes());
        let folders = compositor.write("compose.dir", b"Compose: en_US.UTF-8");
        let folder = folders.parent().expect("a file is in a folder");
        let mut client = start_typing_with(&compositor, |command| {
            if is_own {
                command.env("XCOMPOSEFILE", file);
            } else {
                command.env("XLOCALEDIR", folder);
                command.env("LC_ALL", "en_US.UTF-8");
            }
        });
        focus(&compositor, &client);
        let lines = ["Other", "'é' \"é\""];
        assert_types(&compositor, &mut client, &keys, &lines);
        assert!(client.finish());
    }
    Ok(())
}

/// Returns how many lines of the file `errors` have `what`.
pub(crate) fn reports(errors: &Path, what: &str) -> usize {
    let errors = std::fs::read_to_string(errors).expect("the client writes it");
    errors.lines().filter(|line| line.contains(what)).count()
}

fn without_a_compose_file_only_the_dead_keys_are_lost() -> Result<(), String> {
    let compositor = Scripted::start("no-compose", offer(&[PLAIN]));
    let errors = compositor.write("errors", b"");
    let file = File::create(&errors).expect("the directory is writable");
    let mut client = start_typing_with(&compositor, |command| {
        command.env("XLOCALEDIR", "/nowhere").stderr(file);
    });
    for known in 0..2 {
        focus(&compositor, &client);
        assert_types(&compositor, &mut client, &[E], &["'e' \"e\""]);
        assert_eq!(
            reports(&errors, "dead keys"),
            known,
            "nobody needs the file"
        );
        let lines = ["Other", "'e' \"e\""];
        assert_types(&compositor, &mut client, &[QUOTE, E], &lines);
        compositor.with(|desk| desk.type_at(0, leave));
        assert_says(&client, &["PLAIN-1 focused false"]);
    }
    assert_eq!(reports(&errors, "dead keys"), 1);
    assert!(client.finish());
    Ok(())
}

/// Reads the lines of `client` until one is `wanted`.
#[track_caller]
pub(crate) fn skip_to(client: &Client, wanted: &str) {
    let (before, found) = client.until(|line| line == wanted);
    assert!(found.is_some(), "no {wanted} in {before:#?}");
}

/// Holds [`A`] until it has repeated twice.
fn hold(compositor: &Scripted, client: &Client) {
    compositor.with(|desk| desk.type_at(0, down(A)));
    let again = "PLAIN-1 left again 'a' \"a\"";
    assert_says(client, &["PLAIN-1 left down 'a' \"a\"", again, again]);
}

/// Checks that nothing repeats anymore.
fn assert_quiet(compositor: &Scripted, client: &mut Client, after: &str) {
    said(compositor, client);
    thread::sleep(QUIET);
    let said = said(compositor, client);
    assert_eq!(said, [""; 0], "it repeats after {after}");
}

fn a_held_key_repeats_until_something_ends_it() -> Result<(), String> {
    let compositor = Scripted::start("repeats", offer(&[PLAIN]));
    compositor.with(|desk| desk.change_rate(FAST));
    let mut client = start_typing(&compositor);
    focus(&compositor, &client);

    let started = Instant::now();
    hold(&compositor, &client);
    let least = Duration::from_millis(130);
    assert!(started.elapsed() >= least, "the delay or the gap is short");
    compositor.with(|desk| {
        desk.type_at(0, down(NAMELESS));
        desk.type_at(0, down(SHIFT));
        desk.type_at(0, modifiers(SHIFTED, 0));
    });
    skip_to(&client, "PLAIN-1 left again shift 'A' \"A\"");
    compositor.with(|desk| {
        desk.type_at(0, modifiers(0, 0));
        desk.type_at(0, up(SHIFT));
        desk.type_at(0, up(NAMELESS));
        desk.type_at(0, down(Q));
    });
    let other = "PLAIN-1 left again 'q' \"q\"";
    skip_to(&client, other);
    compositor.with(|desk| desk.type_at(0, up(A)));
    skip_to(&client, "PLAIN-1 left up 'a' \"a\"");
    assert_says(&client, &[other]);
    compositor.with(|desk| desk.type_at(0, up(Q)));
    assert_quiet(&compositor, &mut client, "the release");

    hold(&compositor, &client);
    compositor.with(|desk| desk.type_at(0, leave));
    assert_quiet(&compositor, &mut client, "the keyboard left");

    focus(&compositor, &client);
    hold(&compositor, &client);
    compositor.with(|desk| {
        desk.type_at(0, modifiers(SHIFTED, 0));
        desk.type_at(0, leave);
        desk.type_at(0, enter(&[]));
    });
    assert_quiet(&compositor, &mut client, "it left and came back at once");
    compositor.with(|desk| {
        desk.type_at(0, down(Q));
        desk.type_at(0, up(Q));
    });
    skip_to(&client, "PLAIN-1 left down 'q' \"q\"");
    skip_to(&client, "PLAIN-1 left up 'q' \"q\"");

    hold(&compositor, &client);
    send_keymap(&compositor, KEYMAP);
    assert_quiet(&compositor, &mut client, "another keymap");
    compositor.with(|desk| desk.type_at(0, up(A)));
    said(&compositor, &mut client);

    hold(&compositor, &client);
    compositor.with(|desk| desk.change_rate(Rate::default()));
    assert_quiet(&compositor, &mut client, "keys stopped to repeat");
    compositor.with(|desk| {
        desk.type_at(0, up(A));
        desk.change_rate(FAST);
    });
    said(&compositor, &mut client);

    hold(&compositor, &client);
    compositor.with(|desk| {
        desk.change_rate(Rate::default());
        desk.change_rate(FAST);
    });
    assert_quiet(
        &compositor,
        &mut client,
        "keys stopped to repeat for a moment",
    );
    compositor.with(|desk| desk.type_at(0, up(A)));
    said(&compositor, &mut client);

    hold(&compositor, &client);
    compositor.with(|desk| desk.equip(Capability::Pointer));
    let told = said(&compositor, &mut client);
    assert!(told.contains(&String::from("PLAIN-1 focused false")));
    assert_quiet(&compositor, &mut client, "the keyboard went away");
    compositor.with(|desk| desk.equip(Capability::Pointer | Capability::Keyboard));
    compositor.wait("no keyboard again", |desk| {
        (desk.keyboards() == 2).then_some(())
    });
    focus(&compositor, &client);
    hold(&compositor, &client);
    compositor.with(Desk::unplug_seat);
    let told = said(&compositor, &mut client);
    assert!(told.contains(&String::from("PLAIN-1 focused false")));
    assert_quiet(&compositor, &mut client, "the seat went away");
    assert!(client.finish());
    Ok(())
}

/// The handler of [`F12`] takes longer than the delay.
fn a_release_counts_before_a_repeat_that_is_late() -> Result<(), String> {
    let compositor = Scripted::start("late", offer(&[PLAIN]));
    compositor.with(|desk| desk.change_rate(FAST));
    let mut client = start_typing(&compositor);
    focus(&compositor, &client);
    for _ in 0..3 {
        compositor.with(|desk| desk.type_at(0, down(F12)));
        assert_says(&client, &["PLAIN-1 left down Function(12)"]);
        compositor.with(|desk| desk.type_at(0, up(F12)));
        assert_says(&client, &["PLAIN-1 left up Function(12)"]);
    }
    assert_quiet(&compositor, &mut client, "the release");
    assert!(client.finish());
    Ok(())
}

fn keys_that_come_before_the_first_frame_are_typed() -> Result<(), String> {
    for (name, strip) in [("types", "PLAIN-1"), ("types-alone", "it")] {
        let compositor = Scripted::start("early", offer(&[PLAIN]));
        let client = start_early(&compositor, name, 1);
        compositor.with(|desk| {
            desk.type_at(0, enter(&[]));
            desk.type_at(0, down(A));
            desk.type_at(0, up(A));
            desk.type_at(0, down(SHIFT));
            desk.type_at(0, modifiers(SHIFTED, 0));
            desk.type_at(0, down(Q));
        });
        thread::sleep(Duration::from_millis(100));
        compositor.with(|desk| {
            desk.silent = false;
            desk.resize(0, (800, 32));
        });
        skip_to(&client, &format!("{strip} left down 'a' \"a\""));
        for rest in ["up 'a' \"a\"", "down Other", "down shift 'Q' \"Q\""] {
            assert_says(&client, &[&format!("{strip} left {rest}")]);
        }
        assert!(client.finish());
    }
    Ok(())
}

fn a_key_that_was_down_before_types_nothing() -> Result<(), String> {
    let compositor = Scripted::start("before", offer(&[PLAIN]));
    compositor.with(|desk| desk.change_rate(FAST));
    let mut client = start_typing(&compositor);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            enter(&[SHIFT, A])(keyboard, surface);
            keyboard.modifiers(1, SHIFTED, 0, 0, 0);
        });
    });
    assert_says(&client, &["PLAIN-1 focused true"]);
    assert_quiet(&compositor, &mut client, "a press elsewhere");
    compositor.with(|desk| desk.type_at(0, down(E)));
    assert_says(&client, &["PLAIN-1 left down shift 'E' \"E\""]);
    assert!(client.finish());
    Ok(())
}

fn a_key_stays_the_same_when_the_keymap_changes_below_it() -> Result<(), String> {
    let compositor = Scripted::start("changes", offer(&[PLAIN]));
    let client = start_typing(&compositor);
    focus(&compositor, &client);
    compositor.with(|desk| desk.type_at(0, down(A)));
    assert_says(&client, &["PLAIN-1 left down 'a' \"a\""]);
    let french = KEYMAP
        .replace("[ a, A ]", "[ x, X ]")
        .replace("[ q, Q ]", "[ a, A ]")
        .replace("[ x, X ]", "[ q, Q ]");
    send_keymap(&compositor, &french);
    compositor.with(|desk| {
        for key in [A, Q] {
            desk.type_at(0, up(key));
            desk.type_at(0, down(key));
        }
        desk.type_at(0, up(A));
    });
    assert_says(
        &client,
        &[
            "PLAIN-1 left up 'a' \"a\"",
            "PLAIN-1 left down 'q' \"q\"",
            "PLAIN-1 left up 'a' \"a\"",
            "PLAIN-1 left down 'a' \"a\"",
            "PLAIN-1 left up 'q' \"q\"",
        ],
    );
    assert!(client.finish());
    Ok(())
}

fn a_broken_keymap_gives_no_keys_and_one_report() -> Result<(), String> {
    let compositor = Scripted::start("broken", offer(&[PLAIN]));
    let errors = compositor.write("errors", b"");
    let file = File::create(&errors).expect("the directory is writable");
    let mut client = start_typing_with(&compositor, |command| {
        command.stderr(file);
    });
    let whole = format!("{KEYMAP}\0").into_bytes();
    let size = whole.len() as u32;
    let garbage = b"xkb_keymap { \xff\0";
    let known = KeymapFormat::XkbV1;
    let mut long = KEYMAP.as_bytes().to_vec();
    long.resize(MOST as usize + 1, b' ');
    *long.last_mut().expect("it has bytes") = 0;
    let broken = [
        (&long[..], MOST + 1, known, "it has 1048577 bytes"),
        (&whole[..100], size, known, "it cannot be read"),
        (&whole[..], size - 1, known, "its text has no end"),
        (&whole, 0, known, "it has 0 bytes"),
        (&whole, u32::MAX, known, "it has 4294967295 bytes"),
        (garbage, garbage.len() as u32, known, "broken"),
        (
            &whole,
            size,
            KeymapFormat::NoKeymap,
            "it is no keymap of XKB",
        ),
    ];
    for (at, (bytes, size, format, reason)) in broken.into_iter().enumerate() {
        send_file(&compositor, bytes, size, format);
        for known in [at, at + 1] {
            focus(&compositor, &client);
            assert_eq!(reports(&errors, "keymap is broken"), known, "{reason}");
            assert_types(&compositor, &mut client, &[A, ESCAPE], &[]);
            compositor.with(|desk| desk.type_at(0, leave));
            assert_says(&client, &["PLAIN-1 focused false"]);
        }
        assert!(reports(&errors, reason) > 0, "no word of {reason:?}");
        assert_eq!(reports(&errors, "keymap is broken"), at + 1, "{reason}");
    }
    focus(&compositor, &client);
    long.remove(KEYMAP.len());
    send_file(&compositor, &long, MOST, known);
    assert_types(&compositor, &mut client, &[A], &["'a' \"a\""]);
    assert!(client.finish());
    Ok(())
}

fn old_seats_have_keys_too() -> Result<(), String> {
    for seat in [1, 3, 4, 7, 9] {
        let compositor = Scripted::start(
            "seats",
            Offer {
                seat,
                ..offer(&[PLAIN])
            },
        );
        compositor.with(|desk| desk.change_rate(FAST));
        let client = start_typing(&compositor);
        focus(&compositor, &client);
        hold(&compositor, &client);
        assert!(client.finish(), "seat {seat}");
    }
    Ok(())
}

fn two_keyboards_type_into_the_same_strip() -> Result<(), String> {
    let compositor = Scripted::start(
        "pair",
        Offer {
            seats: 2,
            ..offer(&[PLAIN])
        },
    );
    let mut client = start_typing(&compositor);
    compositor.wait("one keyboard is missing", |desk| {
        (desk.keyboards() == 2).then_some(())
    });
    compositor.with(|desk| desk.type_on(0, 0, enter(&[])));
    assert_says(&client, &["PLAIN-1 focused true"]);
    compositor.with(|desk| {
        desk.type_on(1, 0, enter(&[]));
        desk.type_on(0, 0, modifiers(SHIFTED, 0));
        desk.type_on(0, 0, down(A));
        desk.type_on(1, 0, down(A));
        desk.type_on(0, 0, up(A));
        desk.type_on(0, 0, leave);
        desk.type_on(1, 0, up(A));
    });
    assert_eq!(
        said(&compositor, &mut client),
        [
            "PLAIN-1 left down shift 'A' \"A\"",
            "PLAIN-1 left down 'a' \"a\"",
            "PLAIN-1 left up shift 'A' \"A\"",
            "PLAIN-1 left up 'a' \"a\"",
        ]
    );
    compositor.with(|desk| desk.type_on(1, 0, leave));
    assert_says(&client, &["PLAIN-1 focused false"]);
    assert!(client.finish());
    Ok(())
}

fn a_text_field_takes_what_is_typed_and_only_its_caret_blinks() -> Result<(), String> {
    a_text_field_takes_what_is_typed_in("field")?;
    a_text_field_takes_what_is_typed_in("field-window")
}

fn a_text_field_takes_what_is_typed_in(name: &str) -> Result<(), String> {
    let compositor = Scripted::start("field", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let compose = compositor.write("compose", COMPOSE.as_bytes());
    let mut client = start_with(&compositor, name, |command| {
        command.env("XCOMPOSEFILE", compose).env(BACKEND, "native");
    });
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    let press = |held: u32, key: u32| {
        compositor.with(move |desk| {
            desk.type_at(0, modifiers(held, 0));
            desk.type_at(0, down(key));
            desk.type_at(0, up(key));
        });
    };
    compositor.with(|desk| desk.type_at(0, enter(&[])));
    press(0, A);
    press(SHIFTED, A);
    press(0, QUOTE);
    press(0, E);
    skip_to(&client, "typed aAé");
    press(CONTROL, A);
    press(0, Q);
    skip_to(&client, "typed q");

    settle(&compositor, &mut client);
    let before = compositor.with(|desk| desk.surfaces[0].presents.len());
    let frames = compositor.wait("the caret stands still", move |desk| {
        let frames = &desk.surfaces[0].presents[before..];
        (frames.len() >= 3).then(|| frames.to_vec())
    });
    for frame in frames.iter().skip(1) {
        let small = |[_, _, width, height]: &[i32; 4]| *width <= 4 && *height <= 32;
        assert!(frame.len() == 1 && frame.iter().all(small), "{frame:?}");
    }
    assert!(client.finish());
    Ok(())
}

/// Returns what `client` says of its keys until it settles.
fn typed(compositor: &Scripted, client: &mut Client) -> Vec<String> {
    let mut said = said(compositor, client);
    said.retain(|line| !line.contains(" focused "));
    said
}

/// Starts the client `name` on `compositor`, which gives no surface a size, and
/// waits until as many `surfaces` have asked for one.
fn start_early(compositor: &Scripted, name: &str, surfaces: usize) -> Client {
    compositor.with(|desk| desk.silent = true);
    send_keymap(compositor, KEYMAP);
    let client = start_with(compositor, name, |_| {});
    compositor.wait("no surface with a keyboard", move |desk| {
        let asks = |said: &String| said == "commit";
        let each = desk.surfaces.iter();
        let asking = each.filter(|one| one.trace.iter().any(asks)).count();
        (asking == surfaces && desk.keyboards() > 0).then_some(())
    });
    client
}

fn a_surface_of_the_apps_own_code_keeps_its_input() -> Result<(), String> {
    let compositor = Scripted::start("own", offer(&[PLAIN]));
    compositor.with(|desk| desk.change_rate(FAST));
    send_keymap(&compositor, KEYMAP);
    let compose = compositor.write("compose", COMPOSE.as_bytes());
    let mut client = start_with(&compositor, "types-own", |command| {
        command.env("XCOMPOSEFILE", compose);
    });
    shown(&compositor, 0);
    compositor.wait("no surfaces of its own", |desk| {
        (desk.surfaces.len() == 3).then_some(())
    });
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_at(0, leave);
    });
    skip_to(&client, "it focused true");
    said(&compositor, &mut client);
    for own in [1, 2] {
        compositor.with(move |desk| {
            desk.type_at(own, enter(&[]));
            desk.type_at(own, down(A));
            desk.type_at(own, up(A));
            desk.type_at(own, down(QUOTE));
            desk.point(own, point_at(1, 150.0, 5.0));
            desk.point(own, press(0x110, ButtonState::Pressed));
            desk.point(own, press(0x110, ButtonState::Released));
        });
        assert_quiet(&compositor, &mut client, "a key somewhere else");
        compositor.with(move |desk| {
            desk.type_at(own, leave);
            desk.type_at(0, enter(&[]));
            desk.type_at(0, down(E));
            desk.type_at(0, up(E));
            desk.type_at(0, leave);
        });
        assert_eq!(
            typed(&compositor, &mut client),
            ["it left down 'e' \"e\"", "it left up 'e' \"e\""],
        );
    }
    assert!(client.finish());
    Ok(())
}

/// Takes the devices of the only seat away and gives it others.
fn exchange_devices(compositor: &Scripted) {
    compositor.wait("no devices", |desk| {
        (desk.keyboards() == 1 && desk.pointers() == 1).then_some(())
    });
    compositor.with(|desk| {
        desk.equip(Capability::empty());
        desk.equip(Capability::Pointer | Capability::Keyboard);
    });
    compositor.wait("no other devices", |desk| {
        (desk.keyboards() == 2 && desk.pointers() == 2).then_some(())
    });
}

/// The devices of a seat this old have no request that ends them, so the
/// compositor may go on to use them.
fn the_old_devices_of_a_seat_do_nothing_more() -> Result<(), String> {
    let offer = || Offer {
        seat: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("old", offer());
    let mut client = start_typing(&compositor);
    exchange_devices(&compositor);
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_at(0, down(A));
        desk.type_at(0, up(A));
    });
    assert_eq!(
        typed(&compositor, &mut client),
        ["PLAIN-1 left down 'a' \"a\"", "PLAIN-1 left up 'a' \"a\"",],
    );
    assert!(client.finish());
    drop(compositor);

    let compositor = Scripted::start("old", offer());
    let mut client = start_with(&compositor, "scrolls", |_| {});
    shown(&compositor, 0);
    exchange_devices(&compositor);
    scroll(&compositor, 0);
    let mut said = said(&compositor, &mut client);
    said.retain(|line| line.starts_with("wheel"));
    assert_eq!(said, ["wheel 0 10"]);
    assert!(client.finish());
    Ok(())
}

fn a_key_before_the_end_of_its_surface_is_typed() -> Result<(), String> {
    let compositor = Scripted::start("last", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let client = start_with(&compositor, "types-alone", |_| {});
    shown(&compositor, 0);
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_at(0, down(A));
        desk.close(0);
    });
    skip_to(&client, "it left down 'a' \"a\"");
    skip_to(&client, "ended");
    Ok(())
}

fn what_waits_for_the_first_frame_takes_the_keyboard_from_nobody() -> Result<(), String> {
    let compositor = Scripted::start("waits", offer(&[PLAIN, WIDE]));
    let mut client = start_early(&compositor, "types", 2);
    let first = compositor.with(|desk| {
        let mut each = desk.surfaces.iter();
        let on = |name| {
            move |one: &Surface| {
                one.role
                    .as_ref()
                    .is_some_and(|role| role.screen == Some(name))
            }
        };
        each.position(on("PLAIN-1")).expect("it is open")
    });
    let second = 1 - first;
    compositor.with(move |desk| {
        desk.type_at(first, enter(&[]));
        desk.type_at(first, modifiers(SHIFTED, 0));
        desk.type_at(first, down(A));
        desk.type_at(first, leave);
        desk.type_at(second, enter(&[]));
        desk.point(first, point_at(1, 150.0, 5.0));
        desk.silent = false;
        desk.resize(second, (800, 32));
    });
    skip_to(&client, "WIDE-1 focused true");
    compositor.with(move |desk| desk.resize(first, (800, 32)));
    skip_to(&client, "PLAIN-1 left down shift 'A' \"A\"");
    let rest = said(&compositor, &mut client);
    assert_eq!(rest, [""; 0], "the focus moves");
    compositor.with(move |desk| desk.type_at(second, down(E)));
    assert_says(&client, &["WIDE-1 left down 'e' \"e\""]);
    assert!(client.finish());
    Ok(())
}

fn shift_of_a_keyboard_that_left_ends_with_the_first_frame() -> Result<(), String> {
    let compositor = Scripted::start("now", offer(&[PLAIN]));
    let mut client = start_early(&compositor, "scrolls", 1);
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_at(0, modifiers(SHIFTED, 0));
        desk.type_at(0, down(A));
        desk.type_at(0, leave);
        desk.point(0, point_at(1, 10.0, 5.0));
        desk.silent = false;
        desk.resize(0, (300, 100));
    });
    skip_to(&client, "pressed");
    assert_scrolls(&compositor, &mut client, 0, "wheel 0 10", "nobody is there");
    assert!(client.finish());
    Ok(())
}

fn a_mouse_that_waits_is_over_the_first_frame() -> Result<(), String> {
    let compositor = Scripted::start("over", offer(&[PLAIN]));
    let client = start_early(&compositor, "scrolls", 1);
    compositor.with(|desk| {
        desk.point(0, point_at(1, 10.0, 5.0));
        desk.silent = false;
        desk.resize(0, (300, 100));
    });
    skip_to(&client, "over true");
    assert!(client.finish());
    Ok(())
}

fn only_so_much_waits_for_the_first_frame() -> Result<(), String> {
    let compositor = Scripted::start("much", offer(&[PLAIN]));
    let mut client = start_early(&compositor, "types-alone", 1);
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_at(0, down(Q));
        for _ in 0..WAITING {
            desk.type_at(0, down(A));
            desk.type_at(0, up(A));
        }
    });
    thread::sleep(Duration::from_millis(100));
    compositor.with(|desk| {
        desk.silent = false;
        desk.resize(0, (300, 100));
    });
    skip_to(&client, "it left down 'q' \"q\"");
    let typed = said(&compositor, &mut client);
    assert_eq!(typed.len(), WAITING - 1);
    for (at, line) in typed.iter().enumerate() {
        let way = ["down", "up"][at % 2];
        assert_eq!(*line, format!("it left {way} 'a' \"a\""));
    }
    compositor.with(|desk| desk.type_at(0, down(E)));
    assert_says(&client, &["it left down 'e' \"e\""]);
    assert!(client.finish());
    Ok(())
}

/// Turns the wheel over the surface numbered `at`.
fn scroll(compositor: &Scripted, at: usize) {
    compositor.with(move |desk| {
        desk.point(at, point_at(1, 10.0, 5.0));
        desk.point(at, |pointer, _| pointer.axis(0, Axis::VerticalScroll, 10.0));
    });
}

/// Checks which way the wheel scrolls the surface numbered `at`, which is
/// sideways while Shift is held.
fn assert_scrolls(compositor: &Scripted, client: &mut Client, at: usize, line: &str, when: &str) {
    scroll(compositor, at);
    let said = said(compositor, client);
    assert_eq!(said.last().map(String::as_str), Some(line), "{when}");
}

fn shift_ends_when_nobody_holds_it_there_anymore() -> Result<(), String> {
    const DOWN: &str = "wheel 0 10";
    const SIDEWAYS: &str = "wheel 10 0";
    let compositor = Scripted::start(
        "shift",
        Offer {
            seats: 2,
            ..offer(&[PLAIN])
        },
    );
    send_keymap(&compositor, KEYMAP);
    let mut client = start_with(&compositor, "scrolls", |_| {});
    shown(&compositor, 0);
    compositor.wait("one keyboard is missing", |desk| {
        (desk.keyboards() == 2).then_some(())
    });
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_on(0, 0, modifiers(SHIFTED, 0));
    });
    assert_scrolls(&compositor, &mut client, 0, SIDEWAYS, "one holds Shift");
    compositor.with(|desk| desk.type_on(0, 0, leave));
    assert_scrolls(&compositor, &mut client, 0, DOWN, "that one left");
    compositor.with(|desk| {
        desk.type_on(0, 0, enter(&[]));
        desk.type_on(1, 0, modifiers(SHIFTED, 0));
        desk.type_on(0, 0, modifiers(0, 0));
        desk.type_on(0, 0, leave);
    });
    assert_scrolls(&compositor, &mut client, 0, SIDEWAYS, "the other holds it");
    compositor.with(|desk| desk.type_on(1, 0, leave));
    assert_scrolls(&compositor, &mut client, 0, DOWN, "nobody is there");

    compositor.with(|desk| {
        desk.type_on(0, 0, enter(&[]));
        desk.type_on(0, 0, modifiers(SHIFTED, 0));
    });
    client.say("rename");
    shown(&compositor, 1);
    assert_scrolls(&compositor, &mut client, 1, DOWN, "it opened again");
    assert!(client.finish());
    Ok(())
}

fn no_repeat_wakes_the_app_once_its_window_is_gone() -> Result<(), String> {
    let compositor = Scripted::start("gone-keys", offer(&[PLAIN, WIDE]));
    compositor.with(|desk| desk.change_rate(FAST));
    let mut client = start_typing(&compositor);
    assert_eq!(strips(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    said(&compositor, &mut client);
    let at = compositor.with(|desk| {
        let mut each = desk.surfaces.iter();
        let on = |one: &Surface| {
            one.role
                .as_ref()
                .is_some_and(|role| role.screen == Some("PLAIN-1"))
        };
        each.position(on).expect("it is open")
    });
    compositor.with(move |desk| {
        desk.type_at(at, enter(&[]));
        desk.type_at(at, down(A));
    });
    skip_to(&client, "PLAIN-1 left again 'a' \"a\"");
    compositor.with(|desk| desk.unplug("PLAIN-1"));
    assert_eq!(strips(&compositor, 1), ["WIDE-1"]);
    said(&compositor, &mut client);
    thread::sleep(QUIET);
    let before = wakes(&client);
    thread::sleep(3 * QUIET);
    assert_eq!(wakes(&client), before);
    assert!(client.finish());
    Ok(())
}

fn a_keymap_reads_no_other_file() -> Result<(), String> {
    let compositor = Scripted::start("reads", offer(&[PLAIN]));
    let mut client = start_typing(&compositor);
    let letters = "xkb_symbols \"letters\" { key <AC01> { [ x ] }; };";
    let letters = compositor.write("letters", letters.as_bytes());
    let include = format!(
        "xkb_symbols \"test\" {{ include \"{}(letters)\"",
        letters.display()
    );
    let keymap = KEYMAP.replace("xkb_symbols \"test\" {", &include);
    assert_ne!(keymap, KEYMAP);
    let keymap = keymap
        .replace("key <AC01>", "key <AD02>")
        .replace("<AC01> = 38", "<AC01> = 38; <AD02> = 25");
    send_keymap(&compositor, &keymap);
    focus(&compositor, &client);
    assert_types(&compositor, &mut client, &[A, E], &["Other", "'e' \"e\""]);
    assert!(client.finish());
    Ok(())
}

/// Every kind of key: the modifiers that are pressed, latched and locked, the
/// layout, and the keys to press.
///
/// First come the keys without a modifier: letters, digits and named keys, the
/// arrows and their neighbors, function keys and some that stand for no
/// character, the modifiers themselves, the number pad, and the rarer keys for a
/// line and for a space. Then come the modifiers, and then the second layout and
/// one that the keymap does not have.
///
/// The rest are dead accents before a letter that takes one, before themselves,
/// before a space and before a letter that takes none, also with a modifier in
/// between, and the compose key for one character and for a word.
const KINDS: &[([u32; 3], u32, &[u32])] = &[
    ([0; 3], 0, &[A, 2, 28, ESCAPE, 15, 57, 14, 111, 110]),
    ([0; 3], 0, &[102, 103, 104, 105, 106, 107, 108, 109]),
    ([0; 3], 0, &[59, F12, 183, 99, 163, 142, NAMELESS]),
    ([0; 3], 0, &[29, SHIFT, 56, 58, 69, 100, 125]),
    ([0; 3], 0, &[71, 72, 76, 83, 96, 98, 55, 74, 78]),
    ([0; 3], 0, &[186, 187, 188]),
    ([0, 0, NUM], 0, &[71, 72, 76, 83, 96]),
    ([SHIFTED, 0, 0], 0, &[A, 2, 15, 57, QUOTE, 71]),
    ([0, 0, CAPS], 0, &[A, 2, QUOTE]),
    ([SHIFTED, 0, CAPS], 0, &[A]),
    ([0, SHIFTED, 0], 0, &[A]),
    ([ALT_GR, 0, 0], 0, &[E, 6, 31]),
    ([ALT_GR | SHIFTED, 0, 0], 0, &[E]),
    ([ALT_GR, 0, CAPS], 0, &[E]),
    ([CONTROL, 0, 0], 0, &[46, 57, 28, 3]),
    ([CONTROL | SHIFTED, 0, 0], 0, &[46]),
    ([ALT, 0, 0], 0, &[A]),
    ([META, 0, 0], 0, &[45]),
    ([0; 3], 1, &[A, Q, QUOTE, 2, 28]),
    ([SHIFTED, 0, 0], 1, &[A]),
    ([0, 0, CAPS], 1, &[A]),
    ([CONTROL, 0, 0], 1, &[46]),
    ([0; 3], 5, &[A]),
    ([ALT_GR, 0, 0], 0, &[QUOTE]),
    ([0; 3], 0, &[E]),
    ([ALT_GR, 0, 0], 0, &[QUOTE, QUOTE]),
    ([ALT_GR, 0, 0], 0, &[QUOTE]),
    ([0; 3], 0, &[57, A]),
    ([ALT_GR, 0, 0], 0, &[QUOTE]),
    ([0; 3], 0, &[45, A]),
    ([ALT_GR, 0, 0], 0, &[QUOTE]),
    ([0; 3], 0, &[SHIFT, E]),
    ([0; 3], 0, &[MENU, A, E]),
    ([0; 3], 0, &[MENU, Q, Q]),
    ([0; 3], 0, &[MENU, E]),
];

/// Waits until `client`, an ordinary window of `session`, has the keyboard.
pub(crate) fn wait_for_window(session: &Wayland, client: &Client) {
    let shown = wait_for(|| (!session.titles().is_empty()).then_some(()));
    assert!(shown.is_some(), "no window opens");
    session.key(Q, true);
    session.key(Q, false);
    skip_to(client, "it left up 'q' \"q\"");
}

/// Presses the keys of [`KINDS`] in `session`, and returns what `client` says of
/// them. Repeats and the focus are left out, because a client that comes late
/// may tell of either.
fn type_all(session: &Wayland, client: &Client) -> Vec<String> {
    for (held, layout, keys) in KINDS {
        session.modifiers(*held, *layout);
        for key in *keys {
            session.key(*key, true);
            session.key(*key, false);
        }
    }
    session.modifiers([0; 3], 0);
    session.key(F12, true);
    session.key(F12, false);
    let mut ends = 0;
    let (mut said, last) = client.until(|line| {
        ends += u32::from(line == "it left up Function(12)");
        ends == 2
    });
    said.push(last.unwrap_or_else(|| panic!("the last key is not in {said:#?}")));
    said.retain(|line| !line.contains(" again ") && !line.contains(" focused "));
    said
}

fn the_same_keys_mean_the_same_in_a_strip_and_in_a_window() -> Result<(), String> {
    let session = Wayland::start("same", &[("zwlr_layer_shell_v1", 4)])?;
    let compose = session.write("compose", COMPOSE.as_bytes());
    let start = |name: &str| {
        let mut command = session.client(&this(name));
        command.env("XCOMPOSEFILE", &compose);
        Client::start(command)
    };
    let window = start("types-window");
    wait_for_window(&session, &window);
    let expected = type_all(&session, &window);
    let keys: usize = KINDS.iter().map(|(_, _, keys)| keys.len()).sum();
    assert_eq!(expected.len(), 2 * keys + 2, "{expected:#?}");

    let strip = start("types-alone");
    skip_to(&window, "it focused false");
    skip_to(&strip, "it focused true");
    let said = type_all(&session, &strip);
    for (at, (said, expected)) in said.iter().zip(&expected).enumerate() {
        assert_eq!(said, expected, "line {at}");
    }
    assert_eq!(said.len(), expected.len());
    for known in [
        "'é' \"é\"",
        "control 'c' \"c\"",
        "'ф' \"ф\"",
        "'two q' \"two q\"",
    ] {
        let known = format!("it left down {known}");
        assert!(said.contains(&known), "{known} is not in {said:#?}");
    }
    assert!(strip.finish());
    assert!(window.finish());
    Ok(())
}

fn the_same_keys_mean_the_same_in_x11_windows_with_and_without_winit() -> Result<(), String> {
    let session = Wayland::start("same-keys-x11", &[("zwlr_layer_shell_v1", 4)])?;
    let compose = session.write("compose", COMPOSE.as_bytes());
    let mut said = Vec::new();
    for backend in ["", "native"] {
        let mut command = session.x11_client(&this("types-window"))?;
        command.env("XCOMPOSEFILE", &compose).env(BACKEND, backend);
        let window = Client::start(command);
        wait_for_window(&session, &window);
        said.push(type_all(&session, &window));
        assert!(window.finish());
        let gone = wait_for(|| session.titles().is_empty().then_some(()));
        assert!(gone.is_some(), "the window stays");
    }
    for (at, (said, expected)) in said[1].iter().zip(&said[0]).enumerate() {
        assert_eq!(said, expected, "line {at}");
    }
    assert_eq!(said[1].len(), said[0].len());
    Ok(())
}

fn an_overlay_takes_the_keyboard_and_closes_with_escape() -> Result<(), String> {
    let session = Wayland::start("overlay", &[("zwlr_layer_shell_v1", 4)])?;
    let window = Client::start(session.client(&this("types-window")));
    wait_for_window(&session, &window);
    let mut overlay = Client::start(session.client(&this("overlay")));
    skip_to(&window, "it focused false");
    session.key(A, true);
    session.key(A, false);
    session.key(ESCAPE, true);
    skip_to(&overlay, "it left down 'a' \"a\"");
    skip_to(&overlay, "it left down Escape \"\\u{1b}\"");
    let gone = wait_for(|| overlay.has_ended().then_some(()));
    assert!(gone.is_some(), "the overlay stays");
    assert_says(&window, &["it focused true"]);
    thread::sleep(Duration::from_secs(1));
    session.key(ESCAPE, false);
    session.key(Q, true);
    session.key(Q, false);
    let (mut typed, last) = window.until(|line| line.starts_with("it left up 'q'"));
    assert!(last.is_some(), "the window types nothing: {typed:#?}");
    typed.retain(|line| !line.contains(" up "));
    assert_eq!(typed, ["it left down 'q' \"q\""]);
    assert!(window.finish());
    Ok(())
}

/// Returns how `key` reads in the lines of a client.
fn name(key: &Key) -> String {
    match key {
        Key::Character(text) => format!("'{text}'"),
        named => format!("{named:?}"),
    }
}

/// Prints what `event` is, for the field `field` of `strip`.
fn tell(strip: &str, field: &str, event: &KeyEvent) {
    let mut line = format!("{strip} {field}");
    let held = event.modifiers;
    for (said, word) in [
        (event.pressed && !event.repeat, "down"),
        (event.pressed && event.repeat, "again"),
        (!event.pressed, "up"),
        (held.shift, "shift"),
        (held.control, "control"),
        (held.alt, "alt"),
        (held.meta, "meta"),
    ] {
        if said {
            line = format!("{line} {word}");
        }
    }
    let text = event.text.as_ref();
    let text = text.map_or(String::new(), |text| format!(" {text:?}"));
    println!("{line} {}{text}", name(&event.key));
}

/// Two fields that tell what their keys mean, of which the first has the
/// focus. The handler of F12 takes its time.
fn fields(strip: String) -> Element<Panel> {
    let field = |field: &'static str| {
        let strip = strip.clone();
        panel()
            .width(px(100.0))
            .height(pct(100.0))
            .focusable()
            .on_key(move |event| {
                tell(&strip, field, event);
                if event.pressed && event.key == Key::Function(12) {
                    thread::sleep(Duration::from_millis(300));
                }
                match event.key {
                    Key::Escape => Handled::No,
                    _ => Handled::Yes,
                }
            })
    };
    let (left, right) = (field("left").autofocus(), field("right"));
    RenderEffect::new(move || println!("{strip} focused {}", window::focused()));
    panel()
        .direction(Direction::Row)
        .width(pct(100.0))
        .height(pct(100.0))
        .child(left)
        .child(right)
}

/// A surface above everything else that has the keyboard as long as it shows.
pub(crate) fn overlay() -> WindowAttributes {
    let layer = LayerAttributes::new()
        .layer(ShellLayer::Overlay)
        .keyboard(KeyboardInteractivity::Exclusive);
    WindowAttributes::new()
        .size(Size::new(300.0, 100.0))
        .layer(layer)
}

/// Two surfaces that the app makes itself on its connection.
struct Own;

wayland_client::delegate_noop!(Own: WlCompositor);

impl<D> Dispatch<WlOwnSurface, D> for Own {
    fn event(
        _: &mut Self,
        _: &WlOwnSurface,
        _: wl_surface::Event,
        _: &D,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Own {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Makes the surfaces of [`Own`].
fn make_surfaces() {
    let connection = wayland::connection().expect("the app runs on a connection");
    let globals = registry_queue_init::<Own>(&connection);
    let (globals, queue) = globals.expect("the compositor answers");
    let handle = queue.handle();
    let compositor: WlCompositor = globals.bind(&handle, 4..=4, ()).expect("it has surfaces");
    compositor.create_surface(&handle, 1_u64);
    compositor.create_surface(&handle, ());
    connection.flush().expect("the compositor listens");
}

/// Runs as the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let alone = || fields(String::from("it"));
    let listens = |_: &mut _| listen(RwSignal::new(0.0));
    let ended = match name {
        "types" => run_with(
            hidden(RendererChoice::default()),
            || strips_on_each_monitor(fields),
            listens,
        ),
        "types-window" => {
            let window = WindowAttributes::new().size(Size::new(300.0, 100.0));
            run_with(window, alone, listens)
        }
        "types-alone" => run_with(overlay(), alone, listens),
        "types-own" => {
            let build = move || {
                make_surfaces();
                alone()
            };
            run_with(overlay(), build, listens)
        }
        "scrolls" => {
            let scrolls = |delta: Point| {
                println!("wheel {} {}", delta.x, delta.y);
                Handled::Yes
            };
            let build = move || {
                panel()
                    .width(pct(100.0))
                    .height(pct(100.0))
                    .on_wheel(scrolls)
                    .on_hover(|inside| println!("over {inside}"))
                    .on_key(|_| {
                        println!("pressed");
                        Handled::Yes
                    })
            };
            run_with(overlay(), build, listens)
        }
        "field" | "field-window" => {
            let text = RwSignal::new(String::new());
            let typed = text.clone();
            let build = move || {
                RenderEffect::new(move || println!("typed {}", typed.get()));
                panel()
                    .width(pct(100.0))
                    .child(text_input(text).width(px(200.0)).autofocus())
            };
            let window = WindowAttributes::new().size(Size::new(300.0, 100.0));
            run_with(
                if name == "field" { overlay() } else { window },
                build,
                listens,
            )
        }
        "overlay" => {
            let build = move || {
                alone().on_key(|event| {
                    if event.pressed && event.key == Key::Escape {
                        window::close();
                    }
                    Handled::Yes
                })
            };
            run_with(overlay(), build, |_| {})
        }
        _ => return None,
    };
    Some(exit(ended))
}
