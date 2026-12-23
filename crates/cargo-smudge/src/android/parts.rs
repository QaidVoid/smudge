//! What the app and the crates it is built from bring to the APK, and the
//! entries of the manifest they ask for.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
use serde::Deserialize;

use super::{files, read};

/// The namespace of the attributes Android defines.
const ANDROID: &str = "http://schemas.android.com/apk/res/android";

/// The table `[package.metadata.smudge.android]` of a package. The first
/// keys say what an app is called, and count only for the app itself. The
/// others name what any package brings.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Table {
    /// The application id.
    pub(super) id: Option<String>,
    /// The name people see, which the package's name stands in for.
    pub(super) label: Option<String>,
    /// The version people see, which the package's version stands in for.
    pub(super) version: Option<String>,
    /// The number that orders the app's versions.
    pub(super) version_code: Option<u32>,
    /// The resource that is the app's icon.
    pub(super) icon: Option<String>,
    /// What stays out of the copies Android makes of the app's data.
    pub(super) backup: Option<Backup>,
    /// The color of the window before the app draws.
    pub(super) background: Option<Background>,
    /// What the app does with notifications.
    pub(super) notifications: Option<Notifications>,
    /// The permissions the package needs.
    #[serde(default)]
    permissions: Vec<String>,
    /// The folder of its Java sources.
    java: Option<PathBuf>,
    /// The folder of its Android resources.
    resources: Option<PathBuf>,
    /// The file with its entries for the manifest.
    manifest: Option<PathBuf>,
    /// The file with its rules for the shrinker.
    rules: Option<PathBuf>,
}

/// Less than Android's own backup, which copies an app's data to the cloud
/// and to a new device.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Backup {
    /// The data goes to a new device, and never to the cloud.
    DeviceOnly,
    /// The data goes nowhere.
    None,
}

/// The color of the window before the app draws, as `#rrggbb`.
#[derive(Clone, Debug, Deserialize)]
#[serde(
    untagged,
    expecting = "background takes a color such as \"#101418\", or a table with a `light` and a `dark` one"
)]
pub(super) enum Background {
    /// The same one for everybody.
    Always(String),
    /// One for each color scheme of the system.
    Each(Schemes),
}

/// A color for each color scheme of the system.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Schemes {
    /// The one for people whose apps are light.
    pub(super) light: String,
    /// The one for people whose apps are dark.
    pub(super) dark: String,
}

/// What an app needs in its manifest to post notifications. Without this it
/// gets nothing for them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Notifications {
    /// The resource that is their small icon, which the app's icon stands in
    /// for.
    pub(super) icon: Option<String>,
    /// Whether the app has some posted while it does not run.
    #[serde(default)]
    pub(super) scheduled: bool,
}

/// What one package brings to the APK.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Part {
    /// The name of the package.
    pub(super) name: String,
    /// Its version, which tells two builds of one package apart.
    pub(super) version: String,
    /// The permissions it lists.
    pub(super) permissions: Vec<String>,
    /// The folder of its Java sources.
    pub(super) java: Option<PathBuf>,
    /// The folder of its Android resources.
    pub(super) resources: Option<PathBuf>,
    /// The file with its entries for the manifest.
    pub(super) manifest: Option<PathBuf>,
    /// The file with its rules for the shrinker.
    pub(super) rules: Option<PathBuf>,
}

impl Part {
    /// Reads what the package `name` in `dir` brings from its `table`.
    ///
    /// # Errors
    ///
    /// Returns the file or folder that is not there or that lies outside
    /// the package, or the permission that is none.
    pub(super) fn new(name: &str, version: &str, dir: &Path, table: Table) -> Result<Part, String> {
        let find = |key: &str, path: Option<PathBuf>| {
            let Some(path) = path.map(|path| dir.join(path)) else {
                return Ok(None);
            };
            if path.exists() {
                let root = dir
                    .canonicalize()
                    .map_err(|error| format!("{}: {error}", dir.display()))?;
                contained(&root, &path).map_err(|reason| format!("{name} brings {reason}"))?;
                return Ok(Some(path));
            }
            Err(format!(
                "{name} names {} as its {key} in [package.metadata.smudge.android], and \
                 nothing is there",
                path.display()
            ))
        };
        let named = |permission: &&String| {
            !permission.contains('.')
                || !permission
                    .chars()
                    .all(|each| each.is_ascii_alphanumeric() || each == '_' || each == '.')
        };
        if let Some(wrong) = table.permissions.iter().find(named) {
            return Err(format!(
                "{name} asks for {wrong:?}, which is no full name of a permission, such as \
                 android.permission.CAMERA"
            ));
        }
        let java = find("java", table.java)?;
        if let Some(java) = &java
            && files(java, "java")?.is_empty()
        {
            return Err(format!("{} holds no Java source", java.display()));
        }
        Ok(Part {
            name: String::from(name),
            version: String::from(version),
            permissions: table.permissions,
            java,
            resources: find("resources", table.resources)?,
            manifest: find("manifest", table.manifest)?,
            rules: find("rules", table.rules)?,
        })
    }

