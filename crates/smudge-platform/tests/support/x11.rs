//! Windows on an X server: the one beside the compositor, and one without a window
//! manager, whose mouse and keyboard a check moves itself.

use std::fs::File;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode};

use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_core::window::{self, Cursor, WindowAttributes};
use smudge_platform::run_with;
use x11rb::connection::Connection as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, EventMask, GrabMode,
    GrabStatus, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::{DefaultStream, RustConnection};

use crate::keys::{A, skip_to};
use crate::layers::{exit, listen_for};
use crate::linux::{Check, this};
use crate::server::{BACKEND, Client, Server, Wayland, wait_for};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "the_mouse_and_the_keys_say_the_same_in_x11_windows_with_and_without_winit",
        the_mouse_and_the_keys_say_the_same_in_x11_windows_with_and_without_winit,
    ),
    (
        "an_x11_window_without_winit_shows_the_cursor_of_the_app",
        an_x11_window_without_winit_shows_the_cursor_of_the_app,
    ),
    (
        "an_x11_window_without_winit_keeps_the_pointer",
        an_x11_window_without_winit_keeps_the_pointer,
    ),
    (
        "an_x11_window_without_winit_leaves_a_pointer_that_another_app_holds",
        an_x11_window_without_winit_leaves_a_pointer_that_another_app_holds,
    ),
    (
        "an_x11_window_types_what_a_program_put_on_a_spare_key",
        an_x11_window_types_what_a_program_put_on_a_spare_key,
    ),
];

/// The number of the X server without a window manager.
const DISPLAY: &str = ":7";

/// The variable with another program to use as that server, and its arguments. Its screen
/// has 800 by 600 pixels.
const SERVER: &str = "SMUDGE_X_SERVER";

/// The place of the box that is a button, as the pointer sees it.
const BOX: (i16, i16) = (20, 20);

/// An X server without a window manager.
pub(crate) struct Bare {
    session: Wayland,
    _server: Server,
    pub(crate) connection: RustConnection,
    pub(crate) root: Window,
}

impl Bare {
    pub(crate) fn start(name: &str) -> Result<Bare, String> {
        let session = Wayland::start(name, &[("zwlr_layer_shell_v1", 4)])?;
        let words = std::env::var(SERVER);
        let words = words.unwrap_or_else(|_| String::from("Xwayland -geometry 800x600"));
        let mut words = words.split_whitespace();
        let mut server = Command::new(words.next().ok_or("the server has no name")?);
        server.args([DISPLAY, "-noreset", "-ac"]).args(words);
        let server = session.serve(&server, "bare.log")?;
        let socket = session.temporary().join(".X11-unix/X7");
        let stream = wait_for(|| UnixStream::connect(&socket).ok());
        let stream = stream.ok_or("Xwayland takes no connection")?;
        let (stream, _) =
            DefaultStream::from_unix_stream(stream).map_err(|error| error.to_string())?;
        let connection = RustConnection::connect_to_stream(stream, 0);
        let connection = connection.map_err(|error| error.to_string())?;
        let root = connection.setup().roots[0].root;
        connection
            .xfixes_query_version(5, 0)
            .map_err(|error| error.to_string())?;
        Ok(Bare {
            session,
            _server: server,
            connection,
            root,
        })
    }

    /// Returns the socket of the message bus of its clients.
    #[cfg(feature = "a11y")]
    pub(crate) fn bus(&self) -> std::path::PathBuf {
        self.session.bus()
    }

    /// Prepares the client `name` of this server.
    pub(crate) fn command(&self, name: &str, native: bool) -> Command {
        let mut command = self
            .session
            .x11_client(&this(name))
            .expect("the compositor has an X server");
        command.env("DISPLAY", DISPLAY);
        command.env(BACKEND, if native { "native" } else { "" });
        command
    }

