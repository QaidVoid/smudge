//! The surfaces of a desktop shell, on a compositor that a check scripts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use smudge_core::channel::channel;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{Handled, PointerButton};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Direction, Edges, pct, px};
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Cursor, ExclusiveZone, LayerAttributes, Output, OutputId, ShellLayer, WindowAttributes,
    WindowHandle,
};
use smudge_platform::wayland::{self, wayland_client};
use smudge_platform::{PlatformError, RendererChoice, RunUntil, WindowOptions, run_with};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_server::protocol::wl_pointer::{Axis, ButtonState, WlPointer};
use wayland_server::protocol::wl_seat::Capability as Devices;
use wayland_server::protocol::wl_shm::Format;
use wayland_server::protocol::wl_surface::WlSurface;

use crate::linux::{Check, busy_ticks, this};
use crate::scripted::{Desk, Offer, Screen, Scripted};
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};

/// A monitor of scale 1.5.
pub(crate) const WIDE: Screen = Screen {
    name: "WIDE-1",
    mode: (1920, 1080),
    logical: (1280, 720),
};

/// A small monitor of scale 1.
pub(crate) const PLAIN: Screen = Screen {
    name: "PLAIN-1",
    mode: (800, 600),
    logical: (800, 600),
};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_layer_surface_opens_in_the_order_the_protocol_asks_for",
        a_layer_surface_opens_in_the_order_the_protocol_asks_for,
    ),
    (
        "no_shell_runs_where_the_compositor_has_no_layers",
        no_shell_runs_where_the_compositor_has_no_layers,
    ),
    (
        "a_strip_sits_on_each_monitor_and_comes_back_with_a_new_one",
        a_strip_sits_on_each_monitor_and_comes_back_with_a_new_one,
    ),
    (
        "a_hidden_window_stays_hidden_whatever_changes",
        a_hidden_window_stays_hidden_whatever_changes,
    ),
    (
        "a_change_of_the_namespace_opens_the_surface_again",
        a_change_of_the_namespace_opens_the_surface_again,
    ),
    (
        "a_change_while_the_surface_opens_again_is_kept",
        a_change_while_the_surface_opens_again_is_kept,
    ),
    (
        "a_strip_follows_its_size_and_its_scale",
        a_strip_follows_its_size_and_its_scale,
    ),
    (
        "a_strip_answers_a_new_size_with_its_own_picture",
        a_strip_answers_a_new_size_with_its_own_picture,
    ),
    (
        "a_strip_is_sharp_where_only_whole_scales_are_known",
        a_strip_is_sharp_where_only_whole_scales_are_known,
    ),
    (
        "a_strip_moves_to_the_monitor_that_the_app_names",
        a_strip_moves_to_the_monitor_that_the_app_names,
    ),
    (
        "a_scale_waits_for_the_first_size",
        a_scale_waits_for_the_first_size,
    ),
    (
        "a_strip_opens_where_its_build_and_its_effects_put_it",
        a_strip_opens_where_its_build_and_its_effects_put_it,
    ),
    (
        "timers_go_on_while_a_strip_is_covered",
        timers_go_on_while_a_strip_is_covered,
    ),
    ("a_strip_stays_on_its_monitor", a_strip_stays_on_its_monitor),
    (
        "a_strip_reserves_what_the_compositor_gave_it",
        a_strip_reserves_what_the_compositor_gave_it,
    ),
    (
        "a_size_that_no_app_can_lay_out_shows_nothing",
        a_size_that_no_app_can_lay_out_shows_nothing,
    ),
    (
        "a_shell_says_why_it_cannot_run",
        a_shell_says_why_it_cannot_run,
    ),
    (
        "a_run_leaves_nothing_in_its_process",
        a_run_leaves_nothing_in_its_process,
    ),
    (
        "a_frame_names_what_changed_at_every_scale",
        a_frame_names_what_changed_at_every_scale,
    ),
    (
        "a_buffer_gets_all_that_changed_since_it_was_written",
        a_buffer_gets_all_that_changed_since_it_was_written,
    ),
    (
        "a_buffer_that_the_compositor_holds_is_never_written",
        a_buffer_that_the_compositor_holds_is_never_written,
    ),
    (
        "a_strip_shows_what_is_behind_it",
        a_strip_shows_what_is_behind_it,
    ),
    (
        "a_strip_that_the_compositor_closes_is_closed_for_the_app",
        a_strip_that_the_compositor_closes_is_closed_for_the_app,
    ),
    (
        "a_mouse_reaches_the_strip_it_is_over",
        a_mouse_reaches_the_strip_it_is_over,
    ),
    (
        "the_other_buttons_of_a_mouse_have_their_names",
        the_other_buttons_of_a_mouse_have_their_names,
    ),
    (
        "an_old_seat_has_the_same_mouse",
        an_old_seat_has_the_same_mouse,
    ),
    (
        "a_press_ends_when_the_mouse_is_taken_away",
        a_press_ends_when_the_mouse_is_taken_away,
    ),
    (
        "a_wheel_scrolls_by_notches_and_a_touchpad_by_pixels",
        a_wheel_scrolls_by_notches_and_a_touchpad_by_pixels,
    ),
    (
        "the_cursor_is_the_one_of_the_widget_below_it",
        the_cursor_is_the_one_of_the_widget_below_it,
    ),
    (
        "the_cursor_theme_helps_out_where_cursors_have_no_names",
        the_cursor_theme_helps_out_where_cursors_have_no_names,
    ),
    (
        "an_app_hears_its_own_protocols_until_its_scope_ends",
        an_app_hears_its_own_protocols_until_its_scope_ends,
    ),
    (
        "events_that_the_code_of_the_app_reads_are_not_lost",
        events_that_the_code_of_the_app_reads_are_not_lost,
    ),
    (
        "a_strip_without_news_does_not_wake",
        a_strip_without_news_does_not_wake,
    ),
    (
        "a_strip_that_closes_after_its_first_size_is_closed_for_the_app",
        a_strip_that_closes_after_its_first_size_is_closed_for_the_app,
    ),
    (
        "a_shell_ends_with_its_compositor",
        a_shell_ends_with_its_compositor,
    ),
    (
        "a_strip_is_drawn_for_the_size_and_the_scale_of_its_monitor",
        a_strip_is_drawn_for_the_size_and_the_scale_of_its_monitor,
    ),
    (
        "a_strip_docks_sleeps_and_takes_clicks",
        a_strip_docks_sleeps_and_takes_clicks,
    ),
];

/// Returns the offer of a compositor of today with `screens`.
pub(crate) fn offer(screens: &[Screen]) -> Offer {
    Offer {
        screens: screens.to_vec(),
        layers: true,
        popups: 6,
        decorations: true,
        icons: None,
        fractions: true,
        tokens: true,
        locks: true,
        shapes: true,
        gestures: true,
        text_inputs: false,
        data: 0,
        surfaces: 5,
        seat: 9,
        seats: 1,
    }
}

/// Starts the client `name` on `compositor`.
fn start(compositor: &Scripted, name: &str) -> Client {
    Client::start(compositor.client(&this(name)))
}

/// Does what [`start`] does, with a command that `prepare` changes.
pub(crate) fn start_with(
    compositor: &Scripted,
    name: &str,
    prepare: impl FnOnce(&mut Command),
) -> Client {
    let mut command = compositor.client(&this(name));
    prepare(&mut command);
    Client::start(command)
}

/// Waits until `client` has handled what `compositor` and the check said, and
/// `compositor` what `client` answered.
pub(crate) fn settle(compositor: &Scripted, client: &mut Client) {
    said(compositor, client);
}

/// Returns what `client` says until it [settles](settle).
pub(crate) fn said(compositor: &Scripted, client: &mut Client) -> Vec<String> {
    let tasks = format!("/proc/{}/task", client.id());
    let watching = || count(&tasks, |task| is_thread(task, "smudge-color")) > 0;
    wait_for(|| (!watching()).then_some(())).expect("the desktop's colors are known");
    compositor.with(|_| ());
    client.say("hello");
    let (said, answer) = client.until(|line| line == "hello");
    assert!(answer.is_some(), "no answer after {said:#?}");
    compositor.with(|_| ());
    compositor.with(|_| ());
    said
}

/// Answers a [`settle`], after some rounds of the event loop that each read the
/// socket and send what the app asked for.
fn answer(rounds: u32) {
    match rounds {
        0 => println!("hello"),
        _ => timer::after(Duration::ZERO, move || answer(rounds - 1)),
    }
}

