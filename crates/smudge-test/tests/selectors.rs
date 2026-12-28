//! Finding nodes by role and name over windows, reorders and remounts.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::app::App;
use smudge_core::element::{Element, for_each, show};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::selector::{Script, SelectorError};
use smudge_core::semantics::Role;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, SurfaceState, WindowAttributes, WindowCommand, WindowHandle};
use smudge_test::Harness;
use smudge_text::{TextSystem, text_input};
use smudge_widgets::button;

type Log = Rc<RefCell<Vec<String>>>;

/// Closes the windows that asked for it, as a windowing layer does, and runs a
/// frame of the others.
fn frames(app: &mut App) {
    for (surface, command) in app.take_window_commands() {
        if command == WindowCommand::Close {
            app.set_surface_state(surface, SurfaceState::Closed);
        }
    }
    let open: Vec<_> = app.surfaces().collect();
    for surface in open {
        if let Some(mut surface) = app.surface_mut(surface) {
            surface.frame();
        }
    }
}

fn run(harness: &mut Harness, script: &str) -> Result<(), String> {
    let script = Script::parse(script).expect("the script is well formed");
    let done = script.run(harness.app(), frames);
    done.map_err(|error| error.to_string())
}

fn logging(name: &'static str, entry: String, log: &Log) -> Element<Panel> {
    let log = Rc::clone(log);
    button(name).on_press(move || log.borrow_mut().push(entry.clone()))
}

/// Two windows of the same view.
fn windows(log: &Log) -> (Harness, WindowHandle) {
    TextSystem::bundled_only().install();
    let first = Rc::clone(log);
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        panel().child(logging("Save", "first".into(), &first))
    });
    harness.app().set_window_title("First");
    let second = Rc::clone(log);
    let handle = harness
        .app()
        .open_surface(WindowAttributes::new().title("Second"), move || {
            panel().child(logging("Save", "second".into(), &second))
        });
    harness.frame_all();
    (harness, handle)
}

#[test]
fn a_window_scope_tells_equal_nodes_of_two_windows_apart() {
    let log = Log::default();
    let (mut harness, second) = windows(&log);
    let root = harness.app().root_surface();
    let Err(SelectorError::Ambiguous { matches, .. }) = harness.press("role:button[Save]") else {
        panic!("both windows show the button");
    };
    let [(one, Role::Button), (other, Role::Button)] = matches[..] else {
        panic!("two buttons match, not {matches:?}");
    };
    assert_eq!((one.surface, other.surface), (root, second.id()));
    assert_eq!(one.node, other.node, "the ids of the windows collide");
    assert!(log.borrow().is_empty());

    let pressed = harness.press("role:window[Second] >> role:button[Save]");
    assert_eq!(pressed, Ok(other));
    assert_eq!(*log.borrow(), ["second"]);
    second.close();
    frames(harness.app());
    assert_eq!(harness.find("role:button[Save]"), Ok(one));
    let closed = harness.find("role:window[Second]");
    assert!(matches!(closed, Err(SelectorError::NotFound { .. })));
}

#[test]
fn a_step_on_a_popup_that_closed_fails_with_its_line() {
    let log = Log::default();
    let (mut harness, _second) = windows(&log);
    let open = Rc::clone(&log);
    harness
        .app()
        .open_surface(WindowAttributes::new().title("Menu"), move || {
            let log = Rc::clone(&open);
            panel().child(button("Quit").on_press(move || {
                log.borrow_mut().push("quit".into());
                window::close();
            }))
        });
    let script = "
        press role:window[Menu] >> role:button[Quit]
        press role:window[Menu] >> role:button[Quit]";
    let error = run(&mut harness, script).unwrap_err();
    assert_eq!(error, "line 3: nothing matches `role:window[Menu]`");
    assert_eq!(*log.borrow(), ["quit"]);
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key(u8, bool);

#[test]
fn a_row_is_found_after_a_reorder_and_not_after_it_went() {
    TextSystem::bundled_only().install();
    let rows = RwSignal::new(vec![("Lisbon", 1), ("Osaka", 2), ("Oslo", 3)]);
    let log = Log::default();
    let (shown, pressed) = (rows.clone(), Rc::clone(&log));
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let (shown, pressed) = (shown.clone(), Rc::clone(&pressed));
        panel().child(for_each(
            move || shown.get(),
            |(_, key)| Key(*key, true),
            move |(name, key)| logging(name, format!("{name} {key}"), &pressed),
        ))
    });
    harness.frame();
    let before = harness.press("role:button[Osaka]").unwrap();
    rows.set(vec![("Osaka", 2), ("Oslo", 3), ("Lisbon", 1)]);
    harness.frame();
    assert_eq!(harness.press("role:button[Osaka]"), Ok(before));
    rows.set(vec![("Oslo", 3), ("Lisbon", 1)]);
    harness.frame();
    let gone = harness.press("role:button[Osaka]");
    assert!(matches!(gone, Err(SelectorError::NotFound { .. })));
    rows.set(vec![("Osaka", 9)]);
    harness.frame();
    assert_ne!(harness.press("role:button[Osaka]").unwrap(), before);
    assert_eq!(*log.borrow(), ["Osaka 2", "Osaka 2", "Osaka 9"]);
}

