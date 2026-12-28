//! Guards the size of a small desktop app, and which libraries it can reach.
//!
//! The app is `tests/consumers/entry-dialog`. The sizes of the last
//! measurement, how far each may grow and the libraries are in
//! `tests/consumers/size-budget.toml`. This prints rows with the numbers of
//! the current code, to put into that file:
//!
//! ```sh
//! cargo test -p cargo-smudge --test native_size -- --nocapture
//! ```

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

mod budget;

use std::path::Path;
use std::process::Command;

use budget::{Row, repository, run};

/// The arguments of an app with the machine's fonts and no default feature.
const SYSTEM_FONTS: [&str; 3] = ["--no-default-features", "--features", "system-fonts"];

/// Each row of the budget file, whether `cargo smudge build` builds its app
/// with the minimal profile, and the arguments of the build.
const BUILDS: [(&str, bool, &[&str]); 3] = [
    ("linux-default", false, &[]),
    ("linux-system-fonts", false, &SYSTEM_FONTS),
    ("linux-minimal", true, &SYSTEM_FONTS),
];

/// Compares the report of `cargo smudge inspect` with `row`, and answers what
/// the report has that the row does not allow.
fn compare(row: &Row, report: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let kind = field(report, "ELF type:").join(" ");
    if !["exec", "pie", "static-pie"].contains(&&*kind) {
        errors.push(format!("{} is no executable but {kind}", row.name));
    }
    for (label, allowed, does) in [
        ("needed:", &row.needed, "needs"),
        ("embedded names:", &row.embedded, "names"),
    ] {
        for name in field(report, label) {
            if !allowed.contains(&name) {
                errors.push(format!(
                    "{} {does} {name}, which its row does not allow",
                    row.name
                ));
            }
        }
    }
    errors
}

/// The names behind `label` in a report of `cargo smudge inspect`.
fn field(report: &str, label: &str) -> Vec<String> {
    let line = report.lines().find_map(|line| line.strip_prefix(label));
    let names = line.expect("the report has every label").trim();
    let names = names.split(", ").filter(|name| *name != "none");
    names.map(String::from).collect()
}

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

#[test]
fn a_report_that_reaches_more_than_its_row_fails_with_the_names() {
    let row = &Row::read_all(
        "[dialog]\nbytes = 1\ngrowth_percent = 1\ncompiler = \"rustc 1\"\n\
         needed = \"libc.so.6 libm.so.6\"\nembedded = \"libX11.so.6\"\n",
    )[0];
    let report = "ELF type:       pie\ninterpreter:    /lib/ld.so.1\n\
                  needed:         libc.so.6\nembedded names: libX11.so.6\n\
                  load alignment: 0x1000 (every PT_LOAD)\n";
    assert_eq!(compare(row, report), Vec::<String>::new());
    let more = report
        .replace("libc.so.6", "libc.so.6, libz.so.1")
        .replace("libX11.so.6", "libX11.so.6, libEGL.so.1")
        .replace("pie", "shared-object");
    let errors = compare(row, &more).join("\n");
    for part in [
        "dialog is no executable",
        "dialog needs libz.so.1",
        "dialog names libEGL.so.1",
    ] {
        assert!(errors.contains(part), "{part} is not in: {errors}");
    }
    assert_eq!(errors.lines().count(), 3, "{errors}");
}

#[test]
fn a_small_app_stays_as_small_as_it_was_and_reaches_no_other_library() {
    let rows = budget::rows("linux-");
    let names: Vec<_> = rows.iter().map(|row| &*row.name).collect();
    assert_eq!(names, BUILDS.map(|(name, ..)| name));

    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native-size");
    let app = scratch.join("app");
    copy_app(&app);
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compiler = run(Command::new(rustc).arg("--version"));
    let compiler = String::from_utf8_lossy(&compiler).trim().to_owned();
    let mut errors = Vec::new();
    for (row, (_, minimal, arguments)) in rows.iter().zip(BUILDS) {
        let mut build = if minimal {
            let mut build = Command::new(env!("CARGO_BIN_EXE_cargo-smudge"));
            build.args(["smudge", "build", "--profile", "minimal"]);
            build
        } else {
            let mut build = Command::new(env!("CARGO"));
            build.args(["build", "--release", "--target", "x86_64-unknown-linux-gnu"]);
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
        let said = String::from_utf8_lossy(&output.stderr);
        let lack = said.find("the minimal profile needs");
        if let Some(lack) = lack.filter(|_| std::env::var_os("CI").is_none()) {
            eprintln!("{} skipped, because {}", row.name, said[lack..].trim());
            continue;
        }
        assert!(
            output.status.success(),
            "{} does not build:\n{said}",
            row.name
        );
        let compiler = said
            .split_whitespace()
            .find(|word| minimal && word.starts_with("nightly-"))
            .unwrap_or(&compiler);
        let binary = scratch.join("target/x86_64-unknown-linux-gnu/release/consumer-entry-dialog");
        let bytes = std::fs::metadata(&binary).expect("the app").len();
        let packed = run(Command::new("gzip").args(["-9", "-n", "-c"]).arg(&binary)).len();
        let report = run(Command::new(env!("CARGO_BIN_EXE_cargo-smudge"))
            .args(["smudge", "inspect"])
            .arg(&binary));
        let report = String::from_utf8_lossy(&report);
        eprintln!(
            "# {packed} bytes with gzip\n[{}]\nbytes = {bytes}\ngrowth_percent = {}\n\
             compiler = {compiler:?}\nneeded = {:?}\nembedded = {:?}\n",
            row.name,
            row.growth_percent,
            field(&report, "needed:").join(" "),
            field(&report, "embedded names:").join(" ")
        );
        if let Err(error) = row.check(bytes) {
            errors.push(format!(
                "{error}. {} built it then, and {compiler} now",
                row.compiler
            ));
        }
        errors.extend(compare(row, &report));
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
