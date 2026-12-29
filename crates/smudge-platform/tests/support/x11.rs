//! Windows on an X server without a window manager.

use std::fs::File;
use std::process::{Command, ExitCode};

use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_core::window::{self, Cursor, WindowAttributes};
use smudge_platform::run_with;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    ConnectionExt as _, EventMask, GrabMode, GrabStatus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT,
};

pub(crate) use crate::bare::Bare;
use crate::keys::{A, skip_to};
use crate::layers::{exit, listen_for};
use crate::linux::{Check, keeps_to_its_monitor, this};
use crate::server::{Client, wait_for};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "an_animated_x11_window_keeps_to_its_monitor",
        an_animated_x11_window_keeps_to_its_monitor,
    ),
    (
        "an_x11_window_hears_the_mouse_and_the_keys",
        an_x11_window_hears_the_mouse_and_the_keys,
    ),
    (
        "an_x11_window_shows_the_cursor_of_the_app",
        an_x11_window_shows_the_cursor_of_the_app,
    ),
    (
        "an_x11_window_keeps_the_pointer",
        an_x11_window_keeps_the_pointer,
    ),
    (
        "an_x11_window_leaves_a_pointer_that_another_app_holds",
        an_x11_window_leaves_a_pointer_that_another_app_holds,
    ),
    (
        "an_x11_window_types_what_a_program_put_on_a_spare_key",
        an_x11_window_types_what_a_program_put_on_a_spare_key,
    ),
];

/// The place of the box that is a button, as the pointer sees it.
const BOX: (i16, i16) = (20, 20);

impl Bare {
    /// Returns the socket of the message bus of its clients.
    #[cfg(feature = "a11y")]
    pub(crate) fn bus(&self) -> std::path::PathBuf {
        self.session.bus()
    }

    /// Prepares the client `name` of this server.
    pub(crate) fn command(&self, name: &str) -> Command {
        self.client(&this(name))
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
/// after a line like it is left out, because a server can tell of a click of a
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

fn an_animated_x11_window_keeps_to_its_monitor() -> Result<(), String> {
    let bare = Bare::start("animated-x11")?;
    keeps_to_its_monitor(bare.command("animates-window"));
    Ok(())
}

fn an_x11_window_hears_the_mouse_and_the_keys() -> Result<(), String> {
    let bare = Bare::start("same-x11")?;
    let said = hear_all(&bare, Client::start(bare.command("hears")));
    let expected: Vec<_> = include_str!("x11_input.txt").lines().collect();
    assert_eq!(said, expected);
    Ok(())
}

fn an_x11_window_shows_the_cursor_of_the_app() -> Result<(), String> {
    let bare = Bare::start("cursor-x11")?;
    let mut client = Client::start(bare.command("hears"));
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

fn an_x11_window_keeps_the_pointer() -> Result<(), String> {
    let bare = Bare::start("lock-x11")?;
    let mut client = Client::start(bare.command("hears"));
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

fn an_x11_window_leaves_a_pointer_that_another_app_holds() -> Result<(), String> {
    let bare = Bare::start("refused-lock-x11")?;
    let errors = bare.session.temporary().join("errors");
    let mut command = bare.command("hears");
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
    let client = Client::start(bare.command("hears"));
    skip_to(&client, "ready");
    let window = wait_for(|| bare.windows().first().copied());
    bare.focus(window.expect("the window shows"));
    skip_to(&client, "focused true");
    let types = |character: char| {
        let wanted = format!("down '{character}' Some(\"{character}\")");
        let (before, last) = client.until(|line| line.starts_with(&wanted));
        assert!(last.is_some(), "no {wanted} in {before:#?}");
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
