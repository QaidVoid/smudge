//! What assistive technology reads of an app, recorded over a bus of its own.
//!
//! Each app runs without a window in a process that knows only the bus of its test, so
//! nothing of the machine's session is read or told.

use insta::assert_snapshot;

#[path = "reader_tests/app.rs"]
mod app;
#[path = "reader_tests/desk.rs"]
mod desk;

use desk::Desk;

/// Not a test of its own: it is the app that the tests of this module start.
#[test]
fn shows_what_a_test_asks_for() {
    if let Ok(name) = std::env::var(desk::SHOWS) {
        app::run(&name);
    }
}

/// Records what `name` reads as, and what it tells of everything a reader does there.
fn record(name: &str) -> Option<String> {
    let mut desk = Desk::start(name)?;
    let mut record = desk.read();
    for step in desk.steps() {
        record += &desk.take(&step);
    }
    for line in ["tab", "tab", "type \u{e9}t\u{e9}", "focus off", "focus on"] {
        record += &desk.say(line);
    }
    record += "\n";
    record += &desk.read();
    Some(record)
}

#[test]
fn a_form_reads_as_recorded() {
    if let Some(record) = record("form") {
        assert_snapshot!(record);
    }
}

#[test]
fn an_editor_reads_as_recorded() {
    if let Some(record) = record("editor") {
        assert_snapshot!(record);
    }
}
