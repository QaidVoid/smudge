//! What the app and the crates it is built from bring to the APK, and the
//! entries of the manifest they ask for.

use std::fmt::{self, Write};
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
use serde::Deserialize;

use super::{MIN_API, files, read};

/// The namespace of the attributes Android defines.
const ANDROID: &str = "http://schemas.android.com/apk/res/android";

/// The namespace of the attributes that tell a packer what to do.
const TOOLS: &str = "http://schemas.android.com/tools";

/// The one crate that brings Java libraries.
pub(super) const ADS: &str = "smudge-ads";

/// What stands for the app's id at AdMob in the manifest of a crate.
const ADS_APP_ID: &str = "${adsAppId}";

/// How every id begins that Google has for trying ads out.
pub(super) const TEST_ADS: &str = "ca-app-pub-3940256099942544";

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
    /// The languages the app has texts in, the one to fall back to first.
    #[serde(default)]
    pub(super) languages: Vec<String>,
    /// What stays out of the copies Android makes of the app's data.
    pub(super) backup: Option<Backup>,
    /// The color of the window before the app draws.
    pub(super) background: Option<Background>,
    /// What the app does with notifications.
    pub(super) notifications: Option<Notifications>,
    /// The app's id at AdMob.
    pub(super) ads_app_id: Option<String>,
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
    /// The file with its list of Java libraries. It works for [`ADS`] and for
    /// no other crate, because a build downloads what it names.
    libraries: Option<PathBuf>,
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
    /// The file with its list of Java libraries.
    pub(super) libraries: Option<PathBuf>,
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
        if table.libraries.is_some() && name != ADS {
            return Err(format!(
                "{name} names libraries in [package.metadata.smudge.android], which only {ADS} \
                 can do"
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
            libraries: find("libraries", table.libraries)?,
        })
    }

    /// How messages name the package.
    pub(super) fn title(&self) -> String {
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
    /// What it says.
    element: Element,
    /// Who asks for it.
    owners: Vec<String>,
    /// Whether only libraries do.
    library: bool,
}

/// The entries of all packages, each once.
#[derive(Debug, Default)]
pub(super) struct Entries {
    entries: Vec<Entry>,
    /// The entries that a library keeps the libraries after it from adding.
    removed: Vec<String>,
    /// The class that makes the app's components, and the library that names
    /// it.
    factory: Option<(String, String)>,
}

