//! The `new`, `init` and `android new` commands, which make a Smudge app with
//! cargo's own `new` and `init` and write the template over the source cargo
//! made.
//!
//! They only run cargo and write files, so unlike `dev` they work on every
//! platform.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The template's `src/main.rs`, which the guide shows as its first sample.
const TEMPLATE: &str = include_str!("../template/main.rs");

/// The feature table the template appends to the manifest cargo wrote, so
/// `cargo smudge dev` turns hot reload on and `cargo run` leaves it off.
const FEATURES: &str = "\n[features]\nhot-reload = [\"smudge/hot-reload\"]\n";

/// The `src/lib.rs` of an app that also runs on Android, whose library
/// Android loads and whose binary the desktop starts.
const ANDROID_TEMPLATE: &str = include_str!("../template/android/lib.rs");

/// The icon of an app on Android.
const ANDROID_ICON: &str = include_str!("../template/android/icon.xml");

/// The features of smudge an app that also runs on Android takes: the
/// defaults, with the fonts of the system in place of bundled ones.
const ANDROID_SMUDGE: [&str; 3] = ["window", "a11y", "system-fonts"];

/// What the manifest of an app for Android says above its dependency on
/// smudge.
const ANDROID_GRID: &str =
    "# Grid layout is left out to keep the app small. Add \"grid\" to the features to use it.\n";

/// The profile an app for Android appends to its manifest, which makes a
/// release small. The crates that lay out, draw and send each frame are built
/// for speed.
const ANDROID_PROFILE: &str = r#"[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"

# These crates run for every frame, so they are built for speed.
[profile.release.package]
smudge-android.opt-level = 3
smudge-core.opt-level = 3
smudge-cpu.opt-level = 3
smudge-text.opt-level = 3
taffy.opt-level = 3
"#;

/// The environment variable that makes the commands write the smudge
/// dependency themselves instead of running `cargo add`, as [`make`]
/// describes.
const SKIP_ADD_ENVIRONMENT: &str = "CARGO_SMUDGE_SKIP_ADD";

/// Which of the commands runs.
#[derive(Debug, PartialEq)]
pub(crate) enum Kind {
    /// `new`, which makes a new package at a path.
    New,
    /// `init`, which makes a package in an existing directory.
    Init,
    /// `android new`, which makes a package that also runs on Android.
    Android,
}

/// One `new`, `init` or `android new` invocation.
#[derive(Debug, PartialEq)]
pub(crate) struct Scaffold {
    /// Which command runs.
    kind: Kind,
    /// The path the package goes to, which `init` defaults to the current
    /// directory.
    path: Option<String>,
    /// The options passed through to cargo: `--name`, `--vcs` and
    /// `--edition`, each with its value.
    passed: Vec<String>,
}

/// The options the commands pass through to cargo, each taking a value.
const PASSED: [&str; 3] = ["--name", "--vcs", "--edition"];

/// Parses a `new` or `init` invocation, answering none when the arguments
/// name neither command, and the reason when they name one wrongly.
pub(crate) fn parse(args: &[String]) -> Option<Result<Scaffold, String>> {
    let kind = match args.first().map(String::as_str) {
        Some("new") => Kind::New,
        Some("init") => Kind::Init,
        _ => return None,
    };
    Some(parse_options(kind, &args[1..]))
}

/// Parses what follows `android new`.
///
/// # Errors
///
/// Returns what is wrong with it.
pub(crate) fn parse_android(args: &[String]) -> Result<Scaffold, String> {
    parse_options(Kind::Android, args)
}

/// Parses the path and the options of the command `kind`.
///
/// # Errors
///
/// Returns what is wrong with them.
fn parse_options(kind: Kind, args: &[String]) -> Result<Scaffold, String> {
    let mut path = None;
    let mut passed = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if let Some((flag, value)) = arg.split_once('=')
            && PASSED.contains(&flag)
        {
            passed.push(String::from(flag));
            passed.push(String::from(value));
            index += 1;
        } else if PASSED.contains(&arg.as_str()) {
            let Some(value) = args.get(index + 1) else {
                return Err(format!("{arg} needs a value"));
            };
            passed.push(arg.clone());
            passed.push(value.clone());
            index += 2;
        } else if arg.starts_with('-') {
            return Err(format!(
                "{arg} is not an option of this command, which passes only \
                 --name, --vcs and --edition to cargo"
            ));
        } else if path.is_none() {
            path = Some(arg.clone());
            index += 1;
        } else {
            return Err(format!("the command takes one path, and {arg} is a second"));
        }
    }
    if kind != Kind::Init && path.is_none() {
        return Err(String::from("new needs the path of the package"));
    }
    if passed
        .chunks(2)
        .any(|option| option == ["--edition", "2015"])
    {
        return Err(String::from(
            "the template needs the edition 2018 or a later one",
        ));
    }
    Ok(Scaffold { kind, path, passed })
}

