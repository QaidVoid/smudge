//! The ordinary windows that an app opens beside the surfaces of a desktop shell,
//! on a compositor that a check scripts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::process::ExitCode;

use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{Owner, RenderEffect};
use smudge_core::style::pct;
use smudge_core::widget::panel;
use smudge_core::window::{
    self, Capability, PopupPlace, SurfaceRole, ToplevelKind, WindowAttributes,
};
use smudge_platform::{RunUntil, WindowOptions, run_with};
use wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use wayland_server::Resource;

use crate::layers::{
    PLAIN, WIDE, answers_a_new_size_with_its_own_picture, exit, listen_for, monitor, offer, said,
    settle, shown, start_with, strip,
};
use crate::linux::Check;
use crate::scripted::{Desk, Offer, Scripted, Toplevel};
use crate::server::Client;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_window_opens_in_the_order_the_protocol_asks_for",
        a_window_opens_in_the_order_the_protocol_asks_for,
    ),
    (
        "a_window_takes_the_size_that_the_compositor_gives",
        a_window_takes_the_size_that_the_compositor_gives,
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
        "limits_that_contradict_each_other_do_not_end_the_app",
        limits_that_contradict_each_other_do_not_end_the_app,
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
fn wait_for_size(compositor: &Scripted, at: usize, size: (i32, i32)) {
    compositor.wait(&format!("never {size:?}"), move |desk| {
        let picture = desk.surfaces.get(at)?.picture.as_ref()?;
        (picture.size == size).then_some(())
    });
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
    let compositor = Scripted::start("told-twice", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open plain");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    answers_a_new_size_with_its_own_picture(&compositor, &mut client, 1, (300, 200));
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

fn a_window_that_starts_maximized_comes_back_to_its_size() -> Result<(), String> {
    let compositor = Scripted::start("starts-maximized", offer(&[PLAIN]));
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
}

/// Runs `act` in the window `name`.
fn within<T>(name: &str, act: impl FnOnce() -> T) -> T {
    let scope = SCOPES.with_borrow(|all| all[name].clone());
    scope.with(act)
}

/// Returns the attributes of the window `name`.
fn attributes(name: &str) -> WindowAttributes {
    let plain = WindowAttributes::new()
        .title("Settings")
        .app_id("org.example.shell")
        .size(Size::new(300.0, 200.0));
    let (least, most) = (Size::new(200.0, 100.0), Size::new(600.0, 500.0));
    match name {
        "bare" => plain.decorations(false),
        "fixed" => plain.resizable(false),
        "wrong" => plain.min_size(Size::new(400.0, 100.0)).max_size(least),
        "maximized" => plain.maximized(true),
        "covers" => plain.fullscreen(true).output(monitor("WIDE-1")),
        "elsewhere" => plain.output(monitor("WIDE-1")),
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
    let (stands, types, on) = (name.clone(), name.clone(), name);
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
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(Color::rgb(0, 0, 255))
        .focusable()
        .autofocus()
        .on_key(move |event| {
            if let (Key::Character(key), true) = (&event.key, event.pressed) {
                println!("{types} key '{key}'");
            }
            Handled::No
        })
}

/// Opens the window `name` from the code of the window `from`.
fn open(name: &str, from: &str) {
    let own = name.to_owned();
    let build = own.clone();
    let handle = within(from, || {
        window::open(attributes(name), move || content(build))
    });
    within("strip", || {
        RenderEffect::new(move || {
            let state = handle.state();
            if state.is_over() {
                println!("{own} {state:?}");
            }
        });
    });
}

/// Does what `line` says, and returns whether it is known.
fn follow(line: &str) -> bool {
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["open", name] => open(name, "strip"),
        ["open", name, from] => open(name, from),
        ["title", name, title] => within(name, || window::set_title(title)),
        ["take", name, output] => within(name, || window::set_output(monitor(output))),
        ["close", name] => within(name, window::close),
        _ => return false,
    }
    true
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let run_until = match name {
        "opens" => RunUntil::FirstWindowCloses,
        "opens-last" => RunUntil::LastWindowCloses,
        _ => return None,
    };
    let options = WindowOptions {
        window: strip(),
        run_until,
        ..WindowOptions::default()
    };
    let build = || {
        assert_eq!(
            window::supports(Capability::Toplevel),
            window::supports(Capability::Popup)
        );
        content(String::from("strip"))
    };
    Some(exit(run_with(options, build, |_| listen_for(follow))))
}
