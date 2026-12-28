//! The command palette, by keyboard and pointer, while its commands change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use smudge_core::geometry::Point;
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::WritingDirection;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{
    Command, CommandPaletteExt, command, command_palette, menu, menu_item, modal,
};

type Commands = RwSignal<Rc<[Command]>>;

fn named(titles: &[&str]) -> Rc<[Command]> {
    let commands = titles.iter();
    commands
        .map(|title| command(*title, *title, || {}))
        .collect()
}

fn active(harness: &mut Harness) -> Option<String> {
    let id = harness.app().active_descendant()?;
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().find(|node| node.id == id)?.label
}

/// Returns the texts of the headings and the commands that show, in order.
fn rows(harness: &mut Harness) -> Vec<String> {
    let mut nodes: Vec<SemanticsNode> = harness.app().semantics_nodes();
    let list = nodes.iter().position(|node| node.role == Role::ListBox);
    let rows = nodes.split_off(list.expect("the list shows") + 1);
    let mut end = 0.0;
    rows.into_iter()
        .filter(|row| {
            let is_row = row.bounds.y0 >= end;
            if is_row {
                end = row.bounds.y1;
            }
            is_row
        })
        .filter_map(|row| row.label.or(row.value))
        .collect()
}

fn press(harness: &mut Harness, key: Key) {
    harness.press_key(key);
    harness.settle();
}

fn write(harness: &mut Harness, text: &str) {
    harness.type_text(text);
    harness.settle();
}

/// A window that a palette over `commands` fills.
fn launcher(
    commands: &Commands,
    configure: impl Fn(
        smudge_core::element::Element<smudge_widgets::CommandPalette>,
    ) -> smudge_core::element::Element<smudge_widgets::CommandPalette>
    + 'static,
) -> Harness {
    TextSystem::bundled_only().install();
    let commands = commands.clone();
    let mut harness = Harness::new(560.0, 400.0, 1.0, move || {
        let commands = commands.clone();
        let query = RwSignal::new(String::new());
        configure(command_palette(query, move || commands.get())).autofocus_first()
    });
    harness.settle();
    harness
}

#[test]
fn enter_runs_the_best_match_after_on_run() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let ran = Rc::clone(&log);
    let run = |id: &'static str| {
        let ran = Rc::clone(&ran);
        command(id, id, move || ran.borrow_mut().push(format!("run {id}")))
    };
    let commands = RwSignal::new(Rc::from([run("Thunderbird"), run("Files"), run("Firefox")]));
    let told = Rc::clone(&log);
    let mut harness = launcher(&commands, move |palette| {
        let told = Rc::clone(&told);
        palette.on_run(move |id| told.borrow_mut().push(format!("told {id}")))
    });
    write(&mut harness, "fire");
    assert_eq!(active(&mut harness).as_deref(), Some("Firefox"));
    press(&mut harness, Key::Enter);
    press(&mut harness, Key::Enter);
    assert_eq!(
        *log.borrow(),
        ["told Firefox", "run Firefox", "told Firefox", "run Firefox"]
    );
}

#[test]
fn sections_have_headings_until_someone_types() {
    let commands = RwSignal::new(Rc::from([
        command("new", "New file", || {}).section("File"),
        command("zoom", "Zoom in", || {}).section("View"),
        command("open", "Open file", || {}).section("File"),
    ]));
    let mut harness = launcher(&commands, |palette| palette);
    assert_eq!(
        rows(&mut harness),
        ["File", "New file", "Open file", "View", "Zoom in"]
    );
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(active(&mut harness).as_deref(), Some("Zoom in"));
    write(&mut harness, "view");
    assert_eq!(rows(&mut harness), ["Zoom in"], "found by its section");
}

#[test]
fn recent_commands_come_first_and_the_run_one_joins_them() {
    let recent = RwSignal::new(vec!["gone".to_owned(), "c".to_owned()]);
    let commands = RwSignal::new(named(&["a", "b", "c"]));
    let used = recent.clone();
    let mut harness = launcher(&commands, move |palette| {
        palette.recent("Recent", used.clone())
    });
    assert_eq!(rows(&mut harness), ["Recent", "c", "a", "b"]);
    write(&mut harness, "b");
    press(&mut harness, Key::Enter);
    assert_eq!(recent.get(), ["b", "gone", "c"]);
    press(&mut harness, Key::Backspace);
    assert_eq!(rows(&mut harness), ["Recent", "b", "c", "a"]);
}

#[test]
fn the_keys_skip_a_disabled_command_and_a_press_does_not_run_it() {
    let ran = Rc::new(Cell::new(false));
    let runs = Rc::clone(&ran);
    let commands = RwSignal::new(Rc::from([
        command("a", "First", || {}),
        command("b", "Second", move || runs.set(true)).disabled(true),
        command("c", "Third", || {}),
    ]));
    let mut harness = launcher(&commands, |palette| palette);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(active(&mut harness).as_deref(), Some("Third"));
    let nodes = harness.app().semantics_nodes();
    let second = nodes
        .into_iter()
        .find(|node| node.label.as_deref() == Some("Second"))
        .expect("it shows");
    harness.click(Point {
        x: second.bounds.x0 + 20.0,
        y: (second.bounds.y0 + second.bounds.y1) / 2.0,
    });
    assert!(!ran.get());
}

