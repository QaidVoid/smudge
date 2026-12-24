//! The connection that an app has for protocols of its own, on a compositor
//! that a check scripts.

use std::cell::RefCell;
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use rustix::io::{FdFlags, fcntl_setfd};
use smudge_core::element::Element;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::widget::Panel;
use smudge_platform::wayland::{self, wayland_client};
use smudge_platform::{WindowOptions, run_with};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_server::Resource;

use crate::keys::{enter as type_at, skip_to};
use crate::layers::{
    PLAIN, assert_says, enter as point_at, exit, listen_for, offer, said, settle, shown,
    start_with, strip, view, wakes,
};
use crate::linux::{Check, busy_ticks, this};
use crate::scripted::Scripted;
use crate::server::{BACKEND, Client};

/// How many requests are more than a socket holds.
const MANY: usize = 60_000;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "an_app_has_a_connection_of_its_own_once_it_asks",
        an_app_has_a_connection_of_its_own_once_it_asks,
    ),
    (
        "no_event_on_the_connection_of_the_app_names_a_window",
        no_event_on_the_connection_of_the_app_names_a_window,
    ),
    (
        "an_app_sleeps_until_its_own_connection_has_news",
        an_app_sleeps_until_its_own_connection_has_news,
    ),
    (
        "an_error_on_the_connection_of_the_app_ends_only_that",
        an_error_on_the_connection_of_the_app_ends_only_that,
    ),
    (
        "after_an_error_the_next_call_opens_another_connection",
        after_an_error_the_next_call_opens_another_connection,
    ),
    (
        "a_view_that_is_built_again_keeps_its_own_connection",
        a_view_that_is_built_again_keeps_its_own_connection,
    ),
    (
        "requests_wait_until_the_compositor_takes_them",
        requests_wait_until_the_compositor_takes_them,
    ),
    (
        "what_the_app_asks_for_as_it_ends_is_sent",
        what_the_app_asks_for_as_it_ends_is_sent,
    ),
    (
        "an_app_that_was_given_its_socket_has_no_other_connection",
        an_app_that_was_given_its_socket_has_no_other_connection,
    ),
    (
        "an_ordinary_first_window_leaves_the_app_a_connection_without_winit",
        an_ordinary_first_window_leaves_the_app_a_connection_without_winit,
    ),
];

/// Returns how many connections clients of `compositor` ever opened. Smudge opens
/// some itself.
fn opened(compositor: &Scripted) -> usize {
    compositor.with(|desk| desk.clients)
}

/// Starts a strip on `compositor`, and waits until it shows and has settled.
fn start(compositor: &Scripted) -> Client {
    let mut client = start_with(compositor, "own", |_| {});
    shown(compositor, 0);
    settle(compositor, &mut client);
    client
}

/// Lets `client` use its own connection, on which it makes a surface that is the
/// one numbered `at`.
fn connect(compositor: &Scripted, client: &mut Client, at: usize) {
    client.say("connect");
    skip_to(client, "connected");
    compositor.wait("no surface of its own", move |desk| {
        (desk.surfaces.len() == at + 1).then_some(())
    });
    settle(compositor, client);
}

/// Checks that `client` does not wake for two seconds. A loop that never sleeps
/// does not wake either, but it is busy.
fn assert_sleeps(client: &Client) {
    thread::sleep(Duration::from_millis(300));
    let process = format!("/proc/{}", client.id());
    let before = (wakes(client), busy_ticks(&process));
    thread::sleep(Duration::from_secs(2));
    assert_eq!(wakes(client), before.0);
    let ticks = busy_ticks(&process) - before.1;
    assert!(ticks < 20, "it was busy for {ticks} ticks");
}

fn an_app_has_a_connection_of_its_own_once_it_asks() -> Result<(), String> {
    let compositor = Scripted::start("own-asks", offer(&[PLAIN]));
    let mut client = start(&compositor);
    let before = opened(&compositor);
    client.say("step");
    settle(&compositor, &mut client);
    assert_eq!(opened(&compositor), before);
    connect(&compositor, &mut client, 1);
    assert_eq!(opened(&compositor), before + 1);
    client.say("again");
    assert_says(&client, &["the same: true"]);
    settle(&compositor, &mut client);
    assert_eq!(opened(&compositor), before + 1);
    assert!(client.finish());
    Ok(())
}

fn no_event_on_the_connection_of_the_app_names_a_window() -> Result<(), String> {
    let compositor = Scripted::start("own-apart", offer(&[PLAIN]));
    let mut client = start(&compositor);
    connect(&compositor, &mut client, 1);
    for (at, hears) in [(0, &[][..]), (1, &["own keyboard", "own pointer"][..])] {
        compositor.with(move |desk| {
            desk.type_at(at, type_at(&[]));
            desk.point(at, point_at(1, 5.0, 5.0));
        });
        assert_eq!(said(&compositor, &mut client), hears);
    }
    assert!(client.finish());
    Ok(())
}

