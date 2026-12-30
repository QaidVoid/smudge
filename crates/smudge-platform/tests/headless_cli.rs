//! Runs of a whole app without a window, each in a process of its own because
//! the environment asks for them.

#![cfg(all(
    feature = "headless-cli",
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android"))
))]

use std::cell::RefCell;
use std::fs;
use std::io::Write as _;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Color, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::timer::after;
use smudge_core::widget::panel;
use smudge_core::window::{FitContent, SurfaceRole, ToplevelKind, WindowAttributes, open};
use smudge_platform::{
    PlatformError, RunUntil, WindowOptions, run_view_with, run_with_frame_script,
};
use smudge_text::{TextSystem, label};
use smudge_widgets::{Toasts, button, combobox, number_field, range_slider, slider, toast_host};

const APP: &str = "SMUDGE_TEST_APP";

fn window(title: &str) -> WindowAttributes {
    WindowAttributes::new()
        .title(title)
        .size(Size::new(200.0, 160.0))
        .clear_color(Color::WHITE)
}

/// A directory for the files of one run.
struct Files(PathBuf);

impl Files {
    fn new(name: &str) -> Files {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("headless-{name}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the directory of the test");
        Files(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).expect("the run wrote the file")
    }

    fn size(&self, name: &str) -> (u32, u32) {
        let bytes = fs::read(self.path(name)).expect("the run wrote the picture");
        let side = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().expect("a header"));
        (side(16), side(20))
    }

    /// Runs `app` with every output, `script` and more variables, and with no
    /// way to a window system.
    fn run(&self, app: &str, script: &str, more: &[(&str, &str)]) -> Output {
        fs::write(self.path("script.txt"), script).expect("the script");
        let mut run = Command::new(std::env::current_exe().expect("this test"));
        run.args(["--exact", "app", "--ignored", "--nocapture"])
            .env(APP, app)
            .env("SMUDGE_HEADLESS_SNAP", self.path("app.png"))
            .env("SMUDGE_HEADLESS_TREE", self.path("tree.json"))
            .env("SMUDGE_HEADLESS_SCRIPT", self.path("script.txt"));
        for name in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "WAYLAND_SOCKET",
            "XDG_RUNTIME_DIR",
        ] {
            run.env_remove(name);
        }
        run.envs(more.iter().copied());
        run.output().expect("the app starts")
    }

    fn passes(&self, app: &str, script: &str, more: &[(&str, &str)]) -> String {
        let output = self.run(app, script, more);
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}{error}");
        said
    }

    fn fails(&self, app: &str, script: &str, more: &[(&str, &str)]) -> String {
        let output = self.run(app, script, more);
        assert!(!output.status.success(), "the run must fail");
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        said + &String::from_utf8_lossy(&output.stderr)
    }
}

/// What the other tests start. It does nothing in an ordinary run of the tests.
#[test]
#[ignore = "the other tests run it in a process of its own"]
fn app() {
    let Ok(app) = std::env::var(APP) else {
        return;
    };
    TextSystem::bundled_only().install();
    let ended = match app.as_str() {
        "windows" => several_windows(RunUntil::FirstWindowCloses),
        "fits" => fits(),
        "last-window" => several_windows(RunUntil::LastWindowCloses),
        "faulty" => run_view_with(window("Faulty"), (), faulty, |_| {}),
        "sound" => run_view_with(window("Sound"), (), sound, |_| {}),
        "frames" => frame_script(Some(3)),
        "endless-frames" => frame_script(None),
        other => panic!("there is no app {other}"),
    };
    if let Err(error) = ended {
        assert!(matches!(error, PlatformError::Headless(_)), "{error:?}");
        panic!("{error}");
    }
}

