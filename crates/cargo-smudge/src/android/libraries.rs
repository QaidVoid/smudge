//! The Java libraries that the ads crate brings. Its list names each file with
//! its address, its size and its SHA-256, and nothing else is ever downloaded.
//!
//! Every machine downloads a file once. A program in Java does that, checks
//! the hash and unpacks the file, because the build needs a JDK anyway.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::parts::{Entries, Part};
use super::tools::Tools;
use super::{LIBRARIES_STAMP, fresh_dir, make_dir, read, remove, sizes, step, write};

/// The only places a list may name: Google's Maven repository and Maven
/// Central.
const REPOSITORIES: [&str; 2] = [
    "https://dl.google.com/dl/android/maven2/",
    "https://repo1.maven.org/maven2/",
];

/// The largest file a list may name, in bytes.
const LARGEST: usize = 64 << 20;

/// The most that one library may hold once it is unpacked, in bytes.
const LARGEST_UNPACKED: usize = 256 << 20;

/// The program that downloads, checks and unpacks.
const PROGRAM: &str = include_str!("Libraries.java");

/// The rules that Android's own build adds to every app, which libraries rely
/// on without saying so. The method of a view or an activity can be named in a
/// layout, and an animation finds the properties of a view by their names.
pub(super) const RULES: &str = "\
-allowaccessmodification
-keepattributes AnnotationDefault,EnclosingMethod,InnerClasses,Signature
-keepattributes RuntimeVisibleParameterAnnotations,RuntimeVisibleTypeAnnotations
-keepclassmembers public class * extends android.view.View { void set*(***); *** get*(); }
-keepclassmembers class * extends android.app.Activity { public void *(android.view.View); }
-keepclassmembers enum * {
    public static **[] values();
    public static ** valueOf(java.lang.String);
}
-keepclassmembers class * implements android.os.Parcelable { public static final ** CREATOR; }
";

/// One line of a list.
#[derive(Debug, PartialEq)]
struct Named {
    hash: String,
    address: String,
    size: usize,
    license: String,
}

/// Where a text lies in a file, in bytes.
#[derive(Deserialize)]
struct Range {
    start: usize,
    length: usize,
}

/// A library that is unpacked.
#[derive(Debug)]
pub(super) struct Library {
    /// Its group, its name and its version.
    pub(super) title: String,
    /// The name of its license.
    license: String,
    /// The folder that holds what an app needs of it.
    dir: PathBuf,
}

impl Library {
    /// Its classes.
    pub(super) fn jar(&self) -> PathBuf {
        self.dir.join("classes.jar")
    }

    /// The folder of its resources, when it has some.
    pub(super) fn resources(&self) -> Option<PathBuf> {
        Some(self.dir.join("res")).filter(|path| path.is_dir())
    }

    /// Its rules for the shrinker, when it has some beside its classes.
    pub(super) fn rules(&self) -> Option<PathBuf> {
        Some(self.dir.join("proguard.txt")).filter(|path| path.is_file())
    }

    /// The texts of its licenses, each with what it belongs to. A library of
    /// Google's lists what is inside it, with the place of each text in one
    /// file.
    ///
    /// # Errors
    ///
    /// Returns the file that could not be read, or that does not hold what the
    /// list says.
    fn licenses(&self) -> Result<Vec<(String, String)>, String> {
        let path = self.dir.join("third_party_licenses.json");
        let mut texts = Vec::new();
        if path.is_file() {
            let wrong = |reason: &str| format!("{}: {reason}", path.display());
            let index: BTreeMap<String, Range> =
                serde_json::from_str(&read(&path)?).map_err(|error| wrong(&error.to_string()))?;
            let from = read(&path.with_extension("txt"))?;
            for (name, Range { start, length }) in index {
                let text = start
                    .checked_add(length)
                    .and_then(|end| from.get(start..end));
                let text = text.ok_or_else(|| wrong(&format!("{name} has no text")))?;
                texts.push((name, String::from(text.trim())));
            }
        }
        let own = read(&self.dir.join("licenses.txt"))?;
        if !own.is_empty() {
            texts.push((self.title.clone(), String::from(own.trim())));
        }
        Ok(texts)
    }
}

