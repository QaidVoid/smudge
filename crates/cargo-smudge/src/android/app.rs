//! What cargo knows about the app, and the manifest Android reads.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::parts::{
    Background, Backup, Entries, Notifications, Part, Place, Schemes, TEST_ADS, Table,
};
use super::{Abi, MIN_API, TARGET_API, tool};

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
    /// The directory of its workspace.
    pub(super) workspace: PathBuf,
    /// The directory cargo builds into.
    pub(super) target_dir: PathBuf,
    /// The directory of cargo's intermediate files, which is the one it
    /// builds into unless the configuration names another.
    pub(super) cargo_dir: PathBuf,
    /// The app's application id, which names it on a device and in a store.
    pub(super) id: String,
    /// The name people see.
    label: String,
    /// The version people see.
    version: String,
    /// The number that orders the app's versions.
    code: u32,
    /// The resource that is the app's icon.
    icon: Option<String>,
    /// The languages the app has texts in, the one to fall back to first.
    languages: Vec<String>,
    /// What stays out of the copies Android makes of the app's data.
    backup: Option<Backup>,
    /// The color of the window before the app draws, for people whose apps
    /// are light and for those whose apps are dark.
    background: [[u8; 3]; 2],
    /// What the app does with notifications.
    notifications: Option<Notifications>,
    /// The app's id at AdMob.
    pub(super) ads_app_id: Option<String>,
    /// What the app itself brings.
    pub(super) own: Part,
    /// Every package that brings something to an Android app.
    packages: Vec<Package>,
}

/// A package with a table for Android.
#[derive(Debug)]
struct Package {
    /// Its name.
    name: String,
    /// Its version.
    version: String,
    /// The path of its `Cargo.toml`.
    manifest_path: PathBuf,
    /// Its table.
    table: Value,
}

impl Package {
    /// Reads a `package` of `cargo metadata`.
    ///
    /// # Errors
    ///
    /// Returns the field that is not there.
    fn new(package: &Value) -> Result<Package, String> {
        Ok(Package {
            name: text(&package["name"])?,
            version: text(&package["version"])?,
            manifest_path: PathBuf::from(text(&package["manifest_path"])?),
            table: package["metadata"]["smudge"]["android"].clone(),
        })
    }

    /// What it brings to an app.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with its table.
    fn part(&self) -> Result<Part, String> {
        let dir = self.manifest_path.parent().unwrap_or(&self.manifest_path);
        Part::new(
            &self.name,
            &self.version,
            dir,
            table(&self.name, &self.table)?,
        )
    }
}

/// Every place Android copies an app's data from.
const DOMAINS: [&str; 9] = [
    "root",
    "file",
    "database",
    "sharedpref",
    "external",
    "device_root",
    "device_file",
    "device_database",
    "device_sharedpref",
];

/// The name of the theme of the app's window.
const THEME: &str = "SmudgeWindow";

/// The entry whose value tells the crate for ads that it may show real ones.
/// Without it, or with another value than `true`, there are only test ads.
const REAL_ADS: &str = "dev.smudge.ads.REAL";

/// The color `--window` of the default palette, light and dark.
const WINDOW: [[u8; 3]; 2] = [[0xff; 3], [0x1e; 3]];

/// The permission to post notifications.
const MAY_NOTIFY: &str = r#"<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
"#;

/// The same, and the one to hear that the phone has started, which ends all
/// alarms.
const MAY_NOTIFY_LATER: &str = r#"<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
<uses-permission android:name="android.permission.RECEIVE_BOOT_COMPLETED" />
"#;

/// The receiver of the alarm, which is off until the app schedules something.
const REMINDERS: &str = r#"<receiver
    android:name="dev.smudge.Reminders"
    android:enabled="false"
    android:exported="false">
    <intent-filter>
        <action android:name="android.intent.action.BOOT_COMPLETED" />
        <action android:name="android.intent.action.MY_PACKAGE_REPLACED" />
        <action android:name="android.intent.action.TIME_SET" />
        <action android:name="android.intent.action.TIMEZONE_CHANGED" />
    </intent-filter>
</receiver>
"#;

/// What a build for one target made.
#[derive(Debug, PartialEq)]
pub(super) struct Built {
    /// The app's library.
    pub(super) library: PathBuf,
    /// What the packages in it bring, the app's own part among them.
    pub(super) parts: Vec<Part>,
}