fn several_windows(run_until: RunUntil) -> Result<(), PlatformError> {
    let options = WindowOptions {
        run_until,
        ..window("Main").into()
    };
    let late = RwSignal::new(false);
    run_view_with(
        options,
        late.clone(),
        |late| {
            let (start, shown) = (late.clone(), late.clone());
            panel()
                .column()
                .child(button("Open").on_press(|| {
                    let tools = window("Tools").size(Size::new(90.0, 60.0));
                    let _ = open(tools, || label("Tools are here"));
                    let ask = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: false });
                    let ask = window("Ask").size(Size::new(120.0, 70.0)).role(ask);
                    let _ = open(ask, || button("Done").on_press(smudge_core::window::close));
                }))
                .child(button("Later").on_press(move || {
                    let late = start.clone();
                    after(Duration::from_millis(80), move || late.set(true));
                }))
                .child(label(move || {
                    if shown.get() {
                        "It is later"
                    } else {
                        "It is now"
                    }
                    .to_owned()
                }))
                .child(button("Close").on_press(smudge_core::window::close))
                .into_any()
        },
        |_| {},
    )
}

/// Shows a window that opens as large as its content, and one that follows it.
fn fits() -> Result<(), PlatformError> {
    let fits = |title| window(title).fit_content(FitContent::AtStart);
    let wide = RwSignal::new(false);
    run_view_with(
        fits("Main").min_size(Size::new(0.0, 40.0)),
        wide,
        move |wide| {
            let (grow, shown, other) = (wide.clone(), wide.clone(), wide.clone());
            let bar = move |wide: RwSignal<bool>| {
                panel()
                    .width(move || px(if wide.get() { 110.0 } else { 70.2 }))
                    .height(px(30.0))
            };
            bar(shown)
                .role(Role::Button)
                .accessible_label("Open")
                .on_press(move || {
                    let (other, grow) = (other.clone(), grow.clone());
                    let _ = open(
                        window("Second")
                            .max_size(Size::new(100.0, 500.0))
                            .fit_content(FitContent::Always),
                        move || bar(other).child(button("Grow").on_press(move || grow.set(true))),
                    );
                })
                .into_any()
        },
        |_| {},
    )
}

fn faulty(_: &()) -> AnyElement {
    let gray = Color::rgb(170, 170, 170);
    panel()
        .column()
        .child(
            panel()
                .role(Role::Button)
                .width(px(40.0))
                .height(px(30.0))
                .activate_on_keys()
                .on_press(|| {}),
        )
        .child(panel().width(px(41.0)).height(px(30.0)).on_press(|| {}))
        .child(
            panel()
                .role(Role::Button)
                .accessible_label("Tiny")
                .width(px(12.0))
                .height(px(12.0))
                .on_press(|| {}),
        )
        .child(label("Faint words").text_color(gray))
        .child(
            panel()
                .role(Role::Group)
                .accessible_label("Trap")
                .focusable()
                .width(px(42.0))
                .height(px(30.0))
                .on_key(|event| match event.key {
                    Key::Tab => Handled::Yes,
                    _ => Handled::No,
                }),
        )
        .into_any()
}

fn sound(_: &()) -> AnyElement {
    let toasts = Toasts::new();
    toasts.show("Saved");
    panel()
        .column()
        .child(button("Save").on_press(|| {}))
        .child(button("Cancel").on_press(|| {}))
        .child(button("Off").disabled(true))
        .child(number_field("Count", RwSignal::new(2.0), 0.0..=9.0, 1.0))
        .child(combobox(|| vec!["Oslo".to_owned()], RwSignal::new(None)).accessible_label("City"))
        .child(slider(RwSignal::new(2.0), 0.0..=9.0, 1.0).accessible_label("Volume"))
        .child(
            range_slider(RwSignal::new(2.0), RwSignal::new(7.0), 0.0..=9.0)
                .accessible_labels("From", "To"),
        )
        .child(toast_host(&toasts))
        .child(
            panel()
                .role(Role::ListItem)
                .focusable()
                .height(px(24.0))
                .child(label("Words to read")),
        )
        .into_any()
}