/// The libraries of an app, in the order of their list.
#[derive(Debug, Default)]
pub(super) struct Libraries {
    /// The list, which tells one set of libraries from another.
    pub(super) list: String,
    /// The unpacked libraries. Each one comes before the ones it brings in.
    pub(super) all: Vec<Library>,
}

impl Libraries {
    /// Unpacks the libraries that `parts` name into a folder in `work`, unless
    /// the same ones are there, and downloads what the machine lacks.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with a list, a download or a library.
    pub(super) fn find(tools: &Tools, parts: &[Part], work: &Path) -> Result<Libraries, String> {
        let mut listed = parts.iter().filter(|part| part.libraries.is_some());
        let Some(part) = listed.next() else {
            return Ok(Libraries::default());
        };
        if let Some(other) = listed.next() {
            return Err(format!(
                "the app is built with {} and with {}, whose libraries do not fit together. Change \
                 the dependencies until `cargo tree -i {}` finds one",
                part.title(),
                other.title(),
                part.name
            ));
        }
        let Some(path) = &part.libraries else {
            return Ok(Libraries::default());
        };
        let list = read(path)?;
        let named = parse(&list).map_err(|reason| format!("{}: {reason}", path.display()))?;
        let dir = work.join("libraries");
        let all: Vec<Library> = named
            .iter()
            .map(|named| {
                let title = title(&named.address);
                Library {
                    dir: title
                        .split(':')
                        .fold(dir.clone(), |dir, part| dir.join(part)),
                    license: named.license.clone(),
                    title,
                }
            })
            .collect();
        let stamp = work.join(LIBRARIES_STAMP);
        let input = format!("{list}{PROGRAM}");
        if let Ok(last) = std::fs::read_to_string(&stamp)
            && dir.is_dir()
            && last == format!("{input}{}", sizes(&dir)?)
        {
            return Ok(Libraries { list, all });
        }
        remove(&stamp)?;
        let cache = cache_dir().ok_or("the user's folder for caches is not known")?;
        make_dir(&cache)?;
        let missing = || {
            let is_missing = |named: &&Named| {
                let name = named.address.rsplit('/').next().unwrap_or_default();
                !cache.join(&named.hash).join(name).is_file()
            };
            named.iter().filter(is_missing)
        };
        if missing().count() > 0 {
            let size: usize = missing().map(|named| named.size).sum();
            println!(
                "downloading {} Java libraries with {} MB from Google's Maven repository and \
                 Maven Central, once for this machine",
                missing().count(),
                size.div_ceil(1_000_000)
            );
        }
        fresh_dir(&dir)?;
        let program = work.join("Libraries.java");
        write(&program, PROGRAM)?;
        let lines = work.join("libraries.txt");
        write(&lines, lines_of(&named, &all))?;
        step(
            "unpacking the Java libraries",
            tools
                .java("java")
                .arg(program)
                .args([&lines, &cache, &dir])
                .arg(LARGEST_UNPACKED.to_string()),
        )?;
        write(&stamp, format!("{input}{}", sizes(&dir)?))?;
        Ok(Libraries { list, all })
    }

    /// Adds what the libraries ask for to the `entries` of the app `id`, and
    /// returns the packages of their resources.
    ///
    /// # Errors
    ///
    /// Returns the library that asks for something it may not.
    pub(super) fn ask(&self, entries: &mut Entries, id: &str) -> Result<Vec<String>, String> {
        let mut packages = Vec::new();
        for library in &self.all {
            let path = library.dir.join("AndroidManifest.xml");
            if path.is_file() {
                let package = entries
                    .add_library(&library.title, &read(&path)?, id)
                    .map_err(|reason| format!("{}: {reason}", library.title))?;
                if !packages.contains(&package) {
                    packages.push(package);
                }
            }
        }
        Ok(packages)
    }

    /// The path of every class in the libraries.
    ///
    /// # Errors
    ///
    /// Returns why a file could not be read.
    pub(super) fn classes(&self) -> Result<HashSet<String>, String> {
        let mut classes = HashSet::new();
        for library in &self.all {
            let list = read(&library.dir.join("classes.txt"))?;
            classes.extend(list.lines().map(String::from));
        }
        Ok(classes)
    }

