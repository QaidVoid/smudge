//! What cargo knows about the app, and the manifest Android reads.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::Value;

use super::{ABIS, MIN_API, TARGET_API};

/// The highest version code Google Play takes.
const HIGHEST_CODE: u32 = 2_100_000_000;

/// The longest application id Android installs.
const LONGEST_ID: usize = 223;

/// An app that can be packed.
#[derive(Debug)]
pub(super) struct App {
    /// The name of its package.
    pub(super) name: String,
    /// The path of its `Cargo.toml`.
    pub(super) manifest_path: PathBuf,
    /// The name of its library, as the compiler writes it.
    pub(super) library: String,
    /// The directory cargo builds into.
    pub(super) target_dir: PathBuf,
    /// Whether the configuration keeps cargo's intermediate files in a
    /// directory of their own.
    pub(super) splits_build: bool,
    /// The app's application id, which names it on a device and in a store.
    id: String,
    /// The name people see.
    label: String,
    /// The version people see.
    version: String,
    /// The number that orders the app's versions.
    code: u32,
}

/// The table `[package.metadata.smudge.android]` of an app.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Config {
    /// The application id.
    id: String,
    /// The name people see, which the package's name stands in for.
    label: Option<String>,
    /// The version people see, which the package's version stands in for.
    version: Option<String>,
    /// The number that orders the app's versions.
    #[serde(default = "first_code")]
    version_code: u32,
}

/// The version code of an app that names none.
fn first_code() -> u32 {
    1
}

impl App {
    /// Asks cargo about the package `name`, or about the one of the
    /// current directory.
    ///
    /// # Errors
    ///
    /// Returns why cargo could not answer, or what the package lacks.
    pub(super) fn read(name: Option<&str>) -> Result<App, String> {
        let output = Command::new("cargo")
            .args(["metadata", "--format-version", "1"])
            .args(["--filter-platform", ABIS[0].triple])
            .output()
            .map_err(|error| format!("cargo could not start: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "cargo metadata failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let metadata = serde_json::from_slice(&output.stdout)
            .map_err(|error| format!("cargo metadata is not readable: {error}"))?;
        App::from_metadata(&metadata, name)
    }

    /// Reads the package `name`, or the one of the current directory, from
    /// the answer of `cargo metadata`.
    ///
    /// # Errors
    ///
    /// Returns what the package lacks, and what to write.
    fn from_metadata(metadata: &Value, name: Option<&str>) -> Result<App, String> {
        let id = match name {
            Some(name) => list(&metadata["workspace_members"])
                .iter()
                .find(|id| package(metadata, id).is_some_and(|package| package["name"] == name))
                .ok_or_else(|| format!("the workspace has no package named {name}"))?,
            None => &metadata["resolve"]["root"],
        };
        let package = package(metadata, id).ok_or(
            "the current directory belongs to no package. Name the app's package with -p NAME",
        )?;
        let name = text(&package["name"])?;
        let config = &package["metadata"]["smudge"]["android"];
        if config.is_null() {
            return Err(format!(
                "{name} does not say which Android app it is. Add this to its Cargo.toml, \
                 with an id of your own:\n\n[package.metadata.smudge.android]\n\
                 id = \"com.example.app\"\nlabel = \"My app\""
            ));
        }
        let config = Config::deserialize(config).map_err(|error| {
            format!("[package.metadata.smudge.android] of {name} is not right: {error}")
        })?;
        let label = config.label.unwrap_or_else(|| name.clone());
        let version = match config.version {
            Some(version) => version,
            None => text(&package["version"])?,
        };
        check_id(&config.id)?;
        check_text("label", &label)?;
        check_text("version", &version)?;
        if !(1..=HIGHEST_CODE).contains(&config.version_code) {
            return Err(format!(
                "the version-code {} is not between 1 and {HIGHEST_CODE}",
                config.version_code
            ));
        }
        let library = list(&package["targets"])
            .iter()
            .find(|target| is_library(target))
            .ok_or_else(|| {
                format!(
                    "{name} has no library, and Android loads an app as one. Move the code of \
                     src/main.rs to src/lib.rs, make its main function public, and leave \
                     `fn main() {{ {}::main() }}` in src/main.rs, with the same return type",
                    name.replace('-', "_")
                )
            })?;
        let target_dir = text(&metadata["target_directory"])?;
        if target_dir.contains('%') {
            return Err(format!(
                "cargo builds into {target_dir}, and the NDK's linker cannot write to a path with a \
                 % in it. Set CARGO_TARGET_DIR to another directory"
            ));
        }
        Ok(App {
            library: text(&library["name"])?.replace('-', "_"),
            manifest_path: PathBuf::from(text(&package["manifest_path"])?),
            splits_build: metadata["build_directory"]
                .as_str()
                .is_some_and(|dir| dir != target_dir),
            target_dir: PathBuf::from(target_dir),
            id: config.id,
            code: config.version_code,
            name,
            label,
            version,
        })
    }

    /// The directory only this app's builds write to. Packages may share
    /// their library's name, which cargo names a file after, and even their
    /// own name, so the path of the manifest is a part of it.
    pub(super) fn build_dir(&self) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        self.manifest_path.hash(&mut hasher);
        self.target_dir.join("android/build").join(format!(
            "{}-{:016x}",
            self.name,
            hasher.finish()
        ))
    }

    /// The library in the messages cargo wrote while it built the app into
    /// `dir`, and the Java sources of the `smudge-android` it built there.
    /// What it built elsewhere is for this machine, not for Android.
    ///
    /// # Errors
    ///
    /// Returns that cargo built no library, or no `smudge-android`.
    pub(super) fn built(&self, messages: &[u8], dir: &Path) -> Result<(PathBuf, PathBuf), String> {
        let messages: Vec<Value> = String::from_utf8_lossy(messages)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .filter(|message: &Value| {
                message["reason"] == "compiler-artifact"
                    && list(&message["filenames"])
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|file| Path::new(file).starts_with(dir))
            })
            .collect();
        let manifest = |message: &Value| message["manifest_path"].as_str().map(PathBuf::from);
        let library = messages
            .iter()
            .filter(|message| manifest(message).as_ref() == Some(&self.manifest_path))
            .flat_map(|message| list(&message["filenames"]))
            .filter_map(|file| file.as_str().map(PathBuf::from))
            .find(|file| file.extension().is_some_and(|extension| extension == "so"))
            .ok_or("cargo named no library")?;
        let java = messages
            .iter()
            .filter(|message| is_library(&message["target"]))
            .find(|message| {
                message["target"]["name"]
                    .as_str()
                    .is_some_and(|name| name.replace('-', "_") == "smudge_android")
            })
            .and_then(manifest)
            .ok_or_else(|| {
                format!(
                    "{} was built without smudge-android, which holds the Android side of an \
                     app. The smudge crate brings it along on Android from the version that \
                     supports it. It has to be a normal dependency, which no feature of the \
                     app leaves out",
                    self.name
                )
            })?;
        Ok((library, java.with_file_name("java")))
    }

