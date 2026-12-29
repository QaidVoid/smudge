//! The fonts of the machine in a static program on Linux.
//!
//! Such a program cannot load fontconfig, so this module reads the usual
//! folders itself. The first character that no known font maps, or the first
//! family that no known font belongs to, starts a thread that reads the
//! folders once and picks a family. Nothing waits for it. The text shows
//! what the known fonts have until the thread is done, and then every text
//! that lacked something is laid out again.
//!
//! Only the files of a picked family join the fonts of the thread that lays
//! text out. A family that the program brings keeps all of its faces to
//! itself, whatever the machine has under the same name.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use smudge_core::channel::{UiSender, channel};
use smudge_core::reactive::{Owner, RenderEffect, provide_context};
use smudge_core::sort::sort_small;

use crate::fallback::maps;
use crate::system::TextSystem;

/// Whether this build looks for the fonts of the machine itself.
pub(crate) const SEARCHES: bool = cfg!(any(
    test,
    all(
        feature = "system-fonts",
        target_os = "linux",
        target_feature = "crt-static"
    )
));

/// What a text system knows about the fonts of the machine.
pub(crate) struct MachineFonts {
    folders: Vec<PathBuf>,
    /// The locale of the person, as the environment names it.
    locale: Option<String>,
    /// The fonts in the folders, once they were read and no search has them.
    catalog: Option<Catalog>,
    search: Option<Search>,
    /// What the text needs since the search stopped taking more.
    next: Wanted,
    /// The characters that a search looks for.
    chars: HashSet<char>,
    /// The families that a search looks for, in lowercase.
    families: HashSet<String>,
    /// The families that were looked for, in lowercase.
    named: HashSet<String>,
    /// The families of the machine among the fonts of the text system, in
    /// lowercase.
    joined: HashSet<String>,
    /// The files that joined the fonts of the text system.
    files: HashSet<PathBuf>,
    /// Every family of the machine, once the folders were read.
    names: Vec<String>,
    /// Whether the app asked for all families.
    listed: bool,
    /// Whether text that needs a font of its language was looked for.
    han: bool,
    /// Whether the last search chose its fonts for another language than the
    /// app shows now.
    outdated: bool,
    /// Whether the text that is laid out lacks something a search looks for.
    waits: bool,
}

/// A thread that looks for fonts.
struct Search {
    found: Receiver<Found>,
    /// What it looks for next, or `None` once it takes nothing more.
    wanted: Arc<Mutex<Option<Wanted>>>,
}

/// What the text needs from the fonts of the machine.
#[derive(Default)]
struct Wanted {
    chars: Vec<Lacking>,
    families: Vec<String>,
}

/// A character without a glyph, and whether it belongs to an emoji.
#[derive(Clone, Copy)]
pub(crate) struct Lacking {
    pub(crate) c: char,
    pub(crate) emoji: bool,
}

/// What a search found.
struct Found {
    catalog: Catalog,
    families: Vec<Family>,
}

/// A family of the machine that text needs.
struct Family {
    name: String,
    /// Whether it stands in for a character, rather than being asked for by
    /// its name.
    stands_in: bool,
    files: Vec<PathBuf>,
    /// The other families in these files.
    others: Vec<String>,
}

impl MachineFonts {
    /// Knows `folders`, and reads none of them yet.
    pub(crate) fn new(folders: Vec<PathBuf>, locale: Option<String>) -> MachineFonts {
        MachineFonts {
            folders,
            locale,
            catalog: None,
            search: None,
            next: Wanted::default(),
            chars: HashSet::new(),
            families: HashSet::new(),
            named: HashSet::new(),
            joined: HashSet::new(),
            files: HashSet::new(),
            names: Vec::new(),
            listed: false,
            han: false,
            outdated: false,
            waits: false,
        }
    }

    /// Knows the folders where Linux systems keep their fonts, and the locale
    /// of the person.
    pub(crate) fn of_the_system() -> MachineFonts {
        let read = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().find_map(read);
        MachineFonts::new(
            font_folders(read),
            locale.and_then(|locale| locale.into_string().ok()),
        )
    }

    /// Looks for a family that maps a character.
    pub(crate) fn want_char(&mut self, lacking: Lacking, known: &mut parley::FontContext) {
        if !draws(lacking.c) {
            return;
        }
        self.waits = true;
        self.han |= is_cjk(lacking.c);
        self.chars.insert(lacking.c);
        self.want(known, |wanted| wanted.chars.push(lacking));
    }

    /// Notes that the text that is laid out lacks `c`.
    pub(crate) fn lacks(&mut self, c: char) {
        self.waits |= self.chars.contains(&c);
    }

