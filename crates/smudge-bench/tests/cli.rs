//! Checks the benchmark's command-line guidance without running a scene.

use std::process::Command;

#[test]
fn an_invalid_scene_shows_the_same_choices_as_help() {
    let bench = env!("CARGO_BIN_EXE_smudge-bench");
    let invalid = Command::new(bench)
        .args(["--scene", "invalid"])
        .output()
        .expect("the benchmark executable runs");
    assert!(!invalid.status.success());
    let error = String::from_utf8(invalid.stderr).expect("the error is UTF-8");
    let help = Command::new(bench)
        .arg("--help")
        .output()
        .expect("the benchmark executable runs");
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).expect("the help is UTF-8");
    assert_eq!(
        error.strip_prefix("smudge-bench: unknown scene invalid\n"),
        Some(help.as_str())
    );
    assert!(help.contains("s10|s11|s12|s13"));
    let keys = help
        .split_once("--scene ")
        .and_then(|(_, flags)| flags.split_whitespace().next())
        .expect("help lists scene keys after --scene");
    assert!(keys.split('|').any(|key| key == "s16"));
    assert!(keys.split('|').any(|key| key == "s17"));
}
