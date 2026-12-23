//! Runs the Java side of the crate on this machine, against stand-ins for
//! Android and for Google's libraries. It decides when a form opens and that
//! nothing asks for an ad without consent.

use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Returns a program of the JDK that `JAVA_HOME` names, or the one on the path.
fn tool(name: &str) -> PathBuf {
    env::var_os("JAVA_HOME")
        .map(|home| Path::new(&home).join("bin").join(name))
        .filter(|tool| tool.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Runs `command` and returns what it wrote, or panics with it.
fn run(command: &mut Command) -> String {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().expect("the tool starts");
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(status.success(), "{stderr}");
    String::from_utf8_lossy(&stdout).into_owned()
}

#[test]
fn forms_open_in_front_and_nothing_asks_for_ads_without_consent() {
    if Command::new(tool("javac"))
        .arg("-version")
        .output()
        .is_err()
    {
        let _ = writeln!(std::io::stderr(), "skipped, because there is no JDK");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let classes = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ads");
    let rewards = classes.join("rewards");
    let _ = std::fs::remove_dir_all(&rewards);
    std::fs::create_dir_all(&rewards).expect("a folder");
    let sources = env::join_paths([root.join("java"), root.join("tests/java")]);
    run(Command::new(tool("javac"))
        .arg("-d")
        .arg(&classes)
        .arg("-sourcepath")
        .arg(sources.expect("paths"))
        .arg(root.join("tests/java/dev/smudge/AdsTest.java")));
    let said = run(Command::new(tool("java"))
        .arg("-cp")
        .arg(&classes)
        .arg("dev.smudge.AdsTest")
        .arg(&rewards));
    assert!(said.contains("ADS_OK"), "{said}");
}