/// Counts the entries of `directory` that are `wanted`.
fn count(directory: &str, wanted: fn(&Path) -> bool) -> usize {
    let entries = std::fs::read_dir(directory).expect("a process has these");
    entries.flatten().filter(|one| wanted(&one.path())).count()
}

/// Returns whether the name of the thread `task` starts with `name`.
fn is_thread(task: &Path, name: &str) -> bool {
    std::fs::read_to_string(task.join("comm")).is_ok_and(|its| its.starts_with(name))
}

/// Returns the trace of the surface numbered `at` once it shows something.
pub(crate) fn shown(compositor: &Scripted, at: usize) -> Vec<String> {
    compositor.wait("the surface shows nothing", move |desk| {
        let surface = desk.surfaces.get(at)?;
        surface.picture.as_ref().map(|_| surface.trace.clone())
    })
}

fn a_layer_surface_opens_in_the_order_the_protocol_asks_for() -> Result<(), String> {
    let compositor = Scripted::start("order", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    let trace = shown(&compositor, 0);
    assert_eq!(
        trace[..12],
        [
            "get_layer_surface Top strip",
            "set_layer Top",
            "set_size 0 32",
            "set_anchor 13",
            "set_exclusive_zone 32",
            "set_margin 2 4 0 4",
            "set_keyboard_interactivity None",
            "commit",
            "ack_configure",
            "frame",
            "attach 800 32",
            "commit",
        ]
    );
    settle(&compositor, &mut client);
    let presents = compositor.with(|desk| desk.surfaces[0].presents.len());
    assert_eq!(presents, 1, "nothing changed, so there is nothing to show");
    assert!(client.finish());
    let gone = |desk: &Desk| (desk.open().count() == 0).then_some(());
    compositor.wait("the strip stays", gone);
    Ok(())
}

fn no_shell_runs_where_the_compositor_has_no_layers() -> Result<(), String> {
    for name in ["strip", "strips"] {
        let compositor = Scripted::start(
            name,
            Offer {
                layers: false,
                ..offer(&[PLAIN])
            },
        );
        let client = start(&compositor, name);
        let said = client.line();
        assert_eq!(said.as_deref(), Some("missing LayerShell"), "{name}");
        assert_eq!(client.line(), None, "nothing was built");
        assert_eq!(compositor.with(|desk| desk.surfaces.len()), 0);
    }
    Ok(())
}

/// Returns the names of the monitors with a strip once there are `count`.
pub(crate) fn strips(compositor: &Scripted, count: usize) -> Vec<&'static str> {
    compositor.wait("another number of strips", move |desk| {
        let shown = desk.open().filter(|one| one.picture.is_some());
        let mut names: Vec<_> = shown.filter_map(|one| one.role.as_ref()?.screen).collect();
        names.sort_unstable();
        (names.len() == count && desk.open().count() == count).then_some(names)
    })
}

fn a_strip_sits_on_each_monitor_and_comes_back_with_a_new_one() -> Result<(), String> {
    let compositor = Scripted::start("map", offer(&[PLAIN, WIDE]));
    let client = start(&compositor, "strips");
    assert_eq!(strips(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    assert_eq!(
        compositor.with(|desk| desk.surfaces.len()),
        2,
        "the first window has no surface"
    );
    compositor.with(|desk| desk.unplug("WIDE-1"));
    assert_eq!(strips(&compositor, 1), ["PLAIN-1"]);
    compositor.with(|desk| desk.unplug("PLAIN-1"));
    assert_eq!(strips(&compositor, 0), [""; 0]);

    thread::sleep(Duration::from_millis(300));
    let process = format!("/proc/{}", client.id());
    let before = busy_ticks(&process);
    thread::sleep(Duration::from_secs(2));
    let ticks = busy_ticks(&process) - before;
    assert!(ticks < 3, "it does not sleep: {ticks} ticks in two seconds");

    compositor.with(|desk| desk.plug(WIDE));
    assert_eq!(strips(&compositor, 1), ["WIDE-1"]);
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_stays_hidden_whatever_changes() -> Result<(), String> {
    let compositor = Scripted::start("hidden", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "strips");
    strips(&compositor, 2);
    for change in ["overlay", "rename", "move WIDE-1", "move PLAIN-1"] {
        client.say(change);
    }
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 2);
    assert!(client.finish());
    Ok(())
}

fn a_change_of_the_namespace_opens_the_surface_again() -> Result<(), String> {
    let compositor = Scripted::start("again", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    client.say("overlay");
    let trace = compositor.wait("no other layer", |desk| {
        let trace = &desk.surfaces[0].trace;
        let at = trace.iter().position(|said| said == "set_layer Overlay")?;
        let rest = trace[at..].to_vec();
        rest.contains(&String::from("commit")).then_some(rest)
    });
    assert!(!trace.contains(&String::from("destroy")));
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 1);

    client.say("rename");
    let trace = shown(&compositor, 1);
    assert_eq!(trace[0], "get_layer_surface Overlay other");
    let first = compositor.with(|desk| (desk.surfaces[0].alive, desk.surfaces[1].presents.clone()));
    assert!(!first.0);
    assert_eq!(first.1[0], [[0, 0, 800, 32]], "all of it is new");
    assert!(client.finish());
    Ok(())
}

fn a_change_while_the_surface_opens_again_is_kept() -> Result<(), String> {
    let compositor = Scripted::start("kept", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    compositor.with(|desk| desk.silent = true);
    client.say("rename");
    compositor.wait("no other surface", |desk| desk.surfaces.get(1).map(|_| ()));
    client.say("overlay");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.silent = false;
        desk.resize(1, (800, 32));
    });
    compositor.wait("the change is lost", |desk| {
        let trace = &desk.surfaces[1].trace;
        let raised = trace.iter().any(|said| said == "set_layer Overlay");
        (raised && desk.surfaces[1].picture.is_some()).then_some(())
    });
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 2);
    assert!(client.finish());
    Ok(())
}

fn a_strip_follows_its_size_and_its_scale() -> Result<(), String> {
    let compositor = Scripted::start("scale", offer(&[WIDE]));
    let client = start(&compositor, "strip");
    let size = |desk: &Desk| {
        let picture = desk.surfaces.first()?.picture.as_ref()?;
        Some((picture.size, picture.shows?))
    };
    shown(&compositor, 0);
    let first = compositor.with(move |desk| size(desk));
    assert_eq!(first, Some(((1920, 48), (1280, 32))), "sharp at once");
    let becomes = |wanted| {
        compositor.wait("another size", move |desk| {
            (size(desk) == Some(wanted)).then_some(())
        });
    };
    compositor.with(|desk| desk.resize(0, (1000, 32)));
    becomes(((1500, 48), (1000, 32)));
    compositor.with(|desk| desk.rescale(0, 240));
    becomes(((2000, 64), (1000, 32)));
    compositor.with(|desk| desk.rescale(0, 150));
    becomes(((1250, 40), (1000, 32)));
    compositor.with(|desk| desk.resize(0, (900, 0)));
    becomes(((1125, 40), (900, 32)));
    assert!(client.finish());
    Ok(())
}

/// Lets the box of the client's strip, the surface numbered `at`, move, and returns what the frame that
/// shows it says about its damage.
fn step(compositor: &Scripted, client: &mut Client, at: usize) -> Vec<[i32; 4]> {
    let before = compositor.with(move |desk| desk.surfaces[at].presents.len());
    client.say("step");
    compositor.wait("no frame", move |desk| {
        desk.surfaces[at].presents.get(before).cloned()
    })
}