    /// How messages name the package.
    fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

/// Refuses a `path` that leads out of the package in `root`, itself or
/// through a link below it. The app would ship files of a package it does
/// not depend on, which a published one does not even have.
///
/// # Errors
///
/// Returns the path, or why it could not be followed.
fn contained(root: &Path, path: &Path) -> Result<(), String> {
    let failed = |error| format!("{}: {error}", path.display());
    if !path.canonicalize().map_err(failed)?.starts_with(root) {
        return Err(format!(
            "{}, which lies outside its own folder {}",
            path.display(),
            root.display()
        ));
    }
    if path.is_dir() {
        for entry in std::fs::read_dir(path).map_err(failed)? {
            contained(root, &entry.map_err(failed)?.path())?;
        }
    }
    Ok(())
}

/// Where in the manifest an entry belongs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    /// Directly in the manifest.
    Top,
    /// Among the other apps this one looks for.
    Queries,
    /// In the application.
    Application,
}

/// One entry of the manifest.
#[derive(Debug)]
struct Entry {
    /// Where it belongs.
    place: Place,
    /// What makes it one entry: its tag and its name, or all of it when it
    /// has no name.
    key: String,
    /// Its text.
    xml: String,
    /// The packages that ask for it.
    owners: Vec<String>,
}

/// The entries of all packages, each once.
#[derive(Debug, Default)]
pub(super) struct Entries(Vec<Entry>);

impl Entries {
    /// Collects the entries of the `parts` of the app `id`, after Smudge's
    /// `own`.
    ///
    /// # Errors
    ///
    /// Returns why a file could not be read, what it may not ask for, or
    /// which two packages disagree.
    pub(super) fn collect(own: &str, id: &str, parts: &[Part]) -> Result<Entries, String> {
        let mut entries = Entries::default();
        entries.read("smudge", own, id)?;
        for part in parts {
            let listed: String = part
                .permissions
                .iter()
                .map(|name| format!("<uses-permission android:name=\"{name}\"/>"))
                .collect();
            let listed = format!("<manifest xmlns:android=\"{ANDROID}\">{listed}</manifest>");
            entries.read(&part.title(), &listed, id)?;
            if let Some(path) = &part.manifest {
                entries
                    .read(&part.title(), &read(path)?, id)
                    .map_err(|reason| format!("{}: {reason}", path.display()))?;
            }
        }
        Ok(entries)
    }

    /// Adds the entries of the manifest `text`, which the package `owner`
    /// brings to the app `id`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the text, or who disagrees with it.
    fn read(&mut self, owner: &str, text: &str, id: &str) -> Result<(), String> {
        let text = text.replace("${applicationId}", id);
        let document = Document::parse(&text).map_err(|error| error.to_string())?;
        let root = document.root_element();
        plain(&root, "manifest")?;
        for node in root.children().filter(Node::is_element) {
            match node.tag_name().name() {
                tag @ ("uses-permission" | "uses-feature") => {
                    let named = node.has_attribute((ANDROID, "name"))
                        || tag == "uses-feature" && node.has_attribute((ANDROID, "glEsVersion"));
                    if !named {
                        return Err(format!("a <{tag}> has no android:name"));
                    }
                    self.add_node(owner, Place::Top, &node)?;
                }
                "queries" => {
                    plain(&node, "queries")?;
                    for node in node.children().filter(Node::is_element) {
                        self.add_node(owner, Place::Queries, &node)?;
                    }
                }
                "application" => {
                    plain(&node, "application")?;
                    for node in node.children().filter(Node::is_element) {
                        let tag = node.tag_name().name();
                        if !["activity", "service", "receiver", "provider"].contains(&tag) {
                            return Err(refusal(tag));
                        }
                        let class = node.attribute((ANDROID, "name")).unwrap_or_default();
                        if class.starts_with('.') || !class.contains('.') {
                            return Err(format!(
                                "the <{tag}> {class:?} needs the full name of its class, \
                                 because the app has a package of its own"
                            ));
                        }
                        self.add_node(owner, Place::Application, &node)?;
                    }
                }
                tag => return Err(refusal(tag)),
            }
        }
        Ok(())
    }

    /// Adds the entry `node` of the package `owner`.
    ///
    /// # Errors
    ///
    /// Returns what the entry may not hold, or who disagrees with it.
    fn add_node(&mut self, owner: &str, place: Place, node: &Node<'_, '_>) -> Result<(), String> {
        let mut xml = String::new();
        print(node, &mut xml)?;
        let key = match node.attribute((ANDROID, "name")) {
            Some(name) if place != Place::Queries => {
                format!("{} {name}", node.tag_name().name())
            }
            _ => xml.clone(),
        };
        self.add(owner, place, key, xml)
    }

