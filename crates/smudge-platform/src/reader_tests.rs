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
    for step in desk.steps(usize::MAX) {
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

/// Records what `name` answers to everything with the adapter that `adapter` names.
fn answers(name: &str, adapter: &str) -> Option<Vec<String>> {
    let mut desk = Desk::with(name, adapter, true)?;
    let mut lines: Vec<_> = desk.read().lines().map(String::from).collect();
    lines.extend(desk.question());
    for step in desk.steps(1) {
        lines.extend(desk.take(&step).lines().map(String::from));
    }
    for line in ["tab", "type \u{e9}t\u{e9}", "focus off", "focus on"] {
        lines.extend(desk.say(line).lines().map(String::from));
    }
    lines.extend(desk.read().lines().map(String::from));
    Some(lines)
}

/// Fails if an app is not read as it is through the adapter that readers know.
///
/// The name of the error for arguments that do not fit is the only difference. Clients get
/// the text of an error and not its name, and they send no such arguments themselves.
fn compare(name: &str) {
    let Some((own, known)) = answers(name, "own").zip(answers(name, "known")) else {
        return;
    };
    let pairs = own.iter().zip(&known).filter(|(own, known)| {
        let named = known.strip_suffix("fails with Error");
        own != known && named.is_none_or(|start| **own != format!("{start}fails with InvalidArgs"))
    });
    let pairs: Vec<_> = pairs.collect();
    for (own, known) in pairs.iter().take(40) {
        eprintln!("own:   {own}\nknown: {known}");
    }
    assert_eq!((own.len(), pairs.len()), (known.len(), 0));
}

#[test]
fn a_form_is_read_as_readers_know_it() {
    compare("form");
}

#[test]
fn an_editor_is_read_as_readers_know_it() {
    compare("editor");
}

#[test]
fn lists_are_read_as_readers_know_them() {
    compare("lists");
}

#[test]
fn a_gallery_is_read_as_readers_know_it() {
    compare("gallery");
}

/// Runs `script` against the app `name` on a desktop that has accessibility on or not.
fn play(name: &str, on: bool, script: impl FnOnce(&mut Desk)) {
    if let Some(mut desk) = Desk::with(name, "own", on) {
        script(&mut desk);
    }
}

#[test]
fn a_registry_that_starts_again_hears_of_the_app() {
    play("form", true, |desk| {
        desk.restart_registry();
        desk.meet();
        assert!(desk.read().contains("\"Name\": \"Submit\""));
    });
}

#[test]
fn a_reader_may_come_late_and_leave_early() {
    play("form", false, |desk| {
        desk.settle();
        for _ in 0..3 {
            desk.turn(true);
            desk.meet();
            assert!(desk.read().contains("\"Name\": \"Submit\""));
            desk.turn(false);
            desk.settle();
        }
        desk.turn(true);
        desk.await_app();
        desk.turn(false);
        desk.turn(true);
        desk.meet();
        assert!(desk.read().contains("\"Name\": \"Submit\""));
        desk.turn(false);
        desk.settle();
        desk.turn(true);
        desk.turn(false);
        desk.turn(true);
        desk.meet();
        desk.settle();
    });
}

#[test]
fn a_burst_of_events_arrives_whole() {
    play("form", true, |desk| {
        desk.read();
        desk.focus_text();
        desk.tell_app("burst 500");
        let told = desk.told();
        let typed = told
            .iter()
            .filter(|member| *member == "TextChanged")
            .count();
        assert!(told.len() > 2000, "only {} events", told.len());
        // Each character is told of in the field and in the label below it.
        assert!(typed >= 1000, "only {typed} changes of a text");
    });
}

#[test]
fn a_long_list_is_read_whole() {
    play("rows", true, |desk| {
        assert_eq!(desk.cached(), 20_003);
        desk.tell_app("rows 19999");
        desk.settle();
        assert_eq!(desk.cached(), 20_002);
        desk.tell_app("rows 1");
        desk.settle();
        assert_eq!(desk.cached(), 4);
    });
}

#[test]
fn a_busy_app_answers_what_it_showed_last() {
    play("form", true, |desk| {
        let calm = desk.read();
        desk.tell_app("sleep 3000");
        let start = std::time::Instant::now();
        assert_eq!(desk.read(), calm);
        assert!(start.elapsed().as_millis() < 2500);
        desk.settle();
    });
}

#[test]
fn windows_come_and_go_while_a_reader_asks() {
    play("form", true, |desk| {
        let one = desk.read();
        for _ in 0..5 {
            desk.tell_app("open lists");
            desk.await_windows(2);
            desk.tell_app("close");
            while desk.windows() == 2 {
                desk.cached();
            }
        }
        desk.await_windows(1);
        assert_eq!(desk.read(), one);
    });
}

#[test]
fn an_app_goes_on_without_its_buses() {
    for ends in [
        &[Desk::end_access, Desk::end_session][..],
        &[Desk::end_session],
    ] {
        play("editor", true, |desk| {
            for end in ends {
                end(desk);
                let before = desk.worked();
                std::thread::sleep(std::time::Duration::from_millis(500));
                assert!(desk.worked() - before < 15, "the app does not come to rest");
                for line in ["tab", "burst 50", "open form", "close"] {
                    desk.tell_app(line);
                    desk.settle();
                }
            }
        });
    }
}

#[test]
fn an_app_outlives_a_panic_in_the_crate_of_the_trees() {
    let reader_first: &[&str] = &[];
    for first in [reader_first, &["type a"], &["open form"], &["close"]] {
        play("form", true, |desk| {
            desk.read();
            desk.focus_text();
            desk.tell_app("poison");
            for line in first {
                desk.tell_app(line);
            }
            desk.cached();
            for line in ["type b", "open lists", "tab", "close", "focus off"] {
                desk.tell_app(line);
                desk.settle();
            }
            desk.await_leave();
            let errors = desk.errors();
            let said = errors.matches("accessibility failed").count();
            assert_eq!(said, 1, "{first:?}: {errors}");
            if first == ["close"] {
                desk.await_bus_thread_end();
            } else {
                assert!(desk.has_bus_thread(), "{first:?}");
            }
        });
    }
}

#[test]
fn an_app_outlives_a_tree_that_makes_no_sense() {
    play("rows", true, |desk| {
        desk.tell_app("wrong");
        for line in ["rows 5", "wrong", "rows 3"] {
            desk.tell_app(line);
            desk.settle();
        }
        desk.await_leave();
        let errors = desk.errors();
        assert_eq!(
            errors.matches("accessibility failed").count(),
            1,
            "{errors}"
        );
    });
}