    /// Looks for the family `name`, and returns whether that search is still
    /// to end.
    pub(crate) fn want_family(&mut self, name: &str, known: &mut parley::FontContext) -> bool {
        let key = name.to_lowercase();
        if self.families.contains(&key) {
            self.waits = true;
        } else if self.named.insert(key.clone()) {
            self.waits = true;
            self.families.insert(key);
            self.want(known, |wanted| wanted.families.push(name.to_owned()));
        }
        self.families.contains(&name.to_lowercase())
    }

    /// Whether every face of the family `name` that is known came with the
    /// file of another family, so that more of its faces may be in other files.
    pub(crate) fn has_a_part_of(&self, name: &str) -> bool {
        let key = name.to_lowercase();
        self.joined.contains(&key) && !self.named.contains(&key)
    }

    /// Whether the family `name` came from the machine.
    pub(crate) fn brought(&self, name: &str) -> bool {
        self.joined.contains(&name.to_lowercase())
    }

    /// The names of all families of the machine. The first call reads the
    /// folders and returns none.
    pub(crate) fn names(&mut self, known: &mut parley::FontContext) -> &[String] {
        if !self.listed {
            self.listed = true;
            self.want(known, |_| ());
        }
        &self.names
    }

    /// Returns whether text laid out since the last call lacks something that
    /// a search looks for.
    pub(crate) fn take_waits(&mut self) -> bool {
        std::mem::take(&mut self.waits)
    }

    fn want(&mut self, known: &mut parley::FontContext, add: impl FnOnce(&mut Wanted)) {
        if let Some(search) = &self.search
            && let Ok(mut wanted) = search.wanted.lock()
            && let Some(wanted) = wanted.as_mut()
        {
            add(wanted);
            return;
        }
        add(&mut self.next);
        if self.search.is_none() {
            self.start(known);
        }
    }

    /// Starts a search for what is wanted next.
    fn start(&mut self, known: &mut parley::FontContext) {
        let wanted = Arc::new(Mutex::new(Some(std::mem::take(&mut self.next))));
        let queue = Arc::clone(&wanted);
        let catalog = self.catalog.take();
        let folders = self.folders.clone();
        let order = self.order();
        let names = known.collection.family_names().map(str::to_lowercase);
        let own: HashSet<String> = names.filter(|name| !self.joined.contains(name)).collect();
        let wake = Wake(LISTENERS.with(|listeners| Arc::clone(&listeners.shared)));
        let (send, found) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name(String::from("fonts"));
        let thread = thread.spawn(move || {
            let _wake = wake;
            let send = send;
            let mut catalog = catalog.unwrap_or_else(|| Catalog::read(&folders));
            catalog.prepare(order, own);
            let mut families = Vec::new();
            while let Some(wanted) = take_wanted(&queue) {
                catalog.find(wanted, &mut families);
            }
            catalog.fonts.source_cache = fontique::SourceCache::default();
            let _ = send.send(Found { catalog, families });
        });
        if thread.is_ok() {
            self.search = Some(Search { found, wanted });
        } else {
            self.give_up();
        }
    }

    /// Looks for nothing from now on.
    fn give_up(&mut self) {
        self.folders.clear();
        self.chars.clear();
        self.families.clear();
    }