fn an_app_sleeps_until_its_own_connection_has_news() -> Result<(), String> {
    let compositor = Scripted::start("own-sleeps", offer(&[PLAIN]));
    let mut client = start(&compositor);
    connect(&compositor, &mut client, 1);
    assert_sleeps(&client);
    compositor.with(|desk| desk.type_at(1, type_at(&[])));
    assert_says(&client, &["own keyboard"]);
    assert_sleeps(&client);
    assert!(client.finish());
    Ok(())
}

/// The compositor closes the socket only when it hears of a client again, so the
/// client has to settle before it can be seen to sleep beside a closed one.
fn an_error_on_the_connection_of_the_app_ends_only_that() -> Result<(), String> {
    let compositor = Scripted::start("own-breaks", offer(&[PLAIN]));
    let mut client = start(&compositor);
    connect(&compositor, &mut client, 1);
    let before = opened(&compositor);
    compositor.with(|desk| desk.surfaces[1].object.post_error(7_u32, "a check"));
    let (_, ended) = client.until(|line| line.starts_with("ended: "));
    let ended = ended.expect("the app hears of it");
    assert!(ended.starts_with("ended: Protocol error 7"), "{ended}");
    settle(&compositor, &mut client);
    assert_sleeps(&client);
    let presents = compositor.with(|desk| desk.surfaces[0].presents.len());
    client.say("step");
    compositor.wait("the strip draws no more", move |desk| {
        (desk.surfaces[0].presents.len() > presents).then_some(())
    });
    connect(&compositor, &mut client, 2);
    assert_eq!(opened(&compositor), before + 1);
    compositor.with(|desk| desk.type_at(2, type_at(&[])));
    assert_says(&client, &["own keyboard"]);
    assert!(client.finish());
    Ok(())
}

fn after_an_error_the_next_call_opens_another_connection() -> Result<(), String> {
    let compositor = Scripted::start("own-again", offer(&[PLAIN]));
    let mut client = start(&compositor);
    let before = opened(&compositor);
    client.say("break");
    assert_says(&client, &["broken: true", "another: true"]);
    settle(&compositor, &mut client);
    assert_eq!(opened(&compositor), before + 2);
    assert_sleeps(&client);
    assert!(client.finish());
    Ok(())
}

/// The scope that ends makes a surface too, so the one of the new view is the third
/// of its own.
fn a_view_that_is_built_again_keeps_its_own_connection() -> Result<(), String> {
    let compositor = Scripted::start("own-rebuilt", offer(&[PLAIN]));
    let mut client = start(&compositor);
    connect(&compositor, &mut client, 1);
    let before = opened(&compositor);
    connect(&compositor, &mut client, 3);
    assert_eq!(opened(&compositor), before);
    compositor.with(|desk| desk.type_at(3, type_at(&[])));
    assert_eq!(said(&compositor, &mut client), ["own keyboard"]);
    assert!(client.finish());
    Ok(())
}