fn a_strip_answers_a_new_size_with_its_own_picture() -> Result<(), String> {
    let compositor = Scripted::start("told-twice", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    answers_a_new_size_with_its_own_picture(&compositor, &mut client, 0, (800, 32));
    assert!(client.finish());
    Ok(())
}

/// Tells the surface numbered `at`, which shows `size`, larger ones while it waits
/// for its next frame, and the last one twice.
pub(crate) fn answers_a_new_size_with_its_own_picture(
    compositor: &Scripted,
    client: &mut Client,
    at: usize,
    size: (u32, u32),
) {
    let larger = move |by: u32| (size.0 + by, size.1 + by);
    let tell = |client: &mut Client, by: u32| {
        compositor.with(move |desk| desk.resize(at, larger(by)));
        settle(compositor, client);
    };
    compositor.with(|desk| desk.holds_frames = true);
    tell(client, 1);
    compositor.with(move |desk| desk.surfaces[at].trace.clear());
    for by in [2, 3, 3] {
        tell(client, by);
    }
    compositor.with(move |desk| {
        let trace = &desk.surfaces[at].trace;
        let shows = |one: &String| one == "ack_configure" || one == "commit";
        assert!(
            !trace.iter().any(shows),
            "no picture has the size: {trace:#?}"
        );
        desk.holds_frames = false;
    });
    let (width, height) = larger(3);
    compositor.wait("the last size never shows", move |desk| {
        let picture = desk.surfaces[at].picture.as_ref()?;
        (picture.size == (width as i32, height as i32)).then_some(())
    });
    settle(compositor, client);
    let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
    let answers = trace.iter().filter(|one| *one == "ack_configure");
    assert_eq!(answers.count(), 1, "{trace:#?}");
    let pictures = trace.iter().filter(|one| one.starts_with("attach"));
    let last = format!("attach {width} {height}");
    assert_eq!(pictures.collect::<Vec<_>>(), [&last]);
}

fn a_strip_is_sharp_where_only_whole_scales_are_known() -> Result<(), String> {
    let compositor = Scripted::start(
        "whole",
        Offer {
            fractions: false,
            ..offer(&[WIDE])
        },
    );
    let client = start(&compositor, "strip");
    compositor.wait("another size", |desk| {
        let picture = desk.surfaces.first()?.picture.as_ref()?;
        (picture.size == (2560, 64) && picture.scale == 2 && picture.shows.is_none()).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_strip_moves_to_the_monitor_that_the_app_names() -> Result<(), String> {
    let compositor = Scripted::start("move", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "strip");
    assert_eq!(strips(&compositor, 1), ["PLAIN-1"]);
    client.say("move WIDE-1");
    shown(&compositor, 1);
    assert_eq!(strips(&compositor, 1), ["WIDE-1"]);
    client.say("move WIDE-1");
    step(&compositor, &mut client, 1);
    let count = compositor.with(|desk| desk.surfaces.len());
    assert_eq!(count, 2, "it is there already");
    assert!(client.finish());
    Ok(())
}

/// Checks that `damage` covers a box of 10 logical pixels that moved from `left`
/// at `scale`, and little else.
fn assert_moved(damage: &[[i32; 4]], left: i32, scale: f32) {
    let edge = |logical: i32| logical as f32 * scale;
    for x in [left, left + 10] {
        let (from, to) = (edge(x).floor() as i32, edge(x + 10).ceil() as i32);
        for (x, y) in (from..to).flat_map(|x| (0..edge(10).ceil() as i32).map(move |y| (x, y))) {
            let within = |[left, top, width, height]: &[i32; 4]| {
                (*left..left + width).contains(&x) && (*top..top + height).contains(&y)
            };
            assert!(damage.iter().any(within), "{x} {y} is not in {damage:?}");
        }
    }
    let area: i32 = damage.iter().map(|rect| rect[2] * rect[3]).sum();
    let most = (edge(20) + 4.0) * (edge(10) + 4.0);
    assert!(area as f32 <= most, "only the box moved: {damage:?}");
}

/// Checks that the picture of the first surface stays the same when all of it is
/// drawn again at `scale`, for which it goes to another one and back.
fn assert_drawn_anew(compositor: &Scripted, scale: u32) {
    let picture = |scale: u32| {
        compositor.with(move |desk| desk.rescale(0, scale));
        compositor.wait("another scale", move |desk| {
            let picture = desk.surfaces[0].picture.as_ref()?;
            (picture.size.1 == 32 * scale as i32 / 120).then(|| picture.clone())
        })
    };
    let before = compositor.with(|desk| desk.surfaces[0].picture.clone());
    picture(360);
    assert!(before == Some(picture(scale)), "it differs at {scale}/120");
}

fn a_frame_names_what_changed_at_every_scale() -> Result<(), String> {
    let compositor = Scripted::start("damage", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    let mut left = 0;
    for scale in [120, 150, 180, 240] {
        let height = 32 * scale as i32 / 120;
        compositor.with(move |desk| desk.rescale(0, scale));
        compositor.wait("another scale", move |desk| {
            let picture = desk.surfaces[0].picture.as_ref()?;
            (picture.size.1 == height).then_some(())
        });
        settle(&compositor, &mut client);
        for _ in 0..2 {
            let damage = step(&compositor, &mut client, 0);
            assert_moved(&damage, left, scale as f32 / 120.0);
            left += 10;
        }
        assert_drawn_anew(&compositor, scale);
    }
    assert!(client.finish());
    Ok(())
}

fn a_buffer_gets_all_that_changed_since_it_was_written() -> Result<(), String> {
    let compositor = Scripted::start("missing", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    compositor.with(|desk| desk.keeps_buffers = true);
    let mut left = 0;
    // With one buffer free at a time, each comes back three frames old.
    for free in [0, 0, 0, 1, 1, 1, 1] {
        compositor.with(move |desk| desk.release_oldest(free));
        let damage = step(&compositor, &mut client, 0);
        assert_moved(&damage, left, 1.0);
        left += 10;
        let picture = compositor.with(|desk| desk.surfaces[0].picture.clone());
        let picture = picture.expect("it shows something");
        assert_boxed(picture.size, &picture.pixels, left);
    }
    compositor.with(|desk| desk.release());
    assert!(client.finish());
    Ok(())
}

fn a_buffer_that_the_compositor_holds_is_never_written() -> Result<(), String> {
    let compositor = Scripted::start("held", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    compositor.with(|desk| desk.keeps_buffers = true);
    for _ in 0..3 {
        step(&compositor, &mut client, 0);
    }
    for _ in 0..2 {
        client.say("step");
        settle(&compositor, &mut client);
    }
    let (count, untouched) = compositor.with(|desk| {
        let count = desk.surfaces[0].presents.len();
        (count, desk.release())
    });
    assert_eq!(count, 4, "every buffer is taken");
    assert!(untouched, "a buffer changed while the compositor held it");
    let (picture, damage) = compositor.wait("the last frame never came", |desk| {
        let surface = &desk.surfaces[0];
        let damage = surface.presents.get(4)?.clone();
        Some((surface.picture.clone()?, damage))
    });
    assert_boxed(picture.size, &picture.pixels, 50);
    assert_eq!(damage, [[0, 0, 800, 32]], "it shows more than one step");
    assert!(client.finish());
    Ok(())
}

/// Checks that a red box of 10 pixels starts at `left`, on white.
fn assert_boxed((width, height): (i32, i32), pixels: &[u8], left: i32) {
    for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let x = at as i32 % width;
        let inside = x >= left && x < left + 10 && (at as i32 / width) < 10;
        let color: &[u8] = if inside {
            &[0, 0, 255]
        } else {
            &[255, 255, 255]
        };
        assert_eq!(&pixel[..3], color, "pixel {x} of {width} x {height}");
    }
}

fn a_strip_shows_what_is_behind_it() -> Result<(), String> {
    let compositor = Scripted::start("glass", offer(&[PLAIN]));
    let mut client = start(&compositor, "glass");
    shown(&compositor, 0);
    for left in [0, 10, 20] {
        if left > 0 {
            step(&compositor, &mut client, 0);
        }
        let picture = compositor.with(|desk| desk.surfaces[0].picture.clone());
        let picture = picture.expect("it shows something");
        assert!(!picture.opaque, "what is behind would be left out");
        assert_eq!(picture.format, Format::Argb8888);
        let at = |x: i32| &picture.pixels.as_chunks::<4>().0[x as usize];
        assert_eq!(at(left + 5), &[0, 0, 255, 255], "the box");
        for clear in [left + 15, (left - 5).rem_euclid(800)] {
            assert_eq!(at(clear), &[51, 0, 0, 51], "pixel {clear} beside the box");
        }
    }
    assert!(client.finish());

    let client = start(&compositor, "strip");
    let picture = compositor.wait("no strip", |desk| desk.surfaces.get(1)?.picture.clone());
    assert!(picture.opaque);
    let solid = |pixel: &[u8; 4]| pixel[3] == 255;
    assert!(picture.pixels.as_chunks::<4>().0.iter().all(solid));
    compositor.with(|desk| {
        desk.resize(1, (900, 40));
        desk.rescale(1, 180);
    });
    let picture = compositor.wait("the strip does not grow", |desk| {
        let picture = desk.surfaces[1].picture.as_ref()?;
        (picture.size == (1350, 60)).then(|| picture.clone())
    });
    assert!(picture.opaque, "the region follows the size");
    assert!(client.finish());
    Ok(())
}

fn a_strip_that_the_compositor_closes_is_closed_for_the_app() -> Result<(), String> {
    let compositor = Scripted::start("closed", offer(&[PLAIN]));
    let client = start(&compositor, "strips");
    assert_eq!(strips(&compositor, 1), ["PLAIN-1"]);
    compositor.with(|desk| desk.close(0));
    assert_eq!(client.line().as_deref(), Some("built"));
    assert_eq!(client.line().as_deref(), Some("cleaned up"));
    assert_eq!(client.line().as_deref(), Some("PLAIN-1 is Closed"));
    assert_eq!(strips(&compositor, 0), [""; 0]);
    assert!(client.finish());

    let client = start(&compositor, "strip");
    assert_eq!(strips(&compositor, 1), ["PLAIN-1"]);
    compositor.with(|desk| desk.close(1));
    assert_eq!(client.line().as_deref(), Some("built"));
    assert_eq!(
        client.line().as_deref(),
        Some("ended"),
        "it was the first one"
    );
    Ok(())
}

/// Starts the client whose strips tell their input, and waits for the first.
fn start_listening(compositor: &Scripted) -> Client {
    let client = start(compositor, "listens");
    shown(compositor, 0);
    client
}

/// Puts a pointer over a surface at `x` and `y`.
pub(crate) fn enter(serial: u32, x: f64, y: f64) -> impl Fn(&WlPointer, &WlSurface) {
    move |pointer, surface| pointer.enter(serial, surface, x, y)
}

/// Presses or releases the button that Linux numbers `code`.
pub(crate) fn press(code: u32, state: ButtonState) -> impl Fn(&WlPointer, &WlSurface) {
    move |pointer, _| pointer.button(9, 0, code, state)
}

fn leave(pointer: &WlPointer, surface: &WlSurface) {
    pointer.leave(9, surface);
}

/// Checks that the next lines of `client` are `lines`.
pub(crate) fn assert_says(client: &Client, lines: &[&str]) {
    for line in lines {
        assert_eq!(client.line().as_deref(), Some(*line));
    }
}

fn a_mouse_reaches_the_strip_it_is_over() -> Result<(), String> {
    let compositor = Scripted::start("mouse", offer(&[PLAIN, WIDE]));
    let client = start(&compositor, "listens");
    assert_eq!(strips(&compositor, 2), ["PLAIN-1", "WIDE-1"]);
    compositor.with(|desk| {
        desk.point(0, enter(1, 5.5, 20.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        desk.point(0, |pointer, _| pointer.motion(0, 6.5, 21.0));
        desk.point(0, press(0x110, ButtonState::Released));
        desk.point(0, press(0x111, ButtonState::Pressed));
        desk.point(0, press(0x111, ButtonState::Released));
        desk.point(0, leave);
        desk.point(1, enter(2, 7.0, 8.0));
        desk.point(1, leave);
    });
    assert_says(
        &client,
        &[
            "PLAIN-1 over true",
            "PLAIN-1 down 5.5 20",
            "PLAIN-1 up 6.5 21",
            "PLAIN-1 menu",
            "PLAIN-1 over false",
            "WIDE-1 over true",
            "WIDE-1 over false",
        ],
    );
    assert!(client.finish());
    Ok(())
}

fn the_other_buttons_of_a_mouse_have_their_names() -> Result<(), String> {
    let compositor = Scripted::start("buttons", offer(&[PLAIN]));
    let mut client = start_listening(&compositor);
    compositor.with(|desk| {
        desk.point(0, enter(1, 5.0, 5.0));
        for code in 0x112..=0x117 {
            desk.point(0, press(code, ButtonState::Pressed));
            desk.point(0, press(code, ButtonState::Released));
        }
    });
    assert_eq!(
        said(&compositor, &mut client),
        [
            "PLAIN-1 over true",
            "PLAIN-1 Middle",
            "PLAIN-1 Back",
            "PLAIN-1 Forward",
            "PLAIN-1 Forward",
            "PLAIN-1 Back",
            "PLAIN-1 Other(279)",
        ]
    );
    assert!(client.finish());
    Ok(())
}

/// Before version 5 a seat groups no events, and before version 8 it tells
/// notches in another way.
fn an_old_seat_has_the_same_mouse() -> Result<(), String> {
    const DOWN: Axis = Axis::VerticalScroll;
    for seat in [9, 7, 4] {
        let compositor = Scripted::start(
            &format!("mouse-{seat}"),
            Offer {
                seat,
                ..offer(&[PLAIN])
            },
        );
        let mut client = start_listening(&compositor);
        compositor.with(move |desk| {
            desk.point(0, enter(1, 5.0, 5.0));
            desk.point(0, press(0x110, ButtonState::Pressed));
            desk.point(0, |pointer, _| pointer.motion(0, 6.0, 7.0));
            desk.point(0, press(0x110, ButtonState::Released));
            desk.point(0, |pointer, _| {
                match seat {
                    8.. => pointer.axis_value120(DOWN, 120),
                    5.. => pointer.axis_discrete(DOWN, 1),
                    _ => return pointer.axis(0, DOWN, 40.0),
                }
                pointer.axis(0, DOWN, 15.0);
            });
            desk.point(0, leave);
        });
        let heard = said(&compositor, &mut client);
        assert_eq!(
            heard,
            [
                "PLAIN-1 over true",
                "PLAIN-1 down 5 5",
                "PLAIN-1 up 6 7",
                "PLAIN-1 wheel 0 40",
                "PLAIN-1 over false",
            ],
            "seat {seat}"
        );
        assert!(client.finish());
    }
    Ok(())
}

fn a_press_ends_when_the_mouse_is_taken_away() -> Result<(), String> {
    let compositor = Scripted::start("taken", offer(&[PLAIN]));
    let client = start_listening(&compositor);
    compositor.with(|desk| {
        desk.point(0, enter(1, 5.0, 5.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        desk.point(0, leave);
        desk.point(0, enter(2, 6.0, 5.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        desk.equip(Devices::Keyboard);
    });
    let taken = [
        "PLAIN-1 over true",
        "PLAIN-1 down 5 5",
        "PLAIN-1 cancelled",
        "PLAIN-1 over false",
    ];
    assert_says(&client, &taken);
    assert_says(
        &client,
        &[
            "PLAIN-1 over true",
            "PLAIN-1 down 6 5",
            "PLAIN-1 cancelled",
            "PLAIN-1 over false",
        ],
    );
    compositor.with(|desk| desk.equip(Devices::Keyboard | Devices::Pointer));
    let back = |desk: &Desk| (desk.pointers() == 2).then_some(());
    compositor.wait("no mouse again", back);
    compositor.with(|desk| {
        desk.point(0, enter(3, 5.0, 5.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
    });
    assert_says(&client, &taken[..2]);
    assert!(client.finish());
    Ok(())
}

fn a_wheel_scrolls_by_notches_and_a_touchpad_by_pixels() -> Result<(), String> {
    const DOWN: Axis = Axis::VerticalScroll;
    const RIGHT: Axis = Axis::HorizontalScroll;
    let compositor = Scripted::start("wheel", offer(&[PLAIN]));
    let client = start_listening(&compositor);
    compositor.with(|desk| {
        desk.point(0, enter(1, 5.0, 5.0));
        desk.point(0, |pointer, _| {
            pointer.axis_value120(DOWN, 120);
            pointer.axis(0, DOWN, 15.0);
        });
        desk.point(0, |pointer, _| {
            pointer.axis_value120(DOWN, -30);
            pointer.axis(0, DOWN, -4.0);
        });
        desk.point(0, |pointer, _| {
            pointer.axis_value120(RIGHT, 120);
            pointer.axis(0, RIGHT, 15.0);
        });
        desk.point(0, |pointer, _| {
            pointer.axis(0, DOWN, 2.5);
            pointer.axis(0, RIGHT, -1.0);
        });
        desk.point(0, |pointer, _| pointer.axis_stop(0, DOWN));
        desk.point(0, press(0x110, ButtonState::Pressed));
    });
    assert_says(
        &client,
        &[
            "PLAIN-1 over true",
            "PLAIN-1 wheel 0 40",
            "PLAIN-1 wheel 0 -10",
            "PLAIN-1 wheel 40 0",
            "PLAIN-1 wheel -1 2.5",
            "PLAIN-1 down 5 5",
        ],
    );
    assert!(client.finish());

    for (seat, notches, way) in [(7, true, 80), (5, true, 80), (4, false, 30)] {
        let compositor = Scripted::start(
            &format!("wheel-{seat}"),
            Offer {
                seat,
                ..offer(&[PLAIN])
            },
        );
        let client = start_listening(&compositor);
        compositor.with(move |desk| {
            desk.point(0, enter(1, 5.0, 5.0));
            desk.point(0, move |pointer, _| {
                if notches {
                    pointer.axis_discrete(DOWN, 2);
                }
                pointer.axis(0, DOWN, 30.0);
            });
        });
        let scrolled = format!("PLAIN-1 wheel 0 {way}");
        assert_says(&client, &["PLAIN-1 over true", &scrolled]);
        assert!(client.finish());
    }
    Ok(())
}

fn the_cursor_is_the_one_of_the_widget_below_it() -> Result<(), String> {
    let compositor = Scripted::start("cursor", offer(&[PLAIN]));
    let client = start_listening(&compositor);
    let becomes = |wanted: &'static [&str]| {
        compositor.wait("another cursor", move |desk| {
            let last = desk.cursors.last()?;
            wanted.contains(&last.as_str()).then_some(())
        });
    };
    compositor.with(|desk| desk.point(0, enter(1, 400.0, 20.0)));
    becomes(&["Default 1"]);
    compositor.with(|desk| desk.point(0, |pointer, _| pointer.motion(0, 5.0, 20.0)));
    becomes(&["Pointer 1"]);
    compositor.with(|desk| desk.point(0, |pointer, _| pointer.motion(0, 105.0, 20.0)));
    becomes(&["nothing 1"]);
    compositor.with(|desk| {
        desk.point(0, leave);
        desk.point(0, enter(7, 5.0, 20.0));
    });
    becomes(&["Pointer 7"]);
    assert!(client.finish());
    Ok(())
}

fn the_cursor_theme_helps_out_where_cursors_have_no_names() -> Result<(), String> {
    let nameless = |name, screen| {
        let shapes = false;
        Scripted::start(
            name,
            Offer {
                shapes,
                ..offer(&[screen])
            },
        )
    };
    let start = |compositor: &Scripted, themes: PathBuf| {
        let mut command = compositor.client(&this("listens"));
        command
            .env("XCURSOR_PATH", themes)
            .env("XCURSOR_THEME", "test");
        let client = Client::start(command);
        shown(compositor, 0);
        client
    };
    // What shows over the button, over nothing, over the part without a cursor
    // and over the button again.
    let tour = |compositor: &Scripted, client: &mut Client| {
        compositor.with(|desk| desk.point(0, enter(3, 5.0, 20.0)));
        [5.0, 400.0, 105.0, 5.0].map(|x| {
            compositor
                .with(move |desk| desk.point(0, move |pointer, _| pointer.motion(0, x, 20.0)));
            settle(compositor, client);
            compositor.with(|desk| desk.cursors.last().cloned().unwrap_or_default())
        })
    };

    let sizes = [(24, 4), (48, 10)];
    for (screen, arrow) in [
        (PLAIN, "24 pixels at scale 1, tip 4 4 3"),
        (WIDE, "48 pixels at scale 2, tip 5 5 3"),
    ] {
        let compositor = nameless("theme", screen);
        compositor.write_cursor("left_ptr", &sizes);
        let themes = compositor.write_cursor("pointer", &[(25, 6)]);
        let mut client = start(&compositor, themes);
        let hand = "25 pixels at scale 1, tip 6 6 3";
        assert_eq!(
            tour(&compositor, &mut client),
            [hand, arrow, "nothing 3", hand]
        );
        assert!(client.finish());
    }

    let compositor = nameless("broken-theme", PLAIN);
    let themes = compositor.write_cursor("left_ptr", &sizes);
    std::fs::write(themes.join("test/cursors/pointer"), "Xcur and nothing more")
        .expect("the directory is writable");
    let mut client = start(&compositor, themes);
    let arrow = "24 pixels at scale 1, tip 4 4 3";
    assert_eq!(
        tour(&compositor, &mut client),
        [arrow, arrow, "nothing 3", arrow]
    );
    assert!(client.finish());

    let compositor = nameless("no-theme", PLAIN);
    let mut client = start(&compositor, PathBuf::from("/nonexistent"));
    assert_eq!(
        tour(&compositor, &mut client),
        [""; 4],
        "the cursor could not come back"
    );
    assert!(client.finish());
    Ok(())
}

/// Waits until the surface numbered `at` was asked for, and tells it `scale`
/// before its size.
fn scale_first(compositor: &Scripted, client: &mut Client, at: usize, scale: u32) {
    compositor.wait("no other surface", move |desk| {
        desk.surfaces.get(at).map(|_| ())
    });
    compositor.with(move |desk| desk.rescale(at, scale));
    settle(compositor, client);
    let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
    let early = trace.iter().any(|said| said.starts_with("attach"));
    assert!(!early, "a picture without a size: {trace:?}");
}

fn a_scale_waits_for_the_first_size() -> Result<(), String> {
    let compositor = Scripted::start("scale-first", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    compositor.with(|desk| desk.silent = true);
    client.say("rename");
    scale_first(&compositor, &mut client, 1, 180);
    compositor.with(|desk| desk.resize(1, (800, 32)));
    shown(&compositor, 1);
    let size = compositor.with(|desk| desk.surfaces[1].picture.clone().map(|one| one.size));
    assert_eq!(size, Some((1200, 48)));
    assert!(client.finish());

    let compositor = Scripted::start(
        "whole-first",
        Offer {
            fractions: false,
            surfaces: 6,
            ..offer(&[PLAIN, WIDE])
        },
    );
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    compositor.with(|desk| desk.silent = true);
    client.say("move WIDE-1");
    scale_first(&compositor, &mut client, 1, 240);
    compositor.with(|desk| desk.resize(1, (1280, 32)));
    shown(&compositor, 1);
    let picture = compositor.with(|desk| desk.surfaces[1].picture.clone());
    let picture = picture.expect("it shows something");
    assert_eq!((picture.size, picture.scale), ((2560, 64), 2));
    assert!(client.finish());
    Ok(())
}

fn a_strip_opens_where_its_build_and_its_effects_put_it() -> Result<(), String> {
    let compositor = Scripted::start("build", offer(&[PLAIN, WIDE]));
    compositor.with(|desk| desk.silent = true);
    let mut client = start(&compositor, "shelf");
    let trace = compositor.wait("no surface", |desk| {
        let trace = &desk.surfaces.first()?.trace;
        trace
            .contains(&String::from("commit"))
            .then(|| trace.clone())
    });
    let hidden = [
        "get_layer_surface Overlay shelf",
        "set_layer Overlay",
        "set_size 0 32",
        "set_anchor 13",
        "set_exclusive_zone 0",
        "set_margin -32 4 0 4",
    ];
    assert_eq!(trace[..6], hidden);
    let screen = |at: usize| {
        compositor.with(move |desk| desk.surfaces[at].role.as_ref().and_then(|one| one.screen))
    };
    assert_eq!(screen(0), Some("WIDE-1"));

    // It has no size yet, and still follows the app.
    client.say("show");
    let shows = |trace: &[String]| trace.iter().any(|said| said == "set_exclusive_zone 32");
    compositor.wait("it stays hidden", move |desk| {
        shows(&desk.surfaces[0].trace).then_some(())
    });
    client.say("home");
    compositor.wait("it stays there", |desk| desk.surfaces.get(1).map(|_| ()));
    assert_eq!(screen(1), Some("PLAIN-1"));
    compositor.with(|desk| {
        desk.silent = false;
        desk.resize(1, (792, 32));
    });
    let trace = shown(&compositor, 1);
    assert!(
        trace.contains(&String::from("set_margin 2 4 0 4")),
        "{trace:?}"
    );
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 2);
    assert!(client.finish());
    Ok(())
}

fn timers_go_on_while_a_strip_is_covered() -> Result<(), String> {
    let compositor = Scripted::start("covered", offer(&[PLAIN]));
    let client = start(&compositor, "animates");
    shown(&compositor, 0);
    let process = format!("/proc/{}", client.id());
    assert_eq!(client.line().as_deref(), Some("built"));
    compositor.with(|desk| desk.holds_frames = true);
    assert_eq!(client.line().as_deref(), Some("covered"), "the timer waits");
    let before = busy_ticks(&process);
    let ticks = |line: Option<String>| {
        assert_eq!(line.as_deref(), Some("still"), "the timer waits");
        busy_ticks(&process) - before
    };
    let ticks = ticks(client.line());
    assert!(ticks < 10, "it does not sleep: {ticks} ticks in a second");
    assert_eq!(client.line().as_deref(), Some("ended"));
    Ok(())
}

fn a_strip_stays_on_its_monitor() -> Result<(), String> {
    let compositor = Scripted::start("stays", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    client.say("visit WIDE-1");
    settle(&compositor, &mut client);
    let count = compositor.with(|desk| desk.surfaces.len());
    assert_eq!(count, 1, "it went there and back at once");
    compositor.with(|desk| desk.chooses = Some("WIDE-1"));
    client.say("rename");
    shown(&compositor, 1);
    assert_eq!(strips(&compositor, 1), ["PLAIN-1"]);
    assert!(client.finish());
    Ok(())
}

fn a_strip_reserves_what_the_compositor_gave_it() -> Result<(), String> {
    let compositor = Scripted::start("zone", offer(&[PLAIN]));
    let client = start(&compositor, "strip");
    shown(&compositor, 0);
    compositor.with(|desk| desk.resize(0, (800, 24)));
    compositor.wait("the zone stays", |desk| {
        let trace = &desk.surfaces[0].trace;
        let at = trace
            .iter()
            .position(|said| said == "set_exclusive_zone 24")?;
        trace[at..].contains(&String::from("commit")).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_size_that_no_app_can_lay_out_shows_nothing() -> Result<(), String> {
    let compositor = Scripted::start("size", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    let presents = |desk: &mut Desk| desk.surfaces[0].presents.len();
    let before = compositor.with(presents);
    compositor.with(|desk| desk.resize(0, (16_777_217, 1)));
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(presents), before);
    compositor.with(|desk| desk.resize(0, (700, 32)));
    compositor.wait("it stays away", |desk| {
        let picture = desk.surfaces[0].picture.as_ref()?;
        (picture.size == (700, 32)).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_shell_says_why_it_cannot_run() -> Result<(), String> {
    let compositor = Scripted::start("why", offer(&[PLAIN]));
    let mut nowhere = compositor.client(&this("strips"));
    nowhere.env_remove("WAYLAND_DISPLAY");
    let mut wrong = compositor.client(&this("strips"));
    wrong.env("WAYLAND_DISPLAY", "wayland-of-nobody");
    for (command, reason) in [
        (nowhere, "missing LayerShell"),
        (wrong, "the compositor could not be reached: "),
        (
            compositor.client(&this("gpu")),
            "the GPU renderer cannot draw the surfaces of a desktop shell yet",
        ),
    ] {
        let said = Client::start(command).line().unwrap_or_default();
        assert!(said.contains(reason), "{said}");
    }
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 0);
    Ok(())
}

fn a_run_leaves_nothing_in_its_process() -> Result<(), String> {
    let session = Wayland::start("thrice", &[("zwlr_layer_shell_v1", 4)])?;
    let client = Client::start(session.client(&this("thrice")));
    for run in 1..=3 {
        let (_, left) = client.until(|line| line.starts_with("holds"));
        assert_eq!(
            left.as_deref(),
            Some("holds 0 rings and 0 watchers"),
            "run {run}"
        );
    }
    Ok(())
}

fn an_app_hears_its_own_protocols_until_its_scope_ends() -> Result<(), String> {
    let compositor = Scripted::start("protocols", offer(&[PLAIN]));
    let client = start(&compositor, "asks");
    for wanted in [
        "released before the run",
        "answer 1",
        "answer 2",
        "ends its scope",
        "released in the run",
        "asks again",
        "waited",
    ] {
        assert_eq!(client.line().as_deref(), Some(wanted));
    }
    assert!(client.finish());
    Ok(())
}

fn events_that_the_code_of_the_app_reads_are_not_lost() -> Result<(), String> {
    for (name, before, after) in [
        ("reads", None, None),
        ("reads-one", None, Some("answer")),
        ("reads-two", Some("answer"), Some("answer")),
    ] {
        let compositor = Scripted::start(name, offer(&[PLAIN]));
        let mut client = start(&compositor, name);
        type Lead = fn(&mut Desk);
        let places: [(&str, Lead); 3] = [
            ("timer", |_| {}),
            ("click", |desk| {
                desk.point(0, enter(1, 5.0, 5.0));
                desk.point(0, press(0x110, ButtonState::Pressed));
            }),
            ("bar", |desk| {
                desk.point(0, press(0x111, ButtonState::Pressed))
            }),
        ];
        for (width, (place, leads_there)) in (600_u32..).zip(places) {
            compositor.with(leads_there);
            assert_says(&client, &[place]);
            if name == "reads" {
                compositor.with(move |desk| desk.resize(0, (width, 32)));
            }
            client.say("go");
            for line in before.into_iter().chain([place]).chain(after) {
                assert_says(&client, &[line]);
            }
            if name == "reads" {
                compositor.wait(&format!("a size from a {place}"), move |desk| {
                    let picture = desk.surfaces[0].picture.as_ref()?;
                    (picture.size == (width as i32, 32)).then_some(())
                });
            }
        }
        compositor.with(|desk| {
            desk.point(0, press(0x110, ButtonState::Released));
            desk.point(0, press(0x110, ButtonState::Pressed));
        });
        assert!(client.finish());
    }
    Ok(())
}

/// Returns how often the event loop of `client` slept, in the words of Linux.
pub(crate) fn wakes(client: &Client) -> String {
    let status = std::fs::read_to_string(format!("/proc/{}/status", client.id()));
    let status = status.expect("the client runs");
    let mut lines = status.lines();
    let line = lines.find(|line| line.starts_with("voluntary_ctxt_switches"));
    line.expect("Linux counts them").to_owned()
}

fn a_strip_without_news_does_not_wake() -> Result<(), String> {
    let compositor = Scripted::start("still", offer(&[PLAIN]));
    let mut client = start(&compositor, "strip");
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    let wakes = || wakes(&client);
    let trace = |desk: &mut Desk| desk.surfaces[0].trace.clone();
    thread::sleep(Duration::from_millis(300));
    let before = (wakes(), compositor.with(trace));
    thread::sleep(Duration::from_secs(2));
    assert_eq!((wakes(), compositor.with(trace)), before);
    assert!(client.finish());
    Ok(())
}

fn a_strip_that_closes_after_its_first_size_is_closed_for_the_app() -> Result<(), String> {
    let compositor = Scripted::start("closed-early", offer(&[PLAIN]));
    compositor.with(|desk| desk.silent = true);
    let client = start(&compositor, "strips");
    compositor.wait("no surface", |desk| {
        let trace = &desk.surfaces.first()?.trace;
        trace.contains(&String::from("commit")).then_some(())
    });
    compositor.with(|desk| desk.resize(0, (800, 32)));
    compositor.wait("no answer", |desk| {
        let trace = &desk.surfaces[0].trace;
        trace.contains(&String::from("ack_configure")).then_some(())
    });
    compositor.with(|desk| desk.close(0));
    let (lines, last) = client.until(|line| line.starts_with("PLAIN-1 is "));
    assert_eq!(lines, ["built", "cleaned up"]);
    assert_eq!(last.as_deref(), Some("PLAIN-1 is Closed"));
    assert!(client.finish());
    Ok(())
}

fn a_shell_ends_with_its_compositor() -> Result<(), String> {
    let compositor = Scripted::start("gone", offer(&[PLAIN]));
    let client = start(&compositor, "strips");
    assert_eq!(strips(&compositor, 1), ["PLAIN-1"]);
    drop(compositor);
    assert_eq!(client.line().as_deref(), Some("built"));
    assert_eq!(client.line().as_deref(), Some("cleaned up"));
    let said = client.line();
    assert_eq!(
        said.as_deref(),
        Some("the connection to the window system broke")
    );
    Ok(())
}

/// Waits until a monitor of `session` shows the strip of [`view`] with its box at
/// `left`, drawn for `scale`, and returns the picture.
fn drawn_strip(session: &Wayland, size: (u32, u32), scale: f32, left: u32) -> Picture {
    const RED: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255; 3];
    let edges = |edges: [f32; 4]| edges.map(|edge| edge * scale);
    let (width, left) = (size.0 as f32 / scale, 4.0 + left as f32);
    let strip = edges([4.0, 2.0, width - 4.0, 34.0]);
    let boxed = edges([left, 2.0, left + 10.0, 12.0]);
    let near = |found: Option<[u32; 4]>, wanted: [f32; 4]| {
        let each = |found: [u32; 4]| found.map(|edge| edge as f32).into_iter().zip(wanted);
        found.is_some_and(|found| each(found).all(|(found, wanted)| (found - wanted).abs() < 1.0))
    };
    let mut last = Vec::new();
    let shown = wait_for(|| {
        last.clear();
        session.pictures().into_iter().find(|picture| {
            let found = picture.bounds(|pixel| pixel == WHITE || pixel == RED);
            let red = picture.bounds(|pixel| pixel == RED);
            last.push((picture.size, found, red));
            picture.size == size && near(found, strip) && near(red, boxed)
        })
    });
    shown.unwrap_or_else(|| panic!("no strip at {strip:?} with a box at {boxed:?}: {last:?}"))
}

fn a_strip_is_drawn_for_the_size_and_the_scale_of_its_monitor() -> Result<(), String> {
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_output_manager_v1", 1),
        ("zwlr_screencopy_manager_v1", 1),
    ];
    let session = Wayland::start("scales", &needs)?;
    let start = |left: u32| {
        let mut command = session.client(&this("strip"));
        command.env("LEFT", left.to_string());
        Client::start(command)
    };
    let mut left = 0;
    let mut client = start(left);
    for (size, scale) in [
        ((1280, 720), 1.0),
        ((1280, 720), 1.25),
        ((1600, 900), 2.0),
        ((1000, 600), 1.25),
        ((1000, 600), 1.0),
    ] {
        session.arrange(size, scale.into());
        drawn_strip(&session, size, scale, left);
        client.say("step");
        left += 10;
        let changed = drawn_strip(&session, size, scale, left);

        assert!(client.finish());
        let gone = wait_for(|| {
            let mut pictures = session.pictures().into_iter();
            let empty = |one: Picture| one.bounds(|pixel| pixel == [255; 3]).is_none();
            pictures.all(empty).then_some(())
        });
        assert!(gone.is_some(), "the strip stays at {scale}");
        client = start(left);
        let anew = drawn_strip(&session, size, scale, left);
        assert!(changed == anew, "another picture at {scale}");
    }
    assert!(client.finish());
    Ok(())
}

fn a_strip_docks_sleeps_and_takes_clicks() -> Result<(), String> {
    let session = Wayland::start("strip", &[("zwlr_layer_shell_v1", 4)])?;
    let window = Client::start(session.client(&this("maximized")));
    let height = |wanted: &dyn Fn(u32) -> bool| {
        let parse = |line: &str| line.parse::<u32>().expect("a height");
        let (before, found) = window.until(|line| wanted(parse(line)));
        let found = found.map(|line| parse(&line));
        found.unwrap_or_else(|| panic!("the window keeps its height: {before:?}"))
    };
    // The first frame can come before the compositor made the window larger.
    let whole = height(&|height| height >= 400);
    // The compositor alone knows which of its monitors has the window.
    let strip = Client::start(session.client(&this("strips")));
    // It can draw again before it has another size.
    let other = |than: u32| height(&|height| height != than);
    assert_eq!(other(whole), whole - 34, "the strip and its margin");

    thread::sleep(Duration::from_millis(500));
    let process = format!("/proc/{}", strip.id());
    let before = busy_ticks(&process);
    thread::sleep(Duration::from_secs(5));
    let ticks = busy_ticks(&process) - before;
    assert!(
        ticks < 5,
        "it does not sleep: {ticks} ticks in five seconds"
    );

    assert!(strip.finish());
    assert_eq!(other(whole - 34), whole, "it leaves nothing behind");

    let strip = Client::start(session.client(&this("listens")));
    assert_eq!(other(whole), whole - 34);
    session.click(20, 12);
    // The compositor chooses which of its outputs is on the left.
    for wanted in [" down 16 10", " up 16 10"] {
        let (before, said) = strip.until(|line| line.ends_with(wanted));
        assert!(said.is_some(), "no{wanted} in {before:#?}");
    }
    session.scroll(20, 12);
    let (before, said) = strip.until(|line| line.ends_with(" wheel 0 40"));
    assert!(said.is_some(), "no notch of the wheel in {before:#?}");
    drop(strip);
    assert_eq!(other(whole - 34), whole, "a killed one neither");
    assert!(window.finish());
    Ok(())
}

/// A strip along the top edge.
pub(crate) fn strip() -> WindowAttributes {
    let layer = LayerAttributes::new()
        .anchor(Edges {
            bottom: false,
            ..Edges::all(true)
        })
        .exclusive_zone(ExclusiveZone::Auto)
        .margin(Edges {
            top: 2.0,
            right: 4.0,
            bottom: 0.0,
            left: 4.0,
        })
        .namespace("strip");
    WindowAttributes::new()
        .size(Size::new(0.0, 32.0))
        .clear_color(Color::WHITE)
        .layer(layer)
}

/// A white strip with a red box that starts at `left`.
fn view(left: &RwSignal<f32>) -> Element<Panel> {
    println!("built");
    let left = left.clone();
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .direction(Direction::Row)
        .child(panel().width(move || px(left.get())))
        .child(
            panel()
                .width(px(10.0))
                .height(px(10.0))
                .background(Color::rgb(255, 0, 0)),
        )
}

/// A strip on the monitor `name` that tells its input. A button is at its left
/// end, and a part without a cursor is beside it.
fn listener(name: String) -> Element<Panel> {
    let tell = |what: &'static str| {
        let name = name.clone();
        move |at: Point| println!("{name} {what} {} {}", at.x, at.y)
    };
    let (over, menu, cancelled) = (name.clone(), name.clone(), name.clone());
    let (pressed, wheel) = (name.clone(), tell("wheel"));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .direction(Direction::Row)
        .on_hover(move |inside| println!("{over} over {inside}"))
        .on_button_down(move |event| {
            if !matches!(
                event.button,
                PointerButton::Primary | PointerButton::Secondary
            ) {
                println!("{pressed} {:?}", event.button);
            }
            Handled::No
        })
        .on_pointer_down(tell("down"))
        .on_pointer_up(tell("up"))
        .on_pointer_cancel(move || println!("{cancelled} cancelled"))
        .on_context_menu(move |_| println!("{menu} menu"))
        .on_wheel(move |delta| {
            wheel(delta);
            Handled::Yes
        })
        .child(panel().width(px(100.0)).cursor(Cursor::Pointer))
        .child(panel().width(px(100.0)).cursor(Cursor::Hidden))
}

/// Opens a strip with the `content` for its monitor on every one, also on those
/// that come later, and says what becomes of each.
pub(crate) fn strips_on_each_monitor(content: fn(String) -> Element<Panel>) -> Element<Panel> {
    let mut strips = HashMap::new();
    RenderEffect::new(move || {
        let mut before = std::mem::take(&mut strips);
        for output in window::outputs() {
            let shown = before.remove(&output.id).unwrap_or_else(|| {
                let name = output.name.unwrap_or_default();
                let shows = name.clone();
                let strip = window::open(strip().output(output.id), move || {
                    Owner::on_cleanup(|| println!("cleaned up"));
                    content(shows)
                });
                let state = strip.clone();
                RenderEffect::new(move || {
                    if state.state().is_over() {
                        println!("{name} is {:?}", state.state());
                    }
                });
                strip
            });
            strips.insert(output.id, shown);
        }
        for (_, gone) in before {
            gone.close();
        }
    });
    panel()
}

/// Returns the monitor called `name`.
pub(crate) fn monitor(name: &str) -> OutputId {
    let named = |output: &Output| output.name.as_deref() == Some(name);
    let output = window::outputs().into_iter().find(named);
    output.expect("a monitor").id
}

/// A strip on the monitor "PLAIN-1" that hides behind the edge of "WIDE-1" as
/// long as `there` is false, and that goes home once `home` is true.
fn shelf(there: &RwSignal<bool>, home: &RwSignal<bool>) -> WindowHandle {
    let (there, home) = (there.clone(), home.clone());
    window::open(strip().output(monitor("PLAIN-1")), move || {
        window::update_layer(|layer| layer.layer(ShellLayer::Overlay).namespace("shelf"));
        window::set_output(monitor("WIDE-1"));
        RenderEffect::new(move || {
            let (top, zone) = if there.get() {
                (2.0, ExclusiveZone::Auto)
            } else {
                (-32.0, ExclusiveZone::None)
            };
            window::update_layer(|layer| {
                let margin = Edges {
                    top,
                    ..layer.margin
                };
                layer.margin(margin).exclusive_zone(zone)
            });
        });
        RenderEffect::new(move || {
            if home.get() {
                window::set_output(monitor("PLAIN-1"));
            }
        });
        panel()
    })
}

/// Prints how many descriptors and threads of the last run are left, once they
/// had the time to go.
fn print_rest() {
    let is_ring =
        |fd: &Path| std::fs::read_link(fd).is_ok_and(|to| to.to_string_lossy().contains("eventfd"));
    let left = || {
        let rings = count("/proc/self/fd", is_ring);
        (
            rings,
            count("/proc/self/task", |task| is_thread(task, "smudge-")),
        )
    };
    let gone = wait_for(|| Some(left()).filter(|left| *left == (0, 0)));
    let (rings, watchers) = gone.unwrap_or_else(left);
    println!("holds {rings} rings and {watchers} watchers");
}

/// Does what the check says, one line after the other, until an empty one ends
/// the run.
pub(crate) fn listen(left: RwSignal<f32>) {
    listen_for(move |line| {
        let steps = line == "step";
        if steps {
            left.update(|left| *left += 10.0);
        }
        steps
    });
}

/// Does what [`listen`] does, after `first`, which returns whether it knew the
/// line.
pub(crate) fn listen_for(first: impl Fn(&str) -> bool + 'static) {
    let heard = channel(move |line: String| match line.as_str() {
        line if first(line) => {}
        "hello" => answer(4),
        "overlay" => window::update_layer(|layer| layer.layer(ShellLayer::Overlay)),
        "rename" => window::update_layer(|layer| layer.namespace("other")),
        "" => window::quit(),
        other => {
            let (what, name) = other.split_once(' ').expect("a verb and a monitor");
            let here = window::output().map(|output| output.id);
            window::set_output(monitor(name));
            if let Some(here) = here.filter(|_| what == "visit") {
                window::set_output(here);
            }
        }
    });
    read_lines(move |line| heard.send(line).is_ok());
}

/// Hands every line of the input to `heard`, as long as that is true.
fn read_lines(heard: impl Fn(String) -> bool + Send + 'static) {
    thread::spawn(move || {
        let mut lines = std::io::stdin().lock().lines().map_while(Result::ok);
        lines.all(heard)
    });
}

/// The options of an app that opens its surfaces itself.
pub(crate) fn hidden(renderer: RendererChoice) -> WindowOptions {
    WindowOptions {
        window: WindowAttributes::new()
            .layer(LayerAttributes::new())
            .visible(false),
        run_until: RunUntil::Quit,
        renderer,
        ..WindowOptions::default()
    }
}

/// Says when the code that holds it is dropped.
struct Held(&'static str);

impl Drop for Held {
    fn drop(&mut self) {
        println!("released {}", self.0);
    }
}

/// Counts the answers of the compositor to questions of the app.
struct Answers(u32);

impl Dispatch<WlCallback, ()> for Answers {
    fn event(
        answers: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        answers.0 += 1;
    }
}

/// Asks the compositor three times on a queue of its own, whose scope ends with
/// the second answer.
fn asks() -> Element<Panel> {
    let connection = wayland::connection().expect("the app runs on a connection");
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    let ask = {
        let connection = connection.clone();
        move || {
            connection.display().sync(&handle, ());
        }
    };
    ask();
    let asks_again = ask.clone();
    let mut last = Some(move || {
        println!("asks again");
        asks_again();
        connection.roundtrip().expect("the compositor answers");
        timer::after(Duration::ZERO, || println!("waited"));
    });
    let scope = Owner::new();
    let ends = scope.clone();
    let outside = Owner::current().expect("a view has an owner");
    let mut answers = Answers(0);
    let held = Held("in the run");
    scope.with(|| {
        wayland::on_events(move || {
            let _ = &held;
            if queue
                .dispatch_pending(&mut answers)
                .is_ok_and(|new| new > 0)
            {
                println!("answer {}", answers.0);
            }
            if answers.0 == 2
                && let Some(last) = last.take()
            {
                println!("ends its scope");
                ends.cleanup();
                outside.with(|| timer::after(Duration::ZERO, last));
            }
        });
    });
    timer::after(Duration::from_millis(200), ask);
    panel()
}

/// Reads the socket in a timer, in a click, and while a second strip is built
/// that a click with the other button opens. The answers to questions on
/// `queues` queues come in with that.
fn reads(queues: usize) -> Element<Panel> {
    let connection = wayland::connection().expect("the app runs on a connection");
    let queues: Vec<_> = (0..queues)
        .map(|_| {
            let queue = Rc::new(RefCell::new(connection.new_event_queue()));
            let heard = Rc::clone(&queue);
            wayland::on_events(move || {
                let events = heard.borrow_mut().dispatch_pending(&mut Answers(0));
                if events.is_ok_and(|events| events > 0) {
                    println!("answer");
                }
            });
            queue
        })
        .collect();
    let read = Rc::new(move |place: &str| {
        for queue in &queues {
            connection.display().sync(&queue.borrow().handle(), ());
        }
        println!("{place}");
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        if line.trim().is_empty() {
            return window::quit();
        }
        match &queues[..] {
            [_, last] => {
                let mut answers = Answers(0);
                let read = last.borrow_mut().roundtrip(&mut answers);
                read.expect("the compositor answers");
                if answers.0 > 0 {
                    println!("answer");
                }
            }
            _ => {
                connection.roundtrip().expect("the compositor answers");
            }
        }
        println!("{place}");
    });
    let (clicked, built) = (Rc::clone(&read), Rc::clone(&read));
    timer::after(Duration::from_millis(500), move || read("timer"));
    let second = RefCell::new(None);
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .on_pointer_down(move |_| clicked("click"))
        .on_context_menu(move |_| {
            let built = Rc::clone(&built);
            let bar = window::open(strip(), move || {
                built("bar");
                panel()
            });
            second.replace(Some(bar));
        })
}

/// Runs the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let ended = match name {
        "strip" | "glass" => {
            let color = match name {
                "glass" => Color::rgba(0, 0, 255, 51),
                _ => Color::WHITE,
            };
            let left = std::env::var("LEFT").ok();
            let left = left.and_then(|left| left.parse().ok()).unwrap_or(0.0);
            let left = RwSignal::new(left);
            let shown = left.clone();
            run_with(
                strip().clear_color(color),
                move || view(&shown),
                move |_| listen(left),
            )
        }
        "shelf" => {
            let there = RwSignal::new(false);
            let home = RwSignal::new(false);
            let (shows, returns) = (there.clone(), home.clone());
            run_with(
                hidden(RendererChoice::Cpu),
                move || {
                    let shelf = shelf(&there, &home);
                    Owner::on_cleanup(move || drop(shelf));
                    panel()
                },
                move |_| {
                    let heard = channel(move |line: String| match line.as_str() {
                        "show" => shows.set(true),
                        "home" => returns.set(true),
                        _ => window::quit(),
                    });
                    read_lines(move |line| heard.send(line).is_ok());
                },
            )
        }
        "animates" => run_with(
            strip(),
            || view(&RwSignal::new(0.0)),
            |app| {
                app.set_tick(|_| {});
                timer::after(Duration::from_secs(1), || println!("covered"));
                timer::after(Duration::from_secs(2), || println!("still"));
                timer::after(Duration::from_millis(2100), window::quit);
            },
        ),
        "gpu" => run_with(hidden(RendererChoice::Gpu), panel, |_| {}),
        "thrice" => (0..3).try_for_each(|_| {
            let build = || {
                window::reduced_motion();
                panel()
            };
            run_with(strip(), build, |_| {
                timer::after(Duration::from_millis(500), window::quit);
            })?;
            print_rest();
            Ok(())
        }),
        "reads" => run_with(strip(), || reads(0), |_| {}),
        "reads-one" => run_with(strip(), || reads(1), |_| {}),
        "reads-two" => run_with(strip(), || reads(2), |_| {}),
        "asks" => {
            let held = Held("before the run");
            wayland::on_events(move || {
                let _ = &held;
            });
            run_with(strip(), asks, |_| listen(RwSignal::new(0.0)))
        }
        "maximized" => run_with(
            WindowOptions {
                window: WindowAttributes::new()
                    .size(Size::new(300.0, 200.0))
                    .maximized(true),
                on_frame: Some(Rc::new(|_, stats| println!("{}", stats.surface_height))),
                ..WindowOptions::default()
            },
            panel,
            |_| listen(RwSignal::new(0.0)),
        ),
        "strips" | "listens" => run_with(
            hidden(RendererChoice::default()),
            if name == "strips" {
                || strips_on_each_monitor(|_| view(&RwSignal::new(0.0)))
            } else {
                || strips_on_each_monitor(listener)
            },
            |_| listen(RwSignal::new(0.0)),
        ),
        _ => return None,
    };
    Some(exit(ended))
}

/// Prints how a run `ended`, and returns what its process ends with.
pub(crate) fn exit(ended: Result<(), PlatformError>) -> ExitCode {
    match ended {
        Ok(()) => {
            println!("ended");
            ExitCode::SUCCESS
        }
        Err(PlatformError::Unsupported(missing)) => {
            println!("missing {missing:?}");
            ExitCode::FAILURE
        }
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}