    /// Adds what the search found to `known`, and returns the names of the
    /// families that stand in for characters. Returns `None` while a search
    /// runs, and when it found nothing.
    pub(crate) fn take_found(&mut self, known: &mut parley::FontContext) -> Option<Vec<String>> {
        let found = match self.search.as_ref()?.found.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.search = None;
                self.give_up();
                return None;
            }
        };
        self.search = None;
        self.chars.clear();
        self.families.clear();
        self.outdated = self.han && found.catalog.order != self.order();
        let mut changed = self.outdated;
        if self.names.is_empty() {
            let names = found.catalog.names();
            changed |= self.listed && !names.is_empty();
            self.names = names;
        }
        self.catalog = Some(found.catalog);
        let mut stand_ins = Vec::new();
        for family in found.families {
            if !self.join(&family, known) {
                continue;
            }
            changed = true;
            if family.stands_in && !self.outdated {
                stand_ins.push(family.name);
            }
        }
        for lacking in &self.next.chars {
            self.chars.insert(lacking.c);
        }
        for name in &self.next.families {
            self.families.insert(name.to_lowercase());
        }
        if !self.next.is_empty() {
            self.start(known);
        }
        changed.then_some(stand_ins)
    }

    /// Adds the files of `family` to `known`, unless the program has a family
    /// of its own with a name in them.
    fn join(&mut self, family: &Family, known: &mut parley::FontContext) -> bool {
        let names = || family.others.iter().chain([&family.name]);
        for name in names() {
            if !self.brought(name) && known.collection.family_id(name).is_some() {
                return false;
            }
        }
        let new = family
            .files
            .iter()
            .filter(|file| !self.files.contains(*file));
        known.collection.load_fonts_from_paths(new);
        self.files.extend(family.files.iter().cloned());
        self.joined.extend(names().map(|name| name.to_lowercase()));
        known.collection.family_id(&family.name).is_some()
    }

    /// Takes the faces out of `known` that the machine has for the families of
    /// the font file `data`, which the app brings itself.
    pub(crate) fn give_way(&mut self, data: &fontique::Blob<u8>, known: &mut fontique::Collection) {
        if self.joined.is_empty() {
            return;
        }
        let mut brought = empty_fonts().collection;
        brought.register_fonts(data.clone(), None);
        for name in brought.family_names() {
            if !self.joined.remove(&name.to_lowercase()) {
                continue;
            }
            let Some(family) = known.family_by_name(name) else {
                continue;
            };
            for face in family.fonts() {
                known.unregister_font(family.id(), face.width(), face.style(), face.weight());
            }
        }
    }

    /// Whether the last search chose its fonts for another language than the app
    /// shows now, so that they are to be chosen again.
    pub(crate) fn is_outdated(&self) -> bool {
        self.outdated
    }

    /// Whether the fonts that were chosen depend on the language.
    pub(crate) fn chose_by_language(&self) -> bool {
        self.han
    }

    fn order(&self) -> [Han; 5] {
        LISTENERS.with(|listeners| {
            han_order([
                listeners.language.borrow().as_deref(),
                self.locale.as_deref(),
            ])
        })
    }
}

impl Wanted {
    fn is_empty(&self) -> bool {
        self.chars.is_empty() && self.families.is_empty()
    }
}

/// Takes what a search looks for next, or closes the queue when it is empty.
fn take_wanted(queue: &Mutex<Option<Wanted>>) -> Option<Wanted> {
    let mut queue = queue.lock().ok()?;
    if queue.as_ref()?.is_empty() {
        *queue = None;
        return None;
    }
    queue.as_mut().map(std::mem::take)
}

/// The apps of a thread that show text, and the language that they show.
struct Listeners {
    shared: Arc<Mutex<Vec<UiSender<()>>>>,
    language: RefCell<Option<String>>,
}

thread_local! {
    static LISTENERS: Listeners = Listeners {
        shared: Arc::default(),
        language: RefCell::default(),
    };
}

/// Tells the apps of a thread when it is dropped, also by a panic.
struct Wake(Arc<Mutex<Vec<UiSender<()>>>>);

impl Drop for Wake {
    fn drop(&mut self) {
        if let Ok(mut listeners) = self.0.lock() {
            listeners.retain(|listener| listener.send(()).is_ok());
        }
    }
}

/// Marks the root owner of an app that is told about fonts.
#[derive(Clone)]
struct Listening {
    _language: Rc<RenderEffect>,
}

/// Lets the running app follow the fonts that a search finds. Without any app,
/// takes them right away when they are there.
pub(crate) fn listen() {
    let Some(root) = Owner::app_root() else {
        let alone = LISTENERS.with(|listeners| {
            let listeners = listeners.shared.lock();
            listeners.is_ok_and(|listeners| listeners.is_empty())
        });
        if alone {
            TextSystem::take_found();
        }
        return;
    };
    if root.local_context::<Listening>().is_some() {
        return;
    }
    root.with(|| {
        let listener = channel(|()| TextSystem::take_found());
        LISTENERS.with(|listeners| {
            if let Ok(mut listeners) = listeners.shared.lock() {
                listeners.push(listener);
            }
        });
        provide_context(Listening {
            _language: Rc::new(RenderEffect::new(|| {
                let language = smudge_core::window::language();
                let changed = LISTENERS
                    .with(|listeners| listeners.language.replace(language.clone()) != language);
                if changed {
                    TextSystem::follow_language();
                }
            })),
        });
    });
}

/// The fonts in the folders of the machine.
struct Catalog {
    fonts: parley::FontContext,
    order: [Han; 5],
    /// The families that the program brings, in lowercase.
    own: HashSet<String>,
    /// The families that were picked for characters.
    chosen: Vec<String>,
    /// Whether the family for Chinese characters was picked.
    han: bool,
}

impl Catalog {
    fn read(folders: &[PathBuf]) -> Catalog {
        let mut fonts = empty_fonts();
        fonts.collection.load_fonts_from_paths(font_files(folders));
        Catalog {
            fonts,
            order: han_order([None; 2]),
            own: HashSet::new(),
            chosen: Vec::new(),
            han: false,
        }
    }