#[test]
fn late_commands_leave_the_highlight_where_the_person_moved_it() {
    let commands = RwSignal::new(named(&["bravo", "delta"]));
    let mut harness = launcher(&commands, |palette| palette);
    assert_eq!(active(&mut harness).as_deref(), Some("bravo"));
    commands.set(named(&["alpha", "bravo", "delta"]));
    harness.settle();
    assert_eq!(active(&mut harness).as_deref(), Some("alpha"), "not moved");

    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    commands.set(named(&["zero", "alpha", "beta", "bravo", "delta", "echo"]));
    harness.settle();
    assert_eq!(active(&mut harness).as_deref(), Some("delta"));
    commands.set(named(&["zero", "alpha"]));
    harness.settle();
    assert_eq!(active(&mut harness).as_deref(), Some("zero"), "it is gone");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_command_that_changes_shows_the_change() {
    let commands = RwSignal::new(Rc::from([command("a", "Mute", || {}).detail("off")]));
    let mut harness = launcher(&commands, |palette| palette);
    commands.set(Rc::from([command("a", "Unmute", || {}).detail("on")]));
    harness.settle();
    assert_eq!(rows(&mut harness), ["Unmute"]);
}

#[test]
fn of_two_commands_with_one_id_the_first_shows() {
    let commands = RwSignal::new(Rc::from([
        command("a", "One", || {}),
        command("a", "Two", || {}),
    ]));
    let mut harness = launcher(&commands, |palette| palette);
    assert_eq!(rows(&mut harness), ["One"]);
}

#[test]
fn a_result_found_elsewhere_shows_after_the_matches() {
    let commands = RwSignal::new(Rc::from([
        command("sum", "4", || {}).always_shown(),
        command("two", "2 plus 2 explained", || {}),
    ]));
    let mut harness = launcher(&commands, |palette| palette);
    write(&mut harness, "2 plus");
    assert_eq!(rows(&mut harness), ["2 plus 2 explained", "4"]);
    press(&mut harness, Key::Backspace);
    commands.set(Rc::from([command("sum", "2 plus 2", || {}).always_shown()]));
    harness.settle();
    assert_eq!(rows(&mut harness), ["2 plus 2"], "a match shows once");
}

#[test]
fn nothing_is_said_to_be_missing_while_results_load() {
    let loading = RwSignal::new(true);
    let commands = RwSignal::new(named(&[]));
    let busy = loading.clone();
    let mut harness = launcher(&commands, move |palette| {
        let busy = busy.clone();
        palette
            .loading(move || busy.get())
            .empty_text("Nothing here")
    });
    assert!(rows(&mut harness).is_empty());
    loading.set(false);
    harness.settle();
    assert_eq!(rows(&mut harness), ["Nothing here"]);
}

#[test]
fn a_palette_in_a_dialog_closes_when_a_command_runs() {
    TextSystem::bundled_only().install();
    let open = RwSignal::new(true);
    let shown = open.clone();
    let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
        let close = shown.clone();
        modal(shown, move || {
            let close = close.clone();
            let query = RwSignal::new(String::new());
            command_palette(query, || named(&["Save"])).on_run(move |_| close.set(false))
        })
    });
    harness.settle();
    assert_eq!(active(&mut harness).as_deref(), Some("Save"));
    press(&mut harness, Key::Enter);
    assert!(!open.get());
}

/// Measures typing over 10,000 commands, from the key to the next frame.
#[test]
#[ignore = "a timing, for a release build"]
fn filtering_ten_thousand_commands() {
    let words = [
        "open", "Project", "view", "Terminal", "file", "Settings", "network",
    ];
    let commands: Rc<[Command]> = (0..10_000)
        .map(|at| {
            let word = |by: usize| words[at / by % words.len()];
            let title = format!("{} {} {} {at}", word(1), word(7), word(49));
            command(at.to_string(), title, || {}).section(word(3))
        })
        .collect();
    let commands = RwSignal::new(commands);
    let mut harness = launcher(&commands, |palette| palette);
    let mut times = Vec::new();
    for _ in 0..20 {
        for letter in ["p", "r", "o", "j", " ", "t", "e", "r"] {
            let start = Instant::now();
            harness.type_text(letter);
            harness.app().frame();
            times.push(start.elapsed());
            harness.settle();
        }
        for _ in 0..8 {
            press(&mut harness, Key::Backspace);
        }
    }
    times.sort_unstable();
    println!(
        "p50 {:?} p95 {:?} max {:?}",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1]
    );
}

#[test]
fn a_shortcut_reads_from_left_to_right_in_any_direction() {
    let entry = command("settings", "Settings", || {}).shortcut("Ctrl+,");
    let commands = RwSignal::new(Rc::from([entry]));
    let mut harness = launcher(&commands, |palette| {
        palette.writing_direction(WritingDirection::RightToLeft)
    });
    let mut menu = Harness::new(300.0, 300.0, 1.0, || {
        menu("File", || {
            vec![menu_item("Settings", || {}).shortcut("Ctrl+,")]
        })
        .writing_direction(WritingDirection::RightToLeft)
    });
    menu.press_key(Key::Tab);
    menu.press_key(Key::Enter);
    menu.settle();
    for harness in [&mut harness, &mut menu] {
        let nodes = harness.app().semantics_nodes();
        let keys = nodes
            .into_iter()
            .find(|node| node.value.as_deref() == Some("Ctrl+,"))
            .expect("the shortcut shows");
        let runs: Vec<_> = keys.text_runs.iter().map(|run| &*run.text).collect();
        assert_eq!(runs, ["Ctrl+,"]);
        assert!(!keys.text_runs[0].right_to_left);
    }
}
