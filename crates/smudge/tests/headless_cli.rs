//! The `form` example without a window, against a harness that takes the same
//! steps.

#![cfg(all(
    feature = "headless-cli",
    feature = "window",
    feature = "bundled-fonts",
    not(any(target_arch = "wasm32", target_os = "android"))
))]

use std::path::Path;
use std::process::Command;

use smudge::prelude::*;
use smudge_test::Harness;

#[path = "../examples/form/view.rs"]
mod view;

use view::{CLEAR, WINDOW_SIZE, form};

const STEPS: &str = "\
type \"Ada\" into role:text-input[Name]
press role:radio-button[Pro]
type \"ada@example.org\" into role:text-input[Email]
press role:button[Submit]
";

fn content() -> Element<Panel> {
    form(RwSignal::new(String::new()), RwSignal::new(String::new()))
}

/// The app that the other test starts. It does nothing in an ordinary run.
#[test]
#[ignore = "the other test runs it in a process of its own"]
fn app() {
    if std::env::var_os("SMUDGE_HEADLESS_SNAP").is_none() {
        return;
    }
    TextSystem::bundled_only().install();
    let window = WindowAttributes::new()
        .title("Smudge form")
        .size(WINDOW_SIZE)
        .clear_color(CLEAR);
    run_with(window, content, |app| {
        app.set_color_scheme(Some(ColorScheme::Dark));
    })
    .expect("the run ends well");
}

#[test]
fn a_run_without_a_window_draws_what_a_harness_does() {
    let files = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let [steps, picture, tree] = ["form.txt", "form.png", "form.json"].map(|name| files.join(name));
    std::fs::write(&steps, STEPS).expect("the script");
    let mut run = Command::new(std::env::current_exe().expect("this test"));
    run.args(["--exact", "app", "--ignored"])
        .env("SMUDGE_HEADLESS_SCRIPT", &steps)
        .env("SMUDGE_HEADLESS_SNAP", &picture)
        .env("SMUDGE_HEADLESS_TREE", &tree);
    for name in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "XDG_RUNTIME_DIR",
    ] {
        run.env_remove(name);
    }
    let output = run.output().expect("the app starts");
    assert!(output.status.success(), "{output:?}");

    TextSystem::bundled_only().install();
    let Size { width, height } = WINDOW_SIZE;
    let mut harness = Harness::with_clear_color(width, height, 1.0, CLEAR, content);
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.app().set_system_reduced_motion(true);
    harness.settle();
    for step in STEPS.lines() {
        let step = smudge::core::selector::Script::parse(step).expect("a step");
        step.run(harness.app(), |_| {}).expect("the step works");
        harness.settle();
    }
    let drawn = std::fs::read(&picture).expect("the picture");
    assert!(drawn == harness.png(), "the pictures differ");

    let tree = std::fs::read_to_string(&tree).expect("the tree");
    let tree: serde_json::Value = serde_json::from_str(&tree).expect("the tree is JSON");
    let nodes = tree[0]["nodes"]
        .as_array()
        .expect("the nodes of the window");
    let name = nodes.iter().find(|node| node["name"] == "Name");
    assert_eq!(name.expect("the field")["value"], "Ada");
}