fn requests_wait_until_the_compositor_takes_them() -> Result<(), String> {
    let compositor = Scripted::start("own-many", offer(&[PLAIN]));
    let mut client = start(&compositor);
    connect(&compositor, &mut client, 1);
    let before = compositor.with(|desk| desk.surfaces[1].trace.len());
    thread::scope(|scope| {
        scope.spawn(|| compositor.with(|_| thread::sleep(Duration::from_secs(1))));
        thread::sleep(Duration::from_millis(100));
        client.say("many");
    });
    compositor.wait("some requests are left", move |desk| {
        (desk.surfaces[1].trace.len() == before + MANY).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn what_the_app_asks_for_as_it_ends_is_sent() -> Result<(), String> {
    let compositor = Scripted::start("own-ends", offer(&[PLAIN]));
    let mut client = start(&compositor);
    connect(&compositor, &mut client, 1);
    assert!(client.finish());
    compositor.wait("no surface at the end", |desk| {
        (desk.surfaces.len() == 3).then_some(())
    });
    Ok(())
}

fn an_app_that_was_given_its_socket_has_no_other_connection() -> Result<(), String> {
    let compositor = Scripted::start("own-given", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "own-given", |_| {});
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    let before = opened(&compositor);
    client.say("connect");
    assert_says(&client, &["no connection"]);
    settle(&compositor, &mut client);
    assert_eq!(opened(&compositor), before);
    assert!(client.finish());
    Ok(())
}

fn an_ordinary_first_window_leaves_the_app_a_connection_without_winit() -> Result<(), String> {
    for (backend, has_one) in [("native", true), ("", false)] {
        let compositor = Scripted::start("own-window", offer(&[PLAIN]));
        let mut client = start_with(&compositor, "own-window", |command| {
            command.env(BACKEND, backend);
        });
        compositor.wait("no window shows", |desk| {
            let mut each = desk.surfaces.iter();
            each.any(|one| one.picture.is_some()).then_some(())
        });
        settle(&compositor, &mut client);
        let before = opened(&compositor);
        if has_one {
            connect(&compositor, &mut client, 1);
            compositor.with(|desk| desk.type_at(0, type_at(&[])));
            assert_eq!(said(&compositor, &mut client), [""; 0]);
            compositor.with(|desk| desk.type_at(1, type_at(&[])));
            assert_eq!(said(&compositor, &mut client), ["own keyboard"]);
        } else {
            client.say("connect");
            skip_to(&client, "no connection");
        }
        let more = opened(&compositor) - before;
        assert_eq!(more, usize::from(has_one), "{backend:?}");
        assert!(client.finish());
    }
    Ok(())
}

/// Says what the app hears on its own connection.
struct Own;

delegate_noop!(Own: ignore WlCompositor);
delegate_noop!(Own: ignore WlSeat);
delegate_noop!(Own: ignore WlSurface);
delegate_noop!(Own: ignore WlRegistry);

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

impl Dispatch<WlKeyboard, ()> for Own {
    fn event(
        _: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Enter { .. } = event {
            println!("own keyboard");
        }
    }
}

impl Dispatch<WlPointer, ()> for Own {
    fn event(
        _: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Enter { .. } = event {
            println!("own pointer");
        }
    }
}

/// Makes a surface on the connection of the app, and says what its devices hear
/// and when it ends. The scope makes another surface as it ends. Returns the first one.
fn use_connection() -> Option<WlSurface> {
    let connection = wayland::connection()?;
    let globals = registry_queue_init::<Own>(&connection);
    let (globals, mut queue) = globals.expect("the compositor answers");
    let handle = queue.handle();
    let compositor: WlCompositor = globals.bind(&handle, 4..=4, ()).expect("it has surfaces");
    let seat: WlSeat = globals.bind(&handle, 5..=9, ()).expect("it has a seat");
    seat.get_keyboard(&handle, ());
    seat.get_pointer(&handle, ());
    let surface = compositor.create_surface(&handle, ());
    let mut ended = false;
    wayland::on_events(move || {
        let _ = queue.dispatch_pending(&mut Own);
        if let (Err(error), false) = (queue.flush(), ended) {
            println!("ended: {error}");
            ended = true;
        }
    });
    Owner::on_cleanup(move || {
        compositor.create_surface(&handle, ());
    });
    Some(surface)
}

/// Asks for something that no compositor has, and says whether that ended the
/// connection and whether there is another one right away.
fn break_connection() {
    let connection = wayland::connection().expect("the compositor listens");
    let queue = connection.new_event_queue::<Own>();
    let registry = connection.display().get_registry(&queue.handle(), ());
    let _: WlCompositor = registry.bind(u32::MAX, 1, &queue.handle(), ());
    println!("broken: {}", connection.roundtrip().is_err());
    let next = wayland::connection();
    println!("another: {}", next.is_some_and(|next| next != connection));
}

/// Shows a strip that uses its own connection when a line of the input says so,
/// in a scope that takes the place of the one before.
fn shows() -> Element<Panel> {
    let left = RwSignal::new(0.0);
    let shown = left.clone();
    let owner = Owner::current().expect("a view has an owner");
    let surface = RefCell::new(None);
    let scope = RefCell::new(None::<Owner>);
    listen_for(move |line| {
        match line {
            "step" => left.update(|left| *left += 10.0),
            "connect" => {
                if let Some(before) = scope.take() {
                    before.cleanup();
                }
                let own = owner.with(|| {
                    let new = Owner::new();
                    let own = new.with(use_connection);
                    scope.replace(Some(new));
                    own
                });
                println!(
                    "{}",
                    if own.is_some() {
                        "connected"
                    } else {
                        "no connection"
                    }
                );
                surface.replace(own);
            }
            "again" => {
                let same = wayland::connection() == wayland::connection();
                println!("the same: {same}");
            }
            "break" => break_connection(),
            "many" => {
                let surface = surface.borrow();
                let surface: &WlSurface = surface.as_ref().expect("it is connected");
                (0..MANY).for_each(|_| surface.attach(None, 0, 0));
            }
            _ => return false,
        }
        true
    });
    view(&shown)
}

/// Starts the client "own" again with a socket that is connected already, and
/// without the name of one.
fn start_connected() -> ExitCode {
    let path = |name| PathBuf::from(std::env::var_os(name).expect("the check names it"));
    let socket = UnixStream::connect(path("XDG_RUNTIME_DIR").join(path("WAYLAND_DISPLAY")));
    let socket = socket.expect("the compositor listens");
    fcntl_setfd(&socket, FdFlags::empty()).expect("the socket is open");
    let failed = this("own")
        .env("WAYLAND_SOCKET", socket.into_raw_fd().to_string())
        .env_remove("WAYLAND_DISPLAY")
        .exec();
    println!("{failed}");
    ExitCode::FAILURE
}

/// Runs as the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    match name {
        "own" => Some(exit(run_with(strip(), shows, |_| {}))),
        "own-window" => Some(exit(run_with(WindowOptions::default(), shows, |_| {}))),
        "own-given" => Some(start_connected()),
        _ => None,
    }
}
