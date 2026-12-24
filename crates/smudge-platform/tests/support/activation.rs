//! Tokens for programs that a desktop shell starts, on a compositor that a check
//! scripts and on a real one.

use std::cell::RefCell;
use std::fs::File;
use std::os::fd::AsFd;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::element::Element;
use smudge_core::input::Handled;
use smudge_core::style::pct;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, Capability};
use smudge_platform::wayland::{self, wayland_client};
use smudge_platform::{RendererChoice, run_with};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_server::protocol::wl_keyboard::KeyState;
use wayland_server::protocol::wl_pointer::ButtonState;

use crate::keys::{KEYMAP, send_keymap};
use crate::layers::{PLAIN, WIDE, exit, hidden, listen_for, offer, said, settle, shown, strip};
use crate::linux::{Check, this};
use crate::scripted::{Offer, Scripted};
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_token_names_the_press_and_the_window_it_was_in",
        a_token_names_the_press_and_the_window_it_was_in,
    ),
    (
        "without_a_press_there_is_no_token",
        without_a_press_there_is_no_token,
    ),
    (
        "a_compositor_without_tokens_keeps_nobody_waiting",
        a_compositor_without_tokens_keeps_nobody_waiting,
    ),
    (
        "a_launcher_that_closes_gets_its_token",
        a_launcher_that_closes_gets_its_token,
    ),
    (
        "a_run_that_ends_waits_for_no_token",
        a_run_that_ends_waits_for_no_token,
    ),
    (
        "a_compositor_that_never_answers_is_given_up",
        a_compositor_that_never_answers_is_given_up,
    ),
    (
        "a_busy_app_still_gets_its_token",
        a_busy_app_still_gets_its_token,
    ),
    (
        "a_program_gets_its_own_token_and_no_other",
        a_program_gets_its_own_token_and_no_other,
    ),
    (
        "a_started_program_comes_to_the_front",
        a_started_program_comes_to_the_front,
    ),
];

/// Starts a launcher on `compositor` with a strip on each monitor, and waits
/// until they show.
fn start(compositor: &Scripted) -> Client {
    let mut command = compositor.client(&this("launcher"));
    command.env("XDG_ACTIVATION_TOKEN", "of the launcher");
    command.env("DESKTOP_STARTUP_ID", "of the launcher");
    let client = Client::start(command);
    let screens = compositor.with(|desk| desk.screens());
    for at in 0..screens {
        shown(compositor, at);
    }
    client
}

/// Clicks with the serials 21 and 22 on the strip numbered `at`, and types a key
/// with the serial 30 in between.
fn click(compositor: &Scripted, at: usize) {
    compositor.with(move |desk| {
        desk.point(at, |pointer, surface| pointer.enter(20, surface, 9.0, 5.0));
        desk.point(at, |pointer, _| {
            pointer.button(21, 0, 0x110, ButtonState::Pressed);
        });
        desk.type_at(at, |keyboard, _| keyboard.key(30, 0, 30, KeyState::Pressed));
        desk.type_at(at, |keyboard, _| {
            keyboard.key(31, 0, 30, KeyState::Released);
        });
        desk.point(at, |pointer, _| {
            pointer.button(22, 0, 0x110, ButtonState::Released);
        });
        desk.point(at, |pointer, surface| pointer.leave(23, surface));
    });
}

/// Tells `client` what to do on the next event of a kind.
fn arm(compositor: &Scripted, client: &mut Client, line: &str) {
    client.say(line);
    settle(compositor, client);
}

