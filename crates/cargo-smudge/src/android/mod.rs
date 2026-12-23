//! The `android` commands. `build` packs a Smudge app into an APK with the
//! tools of the Android SDK, the NDK and a JDK, and without Gradle. `run`
//! also starts it on a device, and `new` makes such an app.
//!
//! The steps run in a fixed order: cargo builds the app's library, `aapt2`
//! turns the manifest and the resources into a first APK, `javac` and R8 turn the Java
//! sources into a dex file, `jar` stores that file and the library in the
//! APK, `zipalign` aligns it and `apksigner` signs it. Everything is made
//! in a work directory, and only a finished APK that fits devices with
//! memory pages of 16 KB reaches the output path.

mod app;
mod archive;
mod device;
mod key;
mod pages;
mod parts;
mod tools;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use app::{App, Built};
use device::Device;
use parts::{Entries, Part};
use tools::Tools;

use crate::scaffold::{self, Scaffold};

/// The oldest Android version an app runs on, as an API level.
const MIN_API: u32 = 29;

/// The Android version an app is made for, as an API level, which also
/// names the SDK platform the build needs.
const TARGET_API: &str = "36";

/// Tells the linker to pack the addresses that Android's loader fills in.
///
/// Android reads this form since API 28, but only under tags of its own before
/// API 30.
const PACKED: &str = "link-arg=-Wl,--pack-dyn-relocs=relr,--use-android-relr-tags";

/// The rules that keep what only native code sees: the native methods, the
/// classes that declare them and the types they take.
const RULES: &str =
    "-keepclasseswithmembers,includedescriptorclasses class * { native <methods>; }\n";

/// A processor architecture the command builds for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Abi {
    /// Android's name for it, which is also its folder in an APK.
    name: &'static str,
    /// The Rust target, which the NDK's compilers are named after too.
    triple: &'static str,
}

/// Every architecture the command builds for. The first is the default,
/// because it is the one of phones.
const ABIS: [Abi; 2] = [
    Abi {
        name: "arm64-v8a",
        triple: "aarch64-linux-android",
    },
    Abi {
        name: "x86_64",
        triple: "x86_64-linux-android",
    },
];

/// One `android` invocation.
#[derive(Debug, PartialEq)]
pub(crate) enum Task {
    /// `new`, which makes an app.
    New(Scaffold),
    /// `build`, which packs one.
    Build(Options),
    /// `run`, which packs one for the device of this name, or for the only
    /// one there is, and starts it there.
    Run(Options, Option<String>),
}

/// What to pack.
#[derive(Debug, PartialEq)]
pub(crate) struct Options {
    /// The package to build, or none for the one of the current directory.
    package: Option<String>,
    /// Whether to build with the release profile.
    release: bool,
    /// The architectures the APK holds a library for. The device decides
    /// for `run`.
    abis: Vec<Abi>,
}

/// Parses an `android` invocation, answering none when the arguments name
/// another command, and the reason when they name this one wrongly.
pub(crate) fn parse(args: &[String]) -> Option<Result<Task, String>> {
    let (command, rest) = args.split_first()?;
    (command == "android").then(|| match rest.split_first() {
        Some((command, rest)) if command == "new" => scaffold::parse_android(rest).map(Task::New),
        Some((command, rest)) if command == "build" => {
            let (mut options, _) = parse_options(command, rest, &["--target"])?;
            if options.abis.is_empty() {
                options.abis.push(ABIS[0]);
            }
            Ok(Task::Build(options))
        }
        Some((command, rest)) if command == "run" => {
            let (options, device) = parse_options(command, rest, &["--device"])?;
            Ok(Task::Run(options, device))
        }
        _ => Err(String::from(
            "android takes one of the commands new, build and run",
        )),
    })
}