#[test]
fn each_step_of_a_script_finds_its_node_anew() {
    TextSystem::bundled_only().install();
    let log = Log::default();
    let pressed = Rc::clone(&log);
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let version = RwSignal::new(1);
        let (shown, next, pressed) = (version.clone(), version, Rc::clone(&pressed));
        panel()
            .child(button("Replace").on_press(move || next.update(|version| *version += 1)))
            .child(for_each(
                move || vec![shown.get()],
                |version| *version,
                move |version| logging("Go", format!("go {version}"), &pressed),
            ))
    });
    let script = "press text:Go
        press role:button[Replace]
        press text:Go";
    let script = script.replace("text:Go", "role:button[Go]");
    assert_eq!(run(&mut harness, &script), Ok(()));
    assert_eq!(*log.borrow(), ["go 1", "go 2"]);
}

#[test]
fn a_script_types_waits_and_escapes_quotes() {
    TextSystem::bundled_only().install();
    let name = RwSignal::new(String::new());
    let typed = name.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let open = RwSignal::new(false);
        let show_field = open.clone();
        let typed = typed.clone();
        panel()
            .child(button("Rename").on_press(move || show_field.set(true)))
            .child(show(
                move || open.get(),
                move || text_input(typed.clone()).accessible_label("Name"),
            ))
    });
    let script = "press role:button[Rename]
        wait role:text-input[Name]
        type \"The \\\"Valley\\\"\" into role:text-input[Name]";
    assert_eq!(run(&mut harness, script), Ok(()));
    assert_eq!(name.get(), "The \"Valley\"");
    let error = run(&mut harness, "wait role:dialog").unwrap_err();
    assert_eq!(error, "line 1: nothing matches `role:dialog`");
}

#[test]
fn typing_into_a_field_that_goes_away_fails_as_gone() {
    TextSystem::bundled_only().install();
    let shown = RwSignal::new(true);
    let text = RwSignal::new(String::new());
    let (shows, typed) = (shown.clone(), text.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let (shows, typed) = (shows.clone(), typed.clone());
        let visible = {
            let typed = typed.clone();
            move || shows.get() && typed.with(|text| text.len() < 2)
        };
        panel().child(show(visible, move || {
            text_input(typed.clone()).accessible_label("Pin")
        }))
    });
    harness.frame();
    let gone = harness.type_into("role:text-input[Pin]", "1234");
    let selector = "role:text-input[Pin]".into();
    assert_eq!(gone, Err(SelectorError::Gone { selector }));
    assert_eq!(text.get(), "12");
}

#[test]
fn waiting_runs_frames_only_until_the_node_shows() {
    let ready = RwSignal::new(false);
    let shows = ready.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let shows = shows.clone();
        panel().child(show(
            move || shows.get(),
            || panel().role(Role::Button).accessible_label("Go"),
        ))
    });
    let ticks = Rc::new(std::cell::Cell::new(0));
    let count = Rc::clone(&ticks);
    harness.app().set_tick(move |_| {
        count.set(count.get() + 1);
        if count.get() == 3 {
            ready.set(true);
        }
    });
    assert!(harness.wait_for("text:Go", 2).is_err());
    assert!(harness.wait_for("text:Go", 5).is_ok());
    assert_eq!(ticks.get(), 3);
}
