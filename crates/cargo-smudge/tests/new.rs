//! Integration tests for `cargo smudge new`, `init` and `android new`.
//!
//! Each test makes a package in a fresh directory outside this repository,
//! so cargo never adds it to this workspace, with the switch that writes
//! the smudge dependency without asking the registry. The checks then
//! build the package offline against this workspace's crates, through a
//! patch only the check passes, from this workspace's lockfile, so the
//! files the commands wrote stay as a user gets them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;

/// Serializes the checks, which share one target directory.
static CHECK: Mutex<()> = Mutex::new(());

/// The repository's root.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository's root could not be resolved")
}

/// A fresh, empty directory named after `name`, outside this repository,
/// removed again when the test passes.
struct Scratch(PathBuf);

impl Scratch {
    /// Makes the directory.
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("cargo-smudge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the scratch directory could not be made");
        let dir = dir
            .canonicalize()
            .expect("the scratch directory could not be resolved");
        // Cargo adds a package it makes inside a workspace to that
        // workspace's members, so a scratch directory in this repository
        // would change its manifest.
        assert!(
            !dir.starts_with(repository()),
            "the temporary directory {} lies in the repository",
            dir.display()
        );
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// Runs `cargo smudge` with `args` in `dir`.
fn smudge(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-smudge"))
        .current_dir(dir)
        .env("CARGO_SMUDGE_SKIP_ADD", "1")
        .args(args)
        .output()
        .expect("cargo smudge could not start")
}

/// Checks the package in `dir` offline against this workspace's crates, in
/// this profile, and answers cargo's output.
fn check(dir: &Path, profile: &str) -> Output {
    let _check = CHECK.lock().unwrap_or_else(|lock| lock.into_inner());
    std::fs::copy(repository().join("Cargo.lock"), dir.join("Cargo.lock"))
        .expect("the workspace's lockfile could not be copied");
    let smudge = repository().join("crates/smudge");
    Command::new("cargo")
        .current_dir(dir)
        .env(
            "CARGO_TARGET_DIR",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("scaffold-target"),
        )
        .args([
            "check",
            "--offline",
            "--profile",
            profile,
            "--config",
            &format!(
                "patch.crates-io.smudge.path={:?}",
                smudge.display().to_string()
            ),
        ])
        .output()
        .expect("cargo could not start")
}

/// Panics with cargo's output unless `output` succeeded.
fn assert_ok(output: &Output, what: &str) {
    assert!(
        output.status.success(),
        "{what} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Panics unless the package in `dir`, named `demo`, names this command's
/// smudge version and the `hot-reload` feature, carries the template, and
/// checks without warnings of its own.
fn assert_template(dir: &Path) {
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).expect("a manifest");
    assert!(
        manifest.contains(&format!("smudge = \"={}\"", env!("CARGO_PKG_VERSION"))),
        "the manifest does not pin this command's smudge version:\n{manifest}"
    );
    assert!(
        manifest.contains("hot-reload = [\"smudge/hot-reload\"]"),
        "the manifest has no hot-reload feature:\n{manifest}"
    );
    let main = std::fs::read_to_string(dir.join("src/main.rs")).expect("a main");
    assert_eq!(
        main,
        include_str!("../template/main.rs"),
        "the main is not the template"
    );
    let output = check(dir, "dev");
    assert_ok(&output, "cargo check");
    // Cargo closes the warnings of each package with a line that names it.
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        !errors.contains("warning: `demo`"),
        "the template warns:\n{errors}"
    );
}

#[test]
fn new_makes_an_app_that_checks() {
    let scratch = Scratch::new("new");
    let output = smudge(&scratch.0, &["new", "demo", "--vcs", "none"]);
    assert_ok(&output, "cargo smudge new");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("cd demo") && said.contains("cargo smudge dev"),
        "the command named no next steps:\n{said}"
    );
    assert_template(&scratch.0.join("demo"));
}

#[test]
fn init_makes_an_app_in_an_empty_directory() {
    let scratch = Scratch::new("init");
    let output = smudge(&scratch.0, &["init", "--name", "demo", "--vcs", "none"]);
    assert_ok(&output, "cargo smudge init");
    assert_template(&scratch.0);
}

#[test]
fn init_overwrites_no_source() {
    for source in ["src/main.rs", "main.rs"] {
        let scratch = Scratch::new("init-over");
        let dir = &scratch.0;
        let path = dir.join(source);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a source directory");
        std::fs::write(&path, "fn main() {}\n").expect("a source");
        let output = smudge(dir, &["init", "--vcs", "none"]);
        assert!(!output.status.success(), "init went ahead over {source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(source),
            "the refusal does not name {source}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("the source"),
            "fn main() {}\n",
            "init touched {source}"
        );
        assert!(!dir.join("Cargo.toml").exists(), "init wrote a manifest");
    }
}

