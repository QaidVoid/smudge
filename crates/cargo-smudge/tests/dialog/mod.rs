//! Release builds of `tests/consumers/entry-dialog`, which the tests share.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::budget::repository;

/// The option of `cargo smudge build` for one file that loads no library.
pub(crate) const STATIC: [&str; 1] = ["--static"];

/// What the build says when a static app has the fonts of the machine alone.
pub(crate) const NO_STATIC_FONT: &str = "a static program on Linux needs a font";

/// Copies the app to `dir`, so that its build has a lockfile of its own, and
/// takes the workspace's versions.
fn copy_app(dir: &Path) {
    let source = repository().join("tests/consumers/entry-dialog");
    let read = |file: &str| std::fs::read_to_string(source.join(file)).expect("a file of the app");
    let library = repository().join("crates/smudge").display().to_string();
    let manifest = read("Cargo.toml");
    let there = "\"../../../crates/smudge\"";
    assert!(manifest.contains(there), "the app finds smudge elsewhere");
    let manifest = manifest.replace(there, &format!("{library:?}"));
    std::fs::create_dir_all(dir.join("src")).expect("a directory for the app");
    for (file, text) in [
        ("Cargo.toml", manifest),
        ("src/main.rs", read("src/main.rs")),
    ] {
        std::fs::write(dir.join(file), text).expect("a file of the app");
    }
    std::fs::copy(repository().join("Cargo.lock"), dir.join("Cargo.lock")).expect("the lockfile");
}

/// Builds the app with `options` of `cargo smudge build`, or with cargo where
/// there are none, and with `arguments`. Answers where the program is and what
/// the build said.
///
/// # Errors
///
/// Returns what the build says that the machine or the app lacks.
///
/// # Panics
///
/// Panics when the build fails for another reason.
pub(crate) fn build(options: &[&str], arguments: &[&str]) -> Result<(PathBuf, String), String> {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native-size");
    let app = scratch.join("app");
    copy_app(&app);
    let mut build = if options.is_empty() {
        let mut build = Command::new(env!("CARGO"));
        build.args(["build", "--release", "--target", "x86_64-unknown-linux-gnu"]);
        build
    } else {
        let mut build = Command::new(env!("CARGO_BIN_EXE_cargo-smudge"));
        build.args(["smudge", "build"]).args(options);
        build
    };
    let output = build
        .current_dir(&app)
        .args(arguments)
        .env("CARGO_TARGET_DIR", scratch.join("target"))
        .env("CARGO_ENCODED_RUSTFLAGS", "")
        .env("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER", "cc")
        .output()
        .expect("a build could not start");
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    let lacks = [
        "the minimal profile needs",
        "a static build needs",
        NO_STATIC_FONT,
    ];
    if let Some(lack) = lacks.iter().find_map(|lack| said.find(lack)) {
        return Err(said[lack..].trim().to_owned());
    }
    assert!(output.status.success(), "the app does not build:\n{said}");
    let system = if options.contains(&"--static") {
        "musl"
    } else {
        "gnu"
    };
    let program = format!("target/x86_64-unknown-linux-{system}/release/consumer-entry-dialog");
    Ok((scratch.join(program), said))
}