    /// Does what a mouse or a keyboard does.
    pub(crate) fn fake(&self, kind: u8, detail: u8, (x, y): (i16, i16)) {
        let fake = self
            .connection
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0);
        fake.expect("the server listens")
            .check()
            .expect("the server has XTEST");
    }

    pub(crate) fn point(&self, x: i16, y: i16) {
        self.fake(MOTION_NOTIFY_EVENT, 0, (x, y));
    }

    pub(crate) fn click(&self, button: u8) {
        self.fake(BUTTON_PRESS_EVENT, button, (0, 0));
        self.fake(BUTTON_RELEASE_EVENT, button, (0, 0));
    }

    /// Presses and releases the key that Linux numbers `code`.
    pub(crate) fn key(&self, code: u32) {
        let code = code as u8 + 8;
        self.fake(KEY_PRESS_EVENT, code, (0, 0));
        self.fake(KEY_RELEASE_EVENT, code, (0, 0));
    }

    /// Returns the windows of apps, the lowest one first.
    pub(crate) fn windows(&self) -> Vec<Window> {
        let tree = self.connection.query_tree(self.root);
        let tree = tree.expect("the server listens").reply();
        let children = tree.expect("the root window is there").children;
        let named = |window: &Window| {
            let kind = AtomEnum::STRING;
            let class = AtomEnum::WM_CLASS;
            let class = self
                .connection
                .get_property(false, *window, class, kind, 0, 1);
            let attributes = self.connection.get_window_attributes(*window);
            let shows = attributes.ok().and_then(|sent| sent.reply().ok());
            let shows = shows.is_some_and(|own| u8::from(own.map_state) == 2);
            shows && class.ok().is_some_and(|sent| sent.reply().is_ok())
        };
        children.into_iter().filter(named).collect()
    }

    /// Gives the keyboard to `window`, as a window manager does.
    pub(crate) fn focus(&self, window: Window) {
        let focus =
            self.connection
                .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME);
        let focus = focus.expect("the server listens").check();
        focus.expect("the window shows");
    }

    /// Returns how many pixels of the cursor somebody sees, and its size.
    fn cursor(&self) -> (usize, (u16, u16)) {
        let image = self.connection.xfixes_get_cursor_image();
        let image = image.expect("the server listens").reply();
        let image = image.expect("the pointer has a cursor");
        let seen = image.cursor_image.iter().filter(|pixel| **pixel >> 24 > 0);
        (seen.count(), (image.width, image.height))
    }

    /// Returns where the pointer is on the root window.
    fn pointer(&self) -> (i16, i16) {
        let place = self.connection.query_pointer(self.root);
        let place = place.expect("the server listens").reply();
        let place = place.expect("the server has a pointer");
        (place.root_x, place.root_y)
    }
}

/// Returns the lines that `client` says for all that a mouse and a keyboard do. One
/// after a line like it is left out, because the windowing library tells of a click of a
/// wheel twice where the device has no other wheel.
fn hear_all(bare: &Bare, client: Client) -> Vec<String> {
    skip_to(&client, "ready");
    let shown = wait_for(|| bare.windows().first().copied());
    let window = shown.expect("the window shows");
    bare.point(300, 300);
    bare.point(BOX.0, BOX.1);
    skip_to(&client, "over true");
    bare.focus(window);
    skip_to(&client, "focused true");
    bare.point(BOX.0 + 1, BOX.1);
    skip_to(&client, "moved 21 20");
    bare.click(1);
    bare.point(BOX.0 + 5, BOX.1 + 3);
    for button in [3, 2, 8, 9, 4, 5, 6, 7, 1] {
        bare.click(button);
    }
    for code in [A, 28, 42, 103] {
        bare.key(code);
    }
    bare.fake(KEY_PRESS_EVENT, 42 + 8, (0, 0));
    bare.key(A);
    bare.click(5);
    bare.fake(KEY_RELEASE_EVENT, 42 + 8, (0, 0));
    bare.point(300, 300);
    bare.point(BOX.0, BOX.1);
    bare.key(1);
    let (mut lines, last) = client.until(|line| line.starts_with("up Escape"));
    assert!(last.is_some(), "{lines:#?}");
    lines.dedup();
    assert!(client.finish(), "the client ended with an error");
    lines
}