impl App {
    /// Asks cargo about the package `name`, or about the one of the
    /// current directory, and about what it depends on for `abis`.
    ///
    /// # Errors
    ///
    /// Returns why cargo could not answer, or what the package lacks.
    pub(super) fn read(name: Option<&str>, abis: &[Abi]) -> Result<App, String> {
        let output = tool("cargo")
            .args(["metadata", "--format-version", "1"])
            .args(
                abis.iter()
                    .flat_map(|abi| ["--filter-platform", abi.triple]),
            )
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
        let config = table(&name, config)?;
        let app_id = config.id.ok_or_else(|| {
            format!(
                "[package.metadata.smudge.android] of {name} has no id, such as com.example.app"
            )
        })?;
        let label = config.label.unwrap_or_else(|| name.clone());
        let version = match config.version {
            Some(version) => version,
            None => text(&package["version"])?,
        };
        check_id(&app_id)?;
        check_text("label", &label)?;
        check_text("version", &version)?;
        let code = config.version_code.unwrap_or(1);
        if !(1..=HIGHEST_CODE).contains(&code) {
            return Err(format!(
                "the version-code {code} is not between 1 and {HIGHEST_CODE}"
            ));
        }
        let small = config.notifications.as_ref();
        for icon in [&config.icon, &small.and_then(|small| small.icon.clone())] {
            icon.as_deref().map_or(Ok(()), check_icon)?;
        }
        config
            .languages
            .iter()
            .try_for_each(|tag| check_language(tag))?;
        config
            .ads_app_id
            .as_deref()
            .map_or(Ok(()), check_ads_app_id)?;
        let background = match config.background {
            None => WINDOW,
            Some(Background::Always(color)) => [read_color("background", &color)?; 2],
            Some(Background::Each(Schemes { light, dark })) => [
                read_color("light background", &light)?,
                read_color("dark background", &dark)?,
            ],
        };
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
        let packages = list(&metadata["packages"])
            .iter()
            .filter(|package| !package["metadata"]["smudge"]["android"].is_null())
            .map(Package::new)
            .collect::<Result<_, String>>()?;
        Ok(App {
            library: text(&library["name"])?.replace('-', "_"),
            manifest_path: PathBuf::from(text(&package["manifest_path"])?),
            cargo_dir: PathBuf::from(metadata["build_directory"].as_str().unwrap_or(&target_dir)),
            workspace: PathBuf::from(text(&metadata["workspace_root"])?),
            target_dir: PathBuf::from(target_dir),
            id: app_id,
            code,
            icon: config.icon,
            languages: config.languages,
            backup: config.backup,
            background,
            notifications: config.notifications,
            ads_app_id: config.ads_app_id,
            own: Package::new(package)?.part()?,
            packages,
            name,
            label,
            version,
        })
    }