fn frame_script(last: Option<u64>) -> Result<(), PlatformError> {
    let words = RwSignal::new("before");
    let shown = words.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (began, ended) = (Rc::clone(&seen), Rc::clone(&seen));
    let ran = run_with_frame_script(
        window("Frames"),
        move || label(move || shown.get().to_owned()),
        |_| {},
        move |attempt, _| {
            began.borrow_mut().push(format!("b{attempt}"));
            if attempt == 2 {
                words.set("after");
            }
        },
        move |attempt, stats, present| {
            assert!(present.is_none());
            assert_eq!(stats.nodes_painted > 0, attempt == 2, "attempt {attempt}");
            ended.borrow_mut().push(format!("a{attempt}"));
            match last {
                Some(last) if attempt == last => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        },
    );
    if last.is_some() {
        let seen = seen.borrow().join(" ");
        writeln!(std::io::stdout(), "attempts: {seen}").expect("the test reads it");
    }
    ran
}

#[test]
fn every_open_window_has_a_picture_and_an_entry() {
    let files = Files::new("windows");
    files.passes("windows", "press role:button[Open]", &[]);
    assert_eq!(files.size("app.png"), (200, 160));
    assert_eq!(files.size("app.1.png"), (90, 60));
    assert_eq!(files.size("app.2.png"), (120, 70));
    let tree = files.text("tree.json");
    for entry in [
        r#"{"index": 0, "role": "window", "title": "Main""#,
        r#"{"index": 1, "role": "window", "title": "Tools""#,
        r#"{"index": 2, "role": "dialog", "title": "Ask""#,
        r#""role": "button", "name": "Done""#,
    ] {
        assert!(tree.contains(entry), "{entry} in {tree}");
    }
}

#[test]
fn a_step_for_a_window_that_closed_fails_by_name() {
    let files = Files::new("closed");
    let script = "press role:button[Open]\npress role:button[Done]\npress role:button[Done]";
    let said = files.fails("windows", script, &[]);
    assert!(said.contains("line 3"), "{said}");
    assert!(said.contains("role:button[Done]"), "{said}");
    assert!(files.path("app.1.png").exists());
    assert!(!files.path("app.2.png").exists());
}

#[test]
fn the_size_and_the_scale_come_from_the_environment() {
    let files = Files::new("size");
    let size = ("SMUDGE_HEADLESS_SIZE", "150x100");
    let scale = ("SMUDGE_HEADLESS_SCALE", "2");
    files.passes("windows", "press role:button[Open]", &[size, scale]);
    assert_eq!(files.size("app.png"), (300, 200));
    assert_eq!(files.size("app.1.png"), (180, 120));
    let said = files.fails("windows", "", &[("SMUDGE_HEADLESS_SIZE", "wide")]);
    assert!(said.contains("SMUDGE_HEADLESS_SIZE"), "{said}");
    let huge = ("SMUDGE_HEADLESS_SIZE", "99999x100");
    let said = files.fails("windows", "", &[huge]);
    assert!(said.contains("99999x100"), "{said}");
}

#[test]
fn a_script_waits_while_time_goes_on() {
    let files = Files::new("later");
    let script = "press role:button[Later]\nwait text:It is later";
    files.passes("windows", script, &[]);
    assert!(files.text("tree.json").contains("It is later"));
}

#[test]
fn an_app_that_closes_itself_leaves_empty_lists_and_only_misses_a_picture() {
    let files = Files::new("none");
    let audit = files.path("audit.json");
    let audit = ("SMUDGE_HEADLESS_AUDIT", audit.to_str().expect("a path"));
    let no_picture = ("SMUDGE_HEADLESS_SNAP", "");
    files.passes("windows", "press role:button[Close]", &[audit, no_picture]);
    let said = files.fails("windows", "press role:button[Close]", &[audit]);
    assert!(said.contains("so there is no picture"), "{said}");
    let left = "press role:button[Close]\nkey Enter";
    let said = files.fails("windows", left, &[no_picture]);
    assert!(said.contains("line 2: `role:window` went away"), "{said}");
    assert_eq!(files.text("tree.json"), "[]");
    assert_eq!(files.text("audit.json"), "[]");
    assert!(!files.path("app.png").exists());
}

#[test]
fn a_key_goes_to_the_window_that_opened_last_and_then_to_that_of_the_step_before() {
    let files = Files::new("keys");
    let script = "press role:button[Open]\nkey Tab\nkey Enter\nwait role:button[Open]\n\
                  key Tab\nkey Tab\nkey Enter\nwait text:It is later";
    files.passes("windows", script, &[]);
    assert!(files.path("app.1.png").exists());
    assert!(!files.path("app.2.png").exists(), "Enter closed the dialog");
}

#[test]
fn the_next_window_is_the_first_once_the_first_has_closed() {
    let files = Files::new("last");
    let script = "press role:button[Open]\npress role:button[Close]";
    files.passes("last-window", script, &[]);
    assert_eq!(files.size("app.png"), (90, 60));
    assert_eq!(files.size("app.1.png"), (120, 70));
}

#[test]
fn a_window_that_fits_its_content_has_its_size() {
    let files = Files::new("fits");
    files.passes("fits", "press role:button[Open]", &[]);
    assert_eq!(files.size("app.png"), (71, 40));
    assert_eq!(files.size("app.1.png"), (71, 30));
    let script = "press role:button[Open]\npress role:button[Grow]";
    files.passes("fits", script, &[]);
    assert_eq!(
        files.size("app.png"),
        (71, 40),
        "it fits at the start alone"
    );
    assert_eq!(files.size("app.1.png"), (100, 30), "at most its largest");
    files.passes("fits", "", &[("SMUDGE_HEADLESS_SCALE", "2")]);
    assert_eq!(files.size("app.png"), (142, 80), "whole logical pixels");
    files.passes("fits", "", &[("SMUDGE_HEADLESS_SIZE", "150x100")]);
    assert_eq!(files.size("app.png"), (150, 100));
}

#[test]
fn a_script_or_a_file_that_is_no_good_is_named() {
    let files = Files::new("files");
    let said = files.fails("windows", "dance", &[]);
    assert!(said.contains("script.txt is no script"), "{said}");
    let missing = files.path("missing/app.png");
    let missing = ("SMUDGE_HEADLESS_SNAP", missing.to_str().expect("a path"));
    let said = files.fails("windows", "", &[missing]);
    assert!(said.contains("app.png could not be written"), "{said}");
    let nowhere = ("SMUDGE_HEADLESS_SCRIPT", "/nowhere.txt");
    let said = files.fails("windows", "", &[nowhere]);
    assert!(said.contains("/nowhere.txt could not be read"), "{said}");
}

#[test]
fn a_frame_script_runs_until_it_breaks() {
    let files = Files::new("frames");
    let said = files.passes("frames", "", &[]);
    assert!(
        said.contains("attempts: b0 a0 b1 a1 b2 a2 b3 a3\n"),
        "{said}"
    );
    assert!(files.text("tree.json").contains(r#""after""#));
    let said = files.fails("endless-frames", "", &[]);
    assert!(said.contains("within 10000 attempts"), "{said}");
}

#[test]
fn the_audit_finds_one_problem_of_each_kind() {
    let files = Files::new("audit");
    let audit = files.path("audit.json");
    let audit = ("SMUDGE_HEADLESS_AUDIT", audit.to_str().expect("a path"));
    let said = files.fails("faulty", "", &[audit]);
    let found = files.text("audit.json");
    assert!(said.contains("found 5 problems"), "{said}{found}");
    let problem = |kind: &str| {
        let start = format!("{{\"kind\": \"{kind}\"");
        let mut lines = found.lines().filter(|line| line.contains(&start));
        let line = lines.next().unwrap_or_else(|| panic!("{kind} in {found}"));
        assert!(lines.next().is_none(), "one {kind} in {found}");
        line.to_owned()
    };
    assert!(problem("no-name").contains("40, 30]"));
    assert!(problem("no-role").contains("41, 30]"));
    assert!(problem("small-target").contains("Tiny"));
    assert!(problem("contrast").contains("Faint words"));
    assert!(problem("focus-trap").contains("Trap"));
}

#[test]
fn the_audit_of_a_sound_app_finds_nothing() {
    let files = Files::new("sound");
    let audit = files.path("audit.json");
    let audit = ("SMUDGE_HEADLESS_AUDIT", audit.to_str().expect("a path"));
    let size = ("SMUDGE_HEADLESS_SIZE", "400x600");
    files.passes("sound", "", &[audit, size]);
    assert!(files.text("audit.json").contains("\"problems\": []"));
}