    /// Follows the language and the fonts of the program.
    fn prepare(&mut self, order: [Han; 5], own: HashSet<String>) {
        if self.order != order {
            self.order = order;
            self.chosen.clear();
            self.han = false;
        }
        self.own = own;
    }

    fn names(&self) -> Vec<String> {
        let mut fonts = self.fonts.collection.clone();
        fonts.family_names().map(str::to_owned).collect()
    }

    fn find(&mut self, wanted: Wanted, found: &mut Vec<Family>) {
        for name in wanted.families {
            found.extend(self.family(&name, false));
        }
        for lacking in wanted.chars {
            if is_cjk(lacking.c) && !self.han {
                self.han = true;
                found.extend(self.choose(Lacking {
                    c: '\u{4e00}',
                    emoji: false,
                }));
            }
            let fonts = &mut self.fonts;
            if !self.chosen.iter().any(|name| maps(name, lacking.c, fonts)) {
                found.extend(self.choose(lacking));
            }
        }
    }

    /// Picks the family that draws a character.
    fn choose(&mut self, lacking: Lacking) -> Option<Family> {
        let mut names = Vec::new();
        for name in self.names() {
            if maps(&name, lacking.c, &mut self.fonts) {
                let emoji = lacking.emoji && !name.contains("Emoji");
                let han = if is_cjk(lacking.c) {
                    self.rank(&name)
                } else {
                    0
                };
                let kind = (!name.contains("Symbol"), !name.contains("Sans"));
                names.push(((emoji, han, kind), name));
            }
        }
        sort_small(&mut names, |a, b| a < b);
        let family = names
            .into_iter()
            .find_map(|(_, name)| self.family(&name, true))?;
        self.chosen.push(family.name.clone());
        Some(family)
    }

    /// Describes the family `name`, unless its files have a family that the
    /// program brings.
    fn family(&mut self, name: &str, stands_in: bool) -> Option<Family> {
        let family = self.fonts.collection.family_by_name(name)?;
        let files: Vec<PathBuf> = family.fonts().iter().filter_map(file_of).collect();
        let mut others = Vec::new();
        for other in self.names() {
            let Some(family) = self.fonts.collection.family_by_name(&other) else {
                continue;
            };
            let mut paths = family.fonts().iter().filter_map(file_of);
            if paths.any(|file| files.contains(&file)) {
                others.push(other);
            }
        }
        let owned = others
            .iter()
            .any(|name| self.own.contains(&name.to_lowercase()));
        (!owned).then(|| Family {
            name: family.name().to_owned(),
            stands_in,
            files,
            others,
        })
    }

    /// Returns the place of the family `name` among those for Chinese
    /// characters.
    fn rank(&mut self, name: &str) -> usize {
        let family = self.fonts.collection.family_by_name(name);
        let face = family.as_ref().and_then(|family| family.default_font());
        let language = face.and_then(|face| {
            let data = face.load(Some(&mut self.fonts.source_cache))?;
            let face = skrifa::FontRef::from_index(data.as_ref(), face.index()).ok()?;
            han_of_font(name, &face)
        });
        let place = |language| self.order.iter().position(|other| *other == language);
        language.and_then(place).unwrap_or(self.order.len())
    }
}

/// Fonts without any face.
fn empty_fonts() -> parley::FontContext {
    parley::FontContext {
        collection: fontique::Collection::new(fontique::CollectionOptions {
            shared: false,
            system_fonts: false,
        }),
        source_cache: fontique::SourceCache::default(),
    }
}

fn file_of(font: &fontique::FontInfo) -> Option<PathBuf> {
    match font.source().kind() {
        fontique::SourceKind::Path(path) => Some(path.to_path_buf()),
        fontique::SourceKind::Memory(_) => None,
    }
}