fn a_token_names_the_press_and_the_window_it_was_in() -> Result<(), String> {
    let compositor = Scripted::start("tokens", offer(&[PLAIN, WIDE]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(1, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
    });
    let each = [("down", 0, 21), ("up", 1, 21), ("key", 1, 30)];
    for (number, (on, at, serial)) in each.into_iter().enumerate() {
        arm(&compositor, &mut client, &format!("on {on} asks"));
        click(&compositor, at);
        let answer = client.line();
        let wanted = format!("{on}: Ok(\"token {number}\")");
        assert_eq!(answer.as_deref(), Some(wanted.as_str()));
        let (press, surface, app_id) = compositor.with(move |desk| {
            let token = &desk.tokens[number];
            (token.press, token.surface, token.app_id.clone())
        });
        assert_eq!(press, Some((0, serial)), "on {on}");
        assert_eq!(surface, Some(at), "on {on}");
        assert_eq!(app_id.as_deref(), Some("org.example.Editor"), "on {on}");
    }
    assert!(client.finish());
    Ok(())
}

fn without_a_press_there_is_no_token() -> Result<(), String> {
    let compositor = Scripted::start("no-press", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("now asks");
    assert_eq!(client.line().as_deref(), Some("now: Err(NoPress)"));
    arm(&compositor, &mut client, "on up asks");
    compositor.with(|desk| {
        desk.point(0, |pointer, surface| pointer.enter(20, surface, 9.0, 5.0));
        for (serial, state) in [(21, ButtonState::Pressed), (22, ButtonState::Released)] {
            desk.point(0, move |pointer, _| pointer.button(serial, 0, 0x110, state));
        }
        desk.unplug_seat();
    });
    assert_eq!(client.line().as_deref(), Some("up: Err(NoPress)"));
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.tokens.len()), 0);
    assert!(client.finish());
    Ok(())
}

