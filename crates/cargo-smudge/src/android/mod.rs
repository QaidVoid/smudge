//! The `android` commands. `build` packs a Smudge app into an APK with the
//! tools of the Android SDK, the NDK and a JDK, and without Gradle. `run`
//! also starts it on a device, and `new` makes such an app. `release` makes
//! an app bundle for Google Play, or an APK for other people, and signs it
//! with a key of the person. An app with ads also gets the Java libraries that
//! the ads crate names, which are the only thing a build downloads.
//!
//! The steps run in a fixed order: cargo builds the app's library, `aapt2`
//! turns the manifest and the resources into a first APK, `javac` and R8 turn the Java
//! sources into a dex file, `jar` stores that file and the library in the
//! APK, `zipalign` aligns it and `apksigner` signs it. Everything is made
//! in a work directory, and only a finished APK that fits devices with
//! memory pages of 16 KB reaches the output path.

mod app;
mod archive;
mod bundle;
mod device;
mod key;
mod libraries;
mod pages;
mod parts;
mod place;
mod release;
#[cfg(unix)]
mod terminal;
mod tools;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use app::{App, Built};
use device::Device;
use libraries::{Libraries, Library};
use parts::{ADS, Entries, Part, TEST_ADS};
use release::ReleaseKey;
use tools::Tools;

use crate::scaffold::{self, Scaffold};

/// The oldest Android version an app runs on, as an API level.
const MIN_API: u32 = 29;

/// The files that tell what the dex files and the unpacked libraries were made
/// from, with the sizes of all that is there.
const DEX_STAMP: &str = "dex-input";
const LIBRARIES_STAMP: &str = "libraries-input";

/// The Android version an app is made for, as an API level, which also
/// names the SDK platform the build needs.
const TARGET_API: &str = "36";

/// Tells the linker to pack the addresses that Android's loader fills in.
///
/// Android reads this form since API 28, but only under tags of its own before
/// API 30.
const PACKED: &str = "link-arg=-Wl,--pack-dyn-relocs=relr,--use-android-relr-tags";

/// The permission to read the id by which advertisers know a phone.
const ADVERTISING_ID: &str = "com.google.android.gms.permission.AD_ID";

/// The rules that keep what the shrinker sees nobody use. Native code calls the
/// native methods, with the classes that declare them and the types they take.
/// A page in a `WebView` calls the methods that are marked for it, and finds
/// them by their mark.
const RULES: &str = "\
-keepclasseswithmembers,includedescriptorclasses class * { native <methods>; }
-keepattributes RuntimeVisibleAnnotations
-keepclassmembers class * { @android.webkit.JavascriptInterface <methods>; }
";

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
    /// `release`, which packs one for other people.
    Release(Options, Format),
}

/// What `release` makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Format {
    /// An app bundle, which Google Play takes.
    Bundle,
    /// An APK, which a device installs.
    Apk,
}

/// What signs the app, and what is made of it.
enum Purpose {
    /// An APK with the debug key, to try the app.
    Trial,
    /// An APK with the key of the person.
    Apk(ReleaseKey),
    /// A bundle with that key, made with the `bundletool` at this path.
    Bundle(ReleaseKey, PathBuf),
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
            let parsed = parse_options(command, rest, &["--release"], &["--target"])?;
            Ok(Task::Build(parsed.options.for_phones()))
        }
        Some((command, rest)) if command == "release" => {
            let parsed = parse_options(command, rest, &["--apk"], &["--target"])?;
            let format = if parsed.apk {
                Format::Apk
            } else {
                Format::Bundle
            };
            let mut options = parsed.options.for_phones();
            options.release = true;
            Ok(Task::Release(options, format))
        }
        Some((command, rest)) if command == "run" => {
            let parsed = parse_options(command, rest, &["--release"], &["--device"])?;
            Ok(Task::Run(parsed.options, parsed.device))
        }
        _ => Err(String::from(
            "android takes one of the commands new, build, run and release",
        )),
    })
}

impl Options {
    /// Builds for phones when no target is named.
    fn for_phones(mut self) -> Options {
        if self.abis.is_empty() {
            self.abis.push(ABIS[0]);
        }
        self
    }
}

