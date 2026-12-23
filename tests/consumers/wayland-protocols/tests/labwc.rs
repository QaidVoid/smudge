//! The strip in a headless session, which needs labwc and bwrap and is skipped
//! without them. `SMUDGE_LABWC` names another program for labwc.

#![cfg(target_os = "linux")]
#![allow(clippy::print_stdout, reason = "a skipped test tells why")]

#[allow(dead_code, reason = "other tests need the rest")]
#[path = "../../../../crates/smudge-platform/tests/support/server.rs"]
mod server;

use std::process::Command;

use server::{Client, Wayland, required};

/// Waits until `client` prints `wanted`.
fn says(client: &Client, wanted: &str) {
    let mut said = std::iter::from_fn(|| client.line());
    assert!(said.any(|line| line == wanted), "{wanted}");
}

#[test]
fn a_strip_lists_and_activates_the_windows_of_other_apps() {
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_foreign_toplevel_manager_v1", 3),
    ];
    let session = match Wayland::start("protocols", &needs) {
        Ok(session) => session,
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => return println!("skipped: {reason}"),
    };
    let program = env!("CARGO_BIN_EXE_consumer-wayland-protocols");
    let window = |title: &str| {
        let mut command = Command::new(program);
        command.args(["--window", title]);
        let window = Client::start(session.client(&command));
        says(&window, "connected false");
        window
    };
    let mut letters = window("Letters");
    let mut strip = Client::start(session.client(&Command::new(program)));
    says(&strip, r#"["Letters"]"#);
    let music = window("Music");
    says(&strip, r#"["Letters", "Music"]"#);
    says(&letters, "active false");
    session.click(20, 16);
    says(&letters, "active true");
    letters.say("Two letters");
    says(&strip, r#"["Music", "Two letters"]"#);
    assert!(music.finish());
    says(&strip, r#"["Two letters"]"#);
    assert!(letters.finish());
    says(&strip, "[]");
    strip.say("");
    says(&strip, "ended true");
    assert!(strip.finish());
}