/// Returns the folders that hold fonts on Linux, given a way to read the
/// environment.
fn font_folders(read: impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let home = read("HOME").map(PathBuf::from);
    let own = read("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.or_else(|| Some(home.as_ref()?.join(".local/share")));
    let shared = read("XDG_DATA_DIRS").unwrap_or_default();
    let mut folders: Vec<PathBuf> = own
        .into_iter()
        .chain(std::env::split_paths(&shared))
        .collect();
    folders.extend(["/usr/local/share", "/usr/share"].map(PathBuf::from));
    for folder in &mut folders {
        folder.push("fonts");
    }
    folders.extend(home.map(|home| home.join(".fonts")));
    folders.retain(|folder| folder.is_absolute());
    folders
}

/// Returns the font files in `folders` and the folders in them, each once.
///
/// A folder that a link leads back to is read once, and a file that is no
/// regular one is left out, because opening a pipe would wait for its writer.
fn font_files(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut left: Vec<PathBuf> = folders.iter().rev().cloned().collect();
    while let Some(folder) = left.pop() {
        let Ok(place) = folder.canonicalize() else {
            continue;
        };
        if !seen.insert(place) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match std::fs::metadata(&path) {
                Ok(data) if data.is_dir() => left.push(path),
                Ok(data) if data.is_file() && is_font_file(&path) => files.push(path),
                _ => {}
            }
        }
    }
    files.sort_unstable();
    files.dedup();
    files
}

fn is_font_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["ttf", "otf", "ttc", "otc"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Whether a font can be expected to have a glyph for `c`, which is not so for
/// a character that only controls others or stands for an object.
fn draws(c: char) -> bool {
    let hidden = matches!(c,
        '\u{ad}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | '\u{fff9}'..='\u{fffc}'
        | '\u{e0000}'..='\u{e0fff}');
    !hidden && !c.is_control()
}

/// Whether `c` belongs to the scripts of China, Japan and Korea, whose fonts
/// draw the same characters in the shapes of their own language.
fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}'
        | '\u{2e80}'..='\u{9fff}'
        | '\u{a960}'..='\u{a97f}'
        | '\u{ac00}'..='\u{d7ff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}')
}

/// The languages whose fonts shape Chinese characters in their own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Han {
    Simplified,
    Japanese,
    Traditional,
    HongKong,
    Korean,
}

/// Returns the languages of the fonts for Chinese characters in the order in
/// which they are tried. The first of `languages` that writes such characters
/// goes first. Each is a BCP 47 tag or the name of a locale.
fn han_order(languages: [Option<&str>; 2]) -> [Han; 5] {
    use Han::{HongKong, Japanese, Korean, Simplified, Traditional};
    let first = languages.into_iter().flatten().find_map(han_of_tag);
    match first {
        None | Some(Simplified) => [Simplified, Japanese, Traditional, HongKong, Korean],
        Some(Japanese) => [Japanese, Simplified, Traditional, HongKong, Korean],
        Some(Traditional) => [Traditional, HongKong, Simplified, Japanese, Korean],
        Some(HongKong) => [HongKong, Traditional, Simplified, Japanese, Korean],
        Some(Korean) => [Korean, Simplified, Japanese, Traditional, HongKong],
    }
}

/// Reads the language of a tag such as `zh-Hant-HK` or a locale such as
/// `zh_TW.UTF-8`.
fn han_of_tag(tag: &str) -> Option<Han> {
    let tag = tag.split(['.', '@']).next()?.to_ascii_lowercase();
    let mut parts = tag.split(['-', '_']);
    match parts.next()? {
        "ja" => Some(Han::Japanese),
        "ko" => Some(Han::Korean),
        "yue" => Some(Han::HongKong),
        "zh" => {
            let mut han = Han::Simplified;
            for part in parts {
                match part {
                    "hk" | "mo" => return Some(Han::HongKong),
                    "tw" | "hant" => han = Han::Traditional,
                    _ => {}
                }
            }
            Some(han)
        }
        _ => None,
    }
}

/// Returns the language that a font is made for: the one its name ends with,
/// the only one besides others that its name is translated to, or the only one
/// whose old character set it covers.
fn han_of_font(name: &str, face: &skrifa::FontRef<'_>) -> Option<Han> {
    let word = name.rsplit(' ').next().unwrap_or_default();
    match word {
        "JP" => return Some(Han::Japanese),
        "KR" => return Some(Han::Korean),
        "SC" | "CN" => return Some(Han::Simplified),
        "TC" | "TW" => return Some(Han::Traditional),
        "HK" => return Some(Han::HongKong),
        _ => {}
    }
    let names = face.localized_strings(StringId::FAMILY_NAME);
    let mut named = names.filter_map(|name| han_of_tag(name.language()?));
    if let Some(first) = named.next() {
        return named.all(|other| other == first).then_some(first);
    }
    let sets = face.os2().ok()?.ul_code_page_range_1()?;
    let covered = [
        (17, Han::Japanese),
        (18, Han::Simplified),
        (19, Han::Korean),
        (20, Han::Traditional),
        (21, Han::Korean),
    ];
    let mut covered = covered.into_iter().filter(|(bit, _)| sets >> bit & 1 == 1);
    let (_, first) = covered.next()?;
    covered.all(|(_, other)| other == first).then_some(first)
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
