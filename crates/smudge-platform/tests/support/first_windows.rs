//! An app that starts with an ordinary window, without the windowing library, on a
//! compositor that a check scripts.

use std::process::Command;

use smudge_platform::wayland;
use wayland_protocols::xdg::shell::server::xdg_toplevel::State;

use crate::layers::{PLAIN, WIDE, offer, settle, shown, start_with};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Offer, Screen, Scripted};
use crate::server::{BACKEND, Client, Wayland, wait_for};
use crate::toplevels::{
    BLUE, RED, corner, fronts, gone, shows_icon, start_native, still, striped, wait_for_size,
};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "only_the_chosen_backend_asks_for_windows",
        only_the_chosen_backend_asks_for_windows,
    ),
    (
        "a_first_window_opens_as_a_later_one_does",
        a_first_window_opens_as_a_later_one_does,
    ),
    (
        "a_first_window_has_the_frame_that_nobody_else_draws",
        a_first_window_has_the_frame_that_nobody_else_draws,
    ),
    (
        "the_app_ends_when_a_person_closes_its_first_window",
        the_app_ends_when_a_person_closes_its_first_window,
    ),
    (
        "a_first_window_that_starts_hidden_shows_and_ends_the_run",
        a_first_window_that_starts_hidden_shows_and_ends_the_run,
    ),
    (
        "a_first_window_that_hides_comes_back_with_its_size_and_frame",
        a_first_window_that_hides_comes_back_with_its_size_and_frame,
    ),
    (
        "a_first_window_shows_its_icon",
        a_first_window_shows_its_icon,
    ),
    (
        "a_strip_opens_beside_an_ordinary_first_window",
        a_strip_opens_beside_an_ordinary_first_window,
    ),
    (
        "an_ordinary_first_window_needs_no_desktop_shell",
        an_ordinary_first_window_needs_no_desktop_shell,
    ),
    (
        "a_first_window_uses_the_token_of_the_start",
        a_first_window_uses_the_token_of_the_start,
    ),
    (
        "a_first_window_draws_when_the_compositor_asks_for_it",
        a_first_window_draws_when_the_compositor_asks_for_it,
    ),
    (
        "a_first_window_never_writes_a_buffer_that_is_held",
        a_first_window_never_writes_a_buffer_that_is_held,
    ),
    (
        "a_first_window_repaints_what_it_would_draw_anew",
        a_first_window_repaints_what_it_would_draw_anew,
    ),
    (
        "an_app_says_why_its_first_window_cannot_open",
        an_app_says_why_its_first_window_cannot_open,
    ),
];

/// Prints whether the app has a connection for protocols of its own.
pub(crate) fn tell_connection() {
    println!("connected {}", wayland::connection().is_some());
}

fn only_the_chosen_backend_asks_for_windows() -> Result<(), String> {
    for (backend, own) in [("", false), ("native", true)] {
        let compositor = Scripted::start("connects", offer(&[PLAIN]));
        let mut client = start_with(&compositor, "first", |command| {
            command.env(BACKEND, backend);
        });
        let (_, said) = client.until(|line| line.starts_with("connected"));
        assert_eq!(said, Some(format!("connected {own}")), "{backend:?}");
        compositor.wait("no window shows", |desk| {
            let mut each = desk.surfaces.iter();
            each.any(|one| one.picture.is_some()).then_some(())
        });
        settle(&compositor, &mut client);
        let asked = compositor.with(|desk| desk.windowing);
        assert_eq!(asked, 1, "{backend:?}");
        assert!(client.finish());
    }
    Ok(())
}