/// What the options of an invocation say.
struct Parsed {
    options: Options,
    /// The value of `--device`.
    device: Option<String>,
    /// Whether `--apk` is there.
    apk: bool,
}

/// Parses the options that follow `android` and `command`, which takes the
/// `switches` and the options with a `value` besides `-p`.
///
/// # Errors
///
/// Returns the option that is not one, or that lacks its value.
fn parse_options(
    command: &str,
    args: &[String],
    switches: &[&str],
    values: &[&str],
) -> Result<Parsed, String> {
    let mut parsed = Parsed {
        options: Options {
            package: None,
            release: false,
            abis: Vec::new(),
        },
        device: None,
        apk: false,
    };
    let options = &mut parsed.options;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if switches.contains(&arg.as_str()) {
            options.release |= arg == "--release";
            parsed.apk |= arg == "--apk";
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(String::from(value))),
            None => (arg.as_str(), None),
        };
        if !["-p", "--package"].contains(&flag) && !values.contains(&flag) {
            return Err(format!(
                "{arg} is not an option of android {command}, which takes -p, {} and {}",
                switches.join(", "),
                values.join(", ")
            ));
        }
        let value = inline
            .or_else(|| args.next().cloned())
            .ok_or_else(|| format!("{flag} needs a value"))?;
        if flag == "--target" {
            let abi = ABIS.iter().find(|abi| abi.name == value).ok_or_else(|| {
                format!(
                    "{value} is not a target of android {command}, which knows arm64-v8a and \
                     x86_64"
                )
            })?;
            if !options.abis.contains(abi) {
                options.abis.push(*abi);
            }
        } else if flag == "--device" {
            parsed.device = Some(value);
        } else {
            options.package = Some(value);
        }
    }
    Ok(parsed)
}