fn a_compositor_without_tokens_keeps_nobody_waiting() -> Result<(), String> {
    let offer = Offer {
        tokens: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("no-tokens", offer);
    let mut client = start(&compositor);
    client.say("support");
    assert_eq!(client.line().as_deref(), Some("tokens: false"));
    arm(&compositor, &mut client, "on up asks");
    click(&compositor, 0);
    assert_eq!(client.line().as_deref(), Some("up: Err(Unsupported)"));
    assert!(client.finish());
    Ok(())
}

fn a_launcher_that_closes_gets_its_token() -> Result<(), String> {
    let compositor = Scripted::start("closes", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("support");
    assert_eq!(client.line().as_deref(), Some("tokens: true"));
    compositor.with(|desk| desk.holds_tokens = true);
    arm(&compositor, &mut client, "on up closes");
    click(&compositor, 0);
    compositor.wait("the launcher stays", |desk| {
        (desk.open().count() == 0).then_some(())
    });
    compositor.with(|desk| desk.hand_out(0));
    assert_eq!(client.line().as_deref(), Some("up: Ok(\"token 0\")"));
    let surface = compositor.with(|desk| desk.tokens[0].surface);
    assert_eq!(surface, Some(0));
    assert!(client.finish());
    Ok(())
}

fn a_run_that_ends_waits_for_no_token() -> Result<(), String> {
    let compositor = Scripted::start("quits", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.holds_tokens = true);
    arm(&compositor, &mut client, "on up quits");
    click(&compositor, 0);
    assert_eq!(client.line().as_deref(), Some("up: Err(Unanswered)"));
    assert_eq!(client.line().as_deref(), Some("ended"));
    Ok(())
}

fn a_compositor_that_never_answers_is_given_up() -> Result<(), String> {
    let compositor = Scripted::start("silent", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.holds_tokens = true);
    arm(&compositor, &mut client, "on up asks");
    let clicked = Instant::now();
    click(&compositor, 0);
    assert_eq!(client.line().as_deref(), Some("up: Err(Unanswered)"));
    assert!(clicked.elapsed() >= Duration::from_secs(1), "too early");
    compositor.wait("it waits still", |desk| {
        (!desk.tokens[0].is_awaited()).then_some(())
    });
    compositor.with(|desk| {
        desk.hand_out(0);
        desk.holds_tokens = false;
    });
    assert_eq!(said(&compositor, &mut client), Vec::<String>::new());
    arm(&compositor, &mut client, "on up asks");
    click(&compositor, 0);
    assert_eq!(client.line().as_deref(), Some("up: Ok(\"token 1\")"));
    assert!(client.finish());
    Ok(())
}

fn a_busy_app_still_gets_its_token() -> Result<(), String> {
    let compositor = Scripted::start("busy", offer(&[PLAIN]));
    let mut client = start(&compositor);
    arm(&compositor, &mut client, "on up naps");
    click(&compositor, 0);
    assert_eq!(client.line().as_deref(), Some("up: Ok(\"token 0\")"));
    assert!(client.finish());
    Ok(())
}

fn a_program_gets_its_own_token_and_no_other() -> Result<(), String> {
    let compositor = Scripted::start("programs", offer(&[PLAIN]));
    let mut client = start(&compositor);
    arm(&compositor, &mut client, "on up starts");
    click(&compositor, 0);
    assert_eq!(client.line().as_deref(), Some("up: Ok(\"token 0\")"));
    let program = client.line();
    assert_eq!(
        program.as_deref(),
        Some("started with [Some(\"token 0\"), None]")
    );
    client.say("now starts");
    assert_eq!(client.line().as_deref(), Some("now: Err(NoPress)"));
    assert_eq!(client.line().as_deref(), Some("started with [None, None]"));
    assert!(client.finish());
    Ok(())
}

fn a_started_program_comes_to_the_front() -> Result<(), String> {
    let needs = [("zwlr_layer_shell_v1", 4), ("xdg_activation_v1", 1)];
    let session = Wayland::start("front", &needs)?;
    let mut program = Client::start(session.client(&this("front")));
    let mut becomes = |token: Option<&str>, wanted: &str| {
        let mut last = None;
        if let Some(token) = token {
            program.say(token);
            last = program.line();
        }
        let found = wait_for(|| {
            program.say("look");
            last = program.line();
            (last.as_deref() == Some(wanted)).then_some(())
        });
        assert!(found.is_some(), "{last:?} instead of {wanted}");
    };
    becomes(None, "active");
    let other = Client::start(session.client(&this("window")));
    becomes(None, "inactive");

    let mut launcher = Client::start(session.client(&this("launcher")));
    launcher.say("on up starts");
    let shows = wait_for(|| {
        let pictures = session.pictures();
        let there = |one: &Picture| one.pixels[(12 * one.size.0 + 20) as usize] == [255; 3];
        pictures.iter().all(there).then_some(())
    });
    assert!(shows.is_some(), "no launcher shows");
    session.click(20, 12);
    let started = |line: &str| {
        let token = line.strip_prefix("started with [Some(\"")?;
        token.strip_suffix("\"), None]").map(String::from)
    };
    let (before, line) = launcher.until(|line| started(line).is_some());
    let token = line.as_deref().and_then(started);
    let token = token.unwrap_or_else(|| panic!("no program after {before:#?}"));

    becomes(Some("a token of nobody"), "inactive");
    becomes(Some(&token), "active");
    assert!(launcher.finish());
    assert!(other.finish());
    assert!(program.finish());
    Ok(())
}

thread_local! {
    /// The event that the launcher waits for, and what it does then.
    static ARMED: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// Does what waits for `event`, once.
fn happens(event: &str) {
    let armed = ARMED.with_borrow_mut(|armed| armed.take_if(|(on, _)| on == event));
    if let Some((_, deed)) = armed {
        ask(event, &deed);
    }
}

/// Asks for a token on `event`, and says what came of it.
fn ask(event: &str, deed: &str) {
    let (on, starts) = (event.to_owned(), deed == "starts");
    wayland::request_token(Some("org.example\0.Editor"), move |token| {
        println!("{on}: {token:?}");
        if starts {
            let mut program = this("tells");
            wayland::pass_token(&mut program, token.ok().as_deref());
            let ended = program.status();
            assert!(ended.is_ok_and(|status| status.success()));
        }
    });
    match deed {
        "closes" => window::close(),
        "quits" => window::quit(),
        "naps" => thread::sleep(Duration::from_millis(1500)),
        _ => {}
    }
}

/// Opens a strip on each monitor that does what the check says.
fn strips() -> Element<Panel> {
    for output in window::outputs() {
        let _ = window::open(strip().output(output.id), || {
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .on_pointer_down(|_| happens("down"))
                .on_pointer_up(|_| happens("up"))
                .on_pointer_move(|_| happens("move"))
                .on_long_press(|_| happens("long"))
                .focusable()
                .autofocus()
                .on_key(|event| {
                    if event.pressed {
                        happens("key");
                    }
                    Handled::No
                })
        });
    }
    panel()
}

fn follow(line: &str) -> bool {
    let words: Vec<_> = line.split(' ').collect();
    match words[..] {
        ["on", event, deed] => ARMED.set(Some((event.to_owned(), deed.to_owned()))),
        ["now", deed] => ask("now", deed),
        ["support"] => println!("tokens: {}", window::supports(Capability::Activate)),
        _ => return false,
    }
    true
}

/// A window without Smudge, which knows whether it is the active one.
#[derive(Default)]
struct Front {
    active: bool,
    configured: Option<u32>,
}

delegate_noop!(Front: WlCompositor);
delegate_noop!(Front: WlShmPool);
delegate_noop!(Front: XdgActivationV1);
delegate_noop!(Front: ignore WlBuffer);
delegate_noop!(Front: ignore WlShm);
delegate_noop!(Front: ignore WlSurface);

impl Dispatch<WlRegistry, GlobalListContents> for Front {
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

impl Dispatch<XdgWmBase, ()> for Front {
    fn event(
        _: &mut Self,
        shell: &XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for Front {
    fn event(
        front: &mut Self,
        _: &XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            front.configured = Some(serial);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Front {
    fn event(
        front: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { states, .. } = event {
            let active = (xdg_toplevel::State::Activated as u32).to_ne_bytes();
            front.active = states.as_chunks().0.contains(&active);
        }
    }
}

/// Shows a window, and asks for the front with every token that the check says.
fn front() -> Result<(), Box<dyn std::error::Error>> {
    const SIDE: i32 = 100;
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Front>(&connection)?;
    let handle = queue.handle();
    let compositor: WlCompositor = globals.bind(&handle, 1..=1, ())?;
    let shm: WlShm = globals.bind(&handle, 1..=1, ())?;
    let shell: XdgWmBase = globals.bind(&handle, 1..=1, ())?;
    let activation: XdgActivationV1 = globals.bind(&handle, 1..=1, ())?;

    let surface = compositor.create_surface(&handle, ());
    let shown = shell.get_xdg_surface(&surface, &handle, ());
    let window = shown.get_toplevel(&handle, ());
    window.set_title(String::from("In front"));
    surface.commit();

    let bytes = SIDE * SIDE * 4;
    let path = std::path::Path::new(&std::env::var("XDG_RUNTIME_DIR")?).join("front");
    std::fs::write(&path, vec![0xff; bytes as usize])?;
    let memory = File::options().read(true).write(true).open(path)?;
    let pool = shm.create_pool(memory.as_fd(), bytes, &handle, ());
    let format = wl_shm::Format::Xrgb8888;
    let buffer = pool.create_buffer(0, SIDE, SIDE, SIDE * 4, format, &handle, ());

    let mut front = Front::default();
    let mut look = || {
        for _ in 0..2 {
            queue.roundtrip(&mut front)?;
            if let Some(serial) = front.configured.take() {
                shown.ack_configure(serial);
                surface.attach(Some(&buffer), 0, 0);
                surface.commit();
            }
        }
        println!("{}", if front.active { "active" } else { "inactive" });
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    for line in std::io::stdin().lines() {
        match line?.as_str() {
            "" => break,
            "look" => look()?,
            token => {
                activation.activate(token.to_owned(), &surface);
                look()?;
            }
        }
    }
    Ok(())
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    match name {
        "launcher" => {
            let options = hidden(RendererChoice::Cpu);
            Some(exit(run_with(options, strips, |_| listen_for(follow))))
        }
        "tells" => {
            let names = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];
            println!(
                "started with {:?}",
                names.map(|name| std::env::var(name).ok())
            );
            Some(ExitCode::SUCCESS)
        }
        "front" => {
            let ended = front();
            if let Err(error) = &ended {
                println!("{error}");
            }
            Some(ExitCode::from(u8::from(ended.is_err())))
        }
        _ => None,
    }
}