    /// The license of every library, and each text that comes with one, once
    /// and with the names of all it belongs to.
    ///
    /// # Errors
    ///
    /// Returns the file that could not be read.
    pub(super) fn licenses(&self) -> Result<String, String> {
        let mut all = String::from("This app holds these Java libraries:\n\n");
        let mut texts: Vec<(String, Vec<String>)> = Vec::new();
        for library in &self.all {
            all.push_str(&format!("{}: {}\n", library.title, library.license));
            for (name, text) in library.licenses()? {
                match texts.iter_mut().find(|(known, _)| *known == text) {
                    Some((_, names)) if names.contains(&name) => {}
                    Some((_, names)) => names.push(name),
                    None => texts.push((text, vec![name])),
                }
            }
        }
        for (text, names) in texts {
            let line = "-".repeat(80);
            all.push_str(&format!("\n{line}\n{}\n\n{text}\n", names.join(", ")));
        }
        Ok(all)
    }
}

/// The lines for the program.
fn lines_of(named: &[Named], all: &[Library]) -> String {
    named
        .iter()
        .zip(all)
        .map(|(named, library)| {
            format!(
                "{}\t{}\t{}\t{}\n",
                named.hash,
                named.address,
                named.size,
                library.title.replace(':', "/")
            )
        })
        .collect()
}

/// Reads a list, whose lines hold a SHA-256, an address, a size in bytes and
/// the name of a license, with a tab between them.
///
/// # Errors
///
/// Returns the first line that is not right.
fn parse(list: &str) -> Result<Vec<Named>, String> {
    let mut found: Vec<Named> = Vec::new();
    for line in list.lines() {
        let named = parse_line(line).ok_or_else(|| {
            format!(
                "{line:?} is not the SHA-256, the address, the size and the license of a file in \
                 one of {}",
                REPOSITORIES.join(" and ")
            )
        })?;
        if found
            .iter()
            .any(|known| title(&known.address) == title(&named.address))
        {
            return Err(format!("it names {} twice", title(&named.address)));
        }
        found.push(named);
    }
    if found.is_empty() {
        return Err(String::from("it names no library"));
    }
    Ok(found)
}

fn parse_line(line: &str) -> Option<Named> {
    let mut parts = line.split('\t');
    let mut next = || parts.next().filter(|part| !part.trim().is_empty());
    let (hash, address, size, license) = (next()?, next()?, next()?, next()?);
    let is_hash = hash.len() == 64
        && hash
            .bytes()
            .all(|each| matches!(each, b'0'..=b'9' | b'a'..=b'f'));
    let path = REPOSITORIES
        .iter()
        .find_map(|repository| address.strip_prefix(repository))?;
    let is_name = |part: &str| {
        let known = |each: u8| each.is_ascii_alphanumeric() || b"._-".contains(&each);
        !part.starts_with('.') && !part.is_empty() && part.bytes().all(known)
    };
    let is_path = path.split('/').all(is_name) && path.split('/').count() > 3;
    let is_library = path.ends_with(".aar") || path.ends_with(".jar");
    let size = size.parse().ok().filter(|size| *size <= LARGEST)?;
    (is_hash && is_path && is_library && parts.next().is_none()).then(|| Named {
        hash: String::from(hash),
        address: String::from(address),
        size,
        license: String::from(license),
    })
}

/// The group, the name and the version in an address, which a Maven repository
/// makes folders of.
fn title(address: &str) -> String {
    let path = REPOSITORIES
        .iter()
        .find_map(|repository| address.strip_prefix(repository))
        .unwrap_or(address);
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    let version = parts.pop().unwrap_or_default();
    let name = parts.pop().unwrap_or_default();
    format!("{}:{name}:{version}", parts.join("."))
}

/// The folder that keeps the downloads of every app.
fn cache_dir() -> Option<PathBuf> {
    let dir = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::home_dir().map(|home| home.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(std::env::home_dir()?.join(".cache")))
    };
    dir.map(|dir| dir.join("cargo-smudge/libraries"))
}

#[cfg(test)]
#[path = "libraries_tests.rs"]
mod tests;