    /// The directory of the app's manifest, which can lie outside of the one of
    /// its workspace.
    pub(super) fn dir(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(&self.workspace)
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
    /// `dir`, and what each package it built there brings. What it built
    /// elsewhere is for this machine, not for Android.
    ///
    /// # Errors
    ///
    /// Returns that cargo built no library or no `smudge-android`, or what
    /// is wrong with a package's table.
    pub(super) fn built(&self, messages: &[u8], dir: &Path) -> Result<Built, String> {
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
        let mut parts = Vec::new();
        for package in &self.packages {
            if messages
                .iter()
                .any(|message| manifest(message).as_ref() == Some(&package.manifest_path))
            {
                parts.push(package.part()?);
            }
        }
        if parts.iter().all(|part| part.name != "smudge-android") {
            return Err(format!(
                "{} was built without smudge-android, which holds the Android side of an \
                 app. The smudge crate brings it along on Android from the version that \
                 supports it. It has to be a normal dependency, which no feature of the \
                 app leaves out",
                self.name
            ));
        }
        Ok(Built { library, parts })
    }

    /// The entries of the manifest that `parts` ask for, after Smudge's own
    /// activity and what the app's notifications need. The activity takes the
    /// name of the library to load from the entry `android.app.lib_name`. An app
    /// with ads has an entry that tells whether they are `real_ads`, which no
    /// package can change.
    ///
    /// # Errors
    ///
    /// Returns what a package may not ask for, or which two disagree.
    pub(super) fn entries(&self, parts: &[Part], real_ads: bool) -> Result<Entries, String> {
        let ads = if self.ads_app_id.is_some() {
            format!("<meta-data android:name=\"{REAL_ADS}\" android:value=\"{real_ads}\" />\n")
        } else {
            String::new()
        };
        let (permissions, receiver) = match &self.notifications {
            None => ("", ""),
            Some(Notifications { scheduled, .. }) if !scheduled => (MAY_NOTIFY, ""),
            Some(_) => (MAY_NOTIFY_LATER, REMINDERS),
        };
        let own = format!(
            r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android">
{permissions}<application>
    <activity
        android:name="dev.smudge.SmudgeActivity"
        android:exported="true"
        android:launchMode="singleTop"
        android:resizeableActivity="true"
        android:windowSoftInputMode="stateHidden|adjustResize"
        android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboard|keyboardHidden|navigation|density|fontScale|uiMode|assetsPaths|locale|layoutDirection">
        <meta-data android:name="android.app.lib_name" android:value="{}" />
        <intent-filter>
            <action android:name="android.intent.action.MAIN" />
            <category android:name="android.intent.category.LAUNCHER" />
        </intent-filter>
    </activity>
{receiver}{ads}</application>
</manifest>"#,
            escape(&self.library)
        );
        Entries::collect(&own, &self.id, self.ads_app_id.as_deref(), parts)
    }

    /// The app's `AndroidManifest.xml` with `entries`.
    pub(super) fn manifest(&self, release: bool, entries: &Entries) -> String {
        let icon = self.icon.as_ref().map_or_else(String::new, |icon| {
            format!("\n        android:icon=\"{icon}\"")
        });
        let backup = match self.backup {
            None => "",
            Some(Backup::DeviceOnly) => {
                "\n        android:dataExtractionRules=\"@xml/smudge_data_extraction\"\
                 \n        android:fullBackupContent=\"@xml/smudge_full_backup\""
            }
            Some(Backup::None) => {
                "\n        android:allowBackup=\"false\"\
                 \n        android:dataExtractionRules=\"@xml/smudge_data_extraction\""
            }
        };
        let languages = self.language_list().map_or_else(String::new, |(name, _)| {
            format!("\n        android:localeConfig=\"@xml/{name}\"")
        });
        let factory = entries.factory().map_or_else(String::new, |class| {
            format!("\n        android:appComponentFactory=\"{class}\"")
        });
        let small = self
            .notifications
            .as_ref()
            .and_then(|small| small.icon.as_ref());
        let small = small.map_or_else(String::new, |icon| {
            format!(
                "<meta-data android:name=\"dev.smudge.notification_icon\" \
                 android:resource=\"{icon}\" />\n"
            )
        });
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{id}"
    android:versionCode="{code}"
    android:versionName="{version}">
<uses-sdk android:minSdkVersion="{MIN_API}" android:targetSdkVersion="{TARGET_API}" />
{top}<queries>
{queries}</queries>
<application{icon}{factory}
        android:label="{label}"{backup}{languages}
        android:debuggable="{debuggable}"
        android:extractNativeLibs="false"
        android:supportsRtl="true"
        android:enableOnBackInvokedCallback="true"
        android:theme="@style/{THEME}">
{small}{application}</application>
</manifest>
"#,
            id = self.id,
            code = self.code,
            version = escape(&self.version),
            top = entries.text(Place::Top),
            queries = entries.text(Place::Queries),
            label = escape(&self.label),
            debuggable = !release,
            application = entries.text(Place::Application),
        )
    }

