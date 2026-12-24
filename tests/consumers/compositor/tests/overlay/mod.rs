//! An overlay that Smudge draws in a program of its own.

use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use smudge::commands::{self, KeyboardInteractivity, LayerAttributes, ShellLayer};
use smudge::core::input::{Handled, Key};
use smudge::prelude::*;

use crate::{BLUE, Desk, ESCAPE, LETTER, OUTPUT, RED};

/// The size of the overlay in the middle of the output.
const OVERLAY: (i32, i32) = (100, 60);

/// The program, which ends with the test.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Desk {
    /// Starts the overlay as a client that knows nothing of the session around the
    /// test.
    fn start_overlay(&mut self) -> Program {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("overlay");
        fs::create_dir_all(&folder).expect("the folder of the test");
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        self.compositor.connect(ours).expect("the client connects");
        let program = std::env::current_exe().expect("the test has a program");
        let child = Command::new(program)
            .args(["--exact", "overlay::the_program", "--ignored"])
            .env_clear()
            .env("HOME", &folder)
            .env("XDG_RUNTIME_DIR", &folder)
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}/bus", folder.display()),
            )
            .env("WAYLAND_SOCKET", "0")
            .stdin(OwnedFd::from(theirs))
            .spawn();
        Program(child.expect("the program starts"))
    }

    /// Runs the compositor until the middle of the output has this color.
    fn wait_for_middle(&mut self, color: [u8; 4]) {
        let middle = (OUTPUT.0 / 2, OUTPUT.1 / 2);
        let start = Instant::now();
        while self.area(middle, (1, 1)) != [color] {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "the middle never has the color {color:?}"
            );
            self.round(Duration::from_millis(1));
        }
    }
}

#[test]
fn an_overlay_of_smudge_has_the_keyboard_until_escape_closes_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let mut program = desk.start_overlay();
    desk.wait_for_middle(BLUE);
    assert_eq!(desk.shown(BLUE), {
        let left = (OUTPUT.0 - OVERLAY.0) / 2;
        let top = (OUTPUT.1 - OVERLAY.1) / 2;
        (left, top, left + OVERLAY.0, top + OVERLAY.1)
    });
    assert!(!desk.clients[0].told.has_keys, "the overlay has it alone");
    desk.key(LETTER);
    desk.wait_for_middle(RED);
    assert_eq!(desk.clients[0].told.keys, []);

    desk.key(ESCAPE);
    let start = Instant::now();
    let ended = loop {
        desk.round(Duration::from_millis(1));
        if let Some(ended) = program.0.try_wait().expect("the program is a child") {
            break ended;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "it never ends");
    };
    assert!(ended.success());
    desk.rest();
    assert!(desk.clients[0].told.has_keys, "the window has it again");
}

#[test]
#[ignore = "another test starts it as its client"]
fn the_program() {
    let [blue, green, red, _] = BLUE;
    let blue = Color::rgb(red, green, blue);
    let layer = LayerAttributes::new()
        .layer(ShellLayer::Overlay)
        .keyboard(KeyboardInteractivity::Exclusive);
    let attributes = WindowAttributes::new()
        .size(Size::new(OVERLAY.0 as f32, OVERLAY.1 as f32))
        .clear_color(blue)
        .layer(layer);
    let ended = run(attributes, move || {
        let typed = RwSignal::new(false);
        let shows = typed.clone();
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(move || {
                let [blue, green, red, _] = if shows.get() { RED } else { BLUE };
                Color::rgb(red, green, blue).into()
            })
            .focusable()
            .autofocus()
            .on_key(move |event| {
                match &event.key {
                    Key::Escape => commands::close(),
                    Key::Character(_) if event.pressed => typed.set(true),
                    _ => return Handled::No,
                }
                Handled::Yes
            })
    });
    ended.expect("the overlay runs");
}
