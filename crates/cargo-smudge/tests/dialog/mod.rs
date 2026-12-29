//! Release builds of two apps of `tests/consumers`, which the tests share.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::budget::repository;

/// The option of `cargo smudge build` for one file that loads no library.
pub(crate) const STATIC: [&str; 1] = ["--static"];

/// What the build says when a static app has the fonts of the machine alone.
pub(crate) const NO_STATIC_FONT: &str = "a static program on Linux needs a font";

/// An app of `tests/consumers`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct App {
    /// Its directory.
    directory: &'static str,
    /// The name of its program.
    program: &'static str,
}

/// A small app that asks for a line of text.
pub(crate) const ENTRY: App = App {
    directory: "entry-dialog",
    program: "consumer-entry-dialog",
};

/// A tool with every kind of dialog, for shell scripts.
pub(crate) const TOOL: App = App {
    directory: "dialog",
    program: "smudge-dialog",
};

/// Copies the files of `source` to `dir`, with the paths to the workspace put
/// right in its manifest.
fn copy(source: &Path, dir: &Path) {
    std::fs::create_dir_all(dir).expect("a directory for the app");
    for entry in std::fs::read_dir(source).expect("the app") {
        let path = entry.expect("a file of the app").path();
        let name = path.file_name().expect("a file has a name");
        if path.is_dir() {
            copy(&path, &dir.join(name));
        } else if name == "Cargo.toml" {
            let manifest = std::fs::read_to_string(&path).expect("the manifest");
            let there = "\"../../../crates/";
            assert!(manifest.contains(there), "the app finds smudge elsewhere");
            let crates = repository().join("crates").display().to_string();
            let manifest = manifest.replace(there, &format!("\"{crates}/"));
            std::fs::write(dir.join(name), manifest).expect("the manifest");
        } else {
            std::fs::copy(&path, dir.join(name)).expect("a file of the app");
        }
    }
}

/// Builds `app` with `options` of `cargo smudge build`, or with cargo where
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
pub(crate) fn build(
    app: App,
    options: &[&str],
    arguments: &[&str],
) -> Result<(PathBuf, String), String> {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native-size");
    let App { directory, program } = app;
    let app = scratch.join(directory);
    copy(&repository().join("tests/consumers").join(directory), &app);
    std::fs::copy(repository().join("Cargo.lock"), app.join("Cargo.lock")).expect("the lockfile");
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
    let program = format!("target/x86_64-unknown-linux-{system}/release/{program}");
    Ok((scratch.join(program), said))
}