    /// The resources that every app has, each with its path: the theme of its
    /// window for light and for dark apps. Android shows the window in the
    /// color of the theme until the app draws, and the icons in its bars too.
    pub(super) fn themes(&self) -> [(&'static str, String); 2] {
        let [light, dark] = self.background;
        let theme = |parent: &str, [r, g, b]: [u8; 3]| {
            let light = is_light([r, g, b]);
            let color = format!("#{r:02x}{g:02x}{b:02x}");
            format!(
                r#"<resources>
    <style name="{THEME}" parent="@android:style/{parent}">
        <item name="android:windowBackground">{color}</item>
        <item name="android:statusBarColor">{color}</item>
        <item name="android:navigationBarColor">{color}</item>
        <item name="android:windowLightStatusBar">{light}</item>
        <item name="android:windowLightNavigationBar">{light}</item>
    </style>
</resources>
"#
            )
        };
        [
            (
                "values/smudge_window.xml",
                theme("Theme.Material.Light.NoActionBar", light),
            ),
            (
                "values-night/smudge_window.xml",
                theme("Theme.Material.NoActionBar", dark),
            ),
        ]
    }

    /// The resource that lists the app's languages, with its name, or `None`
    /// for an app that names none. Android 13 and later offer the person these
    /// languages for this app alone.
    pub(super) fn language_list(&self) -> Option<(&'static str, String)> {
        let locales: String = self
            .languages
            .iter()
            .map(|tag| format!("<locale android:name=\"{tag}\" />\n"))
            .collect();
        (!locales.is_empty()).then(|| {
            (
                "smudge_languages",
                format!(
                    "<locale-config xmlns:android=\"http://schemas.android.com/apk/res/android\">\n\
                     {locales}</locale-config>\n"
                ),
            )
        })
    }

    /// The resources that hold the app's backup rules, each with its name.
    /// An app that keeps Android's own backup has none.
    ///
    /// Android 12 and later read the first. There, a direct copy to a new
    /// device runs even where `allowBackup` is off, so it takes a section to
    /// stop it, and one that is not mentioned runs. A copy to another
    /// platform needs a section that names the app there, so nothing has to
    /// stop it. Earlier versions read the second, where a rule that includes
    /// something leaves out everything else, and theirs holds only for a
    /// direct copy.
    pub(super) fn backup_rules(&self) -> Vec<(&'static str, String)> {
        let rules = |start: &str, end: &str| -> String {
            DOMAINS
                .iter()
                .map(|domain| format!("<{start} domain=\"{domain}\" path=\".\"{end}/>\n"))
                .collect()
        };
        let nothing = rules("exclude", "");
        let extraction = |sections: &[&str]| {
            let sections: String = sections
                .iter()
                .map(|section| format!("<{section}>\n{nothing}</{section}>\n"))
                .collect();
            (
                "smudge_data_extraction",
                format!("<data-extraction-rules>\n{sections}</data-extraction-rules>\n"),
            )
        };
        match self.backup {
            None => Vec::new(),
            Some(Backup::DeviceOnly) => {
                let direct = rules("include", " requireFlags=\"deviceToDeviceTransfer\"");
                vec![
                    extraction(&["cloud-backup"]),
                    (
                        "smudge_full_backup",
                        format!("<full-backup-content>\n{direct}</full-backup-content>\n"),
                    ),
                ]
            }
            Some(Backup::None) => vec![extraction(&["cloud-backup", "device-transfer"])],
        }
    }
}

/// Reads a color such as `#101418`, which is there for `what`.
///
/// # Errors
///
/// Returns that it is none.
fn read_color(what: &str, color: &str) -> Result<[u8; 3], String> {
    color
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .map(|color| {
            let [_, r, g, b] = color.to_be_bytes();
            [r, g, b]
        })
        .ok_or_else(|| format!("the {what} {color:?} is no color such as \"#101418\""))
}

/// Whether dark icons show better than light ones on a color.
fn is_light(color: [u8; 3]) -> bool {
    let [r, g, b] = color.map(|channel| (f32::from(channel) / 255.0).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b > 0.179
}

/// Reads the table `android` of the package `name`.
///
/// # Errors
///
/// Returns the key that is not right.
fn table(name: &str, android: &Value) -> Result<Table, String> {
    Table::deserialize(android).map_err(|error| {
        format!("[package.metadata.smudge.android] of {name} is not right: {error}")
    })
}

/// Refuses an icon that is not the name of a picture among the resources.
///
/// # Errors
///
/// Returns how such a name looks.
fn check_icon(icon: &str) -> Result<(), String> {
    let part = |part: &str| {
        let known = |each: char| each.is_ascii_lowercase() || each.is_ascii_digit() || each == '_';
        !part.is_empty() && part.chars().all(known)
    };
    match icon.strip_prefix('@').and_then(|icon| icon.split_once('/')) {
        Some(("drawable" | "mipmap", name)) if part(name) => Ok(()),
        _ => Err(format!(
            "the icon {icon:?} is not the name of a drawable or a mipmap, such as @mipmap/icon \
             for mipmap-anydpi/icon.xml in the folder that resources names"
        )),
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

/// Refuses an id at AdMob that has another form than theirs.
///
/// # Errors
///
/// Returns how such an id looks.
fn check_ads_app_id(id: &str) -> Result<(), String> {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|each| each.is_ascii_digit());
    match id
        .strip_prefix("ca-app-pub-")
        .and_then(|id| id.split_once('~'))
    {
        Some((account, app)) if is_number(account) && is_number(app) => Ok(()),
        _ => Err(format!(
            "the ads-app-id {id:?} in [package.metadata.smudge.android] is no id of an app at \
             AdMob, such as {TEST_ADS}~3347511713. An id with a slash names one ad and not the app"
        )),
    }
}

/// Refuses what cannot be a BCP 47 tag.
///
/// # Errors
///
/// Returns the tag and what one looks like.
fn check_language(tag: &str) -> Result<(), String> {
    let fits = |part: &str| {
        (1..=8).contains(&part.len()) && part.bytes().all(|each| each.is_ascii_alphanumeric())
    };
    let language = tag.split('-').next().unwrap_or_default();
    if tag.split('-').all(fits)
        && language.len() > 1
        && language.bytes().all(|each| each.is_ascii_alphabetic())
    {
        return Ok(());
    }
    Err(format!(
        "{tag:?} among the languages in [package.metadata.smudge.android] is no language tag \
         such as \"en\" or \"pt-BR\""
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
