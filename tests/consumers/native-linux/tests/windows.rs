//! The app in a headless session, which needs labwc and bwrap and is skipped
//! without them. `SMUDGE_LABWC` names another program for labwc.

#![cfg(all(target_os = "linux", any(feature = "wayland", feature = "x11")))]
#![allow(clippy::print_stdout, reason = "a skipped test tells why")]

#[allow(dead_code, reason = "other tests need the rest")]
#[path = "../../../../crates/smudge-platform/tests/support/server.rs"]
mod server;

use std::process::Command;

use server::{Client, Wayland, required};

/// The libraries of the window systems, by the start of their names.
const LIBRARIES: [&str; 6] = [
    "libwayland",
    "libxkbcommon",
    "libX",
    "libxcb",
    "libdecor",
    "libffi",
];

/// Runs `check` in a session with the app as its client on Wayland and on X11.
fn in_session(name: &str, check: impl FnOnce(Command, Command)) {
    let program = Command::new(env!("CARGO_BIN_EXE_consumer-native-linux"));
    let clients = Wayland::start(name, &[]).and_then(|session| {
        let clients = (session.client(&program), session.x11_client(&program)?);
        Ok((session, clients))
    });
    match clients {
        Ok((_session, (wayland, x11))) => check(wayland, x11),
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => println!("skipped: {reason}"),
    }
}

/// Checks that the window of `command` shows without a library of a window system.
fn shows_alone(command: Command) {
    let app = Client::start(command);
    let (loaded, shown) = app.until(|line| line == "shown");
    assert!(shown.is_some(), "the window shows no frame");
    assert!(loaded.iter().any(|line| line.starts_with("loaded libc.so")));
    let window_system: Vec<_> = loaded
        .iter()
        .filter_map(|line| line.strip_prefix("loaded "))
        .filter(|name| LIBRARIES.iter().any(|library| name.starts_with(library)))
        .collect();
    assert!(window_system.is_empty(), "{window_system:?}");
    assert!(app.finish(), "the app ended with an error");
}

/// Checks that the run of `command` ends with an error that says `why`.
#[cfg(not(all(feature = "wayland", feature = "x11")))]
fn refuses(mut command: Command, why: &str) {
    let ended = command.output().expect("the app starts");
    let said = String::from_utf8_lossy(&ended.stderr);
    assert!(!ended.status.success(), "a window opened");
    assert!(said.contains(why), "{said}");
}

#[cfg(feature = "wayland")]
#[test]
fn a_wayland_window_loads_no_library_of_a_window_system() {
    in_session("native-wayland", |wayland, _| shows_alone(wayland));
}

#[cfg(feature = "x11")]
#[test]
fn an_x11_window_loads_no_library_of_a_window_system() {
    in_session("native-x11", |_, x11| shows_alone(x11));
}

#[cfg(not(feature = "x11"))]
#[test]
fn a_build_for_wayland_alone_names_the_feature_that_x11_needs() {
    in_session("no-x11", |_, x11| refuses(x11, "the feature `x11`"));
}

#[cfg(not(feature = "wayland"))]
#[test]
fn a_build_for_x11_alone_names_the_feature_that_wayland_needs() {
    in_session("no-wayland", |wayland, _| {
        refuses(wayland, "the feature `wayland`");
    });
}
