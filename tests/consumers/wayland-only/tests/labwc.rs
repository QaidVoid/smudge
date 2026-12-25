//! The app in a headless session, which needs labwc and bwrap and is skipped
//! without them. `SMUDGE_LABWC` names another program for labwc.

#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![allow(clippy::print_stdout, reason = "a skipped test tells why")]

#[allow(dead_code, reason = "other tests need the rest")]
#[path = "../../../../crates/smudge-platform/tests/support/server.rs"]
mod server;

use std::fs;
use std::process::Command;

use server::{Client, Wayland, private_dir, required};

#[test]
fn a_window_loads_the_x11_libraries_only_when_a_dependency_asks_for_x11() {
    let session = match Wayland::start("only", &[]) {
        Ok(session) => session,
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => return println!("skipped: {reason}"),
    };
    let dir = private_dir("loaded");
    let program = Command::new(env!("CARGO_BIN_EXE_consumer-wayland-only"));
    let mut command = session.client(&program);
    command
        .env("LD_DEBUG", "files")
        .env("LD_DEBUG_OUTPUT", dir.join("log"));
    let app = Client::start(command);
    let (_, shown) = app.until(|line| line == "shown");
    assert!(shown.is_some(), "the window shows no frame");
    let log = dir.join(format!("log.{}", app.id()));
    assert!(app.finish());

    let log = fs::read_to_string(log).expect("the loader writes what it loads");
    let loads = |library: &str| log.contains(library);
    assert!(loads("libwayland-client.so"));
    let x11: Vec<&str> = [
        "libX11.so",
        "libX11-xcb.so",
        "libxcb.so",
        "libXau.so",
        "libXdmcp.so",
        "libXcursor.so",
        "libXi.so",
        "libxkbcommon-x11.so",
    ]
    .into_iter()
    .filter(|library| loads(library))
    .collect();
    assert_eq!(!x11.is_empty(), cfg!(feature = "x11"), "{x11:?}");
}

#[cfg(not(feature = "x11"))]
#[test]
fn without_a_compositor_the_error_says_that_the_app_needs_one() {
    let session = match Wayland::start("lone", &[]) {
        Ok(session) => session,
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => return println!("skipped: {reason}"),
    };
    let program = Command::new(env!("CARGO_BIN_EXE_consumer-wayland-only"));
    let mut command = match session.x11_client(&program) {
        Ok(command) => command,
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => return println!("skipped: {reason}"),
    };
    let ended = command.output().expect("the app starts");
    let said = String::from_utf8_lossy(&ended.stderr);
    assert!(!ended.status.success(), "a window opened on X11");
    let why = "this build runs on Wayland only and found no compositor";
    assert!(said.contains(why), "{said}");
    assert!(!said.contains("winit/x11"), "{said}");
}