/// Parses the options that follow `android` and `command`, which takes `own`
/// besides the common ones. Answers the device they name beside the rest.
///
/// # Errors
///
/// Returns the option that is not one, or that lacks its value.
fn parse_options(
    command: &str,
    args: &[String],
    own: &[&str],
) -> Result<(Options, Option<String>), String> {
    let mut device = None;
    let mut options = Options {
        package: None,
        release: false,
        abis: Vec::new(),
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--release" {
            options.release = true;
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(String::from(value))),
            None => (arg.as_str(), None),
        };
        if !["-p", "--package"].contains(&flag) && !own.contains(&flag) {
            return Err(format!(
                "{arg} is not an option of android {command}, which takes -p, \
                 --release and {}",
                own.join(", ")
            ));
        }
        let value = inline
            .or_else(|| args.next().cloned())
            .ok_or_else(|| format!("{flag} needs a value"))?;
        if flag == "--target" {
            let abi = ABIS.iter().find(|abi| abi.name == value).ok_or_else(|| {
                format!(
                    "{value} is not a target of android build, which knows arm64-v8a and x86_64"
                )
            })?;
            if !options.abis.contains(abi) {
                options.abis.push(*abi);
            }
        } else if flag == "--device" {
            device = Some(value);
        } else {
            options.package = Some(value);
        }
    }
    Ok((options, device))
}

