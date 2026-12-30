//! The ordinary windows that an app opens beside the surfaces of a desktop shell,
//! on a compositor that a check scripts.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Shadow, pct, px};
use smudge_core::timer::after;
use smudge_core::widget::panel;
use smudge_core::window::{
    self, Capability, Cursor, FitContent, KeyboardInteractivity, PopupPlace, ResizeEdge,
    SurfaceRole, ToplevelKind, WindowAttributes, WindowHandle,
};
use smudge_platform::handle::raw_window_handle::HasWindowHandle;
use smudge_platform::handle::{portal_parent, with_window_handles};
use smudge_platform::{ClientFrame, RunUntil, WindowOptions, run_with};
use smudge_widgets::window_frame;
use wayland_protocols::xdg::shell::server::xdg_toplevel::{State, WmCapabilities};
use wayland_server::Resource;
use wayland_server::protocol::wl_pointer::ButtonState;

use crate::first_windows::tell_connection;
use crate::keys::{self, A, KEYMAP, down, reports, send_keymap, up};
use crate::layers::{
    PLAIN, WIDE, answers_a_new_size_with_its_own_picture, exit, listen_for, monitor, offer, said,
    settle, shown, start_with, strip,
};
use crate::linux::{Check, keeps_to_its_monitor, this};
use crate::popups::button;
use crate::scripted::{Desk, Offer, Screen, Scripted, Token, Toplevel};
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};
use crate::wayland;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_compositor_that_asks_for_frames_at_once_gets_those_of_a_monitor",
        a_compositor_that_asks_for_frames_at_once_gets_those_of_a_monitor,
    ),
    (
        "a_window_opens_in_the_order_the_protocol_asks_for",
        a_window_opens_in_the_order_the_protocol_asks_for,
    ),
    (
        "a_window_takes_the_size_that_the_compositor_gives",
        a_window_takes_the_size_that_the_compositor_gives,
    ),
    (
        "the_portal_gets_a_name_for_each_window",
        the_portal_gets_a_name_for_each_window,
    ),
    (
        "a_window_answers_a_new_size_with_its_own_picture",
        a_window_answers_a_new_size_with_its_own_picture,
    ),
    (
        "a_window_comes_back_from_maximized_to_its_size",
        a_window_comes_back_from_maximized_to_its_size,
    ),
    (
        "a_tiled_window_comes_back_to_its_size",
        a_tiled_window_comes_back_to_its_size,
    ),
    (
        "a_window_that_starts_maximized_comes_back_to_its_size",
        a_window_that_starts_maximized_comes_back_to_its_size,
    ),
    (
        "a_window_covers_the_monitor_that_it_names",
        a_window_covers_the_monitor_that_it_names,
    ),
    (
        "the_compositor_chooses_the_monitor_of_a_window",
        the_compositor_chooses_the_monitor_of_a_window,
    ),
    (
        "a_layer_surface_beside_a_window_chooses_its_monitor",
        a_layer_surface_beside_a_window_chooses_its_monitor,
    ),
    (
        "limits_that_contradict_each_other_do_not_end_the_app",
        limits_that_contradict_each_other_do_not_end_the_app,
    ),
    (
        "a_window_takes_the_size_that_code_gives_it",
        a_window_takes_the_size_that_code_gives_it,
    ),
    (
        "a_window_opens_as_large_as_its_content_and_follows_it",
        a_window_opens_as_large_as_its_content_and_follows_it,
    ),
    (
        "a_size_from_code_waits_for_the_first_answer",
        a_size_from_code_waits_for_the_first_answer,
    ),
    (
        "a_window_can_take_back_that_it_covers_the_screen_before_it_shows",
        a_window_can_take_back_that_it_covers_the_screen_before_it_shows,
    ),
    (
        "a_window_can_ask_to_be_maximized_before_it_shows",
        a_window_can_ask_to_be_maximized_before_it_shows,
    ),
    (
        "a_later_window_stays_as_large_as_the_compositor_opens_it",
        a_later_window_stays_as_large_as_the_compositor_opens_it,
    ),
    (
        "code_changes_how_far_a_person_resizes_a_window",
        code_changes_how_far_a_person_resizes_a_window,
    ),
    (
        "a_window_covers_the_screen_and_comes_back",
        a_window_covers_the_screen_and_comes_back,
    ),
    ("a_window_shows_its_icon", a_window_shows_its_icon),
    (
        "a_compositor_shows_the_icon_of_a_window",
        a_compositor_shows_the_icon_of_a_window,
    ),
    (
        "a_window_takes_clicks_where_the_app_says",
        a_window_takes_clicks_where_the_app_says,
    ),
    (
        "a_click_goes_through_to_the_window_behind",
        a_click_goes_through_to_the_window_behind,
    ),
    (
        "a_hidden_window_comes_back_as_the_app_left_it",
        a_hidden_window_comes_back_as_the_app_left_it,
    ),
    (
        "a_hidden_window_comes_back_maximized",
        a_hidden_window_comes_back_maximized,
    ),
    (
        "a_window_comes_back_between_the_limits_that_changed_while_it_was_hidden",
        a_window_comes_back_between_the_limits_that_changed_while_it_was_hidden,
    ),
    (
        "a_window_comes_back_with_the_look_that_changed_while_it_was_hidden",
        a_window_comes_back_with_the_look_that_changed_while_it_was_hidden,
    ),
    (
        "a_window_that_hides_before_it_shows_opens_later",
        a_window_that_hides_before_it_shows_opens_later,
    ),
    (
        "a_hidden_window_closes_its_menu_and_gets_its_dialog_back",
        a_hidden_window_closes_its_menu_and_gets_its_dialog_back,
    ),
    ("a_strip_hides_and_comes_back", a_strip_hides_and_comes_back),
    (
        "a_hidden_window_gives_up_the_keyboard_and_gets_it_again",
        a_hidden_window_gives_up_the_keyboard_and_gets_it_again,
    ),
    (
        "a_window_shows_the_title_that_the_app_sets",
        a_window_shows_the_title_that_the_app_sets,
    ),
    (
        "a_window_says_who_draws_its_frame",
        a_window_says_who_draws_its_frame,
    ),
    (
        "a_window_that_a_person_closes_is_closed_for_the_app",
        a_window_that_a_person_closes_is_closed_for_the_app,
    ),
    (
        "a_window_stays_when_the_strip_closes",
        a_window_stays_when_the_strip_closes,
    ),
    (
        "a_dialog_names_the_window_it_belongs_to",
        a_dialog_names_the_window_it_belongs_to,
    ),
    (
        "a_dialog_of_a_strip_belongs_to_no_window",
        a_dialog_of_a_strip_belongs_to_no_window,
    ),
    (
        "a_window_takes_its_dialog_and_its_popup_along",
        a_window_takes_its_dialog_and_its_popup_along,
    ),
    (
        "a_move_and_a_resize_name_their_own_press",
        a_move_and_a_resize_name_their_own_press,
    ),
    (
        "a_click_counts_after_the_compositor_took_a_press",
        a_click_counts_after_the_compositor_took_a_press,
    ),
    (
        "a_move_without_a_press_is_dropped_with_one_report",
        a_move_without_a_press_is_dropped_with_one_report,
    ),
    (
        "a_window_asks_to_be_maximized_and_minimized",
        a_window_asks_to_be_maximized_and_minimized,
    ),
    (
        "an_app_knows_the_commands_that_the_compositor_has",
        an_app_knows_the_commands_that_the_compositor_has,
    ),
    (
        "a_dialog_without_a_command_leaves_it_to_the_other_windows",
        a_dialog_without_a_command_leaves_it_to_the_other_windows,
    ),
    (
        "a_fixed_edge_does_not_resize_and_is_no_tiled_one",
        a_fixed_edge_does_not_resize_and_is_no_tiled_one,
    ),
    (
        "a_window_that_nobody_sees_draws_nothing",
        a_window_that_nobody_sees_draws_nothing,
    ),
    (
        "a_window_that_nobody_sees_keeps_its_picture_until_the_newest_size",
        a_window_that_nobody_sees_keeps_its_picture_until_the_newest_size,
    ),
    (
        "a_window_that_covers_a_monitor_goes_to_another_one",
        a_window_that_covers_a_monitor_goes_to_another_one,
    ),
    (
        "the_app_draws_the_frame_that_nobody_else_does",
        the_app_draws_the_frame_that_nobody_else_does,
    ),
    (
        "the_frame_changes_hands_when_the_compositor_says_so",
        the_frame_changes_hands_when_the_compositor_says_so,
    ),
    (
        "an_app_without_a_frame_answers_who_draws_it_at_once",
        an_app_without_a_frame_answers_who_draws_it_at_once,
    ),
    (
        "a_framed_window_comes_back_with_its_frame_and_its_size",
        a_framed_window_comes_back_with_its_frame_and_its_size,
    ),
    (
        "a_resize_gives_the_pixels_of_a_window_that_starts_so",
        a_resize_gives_the_pixels_of_a_window_that_starts_so,
    ),
    (
        "the_keyboard_goes_to_a_window_and_back",
        the_keyboard_goes_to_a_window_and_back,
    ),
    (
        "a_panel_opens_a_window_and_types_into_it",
        a_panel_opens_a_window_and_types_into_it,
    ),
    (
        "a_window_asks_for_the_front_with_its_own_press",
        a_window_asks_for_the_front_with_its_own_press,
    ),
    (
        "a_window_that_wants_attention_names_no_press",
        a_window_that_wants_attention_names_no_press,
    ),
    (
        "a_window_that_closed_asks_for_no_front",
        a_window_that_closed_asks_for_no_front,
    ),
    (
        "the_first_ordinary_window_uses_the_token_of_the_start",
        the_first_ordinary_window_uses_the_token_of_the_start,
    ),
    (
        "without_tokens_nothing_asks_for_the_front",
        without_tokens_nothing_asks_for_the_front,
    ),
    (
        "a_click_brings_a_covered_window_to_the_front",
        a_click_brings_a_covered_window_to_the_front,
    ),
    (
        "a_started_program_opens_over_the_window_of_another_app",
        a_started_program_opens_over_the_window_of_another_app,
    ),
    (
        "a_window_is_the_same_maximized_later_or_at_once",
        a_window_is_the_same_maximized_later_or_at_once,
    ),
    (
        "no_window_opens_where_the_compositor_has_none",
        no_window_opens_where_the_compositor_has_none,
    ),
];

/// Starts a strip that opens windows on `compositor`, and waits until it shows.
fn start(compositor: &Scripted) -> Client {
    let client = start_with(compositor, "opens", |_| {});
    shown(compositor, 0);
    client
}

/// Starts a client on `compositor` that shows the window "plain", as its `first`
/// one or beside a strip, and returns it with the number of the window. It draws
/// a frame if it is `framed`.
fn with_plain(compositor: &Scripted, framed: bool, first: bool) -> (Client, usize) {
    if first {
        let name = if framed { "first-framed" } else { "first" };
        return (start_first(compositor, name), 0);
    }
    let name = if framed { "opens-framed" } else { "opens" };
    let mut client = start_with(compositor, name, |_| {});
    shown(compositor, 0);
    client.say("open plain");
    (client, 1)
}

/// Starts the client `name`, whose first window is an ordinary one.
pub(crate) fn start_first(compositor: &Scripted, name: &str) -> Client {
    start_with(compositor, name, |_| {})
}

/// Reads something of the window numbered `at`, which shows.
fn read<T: Send + 'static>(
    compositor: &Scripted,
    at: usize,
    read: impl Fn(&Toplevel) -> T + Send + 'static,
) -> T {
    shown(compositor, at);
    compositor.with(move |desk| {
        let toplevel = desk.surfaces[at].toplevel.as_ref();
        read(toplevel.expect("an ordinary window"))
    })
}

