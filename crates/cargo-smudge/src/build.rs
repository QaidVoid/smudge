//! The `build` command, which builds an app with a recipe for its release.
//!
//! The recipe goes to cargo as arguments, so the manifest of the app stays as
//! it is.

use std::process::{Command, ExitCode};

/// The nightly toolchain of the minimal recipe. Its flags are unstable and may
/// change with any other.
pub(crate) const NIGHTLY: &str = "nightly-2026-11-14";

/// A `build` invocation of the minimal recipe.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Build {
    /// Whether the options name a target. Without one, the build is for the
    /// machine it runs on.
    names_target: bool,
    /// The options that go to cargo as they are.
    passed: Vec<String>,
}

/// Parses a `build` invocation, answering none when the arguments name another
/// command, and the reason when they name this one wrongly.
pub(crate) fn parse(args: &[String]) -> Option<Result<Build, String>> {
    let (name, options) = args.split_first()?;
    (name == "build").then(|| parse_options(options))
}

/// Parses what follows `build`.
///
/// # Errors
///
/// Returns what is wrong with it.
fn parse_options(options: &[String]) -> Result<Build, String> {
    let mut profile = None;
    let mut passed = Vec::new();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let (flag, value) = match option.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (option.as_str(), None),
        };
        if flag == "--profile" {
            let value = value.or_else(|| options.next().map(String::as_str));
            profile = Some(value.ok_or("--profile needs a value")?);
        } else if !["--release", "-r"].contains(&flag) {
            passed.push(option.clone());
        }
    }
    match profile {
        Some("minimal") => Ok(Build {
            names_target: passed
                .iter()
                .any(|option| option == "--target" || option.starts_with("--target=")),
            passed,
        }),
        Some(other) => Err(format!("{other} is no profile of build, which has minimal")),
        None => Err(String::from("build needs --profile minimal")),
    }
}

/// Says what the minimal recipe lacks on this machine and which command adds
/// it, or none when it has everything. `toolchains` and `components` are the
/// lists that rustup prints, the second one for [`NIGHTLY`].
fn missing(toolchains: &str, components: &str) -> Option<String> {
    let has = |list: &str, name: &str| list.lines().any(|line| line.starts_with(name));
    if !has(toolchains, NIGHTLY) {
        return Some(format!(
            "the minimal profile needs the toolchain {NIGHTLY}. Install it with: \
             rustup toolchain install {NIGHTLY} --profile minimal --component rust-src"
        ));
    }
    if !has(components, "rust-src") {
        return Some(format!(
            "the minimal profile needs the component rust-src of {NIGHTLY}. Install it with: \
             rustup component add rust-src --toolchain {NIGHTLY}"
        ));
    }
    None
}

/// The arguments of cargo that build `build` for `host`, unless it names
/// another target.
fn arguments(build: &Build, host: &str) -> Vec<String> {
    let mut arguments = vec![String::from("build"), String::from("--release")];
    if !build.names_target {
        arguments.extend([String::from("--target"), String::from(host)]);
    }
    for feature in [
        "build-std=std,panic_abort",
        "panic-immediate-abort",
        "profile-rustflags",
    ] {
        arguments.push(format!("-Z{feature}"));
    }
    for setting in [
        "opt-level=\"z\"",
        "lto=\"fat\"",
        "codegen-units=1",
        "strip=true",
        "panic=\"immediate-abort\"",
        "rustflags=[\"-Cforce-unwind-tables=no\"]",
    ] {
        arguments.push(String::from("--config"));
        arguments.push(format!("profile.release.{setting}"));
    }
    arguments.extend(build.passed.iter().cloned());
    arguments
}

/// Runs rustup and answers what it printed.
///
/// # Errors
///
/// Returns why it gave nothing.
fn rustup(arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("rustup")
        .args(arguments)
        .output()
        .map_err(|error| format!("the minimal profile needs rustup, which cannot run: {error}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Builds the app.
pub(crate) fn run(build: &Build) -> ExitCode {
    match start(build) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("cargo smudge: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// Runs cargo and answers whether it succeeded.
///
/// # Errors
///
/// Returns what the machine lacks.
fn start(build: &Build) -> Result<bool, String> {
    let toolchains = rustup(&["toolchain", "list"])?;
    let installed = ["component", "list", "--installed", "--toolchain", NIGHTLY];
    if let Some(reason) = missing(&toolchains, &rustup(&installed)?) {
        return Err(reason);
    }
    let version = rustup(&["run", NIGHTLY, "rustc", "-vV"])?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or_else(|| format!("the compiler of {NIGHTLY} does not name its machine"))?;
    eprintln!(
        "cargo smudge: building with {NIGHTLY} for the smallest size. The code runs slower, \
         and a panic ends the app at once, without a message."
    );
    Command::new("rustup")
        .args(["run", NIGHTLY, "cargo"])
        .args(arguments(build, host))
        .status()
        .map(|status| status.success())
        .map_err(|error| format!("cargo could not start: {error}"))
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
