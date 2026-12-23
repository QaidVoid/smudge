//! The panel with the open windows, and the launcher.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use consumer_compositor::LEFT_BUTTON;
use consumer_compositor::launcher::Program;
use smithay::backend::input::KeyState;

use crate::{Desk, ENTER, ESCAPE, LETTER, LOGO, MAXIMIZE, OUTPUT, colors};

/// The codes of further keys.
const F3: u32 = 69;
const DOWN: u32 = 116;

/// The height of the panel and of a title bar.
const PANEL: i32 = 34;
const TITLE: i32 = 30;

/// The area of the panel on the output.
const PANEL_AREA: ((i32, i32), (i32, i32)) = ((0, OUTPUT.1 - PANEL), (OUTPUT.0, PANEL));

impl Desk {
    fn with_panel() -> Desk {
        let mut desk = Desk::new(1.0);
        desk.compositor.open_panel(|| "12:34".to_owned());
        desk
    }

    /// Offers programs that each leave a file behind with the display they
    /// were started on, in a folder of the test.
    fn offer(&mut self, test: &str, names: &[&str]) -> PathBuf {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("launcher-{test}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("the folder of the test");
        let offered = names.iter().map(|name| Program {
            name: (*name).to_owned(),
            command: format!(
                "printf %s \"$WAYLAND_DISPLAY\" > '{0}/new' && mv '{0}/new' '{0}/{name}'",
                folder.display()
            ),
        });
        self.compositor
            .offer_programs(offered.collect(), "the-display");
        folder
    }

    fn open_launcher(&mut self) {
        self.key_goes(LOGO, KeyState::Pressed);
        self.key(F3);
        self.key_goes(LOGO, KeyState::Released);
        self.rest();
    }
}

/// Waits for the program that started and returns its name.
fn started(folder: &PathBuf) -> String {
    let start = Instant::now();
    loop {
        let files = fs::read_dir(folder).expect("the folder of the test");
        let mut files = files.flatten().filter(|file| file.file_name() != "new");
        if let Some(file) = files.next() {
            let display = fs::read_to_string(file.path()).expect("the program wrote it");
            assert_eq!(display, "the-display");
            assert!(files.next().is_none(), "only one program starts");
            return file.file_name().into_string().expect("a plain name");
        }
        assert!(start.elapsed() < Duration::from_secs(10), "nothing started");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_panel_lists_the_windows_and_a_press_raises_one() {
    let mut desk = Desk::with_panel();
    desk.rest();
    let empty = desk.area(PANEL_AREA.0, PANEL_AREA.1);
    assert!(colors(&empty) > 1, "the clock shows");
    desk.open("First");
    desk.open("Second");
    assert!(desk.clients[1].told.has_keys);
    let before = desk.area(PANEL_AREA.0, PANEL_AREA.1);
    assert_ne!(before, empty);

    desk.click((12, OUTPUT.1 - PANEL / 2), LEFT_BUTTON);
    assert!(desk.clients[0].told.has_keys, "the first one is active");
    assert_ne!(desk.area(PANEL_AREA.0, PANEL_AREA.1), before);

    desk.clients.clear();
    desk.rest();
    desk.point(200, 100);
    desk.rest();
    assert!(
        desk.area(PANEL_AREA.0, PANEL_AREA.1) == empty,
        "it is empty again"
    );
}

#[test]
fn a_maximized_window_leaves_the_panel_free() {
    let mut desk = Desk::with_panel();
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let room = OUTPUT.1 - PANEL;
    assert_eq!(desk.clients[0].told.wanted, (OUTPUT.0, room - TITLE));
    assert_eq!(desk.content(), (0, TITLE, OUTPUT.0, room));
}

#[test]
fn a_changed_title_shows_in_the_panel() {
    let mut desk = Desk::with_panel();
    desk.open("Term");
    let before = desk.area(PANEL_AREA.0, PANEL_AREA.1);
    desk.clients[0].window.set_title("Shell".to_owned());
    desk.rest();
    assert_ne!(desk.area(PANEL_AREA.0, PANEL_AREA.1), before);
}

#[test]
fn the_launcher_filters_and_enter_starts_what_is_chosen() {
    let mut desk = Desk::new(1.0);
    let folder = desk.offer("filter", &["Editor", "Atlas", "Mail"]);
    desk.open_launcher();
    desk.key(LETTER);
    desk.key(ENTER);
    desk.rest();
    assert_eq!(started(&folder), "Atlas");

    let folder = desk.offer("arrow", &["Editor", "Atlas", "Mail"]);
    desk.open_launcher();
    desk.key(LETTER);
    desk.key(DOWN);
    desk.key(ENTER);
    desk.rest();
    assert_eq!(started(&folder), "Mail");

    let folder = desk.offer("press", &["Editor", "Atlas", "Mail"]);
    desk.open_launcher();
    desk.click((80, 133), LEFT_BUTTON);
    assert_eq!(
        started(&folder),
        "Atlas",
        "the programs are below each other"
    );
}

#[test]
fn the_launcher_closes_with_escape_or_a_press_outside_and_starts_nothing() {
    let mut desk = Desk::new(1.0);
    let folder = desk.offer("closed", &["Editor"]);
    desk.open("Term");
    let before = desk.area((0, 0), OUTPUT);
    for by_key in [true, false] {
        desk.open_launcher();
        assert!(!desk.clients[0].told.has_keys, "the launcher has them");
        assert!(desk.area((0, 0), OUTPUT) != before, "it shows");
        match by_key {
            true => desk.key(ESCAPE),
            false => desk.click((390, 290), LEFT_BUTTON),
        }
        desk.rest();
        assert!(desk.clients[0].told.has_keys);
        assert!(desk.area((0, 0), OUTPUT) == before, "it is gone");
    }
    desk.open_launcher();
    desk.key(ENTER);
    desk.rest();
    assert_eq!(started(&folder), "Editor");
}

/// Starts a command with the launcher. The test gives it a file to write to.
fn start(test: &str, command: impl Fn(&str) -> String) -> (Desk, PathBuf) {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let folder = desk.offer(test, &[]);
    let file = folder.join("output");
    let program = Program {
        name: "Program".to_owned(),
        command: command(&format!("'{}'", file.display())),
    };
    desk.compositor.offer_programs(vec![program], "the-display");
    desk.open_launcher();
    desk.key(ENTER);
    (desk, file)
}

/// Waits until a program has written a whole line, and returns what it wrote.
fn written(file: &PathBuf) -> String {
    let start = Instant::now();
    loop {
        let text = fs::read_to_string(file).unwrap_or_default();
        if text.ends_with('\n') {
            return text;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "nothing written");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_program_that_takes_its_time_holds_nothing_up() {
    for command in ["sleep 3; true", "sleep 3 # a while", "sleep 3\n"] {
        let before = Instant::now();
        let (_desk, _) = start("slow", |_| command.to_owned());
        assert!(before.elapsed() < Duration::from_secs(2), "{command:?}");
    }
}

#[test]
fn a_program_has_a_group_of_its_own_and_the_signals_of_the_compositor() {
    let value = |status: &str, name: &str| {
        let mut lines = status.lines();
        let value = lines.find_map(|line| line.strip_prefix(name));
        value.expect("it is in the state").trim().to_owned()
    };
    let ignored = |status: &str| {
        let ignored = u64::from_str_radix(&value(status, "SigIgn:"), 16);
        ignored.expect("a number") & 0b110
    };
    let (_desk, file) = start("signals", |file| {
        format!("grep -E 'SigIgn|NSpid|NSpgid' /proc/$$/status > {file}")
    });
    let theirs = written(&file);
    let ours = fs::read_to_string("/proc/self/status").expect("the state of this process");
    assert_eq!(ignored(&theirs), ignored(&ours));
    assert_eq!(value(&theirs, "NSpgid:"), value(&theirs, "NSpid:"));
}

#[test]
fn nothing_is_left_of_a_program_that_ended() {
    let (_desk, file) = start("ended", |file| format!("echo $$ > {file}"));
    let process = PathBuf::from("/proc").join(written(&file).trim());
    let start = Instant::now();
    while process.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "it is still there"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_program_gets_no_connection_of_the_compositor() {
    let (_desk, file) = start("connections", |file| format!("ls -l /proc/$$/fd > {file}"));
    let open = written(&file);
    let mut others = open.lines().filter_map(|line| line.split_once(" -> "));
    let ours = others.find(|(_, to)| to.starts_with("socket:") || to.starts_with("/memfd:"));
    assert_eq!(ours, None, "{open}");
}

#[test]
fn a_second_panel_takes_the_place_of_the_first() {
    let mut desk = Desk::with_panel();
    let clock = Rc::new(());
    let kept = Rc::clone(&clock);
    desk.compositor.open_panel(move || {
        let _ = &kept;
        "12:34".to_owned()
    });
    desk.rest();
    assert_eq!(Rc::strong_count(&clock), 2);
    desk.compositor.open_panel(|| "12:34".to_owned());
    desk.rest();
    assert_eq!(Rc::strong_count(&clock), 1, "nothing asks the first clock");
}

#[test]
fn an_input_method_types_into_the_launcher() {
    let mut desk = Desk::new(1.0);
    let folder = desk.offer("composed", &["Editor", "日本"]);
    desk.start_typist();
    desk.open_launcher();
    desk.types(|typist| typist.write("日"));
    desk.key(ENTER);
    desk.rest();
    assert_eq!(started(&folder), "日本");
}