fn the_mouse_and_the_keys_say_the_same_in_x11_windows_with_and_without_winit() -> Result<(), String>
{
    let bare = Bare::start("same-x11")?;
    let said = [false, true].map(|native| {
        let client = Client::start(bare.command("hears", native));
        let lines = hear_all(&bare, client);
        let gone = wait_for(|| bare.windows().is_empty().then_some(()));
        assert!(gone.is_some(), "the window stays");
        lines
    });
    let [expected, said] = said;
    assert_eq!(said, expected);
    for known in [
        "clicked",
        "wheel 0 40",
        "wheel -40 0",
        "down 'A' Some(\"A\")",
        "over false",
    ] {
        assert!(
            said.iter().any(|line| line.contains(known)),
            "no {known} in {said:#?}"
        );
    }
    Ok(())
}

fn an_x11_window_without_winit_shows_the_cursor_of_the_app() -> Result<(), String> {
    let bare = Bare::start("cursor-x11")?;
    let mut client = Client::start(bare.command("hears", true));
    skip_to(&client, "ready");
    bare.point(BOX.0, BOX.1);
    skip_to(&client, "over true");
    let shows = |wanted: &str, is: &dyn Fn(usize) -> bool| {
        let seen = wait_for(|| is(bare.cursor().0).then_some(()));
        assert!(seen.is_some(), "{wanted}: {:?}", bare.cursor());
    };
    shows("a cursor", &|seen| seen > 0);
    client.say("hide");
    shows("no cursor", &|seen| seen == 0);
    client.say("show");
    shows("a cursor again", &|seen| seen > 0);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_window_without_winit_keeps_the_pointer() -> Result<(), String> {
    let bare = Bare::start("lock-x11")?;
    let mut client = Client::start(bare.command("hears", true));
    skip_to(&client, "ready");
    bare.point(BOX.0, BOX.1);
    skip_to(&client, "over true");
    bare.focus(bare.windows()[0]);
    skip_to(&client, "focused true");
    client.say("lock");
    let hidden = wait_for(|| (bare.cursor().0 == 0).then_some(()));
    assert!(hidden.is_some(), "the cursor shows: {:?}", bare.cursor());
    let relative = |x, y| bare.fake(MOTION_NOTIFY_EVENT, 1, (x, y));
    for _ in 0..200 {
        relative(5, 0);
    }
    let mut left = 1000.0;
    let (lines, last) = client.until(|line| {
        if let Some(by) = line.strip_prefix("by ") {
            left -= by.parse::<f32>().expect("a number");
        }
        left <= 0.0
    });
    assert!(last.is_some(), "{left} left of {lines:#?}");
    let place = bare.pointer();
    assert!(place.0 < 200 && place.1 < 100, "it left to {place:?}");
    client.say("free");
    let shows = wait_for(|| (bare.cursor().0 > 0).then_some(()));
    assert!(shows.is_some(), "the cursor stays hidden");
    bare.point(300, 300);
    assert_eq!(bare.pointer(), (300, 300));
    skip_to(&client, "over false");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_window_without_winit_leaves_a_pointer_that_another_app_holds() -> Result<(), String> {
    let bare = Bare::start("refused-lock-x11")?;
    let errors = bare.session.temporary().join("errors");
    let mut command = bare.command("hears", true);
    command.stderr(File::create(&errors).map_err(|error| error.to_string())?);
    let mut client = Client::start(command);
    skip_to(&client, "ready");
    bare.point(BOX.0, BOX.1);
    skip_to(&client, "over true");
    bare.focus(bare.windows()[0]);
    skip_to(&client, "focused true");
    let mode = GrabMode::ASYNC;
    let (nothing, now) = (x11rb::NONE, x11rb::CURRENT_TIME);
    let grab = bare.connection.grab_pointer(
        false,
        bare.root,
        EventMask::NO_EVENT,
        mode,
        mode,
        nothing,
        nothing,
        now,
    );
    let grab = grab.expect("the server listens").reply();
    let status = grab.expect("the server has a pointer").status;
    assert_eq!(status, GrabStatus::SUCCESS);
    client.say("lock");
    let said = || {
        let text = std::fs::read_to_string(&errors).unwrap_or_default();
        text.matches("does not lock the pointer").count()
    };
    let refused = wait_for(|| (said() > 0).then_some(()));
    assert!(refused.is_some(), "nothing tells why");
    assert!(bare.cursor().0 > 0, "the cursor hides");
    bare.point(300, 300);
    assert_eq!(bare.pointer(), (300, 300));
    client.say("free");
    assert!(client.finish(), "the client ended with an error");
    assert_eq!(said(), 1);
    Ok(())
}

/// A program that types for the person puts characters of other layouts on a key that
/// the keyboard does not have.
fn an_x11_window_types_what_a_program_put_on_a_spare_key() -> Result<(), String> {
    const SPARE: u32 = 0;
    const SHIFT: u8 = 42 + 8;
    let bare = Bare::start("spare-x11")?;
    for native in [false, true] {
        let client = Client::start(bare.command("hears", native));
        skip_to(&client, "ready");
        let window = wait_for(|| bare.windows().first().copied());
        bare.focus(window.expect("the window shows"));
        skip_to(&client, "focused true");
        let types = |character: char| {
            let wanted = format!("down '{character}' Some(\"{character}\")");
            let (before, last) = client.until(|line| line.starts_with(&wanted));
            assert!(
                last.is_some(),
                "no {wanted} in {before:#?}, native {native}"
            );
        };
        for [small, large] in [['ж', 'Ж'], ['é', 'É']] {
            let keysyms = [small, large].map(|one| 0x0100_0000 | u32::from(one));
            bare.connection
                .change_keyboard_mapping(1, SPARE as u8 + 8, 2, &keysyms)
                .expect("the server listens")
                .check()
                .expect("the server has the key");
            bare.key(SPARE);
            types(small);
            bare.fake(KEY_PRESS_EVENT, SHIFT, (0, 0));
            bare.key(SPARE);
            bare.fake(KEY_RELEASE_EVENT, SHIFT, (0, 0));
            types(large);
        }
        assert!(client.finish(), "the client ended with an error");
        let gone = wait_for(|| bare.windows().is_empty().then_some(()));
        assert!(gone.is_some(), "the window stays");
    }
    Ok(())
}

/// Prints all that it hears of the mouse and the keyboard.
fn hears() -> ExitCode {
    let locks = RwSignal::new(false);
    let cursor = RwSignal::new(Cursor::Default);
    let (locked, shown) = (locks.clone(), cursor.clone());
    let build = move || {
        let at = |what: &'static str| move |at: Point| println!("{what} {} {}", at.x, at.y);
        println!("ready");
        RenderEffect::new(|| println!("focused {}", window::focused()));
        panel()
            .size(Size::new(200.0, 100.0))
            .background(Color::WHITE)
            .child(
                panel()
                    .width(px(60.0))
                    .height(px(60.0))
                    .background(Color::BLACK)
                    .cursor(move || Some(shown.get()))
                    .lock_pointer(locked)
                    .on_hover(|inside| println!("over {inside}"))
                    .on_pointer_down(at("at"))
                    .on_pointer_move(at("moved"))
                    .on_pointer_up(at("lifted"))
                    .on_pointer_motion(|by| println!("by {}", by.x))
                    .on_press(|| println!("clicked")),
            )
            .width(pct(100.0))
            .on_button_down(|event| {
                println!("button down {event:?}");
                Handled::Yes
            })
            .on_button_up(|event| println!("button up {event:?}"))
            .on_wheel(|by| {
                println!("wheel {} {}", by.x + 0.0, by.y + 0.0);
                Handled::Yes
            })
            .on_key(|event| {
                let way = if event.pressed { "down" } else { "up" };
                let key = match &event.key {
                    Key::Character(text) => format!("'{text}'"),
                    named => format!("{named:?}"),
                };
                if !event.repeat {
                    println!("{way} {key} {:?} {:?}", event.text, event.modifiers);
                }
                Handled::Yes
            })
            .autofocus()
    };
    let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
    exit(run_with(attributes, build, move |_| {
        listen_for(move |line| {
            match line {
                "lock" => locks.set(true),
                "free" => locks.set(false),
                "hide" => cursor.set(Cursor::Hidden),
                "show" => cursor.set(Cursor::Text),
                _ => return false,
            }
            true
        });
    }))
}

/// Runs the client `name`, if it is one of these.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    (name == "hears").then(hears)
}