fn a_first_window_opens_as_a_later_one_does() -> Result<(), String> {
    let compositor = Scripted::start("first", offer(&[PLAIN]));
    let mut client = start_native(&compositor, "first");
    let trace = shown(&compositor, 0);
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
    settle(&compositor, &mut client);
    let presents = compositor.with(|desk| desk.surfaces[0].presents.len());
    assert_eq!(presents, 1, "nothing changed, so there is nothing to show");
    compositor.with(|desk| desk.tell(0, (400, 300), &[State::Maximized]));
    wait_for_size(&compositor, 0, (400, 300));
    compositor.with(|desk| desk.tell(0, (0, 0), &[]));
    wait_for_size(&compositor, 0, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn a_first_window_has_the_frame_that_nobody_else_draws() -> Result<(), String> {
    const BLUE: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    for (decorations, name, wanted) in [
        (false, "first-framed", GREEN),
        (true, "first-framed", BLUE),
        (false, "first-bare-framed", BLUE),
        (false, "first", BLUE),
    ] {
        let offer = Offer {
            decorations,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start("first-framed", offer);
        let client = start_native(&compositor, name);
        assert_eq!(corner(&compositor, 0), wanted, "{name}, {decorations}");
        wait_for_size(&compositor, 0, (300, 200));
        assert!(client.finish());
    }
    Ok(())
}

fn the_app_ends_when_a_person_closes_its_first_window() -> Result<(), String> {
    let compositor = Scripted::start("first-closes", offer(&[PLAIN]));
    let mut client = start_native(&compositor, "first");
    shown(&compositor, 0);
    client.say("open bare");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.ask_to_close(0));
    let (lines, last) = client.until(|line| line == "ended");
    assert!(last.is_some(), "{lines:#?}");
    assert!(client.finish());
    Ok(())
}

fn a_first_window_that_starts_hidden_shows_and_ends_the_run() -> Result<(), String> {
    for name in ["first-hidden", "first-hidden-last"] {
        let compositor = Scripted::start("first-hidden", offer(&[PLAIN]));
        let mut client = start_native(&compositor, name);
        settle(&compositor, &mut client);
        let surfaces = compositor.with(|desk| desk.surfaces.len());
        assert_eq!(surfaces, 0, "nobody showed {name}");
        client.say("show plain");
        wait_for_size(&compositor, 0, (300, 200));
        settle(&compositor, &mut client);
        compositor.with(|desk| desk.ask_to_close(0));
        let (lines, last) = client.until(|line| line == "ended");
        assert!(last.is_some(), "{name}: {lines:#?}");
        assert!(client.finish());
    }
    Ok(())
}

fn a_first_window_that_hides_comes_back_with_its_size_and_frame() -> Result<(), String> {
    let bare = Offer {
        decorations: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("first-hides", bare);
    let mut client = start_native(&compositor, "first-framed");
    shown(&compositor, 0);
    compositor.with(|desk| desk.tell(0, (320, 240), &[]));
    wait_for_size(&compositor, 0, (320, 240));
    settle(&compositor, &mut client);
    let picture = |desk: &mut Desk| desk.surfaces.last()?.picture.clone();
    let before = compositor.with(picture);
    client.say("hide plain");
    gone(&compositor, 0);
    settle(&compositor, &mut client);
    client.say("show plain");
    wait_for_size(&compositor, 1, (320, 240));
    assert_eq!(corner(&compositor, 1), [0, 255, 0], "the frame is gone");
    settle(&compositor, &mut client);
    assert!(compositor.with(picture) == before, "it looks different");
    assert!(client.finish());
    Ok(())
}

fn a_first_window_shows_its_icon() -> Result<(), String> {
    let sharp = Screen {
        mode: (PLAIN.mode.0 * 2, PLAIN.mode.1 * 2),
        ..PLAIN
    };
    let icons = Offer {
        icons: Some(vec![1, 48]),
        ..offer(&[sharp])
    };
    let compositor = Scripted::start("first-icon", icons);
    let mut client = start_native(&compositor, "first-icon");
    shows_icon(&compositor, 0, striped(RED, RED));
    client.say("icon icon red blue");
    shows_icon(&compositor, 0, striped(RED, BLUE));
    client.say("icon icon none");
    shows_icon(&compositor, 0, Vec::new());
    assert!(client.finish());

    let mut client = start_native(&compositor, "first-icon-hidden");
    settle(&compositor, &mut client);
    client.say("show icon");
    shows_icon(&compositor, 1, striped(RED, RED));
    assert!(client.finish());
    Ok(())
}

fn a_strip_opens_beside_an_ordinary_first_window() -> Result<(), String> {
    let compositor = Scripted::start("beside", offer(&[PLAIN, WIDE]));
    let mut client = start_native(&compositor, "first");
    shown(&compositor, 0);
    client.say("open strip");
    let trace = shown(&compositor, 1);
    let layer = |one: &String| one.starts_with("get_layer_surface");
    assert!(trace.iter().any(layer), "{trace:#?}");
    client.say("close strip");
    let gone = |desk: &Desk| (!desk.surfaces[1].alive).then_some(());
    compositor.wait("the strip stays", gone);
    settle(&compositor, &mut client);
    assert!(compositor.with(|desk| desk.surfaces[0].alive));
    assert!(client.finish());
    Ok(())
}

fn an_ordinary_first_window_needs_no_desktop_shell() -> Result<(), String> {
    let plain = Offer {
        layers: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("no-shell", plain);
    let mut client = start_native(&compositor, "first");
    shown(&compositor, 0);
    client.say("open strip");
    let (lines, last) = client.until(|line| line == "strip Failed(Unsupported(LayerShell))");
    assert!(last.is_some(), "{lines:#?}");
    client.say("open bare");
    shown(&compositor, 1);
    assert!(client.finish());
    Ok(())
}

fn a_first_window_uses_the_token_of_the_start() -> Result<(), String> {
    let compositor = Scripted::start("first-token", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "first", |command| {
        command
            .env(BACKEND, "native")
            .env("XDG_ACTIVATION_TOKEN", "of the start");
    });
    shown(&compositor, 0);
    client.say("open bare");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    let start = (String::from("of the start"), Some(0));
    assert_eq!(fronts(&compositor), [start]);
    assert!(client.finish());
    Ok(())
}

fn a_first_window_draws_when_the_compositor_asks_for_it() -> Result<(), String> {
    let old = Offer {
        popups: 5,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("first-paced", old);
    let mut client = start_native(&compositor, "first");
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.holds_frames = true);
    client.say("shade plain 5");
    settle(&compositor, &mut client);
    let presents = |desk: &mut Desk| desk.surfaces[0].presents.len();
    let before = compositor.with(presents);
    for shade in [10, 20, 30] {
        client.say(&format!("shade plain {shade}"));
        settle(&compositor, &mut client);
    }
    assert_eq!(compositor.with(presents), before, "nobody asked for one");
    compositor.with(|desk| desk.holds_frames = false);
    compositor.wait("the newest frame never came", move |desk| {
        (desk.surfaces[0].presents.len() == before + 1).then_some(())
    });
    assert_eq!(corner(&compositor, 0), [0, 30, 0]);
    assert!(client.finish());
    Ok(())
}

fn a_first_window_never_writes_a_buffer_that_is_held() -> Result<(), String> {
    let compositor = Scripted::start("first-held", offer(&[PLAIN]));
    let mut client = start_native(&compositor, "first");
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.keeps_buffers = true);
    for shade in 1..=6 {
        client.say(&format!("shade plain {}", 10 * shade));
        settle(&compositor, &mut client);
    }
    let (count, untouched) = compositor.with(|desk| {
        let count = desk.surfaces[0].presents.len();
        (count, desk.release())
    });
    assert_eq!(count, 4, "every buffer is taken");
    assert!(untouched, "a buffer changed while the compositor held it");
    compositor.wait("the last frame never came", |desk| {
        let surface = &desk.surfaces[0];
        surface.presents.get(4).map(|_| ())
    });
    let last = corner(&compositor, 0);
    assert_eq!(last, [0, 60, 0], "it shows the newest one");
    Ok(())
}

fn a_first_window_repaints_what_it_would_draw_anew() -> Result<(), String> {
    const GREEN: [u8; 3] = [0, 255, 0];
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_output_manager_v1", 1),
        ("zwlr_screencopy_manager_v1", 1),
    ];
    let session = Wayland::start("repaints", &needs)?;
    for scale in [1.0, 1.25, 2.0] {
        session.arrange((1280, 720), scale);
        let mut command = session.client(&this("first"));
        command.env(BACKEND, "native");
        let mut client = Client::start(command);
        let (lines, there) = client.until(|line| line.starts_with("plain on "));
        assert!(there.is_some(), "{lines:#?}");
        client.say("dot plain");
        let shows = wait_for(|| {
            let mut each = session.pictures().into_iter();
            each.any(|one| one.bounds(|pixel| pixel == GREEN).is_some())
                .then_some(())
        });
        assert!(shows.is_some(), "no box at {scale}");
        let repainted = still(&session);
        for how in ["plain is maximized", "plain is itself"] {
            client.say("maximize plain");
            let (lines, last) = client.until(|line| line == how);
            assert!(last.is_some(), "{lines:#?}");
            still(&session);
        }
        assert!(still(&session) == repainted, "another picture at {scale}");
        assert!(client.finish());
        let gone = wait_for(|| session.titles().is_empty().then_some(()));
        assert!(gone.is_some(), "the window stays at {scale}");
    }
    Ok(())
}

fn an_app_says_why_its_first_window_cannot_open() -> Result<(), String> {
    let compositor = Scripted::start("first-why", offer(&[PLAIN]));
    let native = |name: &str| {
        let mut command = compositor.client(&this(name));
        command.env(BACKEND, "native");
        command
    };
    let mut nowhere = native("first");
    nowhere.env_remove("WAYLAND_DISPLAY");
    let mut wrong = native("first");
    wrong.env("WAYLAND_DISPLAY", "wayland-of-nobody");
    let mut gpu = native("first");
    gpu.env("SMUDGE_RENDERER", "gpu");
    let unknown = |name: &str| {
        let mut command = compositor.client(&this(name));
        command.env(BACKEND, "Native");
        command
    };
    let known = "SMUDGE_BACKEND is set to \"Native\"; expected native";
    let says = |command: Command, reason: &str| {
        let said = Client::start(command).line().unwrap_or_default();
        assert!(said.contains(reason), "{said}");
    };
    says(nowhere, "the session has no Wayland compositor");
    says(wrong, "the compositor could not be reached: ");
    says(
        gpu,
        "the GPU renderer cannot draw without the windowing library yet",
    );
    says(unknown("first"), known);
    says(unknown("strips"), known);
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 0);

    let none = Offer {
        popups: 0,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("first-none", none);
    let client = start_native(&compositor, "first");
    assert_eq!(client.line().as_deref(), Some("missing Toplevel"));
    Ok(())
}
