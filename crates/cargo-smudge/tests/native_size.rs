//! Guards the size of two desktop apps, and which libraries they can reach.
//!
//! The apps are `tests/consumers/entry-dialog`, which is small, and
//! `tests/consumers/dialog`, which is complete. The sizes of the last
//! measurement, how far each may grow and the libraries are in
//! `tests/consumers/size-budget.toml`. This prints rows with the numbers of
//! the current code, to put into that file:
//!
//! ```sh
//! CI=1 cargo test -p cargo-smudge --test native_size -- --nocapture
//! ```
//!
//! Without `CI`, it skips the rows that this machine cannot build, and the
//! smallest static ones, whose builds take long and have little of their own.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

mod budget;
mod dialog;

use std::process::Command;

use budget::{Row, run};
use dialog::{App, ENTRY, STATIC, TOOL};

/// The arguments of an app with the machine's fonts and no default feature.
const SYSTEM_FONTS: [&str; 3] = ["--no-default-features", "--features", "system-fonts"];

/// Each row of the budget file, its app, the options of `cargo smudge build` that build
/// it, or none where cargo does, and the other arguments of the build.
const BUILDS: [(&str, App, &[&str], &[&str]); 8] = [
    ("linux-default", ENTRY, &[], &[]),
    ("linux-system-fonts", ENTRY, &[], &SYSTEM_FONTS),
    ("linux-minimal", ENTRY, &MINIMAL, &SYSTEM_FONTS),
    ("linux-static", ENTRY, &STATIC, &[]),
    (
        "linux-static-minimal",
        ENTRY,
        &["--static", "--profile", "minimal"],
        &[],
    ),
    ("linux-dialog", TOOL, &[], &[]),
    ("linux-dialog-static", TOOL, &STATIC, &[]),
    (
        "linux-dialog-static-minimal",
        TOOL,
        &["--static", "--profile", "minimal"],
        &[],
    ),
];

/// The option of the smallest build.
const MINIMAL: [&str; 2] = ["--profile", "minimal"];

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

    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compiler = run(Command::new(rustc).arg("--version"));
    let compiler = String::from_utf8_lossy(&compiler).trim().to_owned();
    let mut errors = Vec::new();
    let in_ci = std::env::var_os("CI").is_some();
    for (row, (_, app, options, arguments)) in rows.iter().zip(BUILDS) {
        let minimal = options.contains(&"minimal");
        if minimal && options.contains(&"--static") && !in_ci {
            eprintln!("{} skipped, because only CI builds it", row.name);
            continue;
        }
        let (binary, said) = match dialog::build(app, options, arguments) {
            Ok(built) => built,
            Err(lack) if !in_ci => {
                eprintln!("{} skipped, because {lack}", row.name);
                continue;
            }
            Err(lack) => panic!("{} does not build: {lack}", row.name),
        };
        let compiler = said
            .split_whitespace()
            .find(|word| minimal && word.starts_with("nightly-"))
            .unwrap_or(&compiler);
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
