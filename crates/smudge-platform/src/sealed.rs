//! Tests that run an app, in a process that sees nothing of the desktop.

use std::process::Command;
use std::time::Duration;
use std::{env, process, thread};

/// Says that a check runs in the process of its own.
const SEALED: &str = "SMUDGE_TEST_SEALED";

/// How long a check takes at most.
const PATIENCE: Duration = Duration::from_secs(60);

/// Runs `check`, the body of the test with the whole path `name`, in a process that
/// sees nothing of the desktop. An app connects to the session bus when it starts.
pub(crate) fn sealed(name: &str, check: impl FnOnce()) {
    if env::var_os(SEALED).is_some() {
        thread::spawn(|| {
            thread::sleep(PATIENCE);
            eprintln!("the check does not end");
            process::exit(3);
        });
        return check();
    }
    let nowhere = "/nonexistent";
    let output = Command::new(env::current_exe().expect("the test binary"))
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env(SEALED, "1")
        .env("HOME", nowhere)
        .env("XDG_RUNTIME_DIR", nowhere)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")
        .output()
        .expect("the test runs again");
    let said = String::from_utf8_lossy(&output.stdout);
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}{failed}"
    );
}
