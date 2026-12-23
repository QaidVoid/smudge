//! Checks the benchmark's command-line guidance and headless report publication.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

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
    assert!(keys.split('|').any(|key| key == "s18"));
}

const DEFAULT_REPORT: &str = "s2-damage-headless.jsonl";
const GOOD: &[u8] = b"previous good report\n";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bench-{}-{name}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path).expect("private test directory");
        Self(path)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_smudge-bench"));
        command.current_dir(&self.0).args([
            "--scene",
            "s2",
            "--backend",
            "headless",
            "--warmup",
            "0",
            "--frames",
            "2",
            "--repeats",
            "2",
            "--scale",
            "0.125",
        ]);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command()
            .args(args)
            .output()
            .expect("the benchmark executable runs")
    }

    fn entries(&self) -> usize {
        fs::read_dir(&self.0).expect("test output").count()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(not(feature = "gpu"))]
#[test]
fn report_survives_failed_renderer_selection_at_the_default_path() {
    let dir = Scratch::new("default");
    let path = dir.0.join(DEFAULT_REPORT);
    fs::write(&path, GOOD).expect("seed the default report");
    let result = dir.run(&["--renderer", "gpu"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("gpu feature"));
    assert_eq!(fs::read(path).expect("previous report"), GOOD);
    assert_eq!(dir.entries(), 1);
}

#[cfg(not(feature = "gpu"))]
#[test]
fn report_is_not_created_for_a_failed_renderer_at_an_explicit_path() {
    let dir = Scratch::new("missing");
    let result = dir.run(&["--renderer", "gpu", "--out", "missing.jsonl"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("gpu feature"));
    assert_eq!(dir.entries(), 0);
}

#[test]
fn report_replacement_publishes_only_the_complete_ordered_cpu_run() {
    let dir = Scratch::new("cpu");
    let prior = dir.0.join("previous");
    let report = dir.0.join(DEFAULT_REPORT);
    fs::write(&prior, GOOD).expect("seed the old report");
    fs::hard_link(&prior, &report).expect("retain a reader of the previous report");
    let result = dir.run(&[]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(report).expect("complete report");
    let mut lines = text.lines();
    let mut check = |prefix: &str| {
        let line = lines.next().expect("expected a report line");
        assert!(line.starts_with(prefix) && line.ends_with('}'), "{line}");
    };
    check(r#"{"type":"env","#);
    for repeat in 0..2 {
        check(&format!(r#"{{"type":"mount","repeat":{repeat},"#));
        for frame in 0..2 {
            check(&format!(
                r#"{{"type":"frame","repeat":{repeat},"frame":{frame},"#
            ));
        }
        check(&format!(
            r#"{{"type":"repeat_summary","repeat":{repeat},"frames":2,"#
        ));
    }
    check(r#"{"type":"summary","frames":4,"#);
    assert!(lines.next().is_none());
    assert!(
        fs::read(prior).expect("previous report") == GOOD,
        "old reader saw replacement bytes"
    );
    assert_eq!(dir.entries(), 2);
}

#[cfg(unix)]
#[test]
fn report_refuses_links_without_changing_the_link_or_its_target() {
    let dir = Scratch::new("link");
    let link = dir.0.join("output.jsonl");
    let target = dir.0.join("original");
    fs::write(&target, GOOD).expect("seed the link target");
    std::os::unix::fs::symlink(&target, &link).expect("link to prior report");
    let result = dir.run(&["--out", "output.jsonl"]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(
        error.contains("output.jsonl") && (error.contains("link") || error.contains("regular")),
        "{error}"
    );
    assert_eq!(fs::read_link(link).expect("original link"), target);
    assert_eq!(fs::read(target).expect("link target"), GOOD);
    assert_eq!(dir.entries(), 2);
}

#[test]
fn report_refuses_a_directory_as_the_destination() {
    let dir = Scratch::new("dir");
    let target = dir.0.join("output.jsonl");
    fs::create_dir(&target).expect("make directory");
    let result = dir.run(&["--out", "output.jsonl"]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(
        error.contains("output.jsonl") && error.contains("regular"),
        "{error}"
    );
    assert!(target.is_dir());
    assert_eq!(dir.entries(), 1);
}

#[cfg(unix)]
#[test]
fn report_refuses_a_socket_without_replacing_it() {
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixDatagram;

    let dir = Scratch::new("socket");
    let socket = dir.0.join("out");
    let _bound = match UnixDatagram::bind(&socket) {
        Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
            eprintln!("cannot bind socket at {}: {error}", socket.display());
            return;
        }
        result => result.expect("bind private socket"),
    };
    let result = dir.run(&["--out", "out"]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(
        error.contains("out") && error.contains("regular"),
        "{error}"
    );
    assert!(
        fs::symlink_metadata(socket)
            .expect("socket")
            .file_type()
            .is_socket()
    );
    assert_eq!(dir.entries(), 1);
}

#[cfg(unix)]
#[test]
fn report_checks_the_callers_write_access_before_replacing_a_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = Scratch::new("denied");
    let path = dir.0.join(DEFAULT_REPORT);
    fs::write(&path, GOOD).expect("seed the previous report");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o460)).expect("owner can only read");
    if fs::OpenOptions::new().write(true).open(&path).is_ok() {
        eprintln!("write access despite mode 0460, cannot reproduce denied access");
        return;
    }
    let result = dir.run(&[]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains(DEFAULT_REPORT));
    assert_eq!(fs::read(path).expect("previous report"), GOOD);
    assert_eq!(dir.entries(), 1);
}

#[test]
fn report_success_does_not_depend_on_the_stderr_reader() {
    let dir = Scratch::new("stderr");
    let (reader, writer) = std::io::pipe().expect("diagnostic pipe");
    drop(reader);
    let result = dir.command().stderr(writer).status().expect("headless run");
    assert!(result.success(), "{result}");
    let report = fs::read_to_string(dir.0.join(DEFAULT_REPORT)).expect("published report");
    assert!(
        report
            .lines()
            .last()
            .expect("summary")
            .starts_with(r#"{"type":"summary","frames":4,"#)
    );
    assert_eq!(dir.entries(), 1);
}
