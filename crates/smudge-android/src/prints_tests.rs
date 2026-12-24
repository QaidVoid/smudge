//! Tests for the lines that the app prints.

use std::io::Write;

use super::*;

/// Returns the entries of the log for what a process prints.
fn logged(printed: &[u8]) -> Vec<String> {
    let mut entries = Vec::new();
    hand_on(printed, |entry| entries.push(entry.to_owned()));
    entries
}

#[test]
fn each_line_is_an_entry() {
    assert_eq!(
        logged(b"one\n\ntwo\nthe rest"),
        ["one", "", "two", "the rest"]
    );
    assert_eq!(logged(b"\xff!\n"), ["\u{fffd}!"]);
    assert_eq!(logged(b""), [""; 0]);
}

#[test]
fn a_long_line_is_cut_between_characters() {
    let line = format!("a{}", "\u{e9}".repeat(LONGEST));
    let entries = logged(format!("{line}\nnext\n").as_bytes());
    assert_eq!(entries.len(), 4);
    assert!(entries.iter().all(|entry| entry.len() <= LONGEST));
    assert_eq!(entries[..3].concat(), line);
    let full = "b".repeat(LONGEST);
    assert_eq!(
        logged(format!("{full}\nnext\n").as_bytes()),
        [&full, "next"]
    );
}

#[test]
fn a_line_is_logged_while_the_app_goes_on() {
    let (reads, mut writes) = std::io::pipe().expect("the system has a pipe");
    let (tells, told) = std::sync::mpsc::channel();
    let follower = std::thread::spawn(move || {
        hand_on(reads, |entry| {
            tells.send(entry.to_owned()).expect("the test listens")
        });
    });
    writes.write_all(b"now\nlat").expect("the thread reads");
    assert_eq!(told.recv().as_deref(), Ok("now"));
    writes.write_all(b"er\n").expect("the thread reads");
    assert_eq!(told.recv().as_deref(), Ok("later"));
    drop(writes);
    follower.join().expect("it ends with the pipe");
}
