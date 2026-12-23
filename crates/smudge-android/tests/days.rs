//! Runs the calendar of the scheduled notifications on this machine. It is
//! Java, because Android posts them without the app's library, and takes nothing
//! from Android.

use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Returns a program of the JDK that `JAVA_HOME` names, or the one on the path.
fn tool(name: &str) -> PathBuf {
    env::var_os("JAVA_HOME")
        .map(|home| Path::new(&home).join("bin").join(name))
        .filter(|tool| tool.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

#[test]
fn each_day_has_one_notification_whatever_the_clock_does() {
    if Command::new(tool("javac"))
        .arg("-version")
        .output()
        .is_err()
    {
        let _ = writeln!(std::io::stderr(), "skipped, because there is no JDK");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let classes = Path::new(env!("CARGO_TARGET_TMPDIR")).join("days");
    let compiled = Command::new(tool("javac"))
        .arg("-d")
        .arg(&classes)
        .arg(root.join("java/dev/smudge/Daily.java"))
        .arg(root.join("tests/java/DailyTest.java"))
        .output()
        .expect("javac starts");
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let ran = Command::new(tool("java"))
        .arg("-cp")
        .arg(&classes)
        .arg("dev.smudge.DailyTest")
        .output()
        .expect("java starts");
    let said = String::from_utf8_lossy(&ran.stdout);
    let failed = String::from_utf8_lossy(&ran.stderr);
    assert!(said.contains("DAYS_OK"), "{failed}");
}