/// Waits until the window numbered `at` shows a picture of `size`.
pub(crate) fn wait_for_size(compositor: &Scripted, at: usize, size: (i32, i32)) {
    compositor.wait(&format!("never {size:?}"), move |desk| {
        let picture = desk.surfaces.get(at)?.picture.as_ref()?;
        (picture.size == size).then_some(())
    });
}

fn a_compositor_that_asks_for_frames_at_once_gets_those_of_a_monitor() -> Result<(), String> {
    let compositor = Scripted::start("at-once", offer(&[PLAIN]));
    keeps_to_its_monitor(compositor.client(&this("animates-window")));
    Ok(())
}

fn a_window_opens_in_the_order_the_protocol_asks_for() -> Result<(), String> {
    let compositor = Scripted::start("window", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    let trace = shown(&compositor, 1);
    let first = [
        "get_toplevel",
        "set_title",
        "set_app_id",
        "commit",
        "ack_configure",
        "frame",
        "attach 300 200",
        "commit",
    ];
    assert_eq!(trace[..8], first);
    let known = read(&compositor, 1, |window| {
        (window.title.clone(), window.app_id.clone(), window.limits)
    });
    let title = String::from("Settings");
    let app_id = String::from("org.example.shell");
    assert_eq!(known, (title, app_id, [(200, 100), (600, 500)]));
    settle(&compositor, &mut client);
    let presents = compositor.with(|desk| desk.surfaces[1].presents.len());
    assert_eq!(presents, 1, "nothing changed, so there is nothing to show");
    assert!(client.finish());
    Ok(())
}

fn a_window_takes_the_size_that_the_compositor_gives() -> Result<(), String> {
    let compositor = Scripted::start("sizes", offer(&[PLAIN]));
    compositor.with(|desk| desk.starts.0 = (400, 0));
    let mut client = start(&compositor);
    client.say("open plain");
    wait_for_size(&compositor, 1, (400, 200));
    compositor.with(|desk| desk.tell(1, (320, 240), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    compositor.with(|desk| desk.rescale(1, 150));
    wait_for_size(&compositor, 1, (400, 300));
    assert!(client.finish());
    Ok(())
}

fn a_window_answers_a_new_size_with_its_own_picture() -> Result<(), String> {
    a_window_answers_a_new_size_with_its_own_picture_as(false)?;
    a_window_answers_a_new_size_with_its_own_picture_as(true)
}

fn a_window_answers_a_new_size_with_its_own_picture_as(first: bool) -> Result<(), String> {
    let compositor = Scripted::start("told-twice", offer(&[PLAIN]));
    let (mut client, at) = with_plain(&compositor, false, first);
    shown(&compositor, at);
    settle(&compositor, &mut client);
    answers_a_new_size_with_its_own_picture(&compositor, &mut client, at, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn a_window_comes_back_from_maximized_to_its_size() -> Result<(), String> {
    let compositor = Scripted::start("maximized", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.tell(1, (320, 240), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    for (state, name) in [
        (State::Maximized, "maximized"),
        (State::Fullscreen, "fullscreen"),
    ] {
        compositor.with(move |desk| desk.tell(1, (800, 600), &[state]));
        wait_for_size(&compositor, 1, (800, 600));
        let lines = said(&compositor, &mut client);
        assert_eq!(lines.last(), Some(&format!("plain is {name}")));
        compositor.with(|desk| desk.tell(1, (0, 0), &[]));
        wait_for_size(&compositor, 1, (320, 240));
        let lines = said(&compositor, &mut client);
        assert_eq!(lines.last().map(String::as_str), Some("plain is itself"));
    }
    assert!(client.finish());
    Ok(())
}

fn a_tiled_window_comes_back_to_its_size() -> Result<(), String> {
    let compositor = Scripted::start("tiled-size", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.tell(1, (320, 240), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    let left = [State::TiledLeft, State::TiledTop, State::TiledBottom];
    compositor.with(move |desk| desk.tell(1, (400, 600), &left));
    wait_for_size(&compositor, 1, (400, 600));
    compositor.with(move |desk| desk.tell(1, (0, 0), &left));
    settle(&compositor, &mut client);
    wait_for_size(&compositor, 1, (400, 600));
    compositor.with(|desk| desk.tell(1, (0, 0), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    assert!(client.finish());
    Ok(())
}

fn a_window_that_starts_maximized_comes_back_to_its_size() -> Result<(), String> {
    let compositor = Scripted::start("starts-max", offer(&[PLAIN]));
    compositor.with(|desk| desk.starts = ((800, 600), vec![State::Maximized]));
    let mut client = start(&compositor);
    client.say("open maximized");
    let trace = shown(&compositor, 1);
    let asked = trace.iter().position(|one| one == "set_maximized");
    let commit = trace.iter().position(|one| one == "commit");
    assert!(asked.is_some() && asked < commit, "{trace:#?}");
    wait_for_size(&compositor, 1, (800, 600));
    let (lines, last) = client.until(|line| line == "maximized is maximized");
    assert!(last.is_some(), "{lines:#?}");
    compositor.with(|desk| desk.tell(1, (0, 0), &[]));
    wait_for_size(&compositor, 1, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn a_window_covers_the_monitor_that_it_names() -> Result<(), String> {
    let compositor = Scripted::start("covers", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor);
    client.say("open covers");
    let trace = shown(&compositor, 1);
    let asked = trace.iter().position(|one| one == "set_fullscreen WIDE-1");
    let commit = trace.iter().position(|one| one == "commit");
    assert!(asked.is_some() && asked < commit, "{trace:#?}");
    assert!(client.finish());
    Ok(())
}

fn the_compositor_chooses_the_monitor_of_a_window() -> Result<(), String> {
    let compositor = Scripted::start("chooses", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor);
    client.say("open elsewhere");
    shown(&compositor, 1);
    client.say("take elsewhere WIDE-1");
    let lines = said(&compositor, &mut client);
    assert!(
        lines.contains(&String::from("elsewhere on PLAIN-1")),
        "{lines:#?}"
    );
    let wrong = String::from("elsewhere on WIDE-1");
    assert!(!lines.contains(&wrong), "nobody put it there: {lines:#?}");
    let count = compositor.with(|desk| desk.surfaces.len());
    assert_eq!(count, 2, "it does not open again");
    assert!(client.finish());
    Ok(())
}

fn a_layer_surface_beside_a_window_chooses_its_monitor() -> Result<(), String> {
    let compositor = Scripted::start("shelves", offer(&[PLAIN, WIDE]));
    let mut client = start_first(&compositor, "first");
    shown(&compositor, 0);
    client.say("open shelf");
    let is_on = |wanted: &'static str| {
        compositor.wait("the shelf is elsewhere", move |desk| {
            let mut open = desk.open().filter(|one| one.picture.is_some());
            let has = open.any(|one| {
                let role = one.role.as_ref();
                role.is_some_and(|role| role.screen == Some(wanted))
            });
            has.then_some(())
        });
    };
    is_on("WIDE-1");
    client.say("take shelf PLAIN-1");
    is_on("PLAIN-1");
    assert!(client.finish());
    Ok(())
}

fn limits_that_contradict_each_other_do_not_end_the_app() -> Result<(), String> {
    let compositor = Scripted::start("limits", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open wrong");
    wait_for_size(&compositor, 1, (400, 100));
    settle(&compositor, &mut client);
    client.say("open fixed");
    let limits = read(&compositor, 2, |window| window.limits);
    assert_eq!(limits, [(300, 200); 2], "nobody can resize it");
    assert!(client.finish());
    Ok(())
}

fn a_window_takes_the_size_that_code_gives_it() -> Result<(), String> {
    let compositor = Scripted::start("given", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    client.say("size plain 700 250");
    wait_for_size(&compositor, 1, (700, 250));
    compositor.with(|desk| desk.tell(1, (800, 600), &[State::Maximized]));
    wait_for_size(&compositor, 1, (800, 600));
    client.say("size plain 320 240");
    client.say("size plain NaN 240");
    settle(&compositor, &mut client);
    wait_for_size(&compositor, 1, (800, 600));
    compositor.with(|desk| desk.tell(1, (0, 0), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    assert!(client.finish());
    Ok(())
}

fn a_window_opens_as_large_as_its_content_and_follows_it() -> Result<(), String> {
    for (name, bar) in [
        ("first-fits", 0),
        ("first-fits-framed", 20),
        ("opens", 0),
        ("opens-framed", 20),
    ] {
        let offer = Offer {
            decorations: false,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start("fits", offer);
        let mut client = start_with(&compositor, name, |_| {});
        let at = usize::from(name.starts_with("opens"));
        if at == 1 {
            shown(&compositor, 0);
            client.say("open fits");
        }
        let trace = shown(&compositor, at);
        let first = trace.iter().find(|line| line.starts_with("attach"));
        let wanted = format!("attach 230 {}", 15 + bar);
        assert_eq!(first, Some(&wanted), "{name}: {trace:?}");
        client.say("dot fits 280");
        wait_for_size(&compositor, at, (280, 15 + bar));
        client.say("dot fits 5000");
        wait_for_size(&compositor, at, (300, 15 + bar));
        client.say("size fits 150 90");
        wait_for_size(&compositor, at, (150, 90));
        client.say("dot fits 200");
        settle(&compositor, &mut client);
        wait_for_size(&compositor, at, (150, 90));
        assert!(client.finish());
    }
    Ok(())
}

fn a_size_from_code_waits_for_the_first_answer() -> Result<(), String> {
    let compositor = Scripted::start("early", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.silent = true);
    client.say("open plain");
    compositor.wait("the window never asks", |desk| {
        let trace = &desk.surfaces.get(1)?.trace;
        trace.contains(&String::from("commit")).then_some(())
    });
    for line in [
        "size plain 320 240",
        "least plain 250 150",
        "most plain none",
        "cover plain true",
        "cover plain false",
    ] {
        client.say(line);
    }
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        let surface = &desk.surfaces[1];
        assert!(surface.picture.is_none(), "nothing is agreed");
        let mut covers = surface.trace.iter().rev();
        let covers = covers.find(|one| one.contains("fullscreen"));
        assert!(covers.is_none_or(|last| last == "unset_fullscreen"));
        desk.tell(1, (0, 0), &[]);
    });
    wait_for_size(&compositor, 1, (320, 240));
    let limits = read(&compositor, 1, |window| window.limits);
    assert_eq!(limits, [(250, 150), (0, 0)]);
    assert!(client.finish());
    Ok(())
}

fn a_window_can_take_back_that_it_covers_the_screen_before_it_shows() -> Result<(), String> {
    let compositor = Scripted::start("takes-back", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor);
    shown(&compositor, 0);
    compositor.with(|desk| desk.silent = true);
    client.say("open covers");
    let last = |what: &'static str| {
        compositor.wait(&format!("no {what}"), move |desk| {
            let trace = &desk.surfaces.get(1)?.trace;
            (trace.last()? == what).then_some(())
        });
    };
    last("commit");
    client.say("cover covers false");
    last("unset_fullscreen");
    compositor.with(|desk| desk.tell(1, (0, 0), &[]));
    wait_for_size(&compositor, 1, (450, 300));
    assert!(client.finish());
    Ok(())
}

fn a_window_can_ask_to_be_maximized_before_it_shows() -> Result<(), String> {
    let compositor = Scripted::start("asks-early", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.silent = true);
    client.say("open plain");
    asks(&compositor, 1);
    client.say("maximize plain");
    asked(&compositor, 1, "set_maximized");
    client.say("maximize plain");
    asked(&compositor, 1, "unset_maximized");
    assert!(client.finish());
    Ok(())
}

fn a_later_window_stays_as_large_as_the_compositor_opens_it() -> Result<(), String> {
    for state in [State::Maximized, State::Fullscreen] {
        let compositor = Scripted::start("opens-larger", offer(&[PLAIN]));
        let mut client = start(&compositor);
        compositor.with(move |desk| desk.starts = ((640, 480), vec![state]));
        client.say("open plain");
        wait_for_size(&compositor, 1, (640, 480));
        settle(&compositor, &mut client);
        let trace = compositor.with(|desk| desk.surfaces[1].trace.clone());
        let undone = trace.iter().any(|one| one.starts_with("unset_"));
        assert!(!undone, "{trace:#?}");
        assert!(client.finish());
    }
    Ok(())
}

fn code_changes_how_far_a_person_resizes_a_window() -> Result<(), String> {
    let compositor = Scripted::start("bounds", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    let wait = |limits: [(i32, i32); 2]| {
        compositor.wait(&format!("never {limits:?}"), move |desk| {
            let toplevel = desk.surfaces.get(1)?.toplevel.as_ref()?;
            (toplevel.limits == limits).then_some(())
        });
    };
    wait([(200, 100), (600, 500)]);
    client.say("least plain 700 50");
    wait([(700, 50), (700, 500)]);
    client.say("most plain none");
    wait([(700, 50), (0, 0)]);
    client.say("fixed plain true");
    wait([(300, 200); 2]);
    client.say("size plain 320 240");
    wait_for_size(&compositor, 1, (320, 240));
    wait([(320, 240); 2]);
    client.say("fixed plain false");
    wait([(700, 50), (0, 0)]);
    let lines = said(&compositor, &mut client);
    let bound = |line: &&String| line.starts_with("plain resizable");
    let bounds: Vec<_> = lines.iter().filter(bound).collect();
    let all = ["true", "false", "true"].map(|is| format!("plain resizable {is}"));
    assert_eq!(bounds, all.iter().collect::<Vec<_>>());
    assert!(client.finish());
    Ok(())
}

fn a_window_covers_the_screen_and_comes_back() -> Result<(), String> {
    let compositor = Scripted::start("covers", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("cover plain true");
    let asks = asked(&compositor, 1, "set_fullscreen");
    assert_eq!(asks, "set_fullscreen anywhere");
    compositor.with(|desk| desk.tell(1, (800, 600), &[State::Fullscreen]));
    wait_for_size(&compositor, 1, (800, 600));
    client.say("cover plain false");
    asked(&compositor, 1, "unset_fullscreen");
    compositor.with(|desk| desk.tell(1, (0, 0), &[]));
    wait_for_size(&compositor, 1, (300, 200));
    assert!(client.finish());
    Ok(())
}

/// Waits until the surface numbered `at` is gone.
pub(crate) fn gone(compositor: &Scripted, at: usize) {
    compositor.wait(&format!("surface {at} stays"), move |desk| {
        (!desk.surfaces.get(at)?.alive).then_some(())
    });
}

/// Waits until the surface numbered `at` asked the compositor for its size.
fn asks(compositor: &Scripted, at: usize) {
    compositor.wait(&format!("surface {at} never asks"), move |desk| {
        let trace = &desk.surfaces.get(at)?.trace;
        trace.contains(&String::from("commit")).then_some(())
    });
}

pub(crate) const RED: [u8; 4] = [0, 0, 255, 255];
pub(crate) const BLUE: [u8; 4] = [255, 0, 0, 255];

/// Returns what a compositor that prefers icons of 1 and 48 pixels gets of the icon
/// that [`stripes`] makes of the two colors, at a scale of 2.
pub(crate) fn striped(up: [u8; 4], down: [u8; 4]) -> Vec<(i32, i32, Vec<u8>)> {
    let all = [up, up, down, down].map(|row| row.repeat(4)).concat();
    let half = [up.repeat(2), down.repeat(2)].concat();
    let mixed = [0, 1, 2, 3].map(|at| u8::max(up[at], down[at]).div_ceil(2));
    let mixed = if up == down {
        up
    } else {
        [mixed[0], mixed[1], mixed[2], 255]
    };
    vec![(4, 1, all), (1, 1, mixed.to_vec()), (2, 2, half)]
}

/// Waits until the window numbered `at` shows with `icon`.
pub(crate) fn shows_icon(compositor: &Scripted, at: usize, icon: Vec<(i32, i32, Vec<u8>)>) {
    compositor.wait("another icon", move |desk| {
        let surface = desk.surfaces.get(at)?;
        let window = surface.toplevel.as_ref()?;
        (surface.picture.is_some() && window.icon == icon).then_some(())
    });
}

fn a_window_shows_its_icon() -> Result<(), String> {
    let sharp = Screen {
        mode: (PLAIN.mode.0 * 2, PLAIN.mode.1 * 2),
        ..PLAIN
    };
    let compositor = Scripted::start(
        "icons",
        Offer {
            icons: Some(vec![1, 48]),
            ..offer(&[sharp])
        },
    );
    let mut client = start(&compositor);
    let shows = |at, icon| shows_icon(&compositor, at, icon);
    client.say("open icon");
    shows(1, striped(RED, RED));
    let first = shown(&compositor, 1);
    let last = [
        "set_icon",
        "ack_configure",
        "frame",
        "attach 600 400",
        "commit",
    ];
    assert_eq!(first[4..9], last, "its first picture brings the icon");

    client.say("icon icon red blue");
    shows(1, striped(RED, BLUE));
    client.say("hide icon");
    gone(&compositor, 1);
    client.say("icon icon blue blue");
    client.say("show icon");
    shows(2, striped(BLUE, BLUE));
    client.say("icon icon none");
    shows(2, Vec::new());
    assert!(client.finish());

    let compositor = Scripted::start("no-icons", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open icon");
    shown(&compositor, 1);
    client.say("icon icon none");
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

fn a_compositor_shows_the_icon_of_a_window() -> Result<(), String> {
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("xdg_toplevel_icon_manager_v1", 1),
    ];
    let session = Wayland::start("icons", &needs)?;
    let mut client = Client::start(session.client(&this("opens")));
    client.say("open icon");
    typed(&client, "icon focused true");
    client.say("icon icon red blue");
    client.say("hide icon");
    client.say("show icon");
    typed(&client, "icon focused true");
    client.say("icon icon none");
    client.say("title icon Bare");
    let titles = wait_for(|| {
        let titles = session.titles();
        titles.iter().any(|title| title == "Bare").then_some(())
    });
    assert!(titles.is_some(), "the window stays");
    assert!(client.finish());
    Ok(())
}

fn a_window_takes_clicks_where_the_app_says() -> Result<(), String> {
    let compositor = Scripted::start("clicks", offer(&[PLAIN]));
    let mut client = start(&compositor);
    let takes = |at: usize, parts: Option<Vec<[i32; 4]>>| {
        let wanted = parts.clone();
        compositor.wait(&format!("never {parts:?}"), move |desk| {
            let surface = desk.surfaces.get(at)?;
            (surface.picture.is_some() && surface.clickable == wanted).then_some(())
        });
    };
    takes(0, None);
    client.say("clicks strip 0,0,100,32 700.5,0.5,799.5,31.5 5,5,5,9");
    let ends = vec![[0, 0, 100, 32], [700, 0, 100, 32]];
    takes(0, Some(ends));
    client.say("clicks strip");
    takes(0, Some(Vec::new()));
    client.say("clicks strip all");
    takes(0, None);

    compositor.with(|desk| desk.silent = true);
    client.say("open plain");
    asks(&compositor, 1);
    client.say("clicks plain 0,0,50,20");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.silent = false;
        desk.tell(1, (0, 0), &[]);
    });
    takes(1, Some(vec![[0, 0, 50, 20]]));
    client.say("hide plain");
    gone(&compositor, 1);
    client.say("show plain");
    takes(2, Some(vec![[0, 0, 50, 20]]));
    assert!(client.finish());
    Ok(())
}

fn a_click_goes_through_to_the_window_behind() -> Result<(), String> {
    let needs = [("zwlr_layer_shell_v1", 4), ("xdg_wm_base", 2)];
    let session = Wayland::start("behind", &needs)?;
    let mut client = Client::start(session.client(&this("opens")));
    let click = |client: &mut Client, wanted: &str| {
        still(&session);
        session.click(640, 376);
        let (before, clicked) = client.until(|line| line == wanted);
        assert!(clicked.is_some(), "no {wanted} in {before:#?}");
    };
    client.say("open maximized");
    typed(&client, "maximized focused true");
    client.say("open plain");
    typed(&client, "plain focused true");
    click(&mut client, "plain clicked");
    client.say("clicks plain 0,0,10,10");
    client.say("title plain Through");
    let titles = wait_for(|| {
        let titles = session.titles();
        titles.iter().any(|title| title == "Through").then_some(())
    });
    assert!(titles.is_some(), "the title stays");
    click(&mut client, "maximized clicked");
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_comes_back_as_the_app_left_it() -> Result<(), String> {
    let compositor = Scripted::start("hides", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.tell(1, (320, 240), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    client.say("hide plain");
    gone(&compositor, 1);
    client.say("paint plain");
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 2);

    compositor.with(|desk| desk.silent = true);
    client.say("show plain");
    asks(&compositor, 2);
    client.say("size plain 330 230");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        assert!(desk.surfaces[2].picture.is_none(), "nothing is agreed");
        desk.silent = false;
        desk.tell(2, (0, 0), &[]);
    });
    wait_for_size(&compositor, 2, (330, 230));
    let red = [0, 0, 255];
    assert_eq!(corner(&compositor, 2), red, "it changed while hidden");
    let painted = compositor.with(|desk| desk.surfaces[2].presents[0].clone());
    assert_eq!(painted, [[0, 0, 330, 230]], "nothing of it was kept");

    client.say("hide plain");
    gone(&compositor, 2);
    for line in [
        "size plain 350 250",
        "least plain 340 240",
        "most plain none",
        "title plain Sound",
        "show plain",
    ] {
        client.say(line);
    }
    wait_for_size(&compositor, 3, (350, 250));
    let known = read(&compositor, 3, |window| {
        (window.title.clone(), window.limits)
    });
    assert_eq!(known, (String::from("Sound"), [(340, 240), (0, 0)]));
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_comes_back_maximized() -> Result<(), String> {
    let compositor = Scripted::start("hides-large", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.tell(1, (800, 600), &[State::Maximized]));
    wait_for_size(&compositor, 1, (800, 600));
    client.say("hide plain");
    gone(&compositor, 1);
    client.say("show plain");
    let trace = shown(&compositor, 2);
    assert!(trace.contains(&String::from("set_maximized")), "{trace:#?}");
    compositor.with(|desk| desk.tell(2, (0, 0), &[]));
    wait_for_size(&compositor, 2, (300, 200));
    client.say("hide plain");
    gone(&compositor, 2);
    client.say("cover plain true");
    client.say("show plain");
    let trace = shown(&compositor, 3);
    let covers = String::from("set_fullscreen anywhere");
    assert!(trace.contains(&covers), "{trace:#?}");
    assert!(!trace.contains(&String::from("set_maximized")));
    assert!(client.finish());
    Ok(())
}

fn a_window_comes_back_between_the_limits_that_changed_while_it_was_hidden() -> Result<(), String> {
    let compositor = Scripted::start("hides-limits", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    let mut at = 1;
    for (hidden, opening, size, limits) in [
        (
            &["least 400 260"][..],
            &[][..],
            (400, 260),
            [(400, 260), (600, 500)],
        ),
        (
            &["least 100 50", "most 350 240"],
            &[],
            (350, 240),
            [(100, 50), (350, 240)],
        ),
        (
            &["size 900 700"],
            &["least 200 100"],
            (350, 240),
            [(200, 100), (350, 240)],
        ),
        (
            &["most none"],
            &["least 420 300", "size 380 320"],
            (420, 320),
            [(420, 300), (0, 0)],
        ),
        (
            &["least 450 330", "fixed true"],
            &[],
            (450, 330),
            [(450, 330); 2],
        ),
    ] {
        let say = |client: &mut Client, lines: &[&str]| {
            for line in lines {
                let (what, how) = line.split_once(' ').expect("a command");
                client.say(&format!("{what} plain {how}"));
            }
        };
        client.say("hide plain");
        gone(&compositor, at);
        at += 1;
        compositor.with(|desk| desk.silent = true);
        say(&mut client, hidden);
        client.say("show plain");
        asks(&compositor, at);
        say(&mut client, opening);
        settle(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.silent = false;
            desk.tell(at, (0, 0), &[]);
        });
        wait_for_size(&compositor, at, size);
        assert_eq!(read(&compositor, at, |window| window.limits), limits);
    }
    assert!(client.finish());
    Ok(())
}

fn a_window_comes_back_with_the_look_that_changed_while_it_was_hidden() -> Result<(), String> {
    let compositor = Scripted::start("hides-look", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.tell(1, (800, 600), &[State::Fullscreen]));
    wait_for_size(&compositor, 1, (800, 600));
    client.say("hide plain");
    gone(&compositor, 1);
    compositor.with(|desk| desk.silent = true);
    client.say("title plain Sound");
    client.say("cover plain false");
    client.say("cursor plain hand");
    client.say("show plain");
    asks(&compositor, 2);
    let (title, trace) = compositor.with(|desk| {
        let window = &desk.surfaces[2];
        let toplevel = window.toplevel.as_ref().expect("an ordinary window");
        (toplevel.title.clone(), window.trace.clone())
    });
    assert_eq!(title, "Sound", "it opens with the new title");
    let covers = |one: &String| one.starts_with("set_fullscreen");
    assert!(!trace.iter().any(covers), "{trace:#?}");
    compositor.with(|desk| {
        desk.silent = false;
        desk.tell(2, (0, 0), &[]);
    });
    wait_for_size(&compositor, 2, (300, 200));
    compositor.with(|desk| enter(desk, 0, 2));
    compositor.wait("the old cursor", |desk| {
        (desk.cursors.last()? == "Pointer 1").then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_window_that_hides_before_it_shows_opens_later() -> Result<(), String> {
    let compositor = Scripted::start("hides-early", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.silent = true);
    client.say("open plain");
    asks(&compositor, 1);
    client.say("hide plain");
    gone(&compositor, 1);
    compositor.with(|desk| desk.silent = false);
    client.say("show plain");
    wait_for_size(&compositor, 2, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_closes_its_menu_and_gets_its_dialog_back() -> Result<(), String> {
    let compositor = Scripted::start("hides-beside", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("open dialog plain");
    shown(&compositor, 2);
    client.say("open popup plain");
    shown(&compositor, 3);
    client.say("hide plain");
    let (before, closed) = client.until(|line| line == "popup Closed");
    assert!(closed.is_some(), "{before:#?}");
    gone(&compositor, 1);
    settle(&compositor, &mut client);
    assert!(compositor.with(|desk| desk.surfaces[2].alive), "it stays");
    client.say("show plain");
    shown(&compositor, 4);
    compositor.wait("the dialog stands alone", |desk| {
        let dialog = desk.surfaces[2].toplevel.as_ref()?;
        let parent = dialog.parent.as_ref()?;
        (*parent == desk.surfaces[4].object).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_strip_hides_and_comes_back() -> Result<(), String> {
    let compositor = Scripted::start("hides-strip", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("hide strip");
    gone(&compositor, 0);
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 2);
    client.say("show strip");
    let first = compositor.with(|desk| desk.surfaces[0].trace[..8].to_vec());
    let again = shown(&compositor, 2);
    assert_eq!(again[..8], first, "it asks for the same place");
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_gives_up_the_keyboard_and_gets_it_again() -> Result<(), String> {
    let needs = [("zwlr_layer_shell_v1", 4), ("xdg_wm_base", 2)];
    let session = Wayland::start("hides", &needs)?;
    let mut client = Client::start(session.client(&this("opens")));
    client.say("open plain");
    typed(&client, "plain focused true");
    for _ in 0..2 {
        client.say("hide plain");
        typed(&client, "plain focused false");
        client.say("show plain");
        typed(&client, "plain focused true");
        session.key(A, true);
        session.key(A, false);
        assert_eq!(typed(&client, "plain key 'a'"), ["plain key 'a'"]);
    }
    assert!(client.finish());
    Ok(())
}

fn a_window_shows_the_title_that_the_app_sets() -> Result<(), String> {
    let compositor = Scripted::start("title", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("title plain Sound");
    compositor.wait("the old title", |desk| {
        let toplevel = desk.surfaces[1].toplevel.as_ref()?;
        (toplevel.title == "Sound").then_some(())
    });
    client.say(&format!("title plain {}", "long".repeat(2000)));
    compositor.wait("the title is lost", |desk| {
        let toplevel = desk.surfaces[1].toplevel.as_ref()?;
        toplevel.title.starts_with("longlong").then_some(())
    });
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

/// Returns the name that the compositor gave the window of the surface numbered `at`,
/// while it has it.
fn name_of(desk: &Desk, at: usize) -> Option<String> {
    let toplevel = desk.surfaces[at].toplevel.as_ref()?;
    let exported = toplevel.exported.as_ref()?;
    let name = format!("wayland:window-{}", exported.id().protocol_id());
    exported.is_alive().then_some(name)
}

/// Returns what the window `name` tells the portal to be.
fn portal_name(client: &mut Client, name: &str) -> String {
    client.say(&format!("portal {name}"));
    let told = format!("{name} portal ");
    let (lines, last) = client.until(|line| line.starts_with(&told));
    let last = last.unwrap_or_else(|| panic!("{lines:#?}"));
    last[told.len()..].to_owned()
}

fn the_portal_gets_a_name_for_each_window() -> Result<(), String> {
    let compositor = Scripted::start("portal", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("open bare");
    shown(&compositor, 2);
    settle(&compositor, &mut client);
    let given = |at: usize| compositor.with(move |desk| name_of(desk, at));
    let names = [1, 2].map(|at| given(at).expect("the window has a name"));
    assert_ne!(names[0], names[1]);
    assert_eq!(portal_name(&mut client, "plain"), names[0]);
    assert_eq!(portal_name(&mut client, "bare"), names[1]);
    assert_eq!(portal_name(&mut client, "strip"), "");
    client.say("lent plain");
    let (lines, last) = client.until(|line| line.starts_with("plain lent"));
    let lent = if cfg!(feature = "gpu") {
        "plain lent Ok(Ok(()))"
    } else {
        "plain lent Ok(Err(NotSupported))"
    };
    assert_eq!(last.as_deref(), Some(lent), "{lines:#?}");

    client.say("open popup plain");
    shown(&compositor, 3);
    assert_eq!(portal_name(&mut client, "popup"), names[0]);

    client.say("hide bare");
    compositor.wait("the name stays", |desk| {
        name_of(desk, 2).is_none().then_some(())
    });
    assert_eq!(portal_name(&mut client, "bare"), "");
    client.say("show bare");
    shown(&compositor, 4);
    settle(&compositor, &mut client);
    assert_eq!(Some(portal_name(&mut client, "bare")), given(4));
    assert!(client.finish());

    let none = Offer {
        names: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("no-portal", none);
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    assert_eq!(portal_name(&mut client, "plain"), "");
    assert!(client.finish());
    Ok(())
}

fn a_window_says_who_draws_its_frame() -> Result<(), String> {
    let with = |decorations| Offer {
        decorations,
        ..offer(&[PLAIN])
    };
    for (decorations, plain, bare) in [(true, Some(true), Some(false)), (false, None, None)] {
        let compositor = Scripted::start("frames", with(decorations));
        let mut client = start(&compositor);
        client.say("open plain");
        assert_eq!(read(&compositor, 1, |window| window.decorated), plain);
        client.say("open bare");
        assert_eq!(read(&compositor, 2, |window| window.decorated), bare);
        assert!(client.finish());
    }
    Ok(())
}

fn a_window_that_a_person_closes_is_closed_for_the_app() -> Result<(), String> {
    let compositor = Scripted::start("closes", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.ask_to_close(1));
    let (lines, last) = client.until(|line| line == "plain Closed");
    assert!(last.is_some(), "{lines:#?}");
    let gone = |desk: &Desk| (!desk.surfaces[1].alive).then_some(());
    compositor.wait("the window stays", gone);
    assert_eq!(compositor.with(|desk| desk.open().count()), 1);
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

fn a_window_stays_when_the_strip_closes() -> Result<(), String> {
    let compositor = Scripted::start("outlives", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "opens-last", |_| {});
    shown(&compositor, 0);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("close strip");
    let gone = |desk: &Desk| (desk.open().count() == 0).then_some(());
    compositor.wait("the strip stays", gone);
    compositor.with(|desk| desk.tell(1, (320, 240), &[]));
    wait_for_size(&compositor, 1, (320, 240));
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.ask_to_close(1));
    let (lines, last) = client.until(|line| line == "ended");
    assert!(
        last.is_some(),
        "the app ends with its last window: {lines:#?}"
    );
    Ok(())
}

fn a_dialog_names_the_window_it_belongs_to() -> Result<(), String> {
    let compositor = Scripted::start("dialog", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.silent = true);
    client.say("open plain");
    settle(&compositor, &mut client);
    client.say("open dialog plain");
    settle(&compositor, &mut client);
    let count = compositor.with(|desk| desk.surfaces.len());
    assert_eq!(count, 2, "the dialog waits until its parent shows");
    compositor.with(|desk| {
        desk.silent = false;
        desk.tell(1, (0, 0), &[]);
    });
    shown(&compositor, 2);
    let named = compositor.with(|desk| {
        let parent = desk.surfaces[2].toplevel.as_ref()?.parent.as_ref()?;
        desk.surfaces.iter().position(|one| one.is(parent))
    });
    assert_eq!(named, Some(1));
    client.say("open popup plain");
    shown(&compositor, 3);
    client.say("open other popup");
    shown(&compositor, 4);
    let named = compositor.with(|desk| {
        let parent = desk.surfaces[4].toplevel.as_ref()?.parent.as_ref()?;
        desk.surfaces.iter().position(|one| one.is(parent))
    });
    assert_eq!(named, Some(1), "a popup is no window to belong to");
    assert!(client.finish());
    Ok(())
}

fn a_dialog_of_a_strip_belongs_to_no_window() -> Result<(), String> {
    let compositor = Scripted::start("lone-dialog", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open dialog strip");
    let named = read(&compositor, 1, |window| {
        window.parent.as_ref().map(Resource::id)
    });
    assert_eq!(named, None);
    assert!(client.finish());
    Ok(())
}

fn a_window_takes_its_dialog_and_its_popup_along() -> Result<(), String> {
    let compositor = Scripted::start("along", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("open dialog plain");
    shown(&compositor, 2);
    client.say("open popup plain");
    shown(&compositor, 3);
    compositor.with(|desk| desk.ask_to_close(1));
    let gone = |desk: &Desk| {
        let mut each = desk.surfaces[1..].iter();
        each.all(|one| !one.alive).then_some(())
    };
    compositor.wait("something stays", gone);
    let lines = said(&compositor, &mut client);
    for name in ["plain", "dialog", "popup"] {
        assert!(lines.contains(&format!("{name} Closed")), "{lines:#?}");
    }
    assert!(client.finish());
    Ok(())
}

/// Returns the last request of the window numbered `at` that starts with `what`,
/// once there is one.
pub(crate) fn asked(compositor: &Scripted, at: usize, what: &'static str) -> String {
    compositor.wait(&format!("no {what}"), move |desk| {
        let mut each = desk.surfaces.get(at)?.trace.iter().rev();
        each.find(|one| one.starts_with(what)).cloned()
    })
}

/// Puts the pointer of the seat `which` over the window numbered `at`.
fn enter(desk: &mut Desk, which: usize, at: usize) {
    desk.point_with(which, at, |pointer, surface| {
        pointer.enter(1, surface, 20.0, 20.0);
    });
}

fn a_move_and_a_resize_name_their_own_press() -> Result<(), String> {
    let two = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("moves", two);
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    let words = [
        ("move plain", "move", "move 0 21"),
        ("resize plain se", "resize", "resize 0 21 BottomRight"),
        ("resize plain n", "resize", "resize 0 21 Top"),
        (
            "menu plain",
            "show_window_menu",
            "show_window_menu 0 21 30 30",
        ),
    ];
    for (line, what, wanted) in words {
        client.say(&format!("on drag {line}"));
        settle(&compositor, &mut client);
        compositor.with(|desk| {
            enter(desk, 0, 1);
            enter(desk, 1, 0);
            desk.point_with(0, 1, button(21, ButtonState::Pressed));
            desk.point_with(1, 0, button(31, ButtonState::Pressed));
            desk.point_with(0, 1, |pointer, _| pointer.motion(0, 30.0, 30.0));
        });
        assert_eq!(asked(&compositor, 1, what), wanted, "the press of the drag");
        compositor.with(|desk| {
            desk.point_with(1, 0, button(32, ButtonState::Released));
            desk.point_with(0, 1, |pointer, surface| pointer.leave(2, surface));
        });
        compositor.with(|desk| desk.surfaces[1].trace.clear());
    }
    assert!(client.finish());
    Ok(())
}

fn a_click_counts_after_the_compositor_took_a_press() -> Result<(), String> {
    let compositor = Scripted::start("moved", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("on down move plain");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        enter(desk, 0, 1);
        desk.point(1, button(21, ButtonState::Pressed));
    });
    assert_eq!(asked(&compositor, 1, "move"), "move 0 21");
    compositor.with(|desk| {
        desk.point(1, |pointer, surface| pointer.leave(22, surface));
        enter(desk, 0, 1);
        desk.point(1, button(23, ButtonState::Pressed));
        desk.point(1, button(24, ButtonState::Released));
    });
    let (lines, last) = client.until(|line| line == "plain clicked");
    assert!(last.is_some(), "{lines:#?}");
    assert!(client.finish());
    Ok(())
}

fn a_move_without_a_press_is_dropped_with_one_report() -> Result<(), String> {
    let compositor = Scripted::start("unpressed", offer(&[PLAIN]));
    let errors = compositor.write("errors", b"");
    let file = File::create(&errors).expect("the directory is writable");
    let mut client = start_with(&compositor, "opens", |command| {
        command.stderr(file);
    });
    shown(&compositor, 0);
    client.say("open plain");
    shown(&compositor, 1);
    let mut wanted = 0;
    for line in ["move plain", "resize plain se", "menu plain"] {
        client.say(line);
        settle(&compositor, &mut client);
        wanted += 1;
        let reported = reports(&errors, "while something is pressed");
        assert_eq!(reported, wanted, "{line}");
    }
    let trace = compositor.with(|desk| desk.surfaces[1].trace.clone());
    let sent = |one: &String| {
        let mut each = ["move", "resize", "show_window_menu"].iter();
        each.any(|what| one.starts_with(what))
    };
    assert!(!trace.iter().any(sent), "{trace:#?}");
    assert!(client.finish());
    Ok(())
}

fn a_window_asks_to_be_maximized_and_minimized() -> Result<(), String> {
    let compositor = Scripted::start("asks", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("maximize plain");
    asked(&compositor, 1, "set_maximized");
    compositor.with(|desk| desk.tell(1, (800, 600), &[State::Maximized]));
    wait_for_size(&compositor, 1, (800, 600));
    client.say("maximize plain");
    asked(&compositor, 1, "unset_maximized");
    client.say("minimize plain");
    asked(&compositor, 1, "set_minimized");
    assert!(client.finish());
    Ok(())
}

fn an_app_knows_the_commands_that_the_compositor_has() -> Result<(), String> {
    let compositor = Scripted::start("commands", offer(&[PLAIN]));
    compositor.with(|desk| desk.allows = vec![WmCapabilities::Maximize]);
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    let lines = said(&compositor, &mut client);
    let last = lines.iter().rfind(|line| line.starts_with("plain can"));
    assert_eq!(last.map(String::as_str), Some("plain can Maximize"));
    client.say("minimize plain");
    settle(&compositor, &mut client);
    let trace = compositor.with(|desk| desk.surfaces[1].trace.clone());
    assert!(!trace.contains(&String::from("set_minimized")));
    let more = vec![WmCapabilities::Maximize, WmCapabilities::Minimize];
    compositor.with(|desk| desk.allow(1, more));
    let (lines, last) = client.until(|line| line == "plain can Maximize Minimize");
    assert!(last.is_some(), "{lines:#?}");
    compositor.with(|desk| desk.allow(1, Vec::new()));
    let (lines, last) = client.until(|line| line == "plain can nothing");
    assert!(last.is_some(), "{lines:#?}");
    assert!(client.finish());

    let old = Offer {
        popups: 4,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("old-commands", old);
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    let lines = said(&compositor, &mut client);
    let last = lines.iter().rfind(|line| line.starts_with("plain can"));
    let all = "plain can Maximize Minimize Fullscreen WindowMenu";
    assert_eq!(last.map(String::as_str), Some(all), "it says nothing");
    assert!(client.finish());
    Ok(())
}

fn a_dialog_without_a_command_leaves_it_to_the_other_windows() -> Result<(), String> {
    let compositor = Scripted::start("dialog-commands", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.allows = vec![WmCapabilities::Minimize]);
    client.say("open dialog plain");
    shown(&compositor, 2);
    let mut lines = said(&compositor, &mut client);
    client.say("close dialog");
    lines.extend(said(&compositor, &mut client));
    let is_said = |line: &&String| line.starts_with("plain can");
    let last = lines.iter().rfind(is_said).map(String::as_str);
    let all = "plain can Maximize Minimize Fullscreen WindowMenu";
    assert_eq!(last, Some(all), "{lines:#?}");
    client.say("maximize plain");
    asked(&compositor, 1, "set_maximized");
    assert!(client.finish());
    Ok(())
}

fn a_fixed_edge_does_not_resize_and_is_no_tiled_one() -> Result<(), String> {
    let newest = Offer {
        popups: 7,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("fixed", newest);
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    compositor.with(|desk| {
        desk.tell(1, (0, 0), &[State::TiledRight, State::ConstrainedLeft]);
    });
    let (lines, last) = client.until(|line| line == "plain tiles right");
    assert!(last.is_some(), "{lines:#?}");
    client.say("on down resize plain w");
    client.say("on up resize plain e");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        enter(desk, 0, 1);
        desk.point(1, button(21, ButtonState::Pressed));
        desk.point(1, button(22, ButtonState::Released));
    });
    assert_eq!(asked(&compositor, 1, "resize"), "resize 0 21 Right");
    let trace = compositor.with(|desk| desk.surfaces[1].trace.clone());
    assert!(!trace.contains(&String::from("resize 0 21 Left")));
    assert!(client.finish());
    Ok(())
}

fn a_window_that_nobody_sees_draws_nothing() -> Result<(), String> {
    a_window_that_nobody_sees_draws_nothing_as(false)?;
    a_window_that_nobody_sees_draws_nothing_as(true)
}

fn a_window_that_nobody_sees_draws_nothing_as(first: bool) -> Result<(), String> {
    let compositor = Scripted::start("suspended", offer(&[PLAIN]));
    compositor.with(|desk| desk.starts.1 = vec![State::Suspended]);
    let (mut client, at) = with_plain(&compositor, false, first);
    shown(&compositor, at);
    let presents = move |desk: &mut Desk| desk.surfaces[at].presents.len();
    settle(&compositor, &mut client);
    let before = compositor.with(presents);
    client.say("paint plain");
    settle(&compositor, &mut client);
    let after = compositor.with(presents);
    assert_eq!(
        after, before,
        "it shows a frame already, and nobody sees another"
    );
    compositor.with(move |desk| desk.tell(at, (0, 0), &[]));
    compositor.wait("the frame is lost", move |desk| {
        (desk.surfaces[at].presents.len() > before).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_window_that_nobody_sees_keeps_its_picture_until_the_newest_size() -> Result<(), String> {
    a_window_that_nobody_sees_keeps_its_picture_until_the_newest_size_as(false)?;
    a_window_that_nobody_sees_keeps_its_picture_until_the_newest_size_as(true)
}

fn a_window_that_nobody_sees_keeps_its_picture_until_the_newest_size_as(
    first: bool,
) -> Result<(), String> {
    let compositor = Scripted::start("unseen", offer(&[PLAIN]));
    compositor.with(|desk| desk.starts.1 = vec![State::Suspended]);
    let (mut client, at) = with_plain(&compositor, false, first);
    shown(&compositor, at);
    settle(&compositor, &mut client);
    compositor.with(move |desk| desk.surfaces[at].trace.clear());
    let unseen = [State::Maximized, State::Suspended];
    for size in [(400, 300), (500, 400), (500, 400)] {
        compositor.with(move |desk| desk.tell(at, size, &unseen));
        settle(&compositor, &mut client);
    }
    compositor.with(move |desk| {
        let commits = |one: &String| one == "commit" || one.starts_with("attach");
        let trace = &desk.surfaces[at].trace;
        assert!(!trace.iter().any(commits), "{trace:#?}");
        desk.tell(at, (500, 400), &[State::Maximized]);
    });
    wait_for_size(&compositor, at, (500, 400));
    settle(&compositor, &mut client);
    compositor.with(move |desk| {
        let mut trace = desk.surfaces[at].trace.clone();
        let last = trace.iter().rposition(|one| one == "ack_configure");
        let after = trace.split_off(last.expect("it answers"));
        let pictures = after.iter().filter(|one| one.starts_with("attach"));
        assert_eq!(pictures.collect::<Vec<_>>(), ["attach 500 400"]);
        assert!(!trace.iter().any(|one| one.starts_with("attach")));
    });
    assert!(client.finish());
    Ok(())
}

fn a_window_that_covers_a_monitor_goes_to_another_one() -> Result<(), String> {
    let compositor = Scripted::start("goes", offer(&[PLAIN, WIDE]));
    compositor.with(|desk| desk.starts.1 = vec![State::Fullscreen]);
    let mut client = start(&compositor);
    client.say("open covers");
    shown(&compositor, 1);
    client.say("take covers PLAIN-1");
    compositor.wait("it stays", |desk| {
        let mut trace = desk.surfaces[1].trace.iter();
        trace
            .any(|one| one == "set_fullscreen PLAIN-1")
            .then_some(())
    });
    assert!(client.finish());
    Ok(())
}

/// Returns the blue, green and red of the first pixel of the window numbered `at`.
pub(crate) fn corner(compositor: &Scripted, at: usize) -> [u8; 3] {
    shown(compositor, at);
    compositor.with(move |desk| {
        let picture = desk.surfaces[at].picture.as_ref();
        let pixels = &picture.expect("it shows a frame").pixels;
        [pixels[0], pixels[1], pixels[2]]
    })
}

fn the_app_draws_the_frame_that_nobody_else_does() -> Result<(), String> {
    const BLUE: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    for (decorations, client, wanted) in [
        (false, "opens-framed", GREEN),
        (true, "opens-framed", BLUE),
        (false, "opens", BLUE),
    ] {
        let offer = Offer {
            decorations,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start("framed", offer);
        let mut client = start_with(&compositor, client, |_| {});
        assert_eq!(corner(&compositor, 0), BLUE, "a strip has no frame");
        client.say("open plain");
        assert_eq!(corner(&compositor, 1), wanted);
        wait_for_size(&compositor, 1, (300, 200));
        client.say("open bare");
        assert_eq!(corner(&compositor, 2), BLUE, "it wants none");
        client.say("open popup plain");
        assert_eq!(corner(&compositor, 3), BLUE, "a popup has none");
        client.say("open dialog plain");
        assert_eq!(corner(&compositor, 4), wanted, "a dialog is a window");
        assert!(client.finish());
    }
    Ok(())
}

fn the_frame_changes_hands_when_the_compositor_says_so() -> Result<(), String> {
    const BLUE: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    for first in [false, true] {
        let compositor = Scripted::start("leaves", offer(&[PLAIN]));
        compositor.with(|desk| desk.leaves_frames = true);
        let (mut client, at) = with_plain(&compositor, true, first);
        assert_eq!(corner(&compositor, at), GREEN);
        settle(&compositor, &mut client);
        let drawn = |desk: &mut Desk, at: usize| {
            let trace = desk.surfaces[at].trace.iter();
            trace.filter(|one| one.starts_with("attach")).count()
        };
        let pictures = compositor.with(move |desk| drawn(desk, at));
        assert_eq!(pictures, 1, "the first picture has the frame");

        for (is_left, wanted) in [(false, BLUE), (true, GREEN), (false, BLUE)] {
            compositor.with(move |desk| {
                desk.surfaces[at].trace.clear();
                desk.leave_frame(at, is_left);
            });
            compositor.wait("another frame", move |desk| {
                let picture = desk.surfaces[at].picture.as_ref()?;
                (picture.pixels[..3] == wanted).then_some(())
            });
            settle(&compositor, &mut client);
            let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
            let steps = trace.iter().map(String::as_str);
            let answer = steps.skip_while(|one| *one != "ack_configure").take(4);
            let whole = ["ack_configure", "frame", "attach 300 200", "commit"];
            assert!(answer.eq(whole), "the new picture is the answer: {trace:?}");
        }
        assert!(client.finish());
    }

    let compositor = Scripted::start("leaves-bare", offer(&[PLAIN]));
    compositor.with(|desk| desk.leaves_frames = true);
    let client = start_first(&compositor, "first-bare-framed");
    assert_eq!(corner(&compositor, 0), BLUE, "it wants none");
    assert!(client.finish());
    Ok(())
}

fn an_app_without_a_frame_answers_who_draws_it_at_once() -> Result<(), String> {
    for first in [false, true] {
        let compositor = Scripted::start("no-frame", offer(&[PLAIN]));
        let (mut client, at) = with_plain(&compositor, false, first);
        shown(&compositor, at);
        settle(&compositor, &mut client);
        for is_left in [true, false] {
            compositor.with(move |desk| {
                desk.surfaces[at].trace.clear();
                desk.leave_frame(at, is_left);
            });
            settle(&compositor, &mut client);
            let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
            let at_once = trace
                .windows(2)
                .any(|two| two == ["ack_configure", "commit"]);
            if !at_once {
                return Err(format!("first {first}, left {is_left}: {trace:?}"));
            }
        }
        assert!(client.finish());
    }
    Ok(())
}

/// Waits until the window numbered `at` shows a picture of `size`, which has the bar
/// of [`frame`] above the content if it is `framed`.
fn stands(compositor: &Scripted, at: usize, size: (i32, i32), framed: bool) {
    const BLUE: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    let wanted = if framed {
        [GREEN, GREEN, BLUE, BLUE]
    } else {
        [BLUE; 4]
    };
    compositor.wait(&format!("never {size:?}, framed {framed}"), move |desk| {
        let picture = desk.surfaces.get(at)?.picture.as_ref()?;
        let pixels = picture.pixels.as_chunks::<4>().0;
        let row = |y: i32| pixels.get((y * picture.size.0) as usize).copied();
        let rows = [row(0), row(19), row(20), pixels.last().copied()];
        (picture.size == size && rows == wanted.map(Some)).then_some(())
    });
}

fn a_framed_window_comes_back_with_its_frame_and_its_size() -> Result<(), String> {
    for (decorations, first) in [(false, false), (false, true), (true, false), (true, true)] {
        let offer = Offer {
            decorations,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start("hides-bar", offer);
        compositor.with(|desk| desk.leaves_frames = true);
        let (mut client, at) = with_plain(&compositor, true, first);
        stands(&compositor, at, (300, 200), true);
        compositor.with(move |desk| desk.tell(at, (320, 240), &[]));
        stands(&compositor, at, (320, 240), true);
        client.say("hide plain");
        gone(&compositor, at);
        client.say("show plain");
        stands(&compositor, at + 1, (320, 240), true);

        compositor.with(move |desk| desk.tell(at + 1, (800, 600), &[State::Maximized]));
        stands(&compositor, at + 1, (800, 600), true);
        client.say("hide plain");
        gone(&compositor, at + 1);
        compositor.with(|desk| desk.starts = ((800, 600), vec![State::Maximized]));
        client.say("show plain");
        stands(&compositor, at + 2, (800, 600), true);
        compositor.with(move |desk| desk.tell(at + 2, (0, 0), &[]));
        stands(&compositor, at + 2, (320, 240), true);

        client.say("hide plain");
        gone(&compositor, at + 2);
        compositor.with(|desk| {
            desk.starts = ((0, 0), Vec::new());
            desk.leaves_frames = false;
        });
        client.say("show plain");
        stands(&compositor, at + 3, (320, 240), !decorations);
        assert!(client.finish());
    }

    let bare = Offer {
        decorations: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("late-bar", bare);
    let mut client = start_first(&compositor, "first-hidden-framed");
    settle(&compositor, &mut client);
    client.say("show plain");
    stands(&compositor, 0, (300, 200), true);
    assert!(client.finish());
    Ok(())
}

fn a_resize_gives_the_pixels_of_a_window_that_starts_so() -> Result<(), String> {
    let bare = |screen: Screen| Offer {
        decorations: false,
        ..offer(&[screen])
    };
    for (scale, first) in [120, 150, 240]
        .map(|scale| [(scale, false), (scale, true)])
        .concat()
    {
        let compositor = Scripted::start("resized", bare(PLAIN));
        let (mut client, at) = with_plain(&compositor, true, first);
        shown(&compositor, at);
        compositor.with(move |desk| desk.rescale(at, scale));
        for size in [(320, 240), (201, 111), (500, 403), (320, 240)] {
            let whole = |length: i32| (length * scale as i32 + 60) / 120;
            let pixels = (whole(size.0), whole(size.1));
            compositor.with(move |desk| desk.tell(at, size, &[]));
            wait_for_size(&compositor, at, pixels);
            settle(&compositor, &mut client);
            let changed = compositor.with(move |desk| desk.surfaces[at].picture.clone());

            let screen = Screen {
                mode: (whole(800), whole(600)),
                ..PLAIN
            };
            let fresh = Scripted::start("fresh", bare(screen));
            fresh.with(move |desk| desk.starts.0 = size);
            let (mut other, _) = with_plain(&fresh, true, first);
            wait_for_size(&fresh, at, pixels);
            settle(&fresh, &mut other);
            let anew = fresh.with(move |desk| desk.surfaces[at].picture.clone());
            assert!(changed == anew, "another picture of {size:?} at {scale}");
            assert!(other.finish());
        }
        assert!(client.finish());
    }
    Ok(())
}

/// Returns the lines about the focus and the keys up to and with `last`.
pub(crate) fn typed(client: &Client, last: &str) -> Vec<String> {
    let (mut lines, found) = client.until(|line| line == last);
    lines.push(found.unwrap_or_else(|| panic!("no {last} in {lines:#?}")));
    lines.retain(|line| line.contains(" focused ") || line.contains(" key "));
    lines
}

fn the_keyboard_goes_to_a_window_and_back() -> Result<(), String> {
    let compositor = Scripted::start("focus", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor);
    compositor.with(|desk| desk.type_at(0, keys::enter(&[])));
    typed(&client, "strip focused true");
    client.say("open plain");
    shown(&compositor, 1);
    said(&compositor, &mut client);
    let tap = |at: usize| {
        compositor.with(move |desk| {
            desk.type_at(at, down(A));
            desk.type_at(at, up(A));
        });
    };
    compositor.with(|desk| {
        desk.type_at(0, keys::leave);
        desk.type_at(1, keys::enter(&[]));
    });
    let lines = typed(&client, "plain focused true");
    assert_eq!(lines, ["strip focused false", "plain focused true"]);
    tap(1);
    assert_eq!(typed(&client, "plain key 'a'"), ["plain key 'a'"]);
    compositor.with(|desk| desk.ask_to_close(1));
    compositor.wait("the window stays", |desk| {
        (!desk.surfaces[1].alive).then_some(())
    });
    said(&compositor, &mut client);
    compositor.with(|desk| desk.type_at(0, keys::enter(&[])));
    let lines = typed(&client, "strip focused true");
    assert_eq!(lines, ["strip focused true"]);
    tap(0);
    assert_eq!(typed(&client, "strip key 'a'"), ["strip key 'a'"]);
    assert!(client.finish());
    Ok(())
}

fn a_panel_opens_a_window_and_types_into_it() -> Result<(), String> {
    let needs = [("zwlr_layer_shell_v1", 4), ("xdg_wm_base", 2)];
    let session = Wayland::start("settings", &needs)?;
    let mut client = Client::start(session.client(&this("opens")));
    let tap = || {
        session.key(A, true);
        session.key(A, false);
    };
    client.say("ask strip");
    typed(&client, "strip focused false");
    client.say("hello");
    let (before, last) = client.until(|line| line == "hello");
    assert!(last.is_some(), "{before:#?}");
    session.click(20, 12);
    typed(&client, "strip focused true");
    tap();
    typed(&client, "strip key 'a'");
    client.say("open plain");
    let lines = typed(&client, "strip focused false");
    assert!(!lines.iter().any(|line| line.contains(" key ")));
    typed(&client, "plain focused true");
    tap();
    typed(&client, "plain key 'a'");
    client.say("close plain");
    let (before, closed) = client.until(|line| line == "plain Closed");
    assert!(closed.is_some(), "{before:#?}");
    session.click(20, 12);
    typed(&client, "strip focused true");
    tap();
    assert_eq!(typed(&client, "strip key 'a'"), ["strip key 'a'"]);
    assert!(client.finish());
    Ok(())
}

/// The seat and the serial of a press, and the number of the surface it was on.
type Named = (Option<(usize, u32)>, Option<usize>);

/// Returns what each token names that `compositor` was asked for.
fn tokens(compositor: &Scripted) -> Vec<Named> {
    compositor.with(|desk| {
        let tokens = desk.tokens.iter().map(|one| (one.press, one.surface));
        tokens.collect()
    })
}

/// Returns the tokens with which a surface of `compositor` asked for the front.
pub(crate) fn fronts(compositor: &Scripted) -> Vec<(String, Option<usize>)> {
    compositor.with(|desk| desk.fronts.clone())
}

/// Waits until `count` surfaces of `compositor` asked for the front. A token goes to
/// the client and back first.
fn wait_for_fronts(compositor: &Scripted, count: usize) {
    compositor.wait(&format!("never {count} fronts"), move |desk| {
        (desk.fronts.len() == count).then_some(())
    });
}

fn a_window_asks_for_the_front_with_its_own_press() -> Result<(), String> {
    let compositor = Scripted::start("fronts", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("on up focus plain");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        enter(desk, 0, 0);
        desk.point_with(0, 0, button(21, ButtonState::Pressed));
        desk.point_with(0, 0, button(22, ButtonState::Released));
    });
    settle(&compositor, &mut client);
    let front = |number: usize| (format!("token {number}"), Some(1));
    let press = (Some((0, 21)), Some(0));
    assert_eq!(tokens(&compositor), [press]);
    wait_for_fronts(&compositor, 1);
    assert_eq!(fronts(&compositor), [front(0)]);
    client.say("later focus plain");
    let (before, later) = client.until(|line| line == "later");
    assert!(later.is_some(), "{before:#?}");
    settle(&compositor, &mut client);
    let each = [press, (None, None)];
    assert_eq!(tokens(&compositor), each, "a timer has no press");
    wait_for_fronts(&compositor, 2);
    assert_eq!(fronts(&compositor), [front(0), front(1)]);
    let waits = compositor.with(|desk| desk.tokens.iter().any(Token::is_awaited));
    assert!(!waits, "a used token is let go of");
    assert!(client.finish());
    Ok(())
}

fn a_window_that_wants_attention_names_no_press() -> Result<(), String> {
    let compositor = Scripted::start("attention", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("on up point plain");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        enter(desk, 0, 0);
        desk.point_with(0, 0, button(21, ButtonState::Pressed));
        desk.point_with(0, 0, button(22, ButtonState::Released));
    });
    settle(&compositor, &mut client);
    assert_eq!(tokens(&compositor), [(None, None)]);
    wait_for_fronts(&compositor, 1);
    assert_eq!(fronts(&compositor), [(String::from("token 0"), Some(1))]);
    assert!(client.finish());
    Ok(())
}

fn a_window_that_closed_asks_for_no_front() -> Result<(), String> {
    let compositor = Scripted::start("no-front", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_tokens = true);
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("focus plain");
    settle(&compositor, &mut client);
    assert_eq!(tokens(&compositor), [(None, None)]);
    client.say("close plain");
    let (before, closed) = client.until(|line| line == "plain Closed");
    assert!(closed.is_some(), "{before:#?}");
    compositor.with(|desk| desk.hand_out(0));
    settle(&compositor, &mut client);
    assert_eq!(fronts(&compositor), []);
    assert!(client.finish());
    Ok(())
}

fn the_first_ordinary_window_uses_the_token_of_the_start() -> Result<(), String> {
    let compositor = Scripted::start("start-token", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "opens", |command| {
        command.env("XDG_ACTIVATION_TOKEN", "of the start");
    });
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    assert_eq!(fronts(&compositor), [], "the strip has no use for it");
    for (at, name) in [(1, "plain"), (2, "bare")] {
        client.say(&format!("open {name}"));
        shown(&compositor, at);
        settle(&compositor, &mut client);
        let start = (String::from("of the start"), Some(1));
        assert_eq!(fronts(&compositor), [start], "after {name}");
    }
    assert_eq!(tokens(&compositor), []);
    assert!(client.finish());
    Ok(())
}

fn without_tokens_nothing_asks_for_the_front() -> Result<(), String> {
    let none = Offer {
        tokens: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("no-tokens", none);
    let mut client = start_with(&compositor, "opens", |command| {
        command.env("XDG_ACTIVATION_TOKEN", "of the start");
    });
    shown(&compositor, 0);
    client.say("open plain");
    shown(&compositor, 1);
    client.say("focus plain");
    settle(&compositor, &mut client);
    assert_eq!(fronts(&compositor), []);
    assert!(client.finish());
    Ok(())
}

fn a_click_brings_a_covered_window_to_the_front() -> Result<(), String> {
    let needs = [("zwlr_layer_shell_v1", 4), ("xdg_activation_v1", 1)];
    let session = Wayland::start("covered", &needs)?;
    let mut client = Client::start(session.client(&this("opens")));
    client.say("open plain");
    typed(&client, "plain focused true");
    client.say("paint plain");
    let red = |pixel| pixel == [0, 0, 255];
    let is_seen = |pictures: &[Picture]| pictures.iter().any(|one| one.bounds(red).is_some());
    let becomes = |seen: bool| {
        let found = wait_for(|| (is_seen(&session.pictures()) == seen).then_some(()));
        assert!(found.is_some(), "the window is seen: {}", !seen);
    };
    becomes(true);
    let mut other = Client::start(session.client(&this("opens")));
    other.say("open maximized");
    typed(&other, "maximized focused true");
    typed(&client, "plain focused false");
    becomes(false);

    client.say("later focus plain");
    let (before, later) = client.until(|line| line == "later");
    assert!(later.is_some(), "{before:#?}");
    assert!(
        !is_seen(&still(&session)),
        "a timer brought it to the front"
    );

    client.say("on up focus plain");
    client.say("hello");
    let (lines, last) = client.until(|line| line == "hello");
    assert!(last.is_some(), "{lines:#?}");
    assert!(!lines.iter().any(|line| line == "plain focused true"));
    session.click(20, 12);
    typed(&client, "plain focused true");
    becomes(true);
    assert!(other.finish());
    assert!(client.finish());
    Ok(())
}

fn a_started_program_opens_over_the_window_of_another_app() -> Result<(), String> {
    let needs = [("zwlr_layer_shell_v1", 4), ("xdg_activation_v1", 1)];
    let session = Wayland::start("over", &needs)?;
    let mut launcher = Client::start(session.client(&this("launcher")));
    launcher.say("on up asks");
    let shows = wait_for(|| {
        let pictures = session.pictures();
        let there = |one: &Picture| one.pixels[(12 * one.size.0 + 20) as usize] == [255; 3];
        pictures.iter().all(there).then_some(())
    });
    assert!(shows.is_some(), "no launcher shows");
    let mut other = Client::start(session.client(&this("opens")));
    other.say("open maximized");
    typed(&other, "maximized focused true");
    session.click(20, 12);
    let answered = |line: &str| {
        let token = line.strip_prefix("up: Ok(\"")?;
        token.strip_suffix("\")").map(String::from)
    };
    let (before, line) = launcher.until(|line| answered(line).is_some());
    let token = line.as_deref().and_then(answered);
    let token = token.unwrap_or_else(|| panic!("no token after {before:#?}"));

    let mut started = session.client(&this("opens"));
    started.env("XDG_ACTIVATION_TOKEN", token);
    let mut started = Client::start(started);
    started.say("open plain");
    typed(&started, "plain focused true");
    typed(&other, "maximized focused false");
    started.say("paint plain");
    let red = |pixel| pixel == [0, 0, 255];
    let seen = wait_for(|| {
        let pictures = session.pictures();
        let found = pictures.iter().any(|one| one.bounds(red).is_some());
        found.then_some(())
    });
    assert!(seen.is_some(), "the other window covers it");
    assert!(started.finish());
    assert!(other.finish());
    assert!(launcher.finish());
    Ok(())
}

fn a_window_is_the_same_maximized_later_or_at_once() -> Result<(), String> {
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_output_manager_v1", 1),
        ("zwlr_screencopy_manager_v1", 1),
    ];
    let session = Wayland::start("maximizes", &needs)?;
    for (scale, first) in [1.0, 1.25, 2.0]
        .map(|scale| [(scale, false), (scale, true)])
        .concat()
    {
        session.arrange((1280, 720), scale);
        let show = |name: &str| {
            let program = match (first, name) {
                (false, _) => "opens",
                (true, "plain") => "first",
                (true, _) => "first-maximized",
            };
            let command = session.client(&this(program));
            let mut client = Client::start(command);
            if !first {
                client.say(&format!("open {name}"));
            }
            if name == "plain" {
                let (before, there) = client.until(|line| line.starts_with("plain on "));
                assert!(there.is_some(), "{before:#?}");
                client.say("maximize plain");
            }
            let how = format!("{name} is maximized");
            let (before, last) = client.until(|line| line == how);
            assert!(last.is_some(), "{before:#?}");
            let picture = still(&session);
            assert!(client.finish());
            let empty = wait_for(|| {
                let blue = |pixel| pixel == [255, 0, 0];
                let mut each = session.pictures().into_iter();
                each.all(|one| one.bounds(blue).is_none()).then_some(())
            });
            assert!(empty.is_some(), "the window stays at {scale}");
            picture
        };
        let (later, at_once) = (show("plain"), show("maximized"));
        assert!(
            later == at_once,
            "another picture at {scale}, first: {first}"
        );
    }
    Ok(())
}

/// Returns what the monitors show once it stays the same for a while.
pub(crate) fn still(session: &Wayland) -> Vec<Picture> {
    let mut last = Vec::new();
    let mut same = 0;
    let found = wait_for(|| {
        let now = session.pictures();
        same = if now == last { same + 1 } else { 0 };
        last = now;
        (same == 5).then_some(())
    });
    assert!(found.is_some(), "the monitors never rest");
    last
}

fn no_window_opens_where_the_compositor_has_none() -> Result<(), String> {
    let compositor = Scripted::start(
        "no-windows",
        Offer {
            popups: 0,
            ..offer(&[PLAIN])
        },
    );
    let mut client = start(&compositor);
    client.say("open plain");
    let (lines, last) = client.until(|line| line == "plain Failed(Unsupported(Toplevel))");
    assert!(last.is_some(), "{lines:#?}");
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

thread_local! {
    /// The scope of each window that was built, by its name.
    static SCOPES: RefCell<HashMap<String, Owner>> = RefCell::default();
    /// The color of each window, by its name.
    static COLORS: RefCell<HashMap<String, RwSignal<Color>>> = RefCell::default();
    /// How wide the box in the corner of each window is.
    static DOTS: RefCell<HashMap<String, RwSignal<f32>>> = RefCell::default();
    /// The cursor over each window.
    static CURSORS: RefCell<HashMap<String, RwSignal<Option<Cursor>>>> = RefCell::default();
    /// Events, and what to do when each of them happens.
    static ARMED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    /// The windows that opened, by their names.
    static WINDOWS: RefCell<HashMap<String, WindowHandle>> = RefCell::default();
    /// The name of the first window.
    static ROOT: Cell<&'static str> = const { Cell::new("strip") };
}

/// Runs `act` in the window `name`.
fn within<T>(name: &str, act: impl FnOnce() -> T) -> T {
    let scope = SCOPES.with_borrow(|all| all[name].clone());
    scope.with(act)
}

/// Returns an icon of four pixels in a row, with two rows of each color.
fn stripes(up: &str, down: &str) -> Image {
    let color = |name: &str| match name {
        "red" => [255, 0, 0, 255],
        _ => [0, 0, 255, 255],
    };
    let rows = [up, up, down, down].map(|name| color(name).repeat(4));
    Image::from_premultiplied_rgba(4, 4, rows.concat()).expect("the pixels fit")
}

/// Returns the attributes of the window `name`.
fn attributes(name: &str) -> WindowAttributes {
    let plain = WindowAttributes::new()
        .title("Settings")
        .app_id("org.example.shell")
        .size(Size::new(300.0, 200.0));
    let (least, most) = (Size::new(200.0, 100.0), Size::new(600.0, 500.0));
    match name {
        "strip" => strip(),
        "bare" => plain.decorations(false),
        "icon" => plain.icon(stripes("red", "red")),
        "fixed" => plain.resizable(false),
        "fits" => plain.fit_content(FitContent::Always),
        "wrong" => plain.min_size(Size::new(400.0, 100.0)).max_size(least),
        "maximized" => plain.maximized(true),
        "covers" => plain.fullscreen(true).output(monitor("WIDE-1")),
        "elsewhere" => plain.output(monitor("WIDE-1")),
        "shelf" => strip().output(monitor("WIDE-1")),
        "dialog" | "other" => {
            plain.role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: false }))
        }
        "popup" => plain.role(SurfaceRole::Popup(PopupPlace::new(Rect::from_origin_size(
            Point { x: 10.0, y: 10.0 },
            Size::new(20.0, 20.0),
        )))),
        _ => plain.min_size(least).max_size(most),
    }
}

/// The content of the window `name`, which tells how the window stands and what is
/// typed into it.
fn content(name: String) -> impl IntoElement {
    let scope = Owner::current().expect("a build has a scope");
    SCOPES.with_borrow_mut(|all| all.insert(name.clone(), scope));
    let (stands, types, touched) = (name.clone(), name.clone(), name.clone());
    match &*name {
        "hides-maximizes" => {
            window::set_visible(false);
            window::toggle_maximize();
        }
        "maximizes-hides" => {
            window::toggle_maximize();
            window::set_visible(false);
        }
        _ => {}
    }
    if name == "fixed" || name == "maximized" {
        let (size, scale) = (window::size(), window::scale());
        let (width, height) = (size.width, size.height);
        let (maximized, resizable) = (window::maximized(), window::resizable());
        println!(
            "{name} builds {width}x{height} at {scale}, maximized {maximized}, resizable {resizable}"
        );
    }
    let on = name;
    RenderEffect::new(move || {
        if let Some(output) = window::output() {
            println!("{on} on {}", output.name.unwrap_or_default());
        }
    });
    RenderEffect::new(move || {
        let how = match (window::maximized(), window::fullscreen()) {
            (false, false) => "itself",
            (true, _) => "maximized",
            (false, true) => "fullscreen",
        };
        println!("{stands} is {how}");
    });
    let holds = types.clone();
    RenderEffect::new(move || println!("{holds} focused {}", window::focused()));
    let bound = types.clone();
    RenderEffect::new(move || println!("{bound} resizable {}", window::resizable()));
    let (can, touches) = (types.clone(), types.clone());
    RenderEffect::new(move || println!("{can} can {}", commands()));
    RenderEffect::new(move || {
        let edges = tiles();
        if !edges.is_empty() {
            println!("{touches} tiles {edges}");
        }
    });
    let color = RwSignal::new(Color::rgb(0, 0, 255));
    COLORS.with_borrow_mut(|all| all.insert(types.clone(), color.clone()));
    let dot = RwSignal::new(if types == "fits" { 230.0 } else { 0.0 });
    DOTS.with_borrow_mut(|all| all.insert(types.clone(), dot.clone()));
    let cursor = RwSignal::new(None);
    CURSORS.with_borrow_mut(|all| all.insert(types.clone(), cursor.clone()));
    let (clicks, rested) = (types.clone(), types.clone());
    let drags = Rc::new(Cell::new(false));
    let (pressed, released) = (Rc::clone(&drags), Rc::clone(&drags));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(move || color.get().into())
        .cursor(move || cursor.get())
        .child(
            panel()
                .width(move || px(dot.get()))
                .height(px(15.0))
                .background(Color::rgb(0, 255, 0)),
        )
        .on_pointer_down(move |at| {
            println!("{touched} down {} {}", at.x, at.y);
            pressed.set(true);
            happens("down");
        })
        .on_pointer_move(move |_| {
            if drags.get() {
                happens("drag");
            }
        })
        .on_pointer_up(move |_| {
            released.set(false);
            happens("up");
        })
        .on_press(move || println!("{clicks} clicked"))
        .on_long_press(move |_| {
            println!("{rested} long");
            happens("long");
        })
        .role(Role::Button)
        .accessible_label("Pad")
        .focusable()
        .autofocus()
        .on_key(move |event| {
            if let (Key::Character(key), true) = (&event.key, event.pressed) {
                println!("{types} key '{key}'");
            }
            Handled::No
        })
}

/// Does what waits for `event`, once.
fn happens(event: &str) {
    let armed = ARMED.with_borrow_mut(|armed| {
        let at = armed.iter().position(|(on, _)| on == event)?;
        Some(armed.remove(at).1)
    });
    if let Some(line) = armed {
        follow(&line);
    }
}

/// Returns the names of what the window can do on its own.
fn commands() -> String {
    let mut each = vec![
        Capability::Maximize,
        Capability::Minimize,
        Capability::Fullscreen,
        Capability::WindowMenu,
    ];
    each.retain(|one| window::supports(*one));
    let names: Vec<_> = each.iter().map(|one| format!("{one:?}")).collect();
    if names.is_empty() {
        return String::from("nothing");
    }
    names.join(" ")
}

/// Returns the edges of the window that touch something.
fn tiles() -> String {
    let edges = window::tiled();
    let each = [
        (edges.top, "top"),
        (edges.right, "right"),
        (edges.bottom, "bottom"),
        (edges.left, "left"),
    ];
    let names: Vec<_> = each.iter().filter(|one| one.0).map(|one| one.1).collect();
    names.join(" ")
}

/// Opens the window `name` from the code of the window `from`.
fn open(name: &str, from: &str) {
    let own = name.to_owned();
    let build = own.clone();
    let handle = within(from, || {
        window::open(attributes(name), move || content(build))
    });
    WINDOWS.with_borrow_mut(|all| all.insert(own.clone(), handle.clone()));
    within(ROOT.get(), || {
        RenderEffect::new(move || {
            let state = handle.state();
            if state.is_over() {
                println!("{own} {state:?}");
            }
        });
    });
}

/// Reads a size.
fn size(width: &str, height: &str) -> Size {
    let length = |text: &str| text.parse().expect("a length");
    Size::new(length(width), length(height))
}

/// Does what `line` says, and returns whether it is known.
fn follow(line: &str) -> bool {
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["open", name] => open(name, ROOT.get()),
        ["open", name, from] => open(name, from),
        ["lent", name] => within(name, || {
            let lent = with_window_handles(|handles| handles.window_handle().map(|_| ()));
            println!("{name} lent {lent:?}");
        }),
        ["portal", name] => within(name, || {
            println!("{name} portal {}", portal_parent().unwrap_or_default());
        }),
        ["title", name, title] => within(name, || window::set_title(title)),
        ["take", name, output] => within(name, || window::set_output(monitor(output))),
        ["close", name] => within(name, window::close),
        ["ask", name] => within(name, || {
            window::update_layer(|layer| layer.keyboard(KeyboardInteractivity::OnDemand));
        }),
        ["move", name] => within(name, window::start_move),
        ["resize", name, edge] => {
            let edge = match edge {
                "n" => ResizeEdge::North,
                "e" => ResizeEdge::East,
                "w" => ResizeEdge::West,
                _ => ResizeEdge::SouthEast,
            };
            within(name, || window::start_resize(edge));
        }
        ["menu", name] => within(name, window::show_menu),
        ["maximize", name] => within(name, window::toggle_maximize),
        ["point", name] => within(name, window::request_attention),
        ["focus", name] => WINDOWS.with_borrow(|all| all[name].focus()),
        ["later", ..] => {
            let then = line["later ".len()..].to_owned();
            within(ROOT.get(), || {
                after(Duration::from_millis(1), move || {
                    println!("later");
                    follow(&then);
                });
            });
        }
        ["minimize", name] => within(name, window::minimize),
        ["icon", name, "none"] => within(name, || window::set_icon(None)),
        ["icon", name, up, down] => {
            let icon = stripes(up, down);
            within(name, || window::set_icon(Some(icon)));
        }
        ["clicks", name, "all"] => within(name, || window::set_input_region(None)),
        ["clicks", name, ref parts @ ..] => {
            let parts = parts.iter().map(|part| {
                let mut edges = part.split(',').map(|edge| edge.parse().expect("an edge"));
                let mut edge = || edges.next().expect("four edges");
                Rect::new(edge(), edge(), edge(), edge())
            });
            let parts = parts.collect();
            within(name, || window::set_input_region(Some(parts)));
        }
        ["hide", name] => within(name, || window::set_visible(false)),
        ["hide", name, "cover"] => within(name, || {
            window::set_visible(false);
            window::set_fullscreen(true);
        }),
        ["cover", name, "hide"] => within(name, || {
            window::set_fullscreen(true);
            window::set_visible(false);
        }),
        ["hide", name, "maximize"] => within(name, || {
            window::set_visible(false);
            window::toggle_maximize();
        }),
        ["maximize", name, "hide"] => within(name, || {
            window::toggle_maximize();
            window::set_visible(false);
        }),
        ["show", name] => within(name, || window::set_visible(true)),
        ["show", name, "maximize"] => within(name, || {
            window::set_visible(true);
            window::toggle_maximize();
        }),
        ["cover", name, covers] => within(name, || window::set_fullscreen(covers == "true")),
        ["scale", name] => {
            let name = name.to_owned();
            within(&name.clone(), || {
                RenderEffect::new(move || println!("{name} at {}", window::scale()));
            });
        }
        ["fixed", name, fixed] => within(name, || window::set_resizable(fixed != "true")),
        ["size", name, width, height] => {
            within(name, || window::set_size(size(width, height)));
        }
        ["least", name, width, height] => {
            within(name, || window::set_min_size(Some(size(width, height))));
        }
        ["most", name, "none"] => within(name, || window::set_max_size(None)),
        ["most", name, width, height] => {
            within(name, || window::set_max_size(Some(size(width, height))));
        }
        ["cursor", name, "hand"] => {
            CURSORS.with_borrow(|all| all[name].set(Some(Cursor::Pointer)));
        }
        ["paint", name] => COLORS.with_borrow(|all| all[name].set(Color::rgb(255, 0, 0))),
        ["dot", name, width] => {
            let width = width.parse().expect("a width");
            DOTS.with_borrow(|all| all[name].set(width));
        }
        ["dot", name] => DOTS.with_borrow(|all| all[name].set(25.0)),
        ["shade", name, green] => {
            let green = green.parse().expect("a shade");
            COLORS.with_borrow(|all| all[name].set(Color::rgb(0, green, 0)));
        }
        ["on", event, ..] => {
            let then = line.splitn(3, ' ').nth(2).expect("a deed");
            ARMED.with_borrow_mut(|armed| armed.push((event.to_owned(), then.to_owned())));
        }
        _ => return false,
    }
    true
}

/// Puts a green bar with a box at its end above `content`.
pub(crate) fn frame(content: AnyElement) -> AnyElement {
    let white = Color::rgb(255, 255, 255);
    let bar = panel()
        .row()
        .width(pct(100.0))
        .height(px(20.0))
        .shrink(0.0)
        .background(Color::rgb(0, 255, 0))
        .child(panel().grow(1.0))
        .child(panel().width(px(10.0)).height(px(10.0)).background(white));
    let whole = panel().column().width(pct(100.0)).height(pct(100.0));
    whole
        .child(bar)
        .child(panel().grow(1.0).width(pct(100.0)).child(content))
        .into_any()
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    ROOT.set(match name {
        "opens" | "opens-framed" | "opens-last" | "opens-usual" => "strip",
        "first"
        | "first-framed"
        | "first-usual"
        | "first-cast"
        | "first-hidden"
        | "first-hidden-framed"
        | "first-hidden-last"
        | "first-hides"
        | "first-hides-covers"
        | "first-covers-hides" => "plain",
        "first-bare-framed" => "bare",
        "first-fits" | "first-fits-framed" => "fits",
        "first-maximized" => "maximized",
        "first-fixed" | "first-hidden-fixed" => "fixed",
        "first-icon" | "first-icon-hidden" => "icon",
        _ => return None,
    });
    let client_frame: Option<ClientFrame> = match name {
        "opens-usual" | "first-usual" => Some(Rc::new(|content| {
            window_frame(content).floating().into_any()
        })),
        "first-cast" => Some(Rc::new(|content| {
            let cast = Shadow::new(Point { x: 0.0, y: 2.0 }, 6.0, Color::BLACK);
            let all = panel().width(pct(100.0)).height(pct(100.0)).child(content);
            all.shadows(Rc::<[Shadow]>::from([cast])).into_any()
        })),
        _ if name.ends_with("-framed") => Some(Rc::new(frame)),
        _ => None,
    };
    let starts_hidden = name.contains("hidden");
    let options = WindowOptions {
        window: attributes(ROOT.get()).visible(!starts_hidden),
        run_until: if name.ends_with("-last") {
            RunUntil::LastWindowCloses
        } else {
            RunUntil::FirstWindowCloses
        },
        client_frame,
        ..WindowOptions::default()
    };
    let tells = name == "first";
    let hides = name.starts_with("first-hides");
    let covers = name.contains("-covers");
    let covers_first = name.starts_with("first-covers");
    let build = move || {
        if starts_hidden {
            RenderEffect::new(|| println!("{} monitors", window::outputs().len()));
        }
        if covers_first {
            window::set_fullscreen(true);
        }
        if hides || covers_first {
            window::set_visible(false);
        }
        if covers && !covers_first {
            window::set_fullscreen(true);
        }
        if tells {
            tell_connection();
        } else if wayland::connection().is_some() {
            let popups = window::supports(Capability::Popup);
            assert_eq!(window::supports(Capability::Toplevel), popups);
        }
        content(String::from(ROOT.get()))
    };
    Some(exit(run_with(options, build, |_| listen_for(follow))))
}
