//! The `build` command, which builds an app with a recipe for its release.
//!
//! The recipe goes to cargo as arguments, so the manifest of the app stays as
//! it is.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::inspect::{Binary, Kind};

/// The nightly toolchain of the minimal recipe. Its flags are unstable and may
/// change with any other.
pub(crate) const NIGHTLY: &str = "nightly-2026-11-14";

/// The flags of the compiler in a static build. The linker is the one that
/// the toolchain brings, so a build for another processor needs no other.
const STATIC_FLAGS: [&str; 2] = ["-Ctarget-feature=+crt-static", "-Clinker=rust-lld"];

/// Writes the addresses that the program corrects in itself at its start as a bitmap,
/// which the musl of every supported toolchain reads. The flag is one of the linker
/// in [`STATIC_FLAGS`], and a compiler as the linker would refuse it.
const PACKED: &str = "-Clink-arg=--pack-dyn-relocs=relr";

/// The libraries of C that are parts of musl itself. Crates name them for the
/// linker all the same, as they must for other C libraries, and the toolchain
/// has no files for them.
const PARTS_OF_MUSL: [&str; 7] = ["crypt", "dl", "m", "pthread", "resolv", "rt", "util"];

/// A `build` invocation.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Build {
    /// Whether to build with the minimal recipe.
    minimal: bool,
    /// Whether to build one file that loads no library.
    alone: bool,
    /// The targets that the options name. Without one, the build is for the
    /// machine it runs on.
    targets: Vec<String>,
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
    let mut alone = false;
    let mut targets = Vec::new();
    let mut passed = Vec::new();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let (flag, value) = match option.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (option.as_str(), None),
        };
        let mut value = || {
            value
                .or_else(|| options.next().map(String::as_str))
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--profile" => profile = Some(value()?),
            "--target" => targets.push(String::from(value()?)),
            "--static" => alone = true,
            "--release" | "-r" => {}
            _ => passed.push(option.clone()),
        }
    }
    let minimal = match profile {
        Some("minimal") => true,
        Some(other) => return Err(format!("{other} is no profile of build, which has minimal")),
        None if alone => false,
        None => return Err(String::from("build needs --profile minimal or --static")),
    };
    if let Some(other) = targets.iter().find(|name| !name.contains("-linux-musl"))
        && alone
    {
        return Err(format!(
            "--static builds for Linux with the C library musl, such as for \
             x86_64-unknown-linux-musl, and not for {other}"
        ));
    }
    Ok(Build {
        minimal,
        alone,
        targets,
        passed,
    })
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

/// The targets that `build` is for on the machine `host`.
fn targets(build: &Build, host: &str) -> Vec<String> {
    if !build.targets.is_empty() {
        return build.targets.clone();
    }
    let processor = host.split('-').next().unwrap_or(host);
    vec![if build.alone {
        format!("{processor}-unknown-linux-musl")
    } else {
        String::from(host)
    }]
}

/// Says that a static build lacks `target` in `toolchain`, or in the one in use
/// without a name, and which command adds it.
fn lacks_target(target: &str, toolchain: Option<&str>) -> String {
    let toolchain = toolchain.map(|name| format!(" --toolchain {name}"));
    format!(
        "a static build needs the target {target}. Install it with: rustup target add \
         {target}{}",
        toolchain.unwrap_or_default()
    )
}