    /// The app's `AndroidManifest.xml`. The activity takes the name of the
    /// library to load from the entry `android.app.lib_name`.
    pub(super) fn manifest(&self, release: bool) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{id}"
    android:versionCode="{code}"
    android:versionName="{version}">
    <uses-sdk android:minSdkVersion="{MIN_API}" android:targetSdkVersion="{TARGET_API}" />
    <application
        android:label="{label}"
        android:allowBackup="false"
        android:debuggable="{debuggable}"
        android:extractNativeLibs="false"
        android:enableOnBackInvokedCallback="true"
        android:theme="@android:style/Theme.Material.Light.NoActionBar">
        <activity
            android:name="dev.smudge.SmudgeActivity"
            android:exported="true"
            android:launchMode="singleTop"
            android:windowSoftInputMode="stateHidden|adjustResize"
            android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboard|keyboardHidden|navigation|density|fontScale|uiMode|locale|layoutDirection">
            <meta-data android:name="android.app.lib_name" android:value="{library}" />
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#,
            id = self.id,
            code = self.code,
            version = escape(&self.version),
            label = escape(&self.label),
            debuggable = !release,
            library = escape(&self.library),
        )
    }
}

/// Refuses an application id Android would not install.
///
/// # Errors
///
/// Returns the rule the id breaks.
fn check_id(id: &str) -> Result<(), String> {
    let part = |part: &str| {
        part.starts_with(|first: char| first.is_ascii_alphabetic())
            && part
                .chars()
                .all(|each| each.is_ascii_alphanumeric() || each == '_')
    };
    if id.len() <= LONGEST_ID && id.contains('.') && id.split('.').all(part) {
        return Ok(());
    }
    Err(format!(
        "the id {id:?} in [package.metadata.smudge.android] is not an application id. It takes two or more parts with a dot \
         between them, such as com.example.app. Each part starts with a letter and holds \
         only letters, digits and underscores, and the id has at most {LONGEST_ID} characters"
    ))
}

/// Refuses a `label` or a `version` that is empty or holds a character a
/// manifest cannot carry.
///
/// # Errors
///
/// Returns which of the two it is.
fn check_text(field: &str, text: &str) -> Result<(), String> {
    let forbidden = |each: char| each.is_control() || matches!(each, '\u{fffe}' | '\u{ffff}');
    if text.trim().is_empty() || text.contains(forbidden) {
        return Err(format!(
            "the {field} {text:?} in [package.metadata.smudge.android] is empty or holds a \
             character a manifest cannot carry"
        ));
    }
    Ok(())
}

/// `text` as the value of an attribute that shows it unchanged. The first
/// character is written as an escape, because a value that starts with one
/// is never read as a number, a truth value, a color or a resource. All of
/// those start with an ASCII character.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 5);
    for (at, each) in text.char_indices() {
        match each {
            _ if at == 0 && each.is_ascii() => {
                escaped.push_str(&format!("\\u{:04x}", u32::from(each)));
            }
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\&quot;"),
            '\'' => escaped.push_str("\\&apos;"),
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(each),
        }
    }
    escaped
}

/// Whether the cargo target `target` is a library that can be built as one
/// Android loads.
fn is_library(target: &Value) -> bool {
    list(&target["kind"])
        .iter()
        .any(|kind| kind.as_str().is_some_and(|kind| kind.ends_with("lib")))
}

/// The package with the id `id`.
fn package<'a>(metadata: &'a Value, id: &Value) -> Option<&'a Value> {
    list(&metadata["packages"])
        .iter()
        .find(|package| package["id"] == *id)
}

/// The elements of a list, or none for any other value.
fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The text a field of cargo's answer has to hold.
///
/// # Errors
///
/// Returns that cargo's answer is not the expected one.
fn text(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(String::from)
        .ok_or_else(|| String::from("cargo metadata lacks a field this command reads"))
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