#[test]
fn android_new_makes_an_app_that_checks_on_the_desktop() {
    let scratch = Scratch::new("android-new");
    let made = ["android", "new", "my-app", "--vcs", "none"];
    let output = smudge(&scratch.0, &made);
    assert_ok(&output, "cargo smudge android new");
    let said = String::from_utf8_lossy(&output.stdout);
    for step in ["cd my-app", "cargo run", "cargo smudge android run"] {
        assert!(said.contains(step), "{step} is not in:\n{said}");
    }
    let dir = scratch.0.join("my-app");
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).expect("a manifest");
    for part in [
        &*format!("version = \"={}\"", env!("CARGO_PKG_VERSION")),
        "default-features = false",
        "\"system-fonts\"",
        "id = \"com.example.my_app\"",
        "lto = \"fat\"",
        "opt-level = \"s\"",
        "to use it.\nsmudge = ",
        "smudge-core.opt-level = 3",
        "[lib]\nname = \"my_app_lib\"",
    ] {
        assert!(manifest.contains(part), "{part} is not in:\n{manifest}");
    }
    assert!(dir.join("android/res/mipmap-anydpi/icon.xml").is_file());
    let output = check(&dir, "release");
    assert_ok(&output, "cargo check");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        !errors.contains("warning: `my-app`"),
        "the template warns:\n{errors}"
    );
    assert!(
        !errors.contains("did not match any packages"),
        "the profile names a crate the app does not have:\n{errors}"
    );
}

#[test]
fn refuses_what_would_not_become_an_app_before_it_makes_a_folder() {
    let scratch = Scratch::new("refused");
    for (args, part) in [
        (&["android", "new", "\u{e9}t\u{e9}"][..], "--name"),
        (&["new", "a", "--name", "\u{65e5}\u{672c}"], "--name"),
        (&["android", "new", "a", "--edition", "2015"], "2018"),
        (&["android", "new", "."], "android new my-app"),
        (&["new", "."], "cargo smudge init"),
    ] {
        let output = smudge(&scratch.0, args);
        assert!(!output.status.success(), "{args:?} went ahead");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains(part), "{part} is not in:\n{errors}");
        assert!(!errors.contains("cargo init"), "{errors}");
        let made = std::fs::read_dir(&scratch.0)
            .expect("the directory")
            .count();
        assert_eq!(made, 0, "{args:?} made something");
    }
    let named = ["android", "new", "\u{e9}t\u{e9}", "--name", "ete"];
    assert_ok(
        &smudge(&scratch.0, &named),
        "a folder with a name of its own",
    );
}

#[test]
fn a_profile_goes_to_the_root_of_a_workspace() {
    let scratch = Scratch::new("member");
    std::fs::write(
        scratch.0.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\n",
    )
    .expect("a workspace");
    let output = smudge(&scratch.0, &["android", "new", "my-app", "--vcs", "none"]);
    assert_ok(&output, "cargo smudge android new");
    let manifest = scratch.0.join("my-app/Cargo.toml");
    let manifest = std::fs::read_to_string(manifest).expect("a manifest");
    assert!(
        !manifest.contains("[profile"),
        "cargo ignores it:\n{manifest}"
    );
    let said = String::from_utf8_lossy(&output.stdout);
    let root = scratch.0.join("Cargo.toml");
    for part in [
        "[profile.release]",
        "lto = \"fat\"",
        &*root.display().to_string(),
    ] {
        assert!(said.contains(part), "{part} is not in:\n{said}");
    }
}

/// Lists the files below `dir` by their paths from it, except for those that
/// a published template has beside the app.
fn files_of_the_app(dir: &Path) -> Vec<PathBuf> {
    let beside = [
        ".git",
        ".github",
        "Cargo.lock",
        "LICENSE-APACHE",
        "LICENSE-MIT",
        "README.md",
        "target",
    ];
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            let name = path.strip_prefix(dir).expect("a path below the folder");
            if beside.iter().any(|other| name == Path::new(other)) {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                found.push(name.to_path_buf());
            }
        }
    }
    found.sort();
    found
}

/// Compares a checkout of the published template, whose path is in
/// `SMUDGE_ANDROID_TEMPLATE`, with what this version of the command makes.
#[test]
#[ignore = "needs a checkout of the published template"]
fn the_published_template_is_what_android_new_makes() {
    let template = std::env::var_os("SMUDGE_ANDROID_TEMPLATE")
        .map(PathBuf::from)
        .expect("SMUDGE_ANDROID_TEMPLATE holds the path of the template");
    let manifest = std::fs::read_to_string(template.join("Cargo.toml")).expect("a manifest");
    let name = manifest
        .lines()
        .find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
        .expect("the package has a name");
    let scratch = Scratch::new("template");
    assert_ok(
        &smudge(&scratch.0, &["android", "new", name, "--vcs", "git"]),
        "cargo smudge android new",
    );
    let made = scratch.0.join(name);
    let files = files_of_the_app(&made);
    assert_eq!(files_of_the_app(&template), files);
    for file in files {
        let read = |dir: &Path| std::fs::read_to_string(dir.join(&file)).expect("a text file");
        assert_eq!(read(&template), read(&made), "{}", file.display());
    }
}