/// Makes the package, and answers success, or reports why it failed.
pub(crate) fn run(scaffold: &Scaffold) -> ExitCode {
    match make(scaffold) {
        Ok(dir) => {
            println!("made the Smudge app in {}", dir.display());
            println!("next steps:");
            if let Some(path) = &scaffold.path {
                println!("  cd {path}");
            }
            if scaffold.kind == Kind::Android {
                println!("  cargo run");
                println!("  cargo smudge android run");
            } else {
                println!("  cargo smudge dev");
            }
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("cargo smudge: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// Makes the package and answers its directory.
///
/// The smudge dependency is added with `cargo add`, which asks the registry
/// for the version, unless [`SKIP_ADD_ENVIRONMENT`] is set, when it is
/// written as `cargo add` would write it. Only this crate's tests set it,
/// since they build offline, and it is the commands' one test-only path.
///
/// # Errors
///
/// Returns why a step failed: a file `init` would overwrite, or a cargo
/// command that failed. Once cargo has made the package, a later failure
/// also says what was left and how to start again.
fn make(scaffold: &Scaffold) -> Result<PathBuf, String> {
    let dir = PathBuf::from(scaffold.path.as_deref().unwrap_or("."));
    if scaffold.kind != Kind::Init && dir.exists() {
        return Err(format!(
            "{} is there already, and new makes a folder of its own. Give it the name of a new \
             one{}",
            dir.display(),
            match scaffold.kind {
                Kind::Android => ", such as `cargo smudge android new my-app`",
                Kind::New | Kind::Init => ", or use `cargo smudge init` for an empty one",
            }
        ));
    }
    check_name(scaffold, &dir)?;
    if scaffold.kind == Kind::Init {
        // `cargo init` would build on a source it finds, the root
        // `main.rs` included, and the template would then replace it, so
        // the command refuses as `cargo init` does for a manifest.
        for file in ["Cargo.toml", "src/main.rs", "main.rs"] {
            let found = dir.join(file);
            if found.exists() {
                return Err(format!(
                    "{} already exists, and init does not overwrite it",
                    found.display()
                ));
            }
        }
    }
    let command = match scaffold.kind {
        Kind::New | Kind::Android => "new",
        Kind::Init => "init",
    };
    cargo(
        Path::new("."),
        [command, "--bin"]
            .into_iter()
            .map(String::from)
            .chain(scaffold.passed.iter().cloned())
            .chain(std::iter::once(dir.display().to_string())),
    )?;
    finish(&dir, &scaffold.kind).map_err(|reason| match scaffold.kind {
        Kind::New | Kind::Android => format!(
            "{reason}. Cargo made the package at {}, which is not finished: \
             remove that directory and run new again",
            dir.display()
        ),
        // The directory was there before, so only what cargo wrote in it
        // goes, which is what the refusal above looks for.
        Kind::Init => {
            let place = match &scaffold.path {
                Some(path) => path.as_str(),
                None => "the current directory",
            };
            format!(
                "{reason}. Cargo made the package in {place}, which is not \
                 finished: remove the Cargo.toml and src/main.rs it wrote \
                 there and run init again"
            )
        }
    })?;
    Ok(dir)
}

/// Refuses a package name the compiler takes for no crate, before anything
/// is made. Cargo itself only warns about it.
///
/// # Errors
///
/// Returns the name, and how to choose another one.
fn check_name(scaffold: &Scaffold, dir: &Path) -> Result<(), String> {
    let passed = scaffold.passed.chunks(2);
    let mut named = passed.filter(|option| option[0] == "--name");
    let name = match named.next_back() {
        Some(option) => option[1].clone(),
        None => std::path::absolute(dir)
            .ok()
            .and_then(|dir| Some(dir.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default(),
    };
    if name.is_ascii() {
        return Ok(());
    }
    Err(format!(
        "{name} cannot be the name of a package, because Rust takes only the letters a to z, \
         digits, _ and - there. Choose one with --name. The folder can keep its own"
    ))
}

/// Adds the smudge dependency and the feature to the package cargo made in
/// `dir`, and writes the template of `kind` over its source.
///
/// # Errors
///
/// Returns why a step failed.
fn finish(dir: &Path, kind: &Kind) -> Result<(), String> {
    let features: &[&str] = match kind {
        Kind::Android => &ANDROID_SMUDGE,
        Kind::New | Kind::Init => &[],
    };
    let manifest = dir.join("Cargo.toml");
    let version = env!("CARGO_PKG_VERSION");
    if std::env::var_os(SKIP_ADD_ENVIRONMENT).is_some() {
        add_without_registry(&manifest, version, features)?;
    } else {
        cargo(dir, add_arguments(version, features))?;
    }
    append(&manifest, FEATURES)?;
    let source = dir.join("src");
    if *kind != Kind::Android {
        return write(&source.join("main.rs"), TEMPLATE);
    }
    let name = package_name(&manifest)?;
    let workspace = workspace_of(dir);
    let library = format!("{}_lib", name.replace('-', "_"));
    let text = std::fs::read_to_string(&manifest)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let text = text.replacen("\nsmudge = ", &format!("\n{ANDROID_GRID}smudge = "), 1);
    write(&manifest, &text)?;
    append(&manifest, &android_table(&name, &library))?;
    match workspace {
        None => append(&manifest, &format!("\n{ANDROID_PROFILE}"))?,
        Some(root) => println!(
            "the package belongs to the workspace of {}, and cargo reads profiles only there. \
             These lines make a release small:\n\n{ANDROID_PROFILE}",
            root.display()
        ),
    }
    write(&source.join("lib.rs"), ANDROID_TEMPLATE)?;
    let main = format!(
        "fn main() -> Result<(), smudge::prelude::PlatformError> {{\n    {library}::main()\n}}\n"
    );
    write(&source.join("main.rs"), &main)?;
    let icons = dir.join("android/res/mipmap-anydpi");
    std::fs::create_dir_all(&icons).map_err(|error| format!("{}: {error}", icons.display()))?;
    write(&icons.join("icon.xml"), ANDROID_ICON)
}

/// The manifest of the workspace the package in `dir` belongs to, unless
/// that is its own.
fn workspace_of(dir: &Path) -> Option<PathBuf> {
    let output = Command::new("cargo")
        .current_dir(dir)
        .args(["locate-project", "--workspace", "--message-format", "plain"])
        .output()
        .ok()?;
    let root = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    let own = dir.join("Cargo.toml").canonicalize().ok()?;
    (output.status.success() && root.canonicalize().ok()? != own).then_some(root)
}

/// The name of the package whose manifest cargo wrote to `manifest`.
///
/// # Errors
///
/// Returns why it could not be read.
fn package_name(manifest: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(manifest)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    text.lines()
        .find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
        .map(String::from)
        .ok_or_else(|| format!("{} names no package", manifest.display()))
}

/// The tables that name the `library` of the package `name` and say which
/// app it is on Android. The id is a placeholder that already keeps two such
/// apps apart on one device.
fn android_table(name: &str, library: &str) -> String {
    let plain = |each: char| {
        if each.is_ascii_alphanumeric() {
            each
        } else {
            '_'
        }
    };
    let mut part: String = name.chars().map(plain).collect();
    if !part.starts_with(|first: char| first.is_ascii_alphabetic()) {
        part.insert_str(0, "app");
    }
    format!(
        "\n# A name of its own, which `cargo smudge dev` needs to patch the library.\n\
         [lib]\nname = \"{library}\"\n\
         \n[package.metadata.smudge.android]\n\
         # Choose an id of your own before people install the app. It stays for good.\n\
         id = \"com.example.{part}\"\n\
         label = \"{name}\"\n\
         icon = \"@mipmap/icon\"\n\
         resources = \"android/res\"\n"
    )
}

/// The arguments of the `cargo add` that adds smudge at `version`, with only
/// `features` when there are some, run in the package's directory. The app's
/// smudge speaks the wire format of this command, so it is pinned to this
/// command's own version.
pub(crate) fn add_arguments(version: &str, features: &[&str]) -> Vec<String> {
    let mut arguments = vec![String::from("add"), format!("smudge@={version}")];
    if !features.is_empty() {
        arguments.push(String::from("--no-default-features"));
        arguments.push(String::from("--features"));
        arguments.push(features.join(","));
    }
    arguments
}

/// Runs cargo in `dir` with `args`.
///
/// # Errors
///
/// Returns why cargo could not start, or that it failed, whose own
/// output already said why.
fn cargo(dir: &Path, args: impl IntoIterator<Item = String>) -> Result<(), String> {
    let args: Vec<String> = args.into_iter().collect();
    let status = Command::new("cargo")
        .current_dir(dir)
        .args(&args)
        .status()
        .map_err(|error| format!("cargo could not start: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed", args.join(" ")))
    }
}

/// Writes the smudge dependency as `cargo add` would, into the
/// `[dependencies]` table cargo wrote, for the tests that set
/// [`SKIP_ADD_ENVIRONMENT`].
///
/// # Errors
///
/// Returns why the manifest could not be read or written, or that it holds
/// no `[dependencies]` table.
fn add_without_registry(manifest: &Path, version: &str, features: &[&str]) -> Result<(), String> {
    let text = std::fs::read_to_string(manifest)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let Some(at) = text.find("[dependencies]\n") else {
        return Err(format!(
            "{} has no [dependencies] table",
            manifest.display()
        ));
    };
    let end = at + "[dependencies]\n".len();
    let smudge = if features.is_empty() {
        format!("\"={version}\"")
    } else {
        format!("{{ version = \"={version}\", default-features = false, features = {features:?} }}")
    };
    let text = format!("{}smudge = {smudge}\n{}", &text[..end], &text[end..]);
    write(manifest, &text)
}

/// Writes `text` to the file at `path`.
///
/// # Errors
///
/// Returns why it could not be written.
fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Appends `text` to the file at `path`, leaving what is there as it is.
///
/// # Errors
///
/// Returns why the file could not be opened or written.
fn append(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
#[path = "scaffold_tests.rs"]
mod tests;