impl Entries {
    /// Collects the entries of the `parts` of the app `id`, after Smudge's
    /// `own`. The app has the id `ads` at AdMob.
    ///
    /// # Errors
    ///
    /// Returns why a file could not be read, what it may not ask for, or
    /// which two packages disagree.
    pub(super) fn collect(
        own: &str,
        id: &str,
        ads: Option<&str>,
        parts: &[Part],
    ) -> Result<Entries, String> {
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
                let mut text = read(path)?;
                if part.name == ADS {
                    text = text.replace(ADS_APP_ID, ads.ok_or_else(|| no_ads_app_id(&part.name))?);
                }
                entries
                    .read(&part.title(), &text, id)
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
            if node.has_tag_name("application") {
                plain(&node, "application")?;
            }
            self.read_node(owner, &node, false)?;
        }
        Ok(())
    }

    /// Adds the entries of the manifest `text` of the library `owner` to the
    /// app `id`, and returns the package of its resources. The entries of the
    /// app and its crates have to be there already, and the libraries follow in
    /// the order of their list. So a library can keep a permission from the
    /// ones after it, and never from the app or a crate.
    ///
    /// # Errors
    ///
    /// Returns what the library may not ask for, or who disagrees with it.
    pub(super) fn add_library(
        &mut self,
        owner: &str,
        text: &str,
        id: &str,
    ) -> Result<String, String> {
        let text = text.replace("${applicationId}", id);
        let document = Document::parse(&text).map_err(|error| error.to_string())?;
        let root = document.root_element();
        let sets = |node: &Node<'_, '_>, known: &[(Option<&str>, &str)]| {
            let tag = node.tag_name().name();
            let known = |namespace, name| known.contains(&(namespace, name));
            match node
                .attributes()
                .find(|attribute| !known(attribute.namespace(), attribute.name()))
            {
                None => Ok(()),
                Some(attribute) => Err(format!("its <{tag}> sets {}", attribute.name())),
            }
        };
        unprefixed(&root)?;
        sets(&root, &[(None, "package")])?;
        let package = root
            .attribute("package")
            .filter(|_| root.has_tag_name("manifest"))
            .ok_or("it is no manifest with a package")?;
        for node in root.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "uses-sdk" => {
                    let known = [
                        (Some(ANDROID), "minSdkVersion"),
                        (Some(ANDROID), "targetSdkVersion"),
                        (Some(TOOLS), "overrideLibrary"),
                    ];
                    sets(&node, &known)?;
                    let oldest = node.attribute((ANDROID, "minSdkVersion")).unwrap_or("1");
                    if !oldest.parse().is_ok_and(|oldest: u32| oldest <= MIN_API) {
                        return Err(format!(
                            "it needs the API level {oldest}, and an app runs from {MIN_API} on"
                        ));
                    }
                }
                "uses-permission" if node.attribute((TOOLS, "node")) == Some("remove") => {
                    let key = key(Place::Top, &Element::read(&node, true)?);
                    let mut asked = self.entries.iter().filter(|entry| entry.library);
                    if let Some(entry) = asked.find(|entry| entry.key == key) {
                        return Err(format!(
                            "it removes {key}, which {} asks for earlier in the list. Put {owner} \
                             first there",
                            entry.owners.join(", ")
                        ));
                    }
                    self.removed.push(key);
                }
                "permission" => {
                    let name = node.attribute((ANDROID, "name")).unwrap_or_default();
                    if name
                        .strip_prefix(id)
                        .is_none_or(|rest| !rest.starts_with('.'))
                    {
                        return Err(format!(
                            "it defines the permission {name:?}, which does not start with the \
                             id of the app"
                        ));
                    }
                    self.add(owner, Place::Top, Element::read(&node, true)?, true)?;
                }
                "application" => {
                    let factory = "appComponentFactory";
                    sets(&node, &[(Some(ANDROID), factory)])?;
                    if let Some(class) = node.attribute((ANDROID, factory)) {
                        if !is_class(class) {
                            return Err(format!("{class:?} is no full name of a class"));
                        }
                        let (known, first) = self
                            .factory
                            .get_or_insert_with(|| (String::from(class), String::from(owner)));
                        if known != class {
                            return Err(format!("{first} sets another {factory}, {known}"));
                        }
                    }
                    self.read_node(owner, &node, true)?;
                }
                _ => self.read_node(owner, &node, true)?,
            }
        }
        Ok(String::from(package))
    }

    /// Adds what `node` holds, a child of a manifest of `owner`, which can be
    /// a library.
    ///
    /// # Errors
    ///
    /// Returns what it may not hold, or who disagrees with it.
    fn read_node(&mut self, owner: &str, node: &Node<'_, '_>, library: bool) -> Result<(), String> {
        match node.tag_name().name() {
            tag @ ("uses-permission" | "uses-feature") => {
                let named = node.has_attribute((ANDROID, "name"))
                    || tag == "uses-feature" && node.has_attribute((ANDROID, "glEsVersion"));
                if !named {
                    return Err(format!("a <{tag}> has no android:name"));
                }
                self.add(owner, Place::Top, Element::read(node, library)?, library)
            }
            "queries" => {
                plain(node, "queries")?;
                for node in node.children().filter(Node::is_element) {
                    let element = Element::read(&node, library)?;
                    self.add(owner, Place::Queries, element, library)?;
                }
                Ok(())
            }
            "application" => {
                for node in node.children().filter(Node::is_element) {
                    let tag = node.tag_name().name();
                    let name = node.attribute((ANDROID, "name")).unwrap_or_default();
                    match tag {
                        "meta-data" if name.is_empty() => {
                            return Err(String::from("a <meta-data> has no android:name"));
                        }
                        "meta-data" => {}
                        "activity" | "service" | "receiver" | "provider" => {
                            if !is_class(name) {
                                return Err(format!(
                                    "the <{tag}> {name:?} needs the full name of its class, \
                                     because the app has a package of its own"
                                ));
                            }
                        }
                        _ => return Err(refusal(tag)),
                    }
                    let element = Element::read(&node, library)?;
                    self.add(owner, Place::Application, element, library)?;
                }
                Ok(())
            }
            tag => Err(refusal(tag)),
        }
    }

    /// Adds one entry, or its `owner` when the entry is there already. Two
    /// libraries can each say a part of what an entry in the application says.
    ///
    /// # Errors
    ///
    /// Returns both packages when they disagree about the entry.
    fn add(
        &mut self,
        owner: &str,
        place: Place,
        element: Element,
        library: bool,
    ) -> Result<(), String> {
        element.check()?;
        let key = key(place, &element);
        let known = |entry: &&mut Entry| entry.place == place && entry.key == key;
        let Some(entry) = self.entries.iter_mut().find(known) else {
            if !(library && self.removed.contains(&key)) {
                self.entries.push(Entry {
                    place,
                    key,
                    element,
                    owners: vec![String::from(owner)],
                    library,
                });
            }
            return Ok(());
        };
        let mut merged = entry.element.clone();
        let parts = library && entry.library && place == Place::Application;
        let fits = |merged: &mut Element| merged.merge(&element) && merged.check().is_ok();
        if entry.element != element && !(parts && fits(&mut merged)) {
            return Err(format!(
                "{} and {owner} disagree about the manifest entry {key}:\n  {}\n  {element}",
                entry.owners.join(", "),
                entry.element
            ));
        }
        entry.element = merged;
        if entry.owners.iter().all(|known| known != owner) {
            entry.owners.push(String::from(owner));
        }
        Ok(())
    }

    /// The text of the entries that belong to `place`.
    pub(super) fn text(&self, place: Place) -> String {
        self.entries
            .iter()
            .filter(|entry| entry.place == place)
            .map(|entry| format!("{}\n", entry.element))
            .collect()
    }

    /// The class that makes the app's components, when a library names one.
    pub(super) fn factory(&self) -> Option<&str> {
        self.factory.as_ref().map(|(class, _)| class.as_str())
    }

    /// The class of each component, and the one that makes them, with the
    /// packages that ask for it.
    pub(super) fn classes(&self) -> impl Iterator<Item = (&str, String)> {
        let factory = self.factory.iter();
        let factory = factory.map(|(class, owner)| (class.as_str(), owner.clone()));
        let components = self.entries.iter().filter_map(|entry| {
            let is_component =
                entry.place == Place::Application && entry.element.tag != "meta-data";
            let class = entry.element.name().filter(|_| is_component)?;
            Some((class, entry.owners.join(", ")))
        });
        components.chain(factory)
    }

    /// What the libraries open to other apps, want of a phone and define, in a
    /// line for each.
    pub(super) fn additions(&self) -> impl Iterator<Item = String> {
        let brought = self.entries.iter().filter(|entry| entry.library);
        brought.filter_map(|entry| {
            let Element { tag, .. } = &entry.element;
            let name = entry.element.name().unwrap_or("OpenGL ES");
            let owners = entry.owners.join(", ");
            let is = |attribute, value| entry.element.get(attribute) == Some(value);
            match tag.as_str() {
                "uses-feature" if entry.place == Place::Top && is("required", "false") => Some(
                    format!("the app uses {name} where a phone has it, needed by {owners}"),
                ),
                "uses-feature" if entry.place == Place::Top => Some(format!(
                    "the app runs only on phones with {name}, needed by {owners}"
                )),
                "permission" => Some(format!(
                    "the app defines the permission {name}, needed by {owners}"
                )),
                _ if entry.place == Place::Application && is("exported", "true") => {
                    let guard = entry.element.get("permission");
                    let guard = guard.map_or_else(String::new, |name| format!(" that have {name}"));
                    Some(format!(
                        "other apps{guard} can use the {tag} {name}, needed by {owners}"
                    ))
                }
                _ => None,
            }
        })
    }

    /// Each permission with the packages that ask for it.
    pub(super) fn permissions(&self) -> impl Iterator<Item = (&str, String)> {
        self.entries.iter().filter_map(|entry| {
            let name = entry.key.strip_prefix("uses-permission ")?;
            Some((name, entry.owners.join(", ")))
        })
    }
}