/// Does the task, and answers success, or reports why it failed.
pub(crate) fn run(task: Task) -> ExitCode {
    let done = match task {
        Task::New(scaffold) => return scaffold::run(&scaffold),
        Task::Build(options) => Tools::find()
            .and_then(|tools| build(&tools, &options))
            .map(|_| ()),
        Task::Run(options, device) => start(options, device.as_deref()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("cargo smudge: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// Builds the app for the device `wanted` names, starts it there and shows
/// its log.
///
/// # Errors
///
/// Returns why the device, the build or the start failed.
fn start(mut options: Options, wanted: Option<&str>) -> Result<(), String> {
    let tools = Tools::find()?;
    let device = Device::find(tools.adb()?, wanted)?;
    options.abis = vec![device.abi()?];
    let (apk, id, _lock) = build(&tools, &options)?;
    println!("installing on {}", device.model);
    device.install(&apk, &id)?;
    device.start(&id)
}

/// Runs every step, and answers the path of the APK, the app's id, and the
/// lock that keeps another build from replacing the APK.
///
/// The APK holds the library without its symbols, and the one cargo built
/// keeps them for a debugger. Stored files carry a fixed date, so an
/// unchanged app gives the same APK again.
///
/// # Errors
///
/// Returns what is missing, or the message of the step that failed. The
/// output path then holds what it held before.
fn build(tools: &Tools, options: &Options) -> Result<(PathBuf, String, File), String> {
    let app = App::read(options.package.as_deref(), &options.abis)?;
    let profile = if options.release { "release" } else { "debug" };
    let out = app.target_dir.join("android").join(profile);
    let work = app.build_dir().join(profile);
    make_dir(&out)?;
    make_dir(&work)?;
    let lock = lock(&work.join("lock"))?;
    app.entries(std::slice::from_ref(&app.own))?;
    if app.own.resources.is_some() {
        compile_resources(tools, &work, &app, std::slice::from_ref(&app.own))?;
    }

    let stage = work.join("stage");
    fresh_dir(&stage)?;
    let mut entries = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    for abi in &options.abis {
        let entry = format!("lib/{}/lib{}.so", abi.name, app.library);
        make_dir(&stage.join("lib").join(abi.name))?;
        let built = build_library(&app, tools, *abi, options.release)?;
        for part in built.parts {
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        step(
            "llvm-strip",
            Command::new(tools.ndk_tool("llvm-strip"))
                .args(["--strip-unneeded", "-o"])
                .arg(stage.join(&entry))
                .arg(built.library),
        )?;
        check_needed(tools, *abi, &stage.join(&entry))?;
        entries.push(entry);
    }
    parts.sort_by(|one, other| (&one.name, &one.version).cmp(&(&other.name, &other.version)));
    let wanted = app.entries(&parts)?;
    report(&wanted);

    let manifest = work.join("AndroidManifest.xml");
    write(&manifest, app.manifest(options.release, &wanted))?;
    let resources = compile_resources(tools, &work, &app, &parts)?;
    let raw = work.join("raw.apk");
    let kept = work.join("manifest.pro");
    step(
        "aapt2",
        Command::new(&tools.aapt2)
            .arg("link")
            .arg("-o")
            .arg(&raw)
            .arg("-I")
            .arg(&tools.platform)
            .arg("--manifest")
            .arg(&manifest)
            .arg("--proguard")
            .arg(&kept)
            .args(resources),
    )?;

    let dex = build_dex(&parts, tools, &work, &kept, options.release)?;
    check_classes(tools, &work.join("classes"), &wanted)?;
    let mut store = tools.java("jar");
    store
        .args(["--update", "--no-compress", "--no-manifest"])
        .arg("--date=1980-01-01T00:00:02Z")
        .arg("--file")
        .arg(&raw);
    for file in files(&dex, "dex")? {
        store.arg("-C").arg(&dex).args(file.file_name());
    }
    for entry in &entries {
        store.arg("-C").arg(&stage).arg(entry);
    }
    step("jar", &mut store)?;

    let aligned = work.join("aligned.apk");
    step(
        "zipalign",
        Command::new(&tools.zipalign)
            .args(["-P", "16", "-f", "4"])
            .arg(&raw)
            .arg(&aligned),
    )?;
    let signed = work.join("signed.apk");
    let key = key::debug(tools)?;
    step(
        "apksigner",
        tools
            .java("java")
            .arg("-jar")
            .arg(&tools.apksigner)
            .arg("sign")
            .arg("--ks")
            .arg(&key)
            .arg("--ks-pass")
            .arg(format!("pass:{}", key::PASSWORD))
            .args(["--v1-signing-enabled", "false"])
            .args(["--v4-signing-enabled", "false", "--out"])
            .arg(&signed)
            .arg(&aligned),
    )
    .map_err(|reason| key::explain(tools, &key, reason))?;
    if options.release {
        let mut verify = tools.java("java");
        verify.arg("-jar").arg(&tools.apksigner).arg("verify");
        step("apksigner", verify.arg(&signed))
            .map_err(|reason| format!("the signature of the APK is not valid: {reason}"))?;
    }
    pages::check(&signed)?;
    let apk = out.join(format!("{}.apk", app.name));
    std::fs::rename(&signed, &apk).map_err(|error| format!("{}: {error}", apk.display()))?;
    println!("made {}", apk.display());
    Ok((apk, app.id, lock))
}

/// Prints each permission of the app with the packages that ask for it, so
/// none is added unseen.
fn report(entries: &Entries) {
    for (permission, owners) in entries.permissions() {
        println!("the app asks for {permission}, needed by {owners}");
    }
}

/// Compiles the resources of the `parts`, and the theme and the backup rules
/// of the app, and answers a file for each folder.
///
/// # Errors
///
/// Returns what is wrong with a resource.
fn compile_resources(
    tools: &Tools,
    work: &Path,
    app: &App,
    parts: &[Part],
) -> Result<Vec<PathBuf>, String> {
    let dir = work.join("resources");
    fresh_dir(&dir)?;
    let own = dir.join("own");
    for folder in ["values", "values-night", "xml"] {
        make_dir(&own.join(folder))?;
    }
    for (path, text) in app.themes() {
        write(&own.join(path), text)?;
    }
    for (name, text) in app.backup_rules() {
        write(&own.join("xml").join(format!("{name}.xml")), text)?;
    }
    let mut compiled = Vec::new();
    let folders = parts.iter().filter_map(|part| part.resources.as_ref());
    for resources in folders.chain([&own]) {
        let file = dir.join(format!("{}.zip", compiled.len()));
        step(
            "aapt2",
            Command::new(&tools.aapt2)
                .args(["compile", "--dir"])
                .arg(resources)
                .arg("-o")
                .arg(&file),
        )?;
        compiled.push(file);
    }
    Ok(compiled)
}

/// Refuses a component of the manifest whose class is neither among the
/// compiled ones in `classes` nor a part of Android. The app would install
/// and fail when Android starts it.
///
/// # Errors
///
/// Returns the class and who asked for it, or why Android's classes could
/// not be listed.
fn check_classes(tools: &Tools, classes: &Path, entries: &Entries) -> Result<(), String> {
    let file = |class: &str| format!("{}.class", class.replace('.', "/"));
    let mut missing = entries
        .classes()
        .filter(|(class, _)| !classes.join(file(class)).is_file())
        .peekable();
    if missing.peek().is_none() {
        return Ok(());
    }
    let mut list = tools.java("jar");
    let android = step("jar", list.arg("--list").arg("--file").arg(&tools.platform))?;
    match missing.find(|(class, _)| android.lines().all(|line| line != file(class))) {
        None => Ok(()),
        Some((class, owners)) => Err(format!(
            "the manifest entries of {owners} name the class {class}, which no Java source holds"
        )),
    }
}

/// Refuses a library that needs another one Android does not have, since
/// the APK holds only the app's own.
///
/// # Errors
///
/// Returns the name of the other library and what to do, or why the
/// library could not be read.
fn check_needed(tools: &Tools, abi: Abi, library: &Path) -> Result<(), String> {
    let list = tools.system_libraries();
    let system: HashMap<String, String> = serde_json::from_str(&read(&list)?)
        .map_err(|error| format!("{}: {error}", list.display()))?;
    let provided = |name: &str| {
        let since = system.get(name).and_then(|level| level.parse().ok());
        since.is_some_and(|since: u32| since <= MIN_API)
    };
    let needed = step(
        "llvm-readelf",
        Command::new(tools.ndk_tool("llvm-readelf"))
            .arg("--needed-libs")
            .arg(library),
    )?;
    let missing = needed
        .lines()
        .filter_map(|line| line.strip_prefix("  "))
        .find(|name| !provided(name));
    match missing {
        None => Ok(()),
        Some(name) => Err(format!(
            "the library for {} needs {name}, which Android does not have at API level \
             {MIN_API}, and the \
             APK holds only the app's own library. Link it statically. In place of \
             libc++_shared.so, that takes both c++_static and c++abi",
            abi.name
        )),
    }
}

/// Builds the app's library for `abi`, and answers it with what the
/// packages in it bring.
///
/// The crate type comes from here, so the app's own library stays an
/// ordinary one that its binary can use. It is the only crate type of the
/// build, because cargo gives up link-time optimization when another one
/// is built beside it. A symbol no library has fails the build, where it
/// would otherwise only fail the start of the app.
///
/// # Errors
///
/// Returns that cargo failed, whose own output already said why, or that
/// the app was built without its Android side.
fn build_library(app: &App, tools: &Tools, abi: Abi, release: bool) -> Result<Built, String> {
    let dir = app.build_dir().join("cargo");
    let name = abi.triple.replace('-', "_");
    let clang = tools.clang(abi.triple, "clang");
    let mut cargo = Command::new("cargo");
    cargo
        .args(["rustc", "--lib", "--crate-type", "cdylib"])
        .args(["--message-format", "json-render-diagnostics"])
        .args(["--target", abi.triple])
        .arg("--target-dir")
        .arg(&dir)
        .arg("--manifest-path")
        .arg(&app.manifest_path)
        .args(release.then_some("--release"))
        .args(["--", "-C", "link-arg=-Wl,-z,max-page-size=16384"])
        .args(["-C", "link-arg=-Wl,--no-undefined"])
        .args(["-C", PACKED])
        .env(
            format!("CARGO_TARGET_{}_LINKER", name.to_uppercase()),
            &clang,
        )
        .env(format!("CC_{name}"), &clang)
        .env(format!("CXX_{name}"), tools.clang(abi.triple, "clang++"))
        .env(format!("AR_{name}"), tools.ndk_tool("llvm-ar"))
        .stderr(Stdio::inherit());
    if app.splits_build {
        cargo.env("CARGO_BUILD_BUILD_DIR", &dir);
    }
    let output = cargo
        .output()
        .map_err(|error| format!("cargo could not start: {error}"))?;
    if !output.status.success() {
        return Err(format!("the library for {} did not build", abi.name));
    }
    app.built(&output.stdout, &dir.join(abi.triple))
}

/// Compiles the Java sources and answers the directory of the dex files.
///
/// Both compilers are skipped when nothing they read has changed since
/// they last succeeded and the dex files are still there. A text beside
/// those tells, which holds the calls, what identifies the tools, the
/// sources, and the size of each dex file. Rules that read further files,
/// which that text does not hold, compile every time.
///
/// # Errors
///
/// Returns the message of the compiler that failed, or why a file could
/// not be read or written.
fn build_dex(
    parts: &[Part],
    tools: &Tools,
    work: &Path,
    kept: &Path,
    release: bool,
) -> Result<PathBuf, String> {
    let dex = work.join("dex");
    let mut sources = Vec::new();
    for java in parts.iter().filter_map(|part| part.java.as_ref()) {
        sources.extend(files(java, "java")?);
    }
    let shrinker: Vec<&Path> = parts
        .iter()
        .filter_map(|part| part.rules.as_deref())
        .chain([kept])
        .collect();
    let classes = work.join("classes");
    let named = work.join("sources");
    let quoted = |path: &PathBuf| {
        let path = path.display().to_string();
        format!("\"{}\"\n", path.replace('\\', r"\\").replace('"', "\\\""))
    };
    write(&named, sources.iter().map(quoted).collect::<String>())?;
    let mut javac = tools.java("javac");
    javac
        .args(["--release", "17", "-encoding", "UTF-8"])
        .args(["-nowarn", "-proc:none", "-cp"])
        .arg(&tools.platform)
        .arg("-d")
        .arg(&classes)
        .arg(argument_file(&named));
    let rules = work.join("rules.pro");
    write(&rules, RULES)?;
    let mode = if release {
        ["--release"].as_slice()
    } else {
        ["--debug", "--no-minification"].as_slice()
    };
    let mut r8 = tools.java("java");
    r8.arg("-cp")
        .arg(&tools.r8)
        .arg("com.android.tools.r8.R8")
        .args(mode)
        .arg("--min-api")
        .arg(MIN_API.to_string())
        .arg("--lib")
        .arg(&tools.platform)
        .arg("--pg-conf")
        .arg(&rules)
        .args(
            shrinker
                .iter()
                .flat_map(|file| [Path::new("--pg-conf"), file]),
        )
        .arg("--output")
        .arg(&dex);

    let mut input = format!("{javac:?}\n{r8:?}\n{}{RULES}", tools.identity()?);
    let mut reads_more = false;
    for path in &shrinker {
        reads_more |= includes(&read(path)?);
    }
    for path in sources.iter().map(PathBuf::as_path).chain(shrinker) {
        input.push_str(&format!("{path:?}\n{}\n", read(path)?));
    }
    let stamp = dex.join("input");
    if !reads_more
        && let Ok(last) = std::fs::read_to_string(&stamp)
        && last == format!("{input}{}", sizes(&dex)?)
    {
        return Ok(dex);
    }
    fresh_dir(&classes)?;
    fresh_dir(&dex)?;
    step("javac", &mut javac)?;
    let named = work.join("compiled");
    let compiled: String = files(&classes, "class")?
        .iter()
        .map(|path| format!("{}\n", path.display()))
        .collect();
    write(&named, compiled)?;
    step("R8", r8.arg(argument_file(&named)))?;
    write(&stamp, format!("{input}{}", sizes(&dex)?))?;
    Ok(dex)
}

/// The argument that makes a compiler read further ones from the file at
/// `path`, since a command line can be too short for every class of an app.
fn argument_file(path: &Path) -> OsString {
    let mut argument = OsString::from("@");
    argument.push(path);
    argument
}

/// Whether the shrinker `rules` read another file, by an option or by its
/// short form.
fn includes(rules: &str) -> bool {
    rules.contains("-include ")
        || rules
            .lines()
            .any(|line| line.trim_start().starts_with('@') || line.trim_end().ends_with("-include"))
}

/// The dex files in `dir`, each with its size.
///
/// # Errors
///
/// Returns why a file could not be read.
fn sizes(dir: &Path) -> Result<String, String> {
    let mut text = String::new();
    for path in files(dir, "dex")? {
        let data =
            std::fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        text.push_str(&format!("{path:?} {}\n", data.len()));
    }
    Ok(text)
}

/// Runs one tool to its end and answers what it wrote.
///
/// # Errors
///
/// Returns what the tool wrote when it failed, or why it could not start.
fn step(name: &str, command: &mut Command) -> Result<String, String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{name} could not start: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(format!(
        "{name} failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// Holds the lock file at `path` until the answer is dropped, after
/// waiting for another process to give it up.
///
/// # Errors
///
/// Returns why the file could not be opened or locked.
fn lock(path: &Path) -> Result<File, String> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Every file below `dir` whose name ends in `extension`, sorted.
///
/// # Errors
///
/// Returns why a directory could not be read.
fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(dir) = open.pop() {
        let entries =
            std::fs::read_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        for entry in entries {
            let path = entry
                .map_err(|error| format!("{}: {error}", dir.display()))?
                .path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|found| found == extension) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Makes the directory at `path` and the ones above it.
///
/// # Errors
///
/// Returns why it could not be made.
fn make_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Makes the directory at `path` anew, without what it held.
///
/// # Errors
///
/// Returns why it could not be removed or made.
fn fresh_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()))
        }
        _ => make_dir(path),
    }
}

/// Reads the text file at `path`.
///
/// # Errors
///
/// Returns why it could not be read.
fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Writes `text` to the file at `path`.
///
/// # Errors
///
/// Returns why it could not be written.
fn write(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