/// The arguments of cargo that run `build` on the machine `host`.
fn arguments(build: &Build, host: &str) -> Vec<String> {
    let mut arguments = vec![String::from("build"), String::from("--release")];
    for target in targets(build, host) {
        arguments.extend([String::from("--target"), target]);
    }
    if build.alone {
        arguments.push(String::from("--message-format=json-render-diagnostics"));
    }
    if build.minimal {
        for feature in [
            "build-std=std,panic_abort",
            // Naming features replaces the default ones, so they stand here as well.
            "build-std-features=backtrace,panic-unwind,optimize_for_size",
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
    }
    arguments.extend(build.passed.iter().cloned());
    arguments
}

/// The compiler flags of a static build, as cargo reads them from the
/// environment. The linker looks into `libraries` as well. The flags of whoever
/// builds, `encoded` or `plain` as cargo takes them, come last and so win over
/// the others.
fn static_flags(libraries: &Path, encoded: Option<OsString>, plain: Option<OsString>) -> OsString {
    const BETWEEN: &str = "\u{1f}";
    let mut flags = OsString::from(STATIC_FLAGS.join(BETWEEN));
    flags.push(BETWEEN);
    flags.push("-Lnative=");
    flags.push(libraries);
    let own = encoded.or_else(|| {
        let plain = plain?.into_string().ok()?;
        let words: Vec<_> = plain.split_whitespace().collect();
        Some(words.join(BETWEEN).into())
    });
    let names_a_linker = |own: &OsString| own.to_string_lossy().contains("linker=");
    if !own.as_ref().is_some_and(names_a_linker) {
        flags.push(BETWEEN);
        flags.push(PACKED);
    }
    if let Some(own) = own.filter(|own| !own.is_empty()) {
        flags.push(BETWEEN);
        flags.push(own);
    }
    flags
}

/// Writes an empty library for each of [`PARTS_OF_MUSL`] into the target
/// directory of the app, and answers where they are.
///
/// # Errors
///
/// Returns why there is no such directory.
fn write_parts_of_musl(build: &Build) -> Result<PathBuf, String> {
    let mut cargo = tool(build, "cargo");
    cargo.args(["metadata", "--no-deps", "--format-version", "1"]);
    let mut options = build.passed.iter();
    while let Some(option) = options.next() {
        if option.starts_with("--manifest-path") {
            cargo.arg(option);
            if !option.contains('=') {
                cargo.args(options.next());
            }
        }
    }
    let metadata = printed(cargo.stderr(Stdio::inherit()))?;
    let metadata: serde_json::Value =
        serde_json::from_str(&metadata).map_err(|_| String::from("cargo finds no app here"))?;
    let target = metadata["target_directory"].as_str();
    let libraries = Path::new(target.ok_or("cargo names no target directory")?).join("smudge/musl");
    let failed = |error| format!("{}: {error}", libraries.display());
    std::fs::create_dir_all(&libraries).map_err(failed)?;
    for name in PARTS_OF_MUSL {
        std::fs::write(libraries.join(format!("lib{name}.a")), "!<arch>\n").map_err(failed)?;
    }
    Ok(libraries)
}

/// The programs that cargo built, from the messages it printed.
fn programs(messages: &str) -> Vec<String> {
    let messages = messages.lines().filter_map(|line| {
        let message: serde_json::Value = serde_json::from_str(line).ok()?;
        Some(message.get("executable")?.as_str()?.to_owned())
    });
    messages.collect()
}

/// Checks that the program at `path` is one file that runs on its own, and
/// answers the names of libraries that it may still ask for, which it never gets.
///
/// # Errors
///
/// Returns what it needs beside itself.
fn check_static(path: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    let binary = Binary::read(bytes).map_err(|reason| format!("{path}: {reason}"))?;
    let names = |list: &[&[u8]]| -> Vec<String> {
        let names = list.iter().map(|name| String::from_utf8_lossy(name));
        names.map(std::borrow::Cow::into_owned).collect()
    };
    let needed = names(&binary.needed);
    if !needed.is_empty() {
        return Err(format!(
            "{path} is not static: it needs {}",
            needed.join(", ")
        ));
    }
    if let Some(interpreter) = binary.interpreter {
        let interpreter = String::from_utf8_lossy(interpreter);
        return Err(format!("{path} is not static: {interpreter} starts it"));
    }
    if !matches!(binary.kind, Kind::StaticPie | Kind::Exec) {
        return Err(format!("{path} is no program that starts on its own"));
    }
    Ok(names(&binary.embedded))
}

/// Runs rustup and answers what it printed.
///
/// # Errors
///
/// Returns why it gave nothing.
fn rustup(arguments: &[&str]) -> Result<String, String> {
    printed(Command::new("rustup").args(arguments))
        .map_err(|error| format!("the minimal profile needs rustup: {error}"))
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
/// Returns what the machine lacks, or why a program is not static.
fn start(build: &Build) -> Result<bool, String> {
    if build.minimal {
        let toolchains = rustup(&["toolchain", "list"])?;
        let installed = ["component", "list", "--installed", "--toolchain", NIGHTLY];
        if let Some(reason) = missing(&toolchains, &rustup(&installed)?) {
            return Err(reason);
        }
    }
    let version = printed(tool(build, "rustc").arg("-vV"))?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("the compiler does not name its machine")?;
    if build.alone {
        for target in targets(build, host) {
            let print = ["--print", "target-libdir", "--target", &target];
            let library = printed(tool(build, "rustc").args(print))?;
            if library.is_empty() || !Path::new(library.trim()).is_dir() {
                return Err(lacks_target(&target, build.minimal.then_some(NIGHTLY)));
            }
        }
    }
    if build.minimal {
        eprintln!(
            "cargo smudge: building with {NIGHTLY} for the smallest size. The code runs slower, \
             and a panic ends the app at once, without a message."
        );
    }
    let mut cargo = tool(build, "cargo");
    cargo.args(arguments(build, host));
    let failed = |error| format!("cargo could not start: {error}");
    if !build.alone {
        return cargo
            .status()
            .map(|status| status.success())
            .map_err(failed);
    }
    let libraries = write_parts_of_musl(build)?;
    let [encoded, plain] = ["CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS"].map(std::env::var_os);
    let flags = static_flags(&libraries, encoded, plain);
    let output = cargo
        .env("CARGO_ENCODED_RUSTFLAGS", flags)
        .stderr(Stdio::inherit())
        .output()
        .map_err(failed)?;
    if !output.status.success() {
        return Ok(false);
    }
    for path in programs(&String::from_utf8_lossy(&output.stdout)) {
        let bytes = std::fs::read(&path).map_err(|error| format!("{path}: {error}"))?;
        let asked = check_static(&path, &bytes)?;
        eprintln!(
            "cargo smudge: {path} is one static file of {} bytes",
            bytes.len()
        );
        if !asked.is_empty() {
            eprintln!(
                "cargo smudge: it names {}, which a static program cannot load. What asks for \
                 them does not work.",
                asked.join(", ")
            );
        }
    }
    Ok(true)
}

/// Prepares `name`, a program of the toolchain that `build` uses.
fn tool(build: &Build, name: &str) -> Command {
    if build.minimal {
        let mut command = Command::new("rustup");
        command.args(["run", NIGHTLY, name]);
        return command;
    }
    let named = std::env::var_os(name.to_uppercase());
    Command::new(named.unwrap_or_else(|| name.into()))
}

/// Runs `command` and answers what it printed.
///
/// # Errors
///
/// Returns why it does not start.
fn printed(command: &mut Command) -> Result<String, String> {
    let output = command
        .output()
        .map_err(|error| format!("{} cannot run: {error}", command.get_program().display()))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