    /// Adds one entry, or its `owner` when the entry is there already.
    ///
    /// # Errors
    ///
    /// Returns both packages when they disagree about the entry.
    fn add(&mut self, owner: &str, place: Place, key: String, xml: String) -> Result<(), String> {
        let known = |entry: &&mut Entry| entry.place == place && entry.key == key;
        let Some(entry) = self.0.iter_mut().find(known) else {
            self.0.push(Entry {
                place,
                key,
                xml,
                owners: vec![String::from(owner)],
            });
            return Ok(());
        };
        if entry.xml != xml {
            return Err(format!(
                "{} and {owner} disagree about the manifest entry {key}:\n  {}\n  {xml}",
                entry.owners.join(", "),
                entry.xml
            ));
        }
        if entry.owners.iter().all(|known| known != owner) {
            entry.owners.push(String::from(owner));
        }
        Ok(())
    }

    /// The text of the entries that belong to `place`.
    pub(super) fn text(&self, place: Place) -> String {
        self.0
            .iter()
            .filter(|entry| entry.place == place)
            .map(|entry| format!("{}\n", entry.xml))
            .collect()
    }

    /// The class of each component with the packages that ask for it.
    pub(super) fn classes(&self) -> impl Iterator<Item = (&str, String)> {
        self.0.iter().filter_map(|entry| {
            let (_, class) = entry.key.split_once(' ')?;
            (entry.place == Place::Application).then(|| (class, entry.owners.join(", ")))
        })
    }

    /// Each permission with the packages that ask for it.
    pub(super) fn permissions(&self) -> impl Iterator<Item = (&str, String)> {
        self.0.iter().filter_map(|entry| {
            let name = entry.key.strip_prefix("uses-permission ")?;
            Some((name, entry.owners.join(", ")))
        })
    }
}

/// Why a manifest may not hold the element `tag`.
fn refusal(tag: &str) -> String {
    format!(
        "<{tag}> is not an entry a package can bring. It can bring uses-permission, \
         uses-feature, queries, and activity, service, receiver and provider in application"
    )
}

/// Refuses a container that is not called `tag` or that sets something for
/// the whole app.
///
/// # Errors
///
/// Returns which of the two it is.
fn plain(node: &Node<'_, '_>, tag: &str) -> Result<(), String> {
    unprefixed(node)?;
    if !node.has_tag_name(tag) {
        return Err(format!("it has to be a <{tag}>"));
    }
    match node.attributes().next() {
        None => Ok(()),
        Some(attribute) => Err(format!(
            "<{tag}> takes no attribute here, and {} would hold for the whole app",
            attribute.name()
        )),
    }
}

/// Refuses an element of another namespace, which only looks like the entry
/// of the same name.
///
/// # Errors
///
/// Returns the element and its namespace.
fn unprefixed(node: &Node<'_, '_>) -> Result<(), String> {
    match node.tag_name().namespace() {
        None => Ok(()),
        Some(other) => Err(format!(
            "<{}> of {other} is not an entry Android reads",
            node.tag_name().name()
        )),
    }
}

/// Writes `node` to `xml` in one form, whatever its order and spacing, so
/// equal entries have equal texts.
///
/// # Errors
///
/// Returns the text or the attribute an entry may not hold.
fn print(node: &Node<'_, '_>, xml: &mut String) -> Result<(), String> {
    unprefixed(node)?;
    let tag = node.tag_name().name();
    let mut attributes = Vec::new();
    for attribute in node.attributes() {
        match attribute.namespace() {
            Some(ANDROID) => {}
            None => {
                return Err(format!(
                    "<{tag}> has the attribute {0}, which Android does not read. Write \
                     android:{0}",
                    attribute.name()
                ));
            }
            Some(other) => {
                return Err(format!(
                    "<{tag}> has the attribute {} of {other}, which Android does not read",
                    attribute.name()
                ));
            }
        }
        attributes.push((attribute.name(), attribute.value()));
    }
    attributes.sort_unstable();
    write!(xml, "<{tag}").ok();
    for (name, value) in attributes {
        write!(xml, " android:{name}=\"").ok();
        for each in value.chars() {
            match each {
                '&' => xml.push_str("&amp;"),
                '<' => xml.push_str("&lt;"),
                '"' => xml.push_str("&quot;"),
                '\n' | '\r' | '\t' => write!(xml, "&#{};", u32::from(each)).unwrap_or_default(),
                _ => xml.push(each),
            }
        }
        xml.push('"');
    }
    xml.push('>');
    for child in node.children() {
        if child.is_element() {
            print(&child, xml)?;
        } else if child.is_text() && !child.text().unwrap_or_default().trim().is_empty() {
            return Err(format!("<{tag}> holds text"));
        }
    }
    write!(xml, "</{tag}>").ok();
    Ok(())
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
