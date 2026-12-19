//! Where a failed comparison writes its images.
//!
//! The working directory and the environment belong to the whole process, so
//! every case runs one of the ignored tests in a child process of its own.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use smudge_core::geometry::Color;
use smudge_core::widget::panel;
use smudge_test::Harness;

/// The ignored test whose comparison fails.
const MISMATCH: &str = "a_child_compares_surfaces_that_differ";

/// The ignored test whose comparison passes.
const MATCH: &str = "a_child_compares_surfaces_that_match";

/// The variable [`run`] sets, without which the ignored tests do nothing.
const CHILD: &str = "SMUDGE_TEST_FAILURE_IMAGES_CHILD";

/// The panic both processes of a failed comparison agree on.
const DIFFERENCE: &str = "the surface differs from the expected surface at pixel (0, 0): \
                          damaged [255, 0, 0, 255], expected [0, 0, 255, 255].";

/// A small surface filled with `color`, after its first frame.
fn filled(color: Color) -> Harness {
    let mut harness = Harness::with_clear_color(4.0, 3.0, 1.0, color, panel);
    harness.frame();
    harness
}

/// The surface the failing child damaged.
fn damaged() -> Harness {
    filled(Color::rgb(255, 0, 0))
}

/// The surface the failing child expected.
fn expected() -> Harness {
    filled(Color::rgb(0, 0, 255))
}

#[test]
#[ignore = "fails on purpose, and only in a child process"]
fn a_child_compares_surfaces_that_differ() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    damaged().assert_matches(&expected());
}

#[test]
#[ignore = "compares only in a child process"]
fn a_child_compares_surfaces_that_match() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    damaged().assert_matches(&damaged());
    damaged().assert_matches_full_repaint();
}

/// Creates an empty directory for the case called `name`, holding a project
/// directory at each of the `projects` paths.
fn scratch(name: &str, projects: &[&str]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("the last run's directory is removable");
    }
    std::fs::create_dir_all(&root).expect("the scratch directory is writable");
    for project in projects {
        std::fs::create_dir_all(root.join(project)).expect("the scratch directory is writable");
    }
    std::fs::canonicalize(root).expect("the scratch directory exists")
}

/// Runs the ignored `test` from `project`, with `target` as its
/// `CARGO_TARGET_DIR`.
fn run(test: &str, project: &Path, target: Option<&Path>) -> Output {
    let binary = std::env::current_exe().expect("the test binary has a path");
    let mut command = Command::new(binary);
    command
        .args([test, "--exact", "--ignored", "--nocapture"])
        .current_dir(project)
        .env(CHILD, "1")
        .env_remove("CARGO_TARGET_DIR");
    if let Some(target) = target {
        command.env("CARGO_TARGET_DIR", target);
    }
    command.output().expect("the test binary runs")
}

/// Runs the failing comparison from `project` and returns what it printed.
fn fail(project: &Path, target: Option<&Path>) -> String {
    let output = run(MISMATCH, project, target);
    assert!(!output.status.success(), "the comparison fails");
    let printed = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(printed.contains(DIFFERENCE), "{printed}");
    printed
}

/// Runs the failing comparison from `project` and returns the directory it
/// reports, after checking that the directory is below `target` and holds both
/// images.
fn images(project: &Path, setting: Option<&Path>, target: &Path) -> PathBuf {
    let printed = fail(project, setting);
    let (_, rest) = printed
        .split_once("Wrote both images to ")
        .unwrap_or_else(|| panic!("no directory is reported: {printed}"));
    let (directory, _) = rest.split_once(".\n").expect("the report ends the panic");
    let directory = PathBuf::from(directory);
    assert!(
        directory.starts_with(target.join("smudge-test-failures")),
        "{} is not below {}",
        directory.display(),
        target.display()
    );
    assert!(directory.ends_with(MISMATCH), "{}", directory.display());
    let read = |name: &str| std::fs::read(directory.join(name)).expect("the image was written");
    assert_eq!(read("damaged.png"), damaged().png());
    assert_eq!(read("expected.png"), expected().png());
    directory
}

/// Where the harness would write if it followed its own source.
fn beside_the_harness() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/smudge-test-failures")
}

#[test]
fn a_failure_writes_below_the_working_directory_by_default() {
    let root = scratch("default-target", &["app"]);
    let app = root.join("app");

    images(&app, None, &app.join("target"));
    images(&app, Some(Path::new("")), &app.join("target"));

    assert!(!beside_the_harness().join(MISMATCH).exists());
}

#[test]
fn a_failure_follows_a_relative_target_directory() {
    let root = scratch("relative-target", &["app"]);

    images(
        &root.join("app"),
        Some(Path::new("../built")),
        &root.join("built"),
    );

    assert!(!root.join("app/target").exists());
}

#[test]
fn projects_with_one_target_directory_keep_their_images_apart() {
    let root = scratch("shared-target", &["one/app", "two/app"]);
    let target = root.join("shared");

    let one = images(&root.join("one/app"), Some(&target), &target);
    let two = images(&root.join("two/app"), Some(&target), &target);

    assert_ne!(one, two);
    assert!(one.join("damaged.png").exists(), "the first pair is kept");
    assert_eq!(
        images(&root.join("one/app"), Some(&target), &target),
        one,
        "a project reuses its directory"
    );
}

#[test]
fn a_blocked_directory_keeps_the_mismatch_and_says_why() {
    let root = scratch("blocked-target", &["app"]);
    let app = root.join("app");
    std::fs::write(app.join("target"), "a file").expect("the scratch directory is writable");

    let printed = fail(&app, None);

    let blocked = app.join("target").join("smudge-test-failures");
    assert!(
        printed.contains(&format!("Could not create {}", blocked.display())),
        "{printed}"
    );
}

#[test]
fn a_passing_comparison_writes_nothing() {
    let root = scratch("passing", &["app"]);
    let app = root.join("app");

    let output = run(MATCH, &app, None);

    assert!(output.status.success());
    let mut entries = std::fs::read_dir(&app).expect("the project directory exists");
    assert!(entries.next().is_none());
}
