//! The app on the X server of a headless session, which needs labwc and bwrap and
//! is skipped without them. `SMUDGE_LABWC` names another program for labwc.

#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![allow(clippy::print_stdout, reason = "a skipped test tells why")]

#[allow(dead_code, reason = "other tests need the rest")]
#[path = "../../../../crates/smudge-platform/tests/support/server.rs"]
mod server;

use std::ffi::OsString;
use std::fs;
use std::process::Command;

use server::{Client, Wayland, private_dir, required};

/// Starts a session and prepares the app as a client of its X server.
fn on_x11(name: &str) -> Option<(Wayland, Command)> {
    let program = Command::new(env!("CARGO_BIN_EXE_consumer-x11-only"));
    let started = Wayland::start(name, &[]).and_then(|session| {
        let command = session.x11_client(&program)?;
        Ok((session, command))
    });
    match started {
        Ok(started) => Some(started),
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => {
            println!("skipped: {reason}");
            None
        }
    }
}

/// Returns the socket of the compositor in `session`.
fn compositor(session: &Wayland) -> OsString {
    let client = session.client(&Command::new("true"));
    let mut variables = client.get_envs();
    let socket = variables.find(|(name, _)| *name == "WAYLAND_DISPLAY");
    let socket = socket.and_then(|(_, value)| value);
    socket.expect("a client finds the compositor").to_owned()
}

#[test]
fn a_window_loads_the_wayland_libraries_only_when_a_dependency_asks_for_wayland() {
    let Some((session, mut command)) = on_x11("only") else {
        return;
    };
    let dir = private_dir("loaded");
    command
        .env("WAYLAND_DISPLAY", compositor(&session))
        .env("LD_DEBUG", "files")
        .env("LD_DEBUG_OUTPUT", dir.join("log"));
    let app = Client::start(command);
    let (_, shown) = app.until(|line| line == "shown");
    assert!(shown.is_some(), "the window shows no frame");
    assert!(app.finish());

    let logs = fs::read_dir(&dir).expect("the directory is there");
    let log: String = logs
        .map(|log| fs::read_to_string(log.expect("a file").path()).expect("a log"))
        .collect();
    let loads = |library: &str| log.contains(library);
    assert!(loads("libX11.so"), "the loader writes what it loads");
    assert_eq!(loads("libwayland-"), cfg!(feature = "wayland"));
}

#[cfg(not(feature = "wayland"))]
#[test]
fn without_an_x_server_the_error_says_that_the_app_needs_one() {
    let Some((session, _)) = on_x11("lone") else {
        return;
    };
    let program = Command::new(env!("CARGO_BIN_EXE_consumer-x11-only"));
    let ended = session.client(&program).output().expect("the app starts");
    let said = String::from_utf8_lossy(&ended.stderr);
    assert!(!ended.status.success(), "a window opened on Wayland");
    let why = "this build runs on X11 only and found no X server";
    assert!(said.contains(why), "{said}");
}