/// What makes `element` one entry at `place`: its tag and its name, or all of
/// it when it has no name.
fn key(place: Place, element: &Element) -> String {
    match element.name() {
        Some(name) if place != Place::Queries => format!("{} {name}", element.tag),
        _ => element.to_string(),
    }
}

/// Whether `name` is the full name of a class, with its package.
fn is_class(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_letter = |each: char| each.is_alphanumeric() || each == '_' || each == '$';
        !part.is_empty() && !part.starts_with(char::is_numeric) && part.chars().all(is_letter)
    };
    name.contains('.') && name.split('.').all(is_part)
}

/// How to give an app the id that the package `name` needs.
fn no_ads_app_id(name: &str) -> String {
    format!(
        "{name} needs the app's id at AdMob. Add ads-app-id to [package.metadata.smudge.android] \
         in the Cargo.toml of the app. AdMob shows the id among the settings of the app, and \
         ads-app-id = \"{TEST_ADS}~3347511713\" is the one of Google for trying ads out"
    )
}

/// Why a manifest may not hold the element `tag`.
fn refusal(tag: &str) -> String {
    format!(
        "<{tag}> is not an entry a package can bring. It can bring uses-permission, \
         uses-feature, queries, and activity, service, receiver, provider and meta-data in application"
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

/// An element of a manifest, whose attributes have one order, so equal
/// elements have equal texts.
#[derive(Clone, Debug, PartialEq)]
struct Element {
    tag: String,
    /// The attributes that Android defines, each with its value.
    attributes: Vec<(String, String)>,
    children: Vec<Element>,
}

impl Element {
    /// Reads `node` with all it holds. The manifest of a `library` can also
    /// have hints for a packer that change nothing here.
    ///
    /// # Errors
    ///
    /// Returns the text or the attribute an entry may not hold.
    fn read(node: &Node<'_, '_>, library: bool) -> Result<Element, String> {
        unprefixed(node)?;
        let tag = node.tag_name().name();
        let takes = |mode: &str| mode == "merge" || mode == "remove" && tag == "uses-permission";
        let mut attributes = Vec::new();
        for attribute in node.attributes() {
            let name = attribute.name();
            match (attribute.namespace(), name) {
                (Some(ANDROID), _) => {
                    attributes.push((String::from(name), String::from(attribute.value())));
                }
                (None, _) => {
                    return Err(format!(
                        "<{tag}> has the attribute {name}, which Android does not read. Write \
                         android:{name}"
                    ));
                }
                (Some(TOOLS), "ignore" | "targetApi") if library => {}
                (Some(TOOLS), "node") if library && takes(attribute.value()) => {}
                (Some(TOOLS), _) if library => {
                    return Err(format!(
                        "its <{tag}> has tools:{name}={:?}, which this command does not know",
                        attribute.value()
                    ));
                }
                (Some(other), _) => {
                    return Err(format!(
                        "<{tag}> has the attribute {name} of {other}, which Android does not read"
                    ));
                }
            }
        }
        attributes.sort_unstable();
        let mut children = Vec::new();
        for child in node.children() {
            if child.is_element() {
                children.push(Element::read(&child, library)?);
            } else if child.is_text() && !child.text().unwrap_or_default().trim().is_empty() {
                return Err(format!("<{tag}> holds text"));
            }
        }
        Ok(Element {
            tag: String::from(tag),
            attributes,
            children,
        })
    }

    /// The value of the attribute `android:name`, for the `name` given.
    fn get(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        let (_, value) = attributes.find(|(attribute, _)| attribute == name)?;
        Some(value)
    }

    /// Its `android:name`.
    fn name(&self) -> Option<&str> {
        self.get("name")
    }

    /// Refuses values that Android would read in another way than they look.
    ///
    /// # Errors
    ///
    /// Returns the element and what is wrong with it.
    fn check(&self) -> Result<(), String> {
        let tag = &self.tag;
        for (name, value) in &self.attributes {
            if value.contains("${") {
                return Err(format!(
                    "<{tag}> has android:{name}={value:?}, and nothing stands for that name"
                ));
            }
            if name == "parentActivityName" && !is_class(value) {
                return Err(format!(
                    "<{tag}> has android:{name}={value:?}, which is no full name of a class"
                ));
            }
        }
        if tag == "meta-data" && self.get("value").is_some() && self.get("resource").is_some() {
            let name = self.name().unwrap_or_default();
            return Err(format!(
                "the <meta-data> {name:?} has a value and a resource, and Android reads only one"
            ));
        }
        self.children.iter().try_for_each(Element::check)
    }

    /// Adds what `other` says more about the same thing, and returns false when
    /// the two contradict each other. This one can then hold a part of it.
    fn merge(&mut self, other: &Element) -> bool {
        for (name, value) in &other.attributes {
            match self.attributes.iter().find(|(known, _)| known == name) {
                None => self.attributes.push((name.clone(), value.clone())),
                Some((_, known)) if known != value => return false,
                Some(_) => {}
            }
        }
        self.attributes.sort_unstable();
        for child in &other.children {
            if self.children.contains(child) {
                continue;
            }
            let same =
                |known: &&mut Element| known.tag == child.tag && known.name() == child.name();
            match self.children.iter_mut().find(same) {
                Some(known) if child.name().is_some() => {
                    if !known.merge(child) {
                        return false;
                    }
                }
                _ => self.children.push(child.clone()),
            }
        }
        true
    }
}

impl fmt::Display for Element {
    fn fmt(&self, xml: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(xml, "<{}", self.tag)?;
        for (name, value) in &self.attributes {
            write!(xml, " android:{name}=\"")?;
            for each in value.chars() {
                match each {
                    '&' => xml.write_str("&amp;")?,
                    '<' => xml.write_str("&lt;")?,
                    '"' => xml.write_str("&quot;")?,
                    '\n' | '\r' | '\t' => write!(xml, "&#{};", u32::from(each))?,
                    _ => xml.write_char(each)?,
                }
            }
            xml.write_char('"')?;
        }
        xml.write_char('>')?;
        for child in &self.children {
            write!(xml, "{child}")?;
        }
        write!(xml, "</{}>", self.tag)
    }
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