/// Does the task, and answers success, or reports why it failed.
pub(crate) fn run(task: Task) -> ExitCode {
    let done = match task {
        Task::New(scaffold) => return scaffold::run(&scaffold),
        Task::Build(options) => Tools::find()
            .and_then(|tools| build(&tools, &options, None))
            .map(|_| ()),
        Task::Release(options, format) => Tools::find()
            .and_then(|tools| build(&tools, &options, Some(format)))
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
    let (apk, id, _lock) = build(&tools, &options, None)?;
    println!("installing on {}", device.model);
    device.install(&apk, &id)?;
    device.start(&id)
}

/// Runs every step, and answers the path of what it made, the app's id, and
/// the lock that keeps another build from replacing it. That is an APK to try
/// the app, or what `format` names for other people.
///
/// The key for those is opened and tried out first, so one that cannot sign
/// costs no time. Their work folder is made anew each time, so nothing that
/// lies in it, such as a link to the key, takes what the steps write.
///
/// The APK holds the library without its symbols, and the one cargo built
/// keeps them for a debugger. Stored files carry a fixed date, so an
/// unchanged app gives the same APK again.
///
/// # Errors
///
/// Returns what is missing, or the message of the step that failed. The
/// output path then holds what it held before.
fn build(
    tools: &Tools,
    options: &Options,
    format: Option<Format>,
) -> Result<(PathBuf, String, File), String> {
    let app = App::read(options.package.as_deref(), &options.abis)?;
    let profile = if options.release { "release" } else { "debug" };
    let out = app.target_dir.join("android").join(match format {
        None => profile,
        Some(_) => "signed",
    });
    let dir = app.build_dir();
    let work = dir.join(if format.is_some() { "signed" } else { profile });
    let cargo = dir.join("cargo");
    let built = [&*app.target_dir, &app.cargo_dir, &out, &dir, &work, &cargo];
    let ads = app.ads_app_id.as_deref();
    if format.is_some() && ads.is_some_and(|id| id.starts_with(TEST_ADS)) {
        return Err(String::from(
            "ads-app-id in [package.metadata.smudge.android] is the one of Google for trying ads \
             out, which earns nothing. Give the app an id of its own before other people get it",
        ));
    }
    let own = [&*app.workspace, app.dir()];
    let find = |format| ReleaseKey::find(tools, &own, &built, format);
    let purpose = match format {
        None => Purpose::Trial,
        Some(Format::Apk) => Purpose::Apk(find(Format::Apk)?),
        Some(Format::Bundle) => {
            let bundletool = Tools::bundletool()?;
            Purpose::Bundle(find(Format::Bundle)?, bundletool)
        }
    };
    make_dir(&out)?;
    make_dir(&dir)?;
    let lock = lock(&work.with_extension("lock"))?;
    if let Purpose::Apk(key) | Purpose::Bundle(key, _) = &purpose {
        fresh_dir(&work)?;
        key.try_out(tools, &work)?;
    }
    make_dir(&work)?;
    app.entries(std::slice::from_ref(&app.own), format.is_some())?;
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
            tool(tools.ndk_tool("llvm-strip"))
                .args(["--strip-unneeded", "-o"])
                .arg(stage.join(&entry))
                .arg(built.library),
        )?;
        check_needed(tools, *abi, &stage.join(&entry))?;
        entries.push(entry);
    }
    if format.is_some() {
        for stamp in [DEX_STAMP, LIBRARIES_STAMP] {
            remove(&work.join(stamp))?;
        }
    }
    parts.sort_by(|one, other| (&one.name, &one.version).cmp(&(&other.name, &other.version)));
    if app.ads_app_id.is_some() && parts.iter().all(|part| part.name != ADS) {
        return Err(format!(
            "{} has an ads-app-id in [package.metadata.smudge.android], and is built without \
             {ADS}, which shows the ads",
            app.name
        ));
    }
    let mut wanted = app.entries(&parts, format.is_some())?;
    let libraries = Libraries::find(tools, &parts, &work)?;
    let packages = libraries.ask(&mut wanted, &app.id)?;
    report(&wanted);
    if app.ads_app_id.is_some() {
        println!(
            "{}",
            if format.is_some() {
                "this app shows real ads. Never tap one yourself, because Google can close the \
                 account for that"
            } else {
                "this app shows only Google's test ads. `cargo smudge android release` makes one \
                 with real ads"
            }
        );
    }

    let manifest = work.join("AndroidManifest.xml");
    write(&manifest, app.manifest(options.release, &wanted))?;
    let resources = compile_resources(tools, &work, &app, &parts)?;
    let mut brought = Vec::new();
    for (at, folder) in libraries
        .all
        .iter()
        .filter_map(Library::resources)
        .enumerate()
    {
        let file = work.join(format!("resources/library-{at}.zip"));
        compile_folder(tools, &folder, &file)?;
        brought.push(file);
    }
    let raw = work.join("raw.apk");
    let kept = work.join("manifest.pro");
    let numbers = work.join("numbers");
    fresh_dir(&numbers)?;
    if !brought.is_empty() {
        let unused = work.join("check.apk");
        step(
            "aapt2",
            &mut linker(tools, &manifest, &unused, &resources, &brought),
        )?;
    }
    let mut last = linker(tools, &manifest, &raw, &brought, &resources);
    last.args(matches!(purpose, Purpose::Bundle(..)).then_some("--proto-format"))
        .arg("--proguard")
        .arg(&kept);
    if !packages.is_empty() {
        last.args(["--non-final-ids", "--custom-package", "dev.smudge.numbers"])
            .arg("--extra-packages")
            .arg(packages.join(":"))
            .arg("--java")
            .arg(&numbers);
    }
    step("aapt2", &mut last)?;

    let dex = build_dex(&parts, &libraries, tools, &work, &kept, options.release)?;
    check_classes(tools, &work.join("classes"), &libraries, &wanted)?;
    let (made, kind) = match &purpose {
        Purpose::Trial => (
            make_apk(tools, &work, &dex, &entries, options, None)?,
            "apk",
        ),
        Purpose::Apk(key) => {
            let apk = make_apk(tools, &work, &dex, &entries, options, Some(key))?;
            (apk, "apk")
        }
        Purpose::Bundle(key, bundletool) => {
            let content = bundle::Content {
                linked: &raw,
                dex: &dex,
                stage: &stage,
            };
            let work = work.join("bundle");
            let bundle = bundle::make(tools, bundletool, &work, &content, key)?;
            (bundle, "aab")
        }
    };
    let path = out.join(format!("{}.{kind}", app.name));
    let place = |made: &Path, path: &Path| {
        std::fs::rename(made, path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let shown = out.join(format!("{}-licenses.txt", app.name));
    if libraries.all.is_empty() {
        remove(&shown)?;
        place(&made, &path)?;
        println!("made {}", path.display());
    } else {
        let licenses = libraries.licenses()?;
        let written = work.join("licenses.txt");
        write(&written, &licenses)?;
        place(&written, &shown)?;
        place(&made, &path)?;
        println!("made {}", path.display());
        println!(
            "The app has to show the licenses of its Java libraries, which are in {} with {} KB",
            shown.display(),
            licenses.len().div_ceil(1000)
        );
    }
    if options.release && matches!(purpose, Purpose::Trial) {
        println!(
            "It is signed with the debug key and only for trying the app. `cargo smudge android \
             release` makes one to give away"
        );
    }
    Ok((path, app.id, lock))
}

/// Puts the code of the app into the `raw.apk` that `aapt2` left in `work`,
/// aligns it, signs it with the `release` key or the debug key, checks it and
/// answers its path.
///
/// # Errors
///
/// Returns the message of the step that failed, or what is wrong with the APK.
fn make_apk(
    tools: &Tools,
    work: &Path,
    dex: &Path,
    entries: &[String],
    options: &Options,
    release: Option<&ReleaseKey>,
) -> Result<PathBuf, String> {
    let raw = work.join("raw.apk");
    let stage = work.join("stage");
    let mut store = tools.java("jar");
    store
        .args(["--update", "--no-compress", "--no-manifest"])
        .arg("--date=1980-01-01T00:00:02Z")
        .arg("--file")
        .arg(&raw);
    for file in files(dex, "dex")? {
        store.arg("-C").arg(dex).args(file.file_name());
    }
    for entry in entries {
        store.arg("-C").arg(&stage).arg(entry);
    }
    for file in data(dex)? {
        store.arg("-C").arg(dex).arg(file);
    }
    step("jar", &mut store)?;

    let aligned = work.join("aligned.apk");
    step(
        "zipalign",
        tool(&tools.zipalign)
            .args(["-P", "16", "-f", "4"])
            .arg(&raw)
            .arg(&aligned),
    )?;
    let signed = work.join("signed.apk");
    let mut sign = tools.java("java");
    sign.arg("-jar").arg(&tools.apksigner).arg("sign");
    sign.args(["--v1-signing-enabled", "false"])
        .args(["--v4-signing-enabled", "false", "--out"])
        .arg(&signed);
    if let Some(key) = release {
        sign.args(["--ks-pass", "stdin", "--ks-key-alias"]);
        sign.arg(&key.alias).arg("--ks").arg(&key.path);
        step_with("apksigner", sign.arg(&aligned), Some(&key.password))?;
    } else {
        let key = key::debug(tools)?;
        sign.arg("--ks-pass").arg(format!("pass:{}", key::PASSWORD));
        sign.arg("--ks").arg(&key).arg(&aligned);
        step("apksigner", &mut sign).map_err(|reason| key::explain(tools, &key, reason))?;
    }
    if options.release {
        let mut verify = tools.java("java");
        verify.arg("-jar").arg(&tools.apksigner).arg("verify");
        let found = step("apksigner", verify.arg("--print-certs").arg(&signed))
            .map_err(|reason| format!("the signature of the APK is not valid: {reason}"))?;
        if let Some(key) = release {
            key.made(&found)?;
        }
    }
    pages::check(&signed)?;
    Ok(signed)
}

/// Prints each permission of the app with the packages that ask for it, and
/// what else its libraries open, want and define, so nothing is added unseen.
fn report(entries: &Entries) {
    let mut advertises = false;
    for (permission, owners) in entries.permissions() {
        println!("the app asks for {permission}, needed by {owners}");
        advertises |= permission == ADVERTISING_ID;
    }
    for line in entries.additions() {
        println!("{line}");
    }
    if advertises {
        println!(
            "AD_ID lets the app read the advertising id of the phone. The Play Console asks two \
             questions about that. Answer that the app uses an advertising id, for advertising or \
             marketing, and that it contains ads"
        );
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
    for (name, text) in app.backup_rules().into_iter().chain(app.language_list()) {
        write(&own.join("xml").join(format!("{name}.xml")), text)?;
    }
    let mut compiled = Vec::new();
    let folders = parts.iter().filter_map(|part| part.resources.as_ref());
    for resources in folders.chain([&own]) {
        let file = dir.join(format!("{}.zip", compiled.len()));
        compile_folder(tools, resources, &file)?;
        compiled.push(file);
    }
    Ok(compiled)
}

/// Compiles the resources in `folder` to `file`.
///
/// # Errors
///
/// Returns what is wrong with a resource.
fn compile_folder(tools: &Tools, folder: &Path, file: &Path) -> Result<(), String> {
    let mut compile = tool(&tools.aapt2);
    compile.args(["compile", "--dir"]).arg(folder);
    step("aapt2", compile.arg("-o").arg(file)).map(|_| ())
}

/// The call of `aapt2` that links the `first` resources with `manifest` to
/// `linked`. What the `rest` defines takes the place of the same thing in the
/// first ones. No two of the first ones can define the same thing.
fn linker(
    tools: &Tools,
    manifest: &Path,
    linked: &Path,
    first: &[PathBuf],
    rest: &[PathBuf],
) -> Command {
    let (first, rest) = if first.is_empty() {
        (rest, first)
    } else {
        (first, rest)
    };
    let mut link = tool(&tools.aapt2);
    link.arg("link")
        .args((!rest.is_empty()).then_some("--auto-add-overlay"))
        .arg("-o")
        .arg(linked)
        .arg("-I")
        .arg(&tools.platform)
        .arg("--manifest")
        .arg(manifest)
        .args(first)
        .args(rest.iter().flat_map(|file| [Path::new("-R"), file]));
    link
}

/// Refuses a component of the manifest whose class is neither among the
/// compiled ones in `classes` nor in a library nor a part of Android. The app
/// would install and fail when Android starts it.
///
/// # Errors
///
/// Returns the class and who asked for it, or why Android's classes could
/// not be listed.
fn check_classes(
    tools: &Tools,
    classes: &Path,
    libraries: &Libraries,
    entries: &Entries,
) -> Result<(), String> {
    let file = |class: &str| format!("{}.class", class.replace('.', "/"));
    let brought = libraries.classes()?;
    let mut missing = entries
        .classes()
        .filter(|(class, _)| {
            !classes.join(file(class)).is_file() && !brought.contains(&file(class))
        })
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
        tool(tools.ndk_tool("llvm-readelf"))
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
    let mut cargo = tool("cargo");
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
    if app.cargo_dir != app.target_dir {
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

/// Compiles the Java sources and answers the directory of the dex files, which
/// also holds what the `libraries` keep beside their classes.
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
    libraries: &Libraries,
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
    let numbers = work.join("numbers");
    if numbers.is_dir() {
        sources.extend(files(&numbers, "java")?);
    }
    let shrinker: Vec<PathBuf> = parts
        .iter()
        .filter_map(|part| part.rules.clone())
        .chain([kept.to_path_buf()])
        .chain(libraries.all.iter().filter_map(Library::rules))
        .collect();
    let jars: Vec<PathBuf> = libraries.all.iter().map(Library::jar).collect();
    let known = std::env::join_paths([&tools.platform].into_iter().chain(&jars))
        .map_err(|error| format!("the libraries lie where Java cannot read them: {error}"))?;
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
        .arg(known)
        .arg("-d")
        .arg(&classes)
        .arg(argument_file(&named));
    let rules = work.join("rules.pro");
    let own = if jars.is_empty() {
        String::from(RULES)
    } else {
        format!("{RULES}{}", libraries::RULES)
    };
    write(&rules, &own)?;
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
                .flat_map(|file| [Path::new("--pg-conf"), file.as_path()]),
        )
        .arg("--output")
        .arg(&dex);

    let list = &libraries.list;
    let mut input = format!("{javac:?}\n{r8:?}\n{}{own}{list}", tools.identity()?);
    let mut reads_more = false;
    for path in parts.iter().filter_map(|part| part.rules.as_deref()) {
        reads_more |= includes(&read(path)?);
    }
    for path in sources.iter().chain(&shrinker) {
        input.push_str(&format!("{path:?}\n{}\n", read(path)?));
    }
    let stamp = work.join(DEX_STAMP);
    if !reads_more
        && let Ok(last) = std::fs::read_to_string(&stamp)
        && last == format!("{input}{}", sizes(&dex)?)
    {
        return Ok(dex);
    }
    remove(&stamp)?;
    fresh_dir(&classes)?;
    fresh_dir(&dex)?;
    step("javac", &mut javac)?;
    let named = work.join("compiled");
    let compiled: String = files(&classes, "class")?
        .iter()
        .chain(&jars)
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

/// The files that the libraries keep beside their classes and look for while
/// the app runs, by their paths in the directory `dex`. The notes for tools in
/// `META-INF` stay out of the app, and so do those of Kotlin.
///
/// # Errors
///
/// Returns why a directory could not be read.
fn data(dex: &Path) -> Result<Vec<PathBuf>, String> {
    let is_read = |path: &PathBuf| {
        let is_note = path.starts_with("META-INF") && !path.starts_with("META-INF/services");
        let extension = path.extension().and_then(OsStr::to_str);
        !is_note && !matches!(extension, Some("dex" | "kotlin_metadata"))
    };
    let found = below(dex, |_| true)?;
    let found = found.iter().filter_map(|path| path.strip_prefix(dex).ok());
    Ok(found.map(Path::to_path_buf).filter(is_read).collect())
}

/// The files in `dir`, each with its size.
///
/// # Errors
///
/// Returns why a file could not be read.
fn sizes(dir: &Path) -> Result<String, String> {
    let mut text = String::new();
    for path in below(dir, |_| true)? {
        let data =
            std::fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        text.push_str(&format!("{path:?} {}\n", data.len()));
    }
    Ok(text)
}

/// A call of `program`, which does not hear where the release key is, nor its
/// password. A build script that cargo runs, for example, is code of somebody
/// else.
fn tool(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env_remove(release::KEY)
        .env_remove(release::PASSWORD);
    command
}

/// Runs one tool to its end and answers what it wrote.
///
/// # Errors
///
/// Returns what the tool wrote when it failed, or why it could not start.
fn step(name: &str, command: &mut Command) -> Result<String, String> {
    step_with(name, command, None)
}

/// Runs one tool as [`step`] does, with `line` as what somebody types. A tool
/// that ends without reading it says itself what is wrong.
///
/// # Errors
///
/// Returns the same as [`step`], with a stand-in for each `line` in it.
fn step_with(name: &str, command: &mut Command, line: Option<&str>) -> Result<String, String> {
    let input = if line.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let failed = |error| format!("{name} could not start: {error}");
    let mut child = command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let (Some(line), Some(mut input)) = (line, child.stdin.take()) {
        let _ = writeln!(input, "{line}");
    }
    let output = child.wait_with_output().map_err(failed)?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let mut said = [output.stdout, output.stderr]
        .map(|part| String::from_utf8_lossy(&part).into_owned())
        .concat();
    if let Some(line) = line {
        said = said.replace(line, "[password]");
    }
    Err(format!("{name} failed:\n{said}"))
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
    below(dir, |path| {
        path.extension().is_some_and(|found| found == extension)
    })
}

/// Every file below `dir` that is `wanted`, sorted.
///
/// # Errors
///
/// Returns why a directory could not be read.
fn below(dir: &Path, wanted: impl Fn(&Path) -> bool) -> Result<Vec<PathBuf>, String> {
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
            } else if wanted(&path) {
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

/// Removes the file at `path`, if there is one.
///
/// # Errors
///
/// Returns why it could not be removed.
fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()))
        }
        _ => Ok(()),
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
