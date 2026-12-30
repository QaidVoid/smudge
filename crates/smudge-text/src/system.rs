//! Per-thread ownership of parley's font and layout contexts.
//!
//! parley's contexts are not `Send`, so each thread owns one system in a
//! thread-local. Widgets reach it through [`TextSystem::with`], which creates
//! a system on first use and reuses it afterwards.
//!
//! A system created by [`TextSystem::bundled_only`] sees the embedded fonts
//! and nothing else, which is what tests and wasm build on. A system created
//! by [`TextSystem::with_system_fonts`] sees the fonts installed on the host
//! as well. A generic family such as sans serif then resolves to the host's
//! choices first and to the bundled face last, while the default text style
//! names the bundled family directly, so it never depends on the host.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashSet,
    thread::JoinHandle,
};

use crate::counts::FrameCounts;
use crate::machine::{MachineFonts, SEARCHES};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};

/// The font and layout contexts a thread lays text out with.
///
/// One system per thread keeps parley's non-`Send` contexts out of shared
/// state. The system is inert state: creating, replacing or dropping one
/// touches nothing but this thread. It cannot move to another thread, which
/// makes a system of its own.
pub struct TextSystem {
    /// The registered fonts and the queries against them.
    pub(crate) fonts: parley::FontContext,
    /// The search for the fonts of the system, while `fonts` holds only its
    /// default font.
    scan: Option<JoinHandle<parley::FontContext>>,
    /// Scratch space reused across layouts.
    pub(crate) layouts: parley::LayoutContext<()>,
    /// Scratch space reused across rich layouts, whose brush is the index of
    /// the span a run belongs to.
    pub(crate) rich_layouts: parley::LayoutContext<u32>,
    /// The host families found for characters font matching left without a
    /// glyph.
    pub(crate) fallback: crate::fallback::CharFallback,
    /// The fonts of the machine, in a program that looks for them itself.
    pub(crate) machine: Option<Box<MachineFonts>>,
    /// The layouts that labels with the same text share.
    pub(crate) shared: crate::shared::SharedLayouts,
    /// True once this system is known to have a font.
    has_fonts: bool,
    /// A system without a font only reports it on the first non-empty shape.
    warned_empty: bool,
    /// Named families already reported absent.
    warned_families: HashSet<String>,
}

impl TextSystem {
    /// Creates a system that sees only the bundled fonts.
    ///
    /// Without the `bundled-fonts` feature the system starts empty, and text
    /// draws nothing until the app registers a font with
    /// [`TextSystem::register_font`].
    pub fn bundled_only() -> TextSystem {
        let mut system = TextSystem::empty();
        system.register_bundled_fonts();
        system
    }

    /// Creates a system that sees no fonts at all.
    pub(crate) fn empty() -> TextSystem {
        let collection = fontique::Collection::new(fontique::CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let source_cache =
            fontique::SourceCache::new(fontique::SourceCacheOptions { shared: false });

        TextSystem::of(parley::FontContext {
            collection,
            source_cache,
        })
    }

    /// Creates a system that sees `fonts`.
    fn of(fonts: parley::FontContext) -> TextSystem {
        TextSystem {
            fonts,
            scan: None,
            layouts: parley::LayoutContext::new(),
            rich_layouts: parley::LayoutContext::new(),
            fallback: crate::fallback::CharFallback::default(),
            machine: None,
            shared: crate::shared::SharedLayouts::default(),
            has_fonts: false,
            warned_empty: false,
            warned_families: HashSet::new(),
        }
    }

    /// Creates a system that sees the system fonts, with the bundled ones as a
    /// fallback when the `bundled-fonts` feature is on.
    ///
    /// System fonts are discovered only when the `system-fonts` feature is
    /// enabled, and only on Linux, FreeBSD, Windows, Android and Apple
    /// platforms. Without it, this behaves like [`TextSystem::bundled_only`].
    /// Without `bundled-fonts`, text depends entirely on the faces the host
    /// has and the fonts the app registers.
    ///
    /// A static program on Linux cannot load fontconfig, so it reads the usual
    /// folders itself, on a thread of its own, once a character or a family is
    /// needed that no known font has. The text is laid out again when the
    /// thread found one.
    ///
    /// Android has hundreds of font files, and reading them all takes a good
    /// part of the start of a small app. Without `bundled-fonts`, the system
    /// therefore starts there with the default font alone and reads the
    /// others on a thread of its own. The first text that needs one of them
    /// waits until they are read, so every text draws in the same font as
    /// without the thread.
    pub fn with_system_fonts() -> TextSystem {
        #[cfg(all(
            target_os = "android",
            feature = "system-fonts",
            not(feature = "bundled-fonts")
        ))]
        {
            let root = std::env::var_os("ANDROID_ROOT").unwrap_or_else(|| "/system".into());
            let fonts = std::path::Path::new(&root).join("fonts");
            if let Some(system) =
                TextSystem::while_scanning(&fonts, "Roboto", &["Roboto Flex", "Roboto"], || {
                    TextSystem::with_all_system_fonts().fonts
                })
            {
                return system;
            }
        }
        TextSystem::with_all_system_fonts()
    }

    /// Creates a system that starts with the fonts in the folder `fonts` whose
    /// file names start with `files`, and runs `all` on a thread for the rest.
    /// Sans serif text uses those of `families` that are there, in this order.
    ///
    /// Answers `None` when none of them is there or the folder has the font
    /// that text in the default style names first, and when no thread starts.
    #[cfg(any(
        all(test, feature = "bundled-fonts"),
        all(
            target_os = "android",
            feature = "system-fonts",
            not(feature = "bundled-fonts")
        )
    ))]
    fn while_scanning(
        fonts: &std::path::Path,
        files: &str,
        families: &[&str],
        all: fn() -> parley::FontContext,
    ) -> Option<TextSystem> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(fonts).ok()?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(files) {
                paths.push(entry.path());
            } else if name.starts_with("NotoSans-") || name.starts_with("NotoSans[") {
                return None;
            }
        }
        let mut system = TextSystem::empty();
        let collection = &mut system.fonts.collection;
        collection.load_fonts_from_paths(&paths);
        let found: Vec<_> = families
            .iter()
            .filter_map(|name| collection.family_id(name))
            .collect();
        if found.is_empty() {
            return None;
        }
        collection.set_generic_families(fontique::GenericFamily::SansSerif, found.into_iter());
        let scan = std::thread::Builder::new().name(String::from("fonts"));
        system.scan = Some(scan.spawn(all).ok()?);
        Some(system)
    }

    /// Waits for the fonts of the system, if they are still being read.
    pub(crate) fn finish_scan(&mut self) {
        if let Some(scan) = self.scan.take() {
            self.fonts = scan
                .join()
                .unwrap_or_else(|_| TextSystem::with_all_system_fonts().fonts);
        }
    }

    /// Whether every face of the default font has a glyph for each character
    /// of `text`, so that no other font can draw a part of it. A text of
    /// ASCII alone is never looked up in the other fonts anyway.
    fn default_font_covers(&mut self, text: &str) -> bool {
        if text.is_ascii() {
            return true;
        }
        let collection = &mut self.fonts.collection;
        let sans = collection
            .generic_families(fontique::GenericFamily::SansSerif)
            .next();
        let Some(family) = sans.and_then(|id| collection.family(id)) else {
            return false;
        };
        let drawn = || text.chars().filter(|c| *c != '\n');
        family.fonts().iter().all(|font| {
            let blob = font.load(Some(&mut self.fonts.source_cache));
            blob.is_some_and(|blob| {
                crate::fallback::face_maps(blob.as_ref(), font.index(), drawn())
            })
        })
    }

    /// Creates a system once every font of the host is read.
    fn with_all_system_fonts() -> TextSystem {
        if !crate::SYSTEM_FONTS {
            let mut system = TextSystem::bundled_only();
            if SEARCHES && cfg!(not(test)) {
                system.machine = Some(Box::new(MachineFonts::of_the_system()));
            }
            return system;
        }
        let mut system = TextSystem::of(parley::FontContext::default());
        system.register_bundled_fonts();
        #[cfg(all(target_os = "android", feature = "system-fonts"))]
        {
            let _ = system.prefer_family(crate::GenericFamily::Monospace, ANDROID_MONOSPACE);
            if let Ok(font) = std::env::var("SMUDGE_EMOJI_FONT")
                && let Some((face, path)) = font.split_once(' ')
                && let Ok(face) = face.parse()
            {
                system.prefer_emoji_font(path.as_ref(), face);
            }
        }
        system
    }

    /// Draws emoji with a face of the font file at `path` before any other. A
    /// file that cannot be read or has no such face changes nothing.
    ///
    /// Android updates its emoji font on its own, into a directory that apps
    /// cannot list. `SmudgeActivity.java` puts the number of the face and the
    /// path into the environment variable `SMUDGE_EMOJI_FONT`, with a space
    /// between them.
    #[cfg(any(
        all(test, feature = "bundled-fonts"),
        all(target_os = "android", feature = "system-fonts")
    ))]
    fn prefer_emoji_font(&mut self, path: &std::path::Path, face: u32) {
        let collection = &mut self.fonts.collection;
        let known: HashSet<_> = collection.family_ids().collect();
        collection.load_fonts_from_paths([path]);
        let mut added: Vec<_> = collection.family_ids().collect();
        added.retain(|id| !known.contains(id));
        let updated = added.into_iter().find(|id| {
            let family = collection.family(*id);
            family.is_some_and(|family| family.fonts().iter().any(|font| font.index() == face))
        });
        if let Some(family) = updated {
            collection
                .set_generic_families(fontique::GenericFamily::Emoji, std::iter::once(family));
        }
    }

    /// Reports a missing font source or explicit named family before shaping.
    pub(crate) fn check_fonts(&mut self, text: &str, family: &parley::FontFamily<'_>) {
        if text.is_empty() {
            return;
        }
        if self.scan.is_some()
            && !(crate::style::is_default_family(family) && self.default_font_covers(text))
        {
            self.finish_scan();
        }
        if !self.has_fonts && !self.warned_empty {
            self.has_fonts = self.fonts.collection.family_names().next().is_some();
            if !self.has_fonts {
                self.warned_empty = true;
                smudge_core::diagnostics::warn(
                    "no fonts are registered. Call TextSystem::register_font before laying out text; see Fonts in the Text and input guide.",
                );
            }
        }
        if !self.has_fonts || crate::style::is_default_family(family) {
            return;
        }
        match family {
            parley::FontFamily::Single(name) => self.check_named_font(name),
            parley::FontFamily::List(names) => {
                for name in names.iter() {
                    self.check_named_font(name);
                }
            }
            parley::FontFamily::Source(source) => {
                for name in parley::FontFamilyName::parse_css_list(source).flatten() {
                    self.check_named_font(&name);
                }
            }
        }
    }

    /// A generic family can legitimately pick a fallback. Only report
    /// an explicit family name that is unknown to this text system.
    fn check_named_font(&mut self, name: &parley::FontFamilyName<'_>) {
        let parley::FontFamilyName::Named(name) = name else {
            return;
        };
        let known = self.fonts.collection.family_by_name(name).is_some();
        if SEARCHES
            && let Some(machine) = &mut self.machine
            && (!known || machine.has_a_part_of(name))
            && machine.want_family(name, &mut self.fonts)
        {
            return;
        }
        if !known
            && self
                .warned_families
                .insert(name.chars().flat_map(char::to_lowercase).collect())
        {
            smudge_core::diagnostics::warn(&format!(
                "unknown font family {name:?}; using fallback"
            ));
        }
    }

    /// Installs this system for the current thread, replacing whatever the
    /// thread owned before.
    ///
    /// # Panics
    ///
    /// Panics if the thread's system is in use, because a system cannot be
    /// replaced while a layout borrows it.
    // Kept out of line, so an application crate never inlines the access to
    // the thread-local, for the reason `with_current` gives.
    #[inline(never)]
    pub fn install(self) {
        CURRENT.with(|slot| {
            let mut slot = slot.try_borrow_mut().expect(
                "the thread's text system cannot be replaced while it is in \
                 use",
            );
            *slot = Some(self);
        });
        CATALOG_INSTALL_REVISION.with(|revision| revision.update(|count| *count += 1));
    }

    /// Runs `f` with the current thread's system, creating one on first use:
    /// [`TextSystem::with_system_fonts`] on native targets and
    /// [`TextSystem::bundled_only`] on wasm.
    ///
    /// # Panics
    ///
    /// Panics if called from inside another `with` call on the same thread,
    /// for example from a [`crate::TextLayout`] constructor, because a system
    /// cannot be handed out twice at once.
    pub fn with<R>(f: impl FnOnce(&mut TextSystem) -> R) -> R {
        let mut f = Some(f);
        let mut result = None;
        with_current(&mut |system| {
            let f = f.take().expect("with_current calls its closure once");
            result = Some(f(system));
        });
        result.expect("with_current calls its closure once")
    }

    /// Runs `frame`, and returns its result with how much text work it did on
    /// this thread. A test asserts with it that a frame shapes only the text
    /// that changed.
    ///
    /// ```
    /// use smudge_text::{TextLayout, TextStyle, TextSystem};
    ///
    /// let style = TextStyle::default();
    /// let (_, counts) =
    ///     TextSystem::frame_counts(|| TextLayout::new("Valley", &style, None));
    /// assert_eq!((counts.shapes, counts.line_breaks), (1, 1));
    /// ```
    pub fn frame_counts<R>(frame: impl FnOnce() -> R) -> (R, FrameCounts) {
        crate::counts::during(frame)
    }

    /// Reads this thread's font revision for caches of shaped text.
    /// A reactive read tracks font registration and changes to preferred
    /// families, like [`crate::TextLayout::new`]. Replacing the installed
    /// system does not invalidate existing layouts.
    #[inline(never)]
    pub fn font_generation() -> u64 {
        let generation = Self::track_fonts();
        if SEARCHES {
            return generation.max(tracked(&FOUND_NOTIFIER));
        }
        generation
    }

    /// Tracks the changes that concern every text, which the discovery of a
    /// font for a text that lacks something is not.
    pub(crate) fn track_fonts() -> u64 {
        if SEARCHES {
            crate::machine::listen();
        }
        tracked(&FONT_NOTIFIER)
    }

    /// Tracks the discovery of fonts for text that lacks something.
    #[inline(never)]
    pub(crate) fn track_found() {
        tracked(&FOUND_NOTIFIER);
    }

    /// The last revision that concerned every text.
    pub(crate) fn generation_for_all() -> u64 {
        if SEARCHES {
            GENERATION_FOR_ALL.get()
        } else {
            FONT_GENERATION.get()
        }
    }

    /// Whether the fonts changed since the revision `since` in a way that
    /// concerns every text, and not only the text that lacked something.
    pub(crate) fn changed_for_all(since: u64) -> bool {
        !SEARCHES || GENERATION_FOR_ALL.get() > since
    }

    /// Takes the fonts that a search on the machine found and lays the text
    /// out again that lacked them. Does nothing while the search runs.
    pub(crate) fn take_found() {
        Self::with(|system| {
            let Some(machine) = &mut system.machine else {
                return;
            };
            let Some(stand_ins) = machine.take_found(&mut system.fonts) else {
                return;
            };
            system.fallback.add(stand_ins);
            system.has_fonts = false;
            if machine.is_outdated() {
                system.fallback = crate::fallback::CharFallback::default();
                bump_font_generation();
                return;
            }
            system.shared.forget_waiting();
            bump_found();
        });
    }

    /// Chooses the fonts of the machine again after the language of the app
    /// changed, when text showed that depends on it.
    pub(crate) fn follow_language() {
        Self::with(|system| {
            let machine = system.machine.as_ref();
            if machine.is_some_and(|machine| machine.chose_by_language()) {
                system.fallback = crate::fallback::CharFallback::default();
                bump_font_generation();
            }
        });
    }

    /// Whether the family `name` was reported as unknown.
    #[cfg(test)]
    pub(crate) fn has_reported(&self, name: &str) -> bool {
        self.warned_families.contains(&name.to_lowercase())
    }

    /// Returns whether the text laid out since the last call lacks something
    /// that a search on the machine looks for.
    pub(crate) fn take_waits(&mut self) -> bool {
        let machine = self.machine.as_mut();
        SEARCHES && machine.is_some_and(|machine| machine.take_waits())
    }

    /// Current font revision without subscribing an editor's caller or
    /// allocating a reactive owner for a standalone editor.
    #[inline(never)]
    pub(crate) fn font_generation_untracked() -> u64 {
        FONT_GENERATION.get()
    }

    /// The current thread's available font families, sorted by name.
    ///
    /// Includes bundled and application fonts, and system fonts when enabled.
    /// A reactive read updates after registration or system replacement. In a
    /// static program on Linux, the first call starts to read the folders of
    /// the system, and a reactive read updates once they are read.
    ///
    /// # Panics
    ///
    /// Panics if called inside [`TextSystem::with`] on the same thread.
    pub fn family_names() -> Vec<String> {
        let _ = Self::font_generation();
        let _ = CATALOG_INSTALL_REVISION.with(RwSignal::get);
        let mut names: Vec<String> = Self::with(|system| {
            system.finish_scan();
            let names = system.fonts.collection.family_names();
            let mut names: Vec<String> = names.map(str::to_owned).collect();
            if SEARCHES && let Some(machine) = &mut system.machine {
                names.extend_from_slice(machine.names(&mut system.fonts));
            }
            names
        });
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Registers the font faces in `data`, a font file or a font collection
    /// file, and answers the names of the families they belong to, in the
    /// order the file holds them.
    ///
    /// Text finds a registered face by its family name, through
    /// [`TextStyle::family`](crate::TextStyle::family) and
    /// [`FontFamily::named`](crate::FontFamily::named), and
    /// [`TextSystem::prefer_family`] makes it what a generic family such as
    /// sans serif resolves to first. This is how an app ships fonts of its
    /// own, embedded with `include_bytes!`, on native targets and on the web,
    /// where nothing else brings fonts besides the bundled faces.
    ///
    /// A face joins the family of its name that was registered before, a
    /// bundled one included, behind that family's faces: for each character,
    /// text uses the first face of the right weight, style and width that
    /// has a glyph for it, so a later file covers what earlier ones lack, as
    /// a font split into one file per script expects. A registered family
    /// takes the place of an installed family of the same name, so text that
    /// names it lays out the same on every machine. Register every face of
    /// it the app uses.
    ///
    /// When the build has no font source besides the app, through the
    /// `app-fonts` feature, the sans serif, system UI and monospace families
    /// resolve to nothing until a registration. The first family registered
    /// then becomes what each of them resolves to, so text in the default
    /// style and monospace text draw in it. A generic family that already
    /// resolves to a font, a bundled or an installed one, keeps it.
    ///
    /// Each thread has a system of its own, so register fonts on the thread
    /// that runs the window. Text already laid out is laid out again with
    /// the new fonts in the next frame, so registering after the window
    /// shows works too. The system keeps registered data for as long as the thread
    /// lives, so register a font once.
    ///
    /// ```
    /// use smudge_text::{FontError, GenericFamily, TextSystem};
    ///
    /// /// Registers the app's font, embedded with
    /// /// `include_bytes!("../assets/Brand.ttf")`, and makes it the first
    /// /// choice of sans serif text.
    /// fn use_brand_font(data: &'static [u8]) -> Result<(), FontError> {
    ///     TextSystem::with(|system| {
    ///         for family in system.register_font(data)? {
    ///             system.prefer_family(GenericFamily::SansSerif, &family)?;
    ///         }
    ///         Ok(())
    ///     })
    /// }
    ///
    /// assert_eq!(use_brand_font(&[]), Err(FontError::NoFace));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`FontError::NoFace`] when `data` holds no face the system can
    /// read.
    pub fn register_font(
        &mut self,
        data: impl AsRef<[u8]> + Send + Sync + 'static,
    ) -> Result<Vec<String>, FontError> {
        self.finish_scan();
        let blob = fontique::Blob::new(std::sync::Arc::new(data));
        let collection = &mut self.fonts.collection;
        if SEARCHES && let Some(machine) = &mut self.machine {
            machine.give_way(&blob, collection);
        }
        let mut registered = collection.register_fonts(blob, None);
        if registered.is_empty() {
            return Err(FontError::NoFace);
        }
        self.has_fonts = true;
        bump_font_generation();
        registered.sort_by_key(|(_, faces)| faces.iter().map(|face| face.index()).min());
        let first = registered[0].0;
        for generic in DEFAULT_GENERICS {
            if collection.generic_families(generic).next().is_none() {
                collection.set_generic_families(generic, std::iter::once(first));
            }
        }
        Ok(registered
            .into_iter()
            .filter_map(|(family, _)| collection.family_name(family).map(str::to_owned))
            .collect())
    }

    /// Makes the family named `family` the first choice of `generic`, so
    /// text whose style names the generic family uses it, and the families
    /// behind it cover the characters it lacks.
    ///
    /// The family is a registered one, an installed one when system fonts
    /// are on, or a bundled one. Naming a family that is already among the
    /// choices moves it to the front. Text already laid out is laid out
    /// again with the new choice in the next frame, unless the family was
    /// already the first choice, which changes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`FontError::UnknownFamily`] when no font the system knows
    /// belongs to `family`.
    pub fn prefer_family(
        &mut self,
        generic: crate::GenericFamily,
        family: &str,
    ) -> Result<(), FontError> {
        self.finish_scan();
        let collection = &mut self.fonts.collection;
        let id = collection
            .family_id(family)
            .ok_or(FontError::UnknownFamily)?;
        if collection.generic_families(generic).next() == Some(id) {
            return Ok(());
        }
        let mut families = vec![id];
        for other in collection.generic_families(generic) {
            if !families.contains(&other) {
                families.push(other);
            }
        }
        collection.set_generic_families(generic, families.into_iter());
        bump_font_generation();
        Ok(())
    }

    /// Registers the bundled faces and makes each one the last choice of its
    /// generic family, so that text without an explicit family still reaches
    /// them when the host offers nothing else.
    #[cfg(feature = "bundled-fonts")]
    fn register_bundled_fonts(&mut self) {
        use std::sync::Arc;

        let register = |system: &mut TextSystem, data: &'static [u8]| {
            let blob = fontique::Blob::new(Arc::new(data));
            system.fonts.collection.register_fonts(blob, None)
        };

        let [regular, mono, bold, italic, bold_italic] = crate::fonts::bundled_faces();
        let sans = register(self, regular);
        let mono = register(self, mono);

        let sans_family = sans
            .first()
            .map(|(family, _)| *family)
            .expect("a font file yields at least one family");
        for face in [bold, italic, bold_italic] {
            let family = register(self, face)
                .first()
                .map(|(family, _)| *family)
                .expect("a font file yields at least one family");
            debug_assert_eq!(
                sans_family, family,
                "the bundled sans faces share a family name"
            );
        }
        let mono_family = mono
            .first()
            .map(|(family, _)| *family)
            .expect("a font file yields at least one family");

        self.fall_back_to(fontique::GenericFamily::SansSerif, sans_family);
        self.fall_back_to(fontique::GenericFamily::SystemUi, sans_family);
        self.fall_back_to(fontique::GenericFamily::Monospace, mono_family);
    }

    /// Puts `family` at the end of the families `generic` resolves to, unless
    /// it is already among them.
    ///
    /// The collection lists registered families ahead of the system's own
    /// choices, so appending would put the bundled face first. Rebuilding the
    /// list keeps the system's order and makes the bundled face its fallback.
    #[cfg(feature = "bundled-fonts")]
    fn fall_back_to(&mut self, generic: fontique::GenericFamily, family: fontique::FamilyId) {
        let collection = &mut self.fonts.collection;
        // The collection answers the families set here followed by the
        // system's own, so the system's appear twice once a list is set.
        let mut families = Vec::new();
        for other in collection.generic_families(generic) {
            if other != family && !families.contains(&other) {
                families.push(other);
            }
        }
        families.push(family);
        collection.set_generic_families(generic, families.into_iter());
    }

    /// Keeps the generic families from resolving to anything when no fonts
    /// are bundled.
    #[cfg(not(feature = "bundled-fonts"))]
    fn register_bundled_fonts(&mut self) {}
}

/// The font with fixed widths on Android. The collection only knows it by the
/// name of its family there, which it has not read yet when it looks for it.
#[cfg(all(target_os = "android", feature = "system-fonts"))]
const ANDROID_MONOSPACE: &str = "Droid Sans Mono";

/// The generic families the bundled faces serve, and which the first font
/// an app registers serves when nothing else does.
const DEFAULT_GENERICS: [fontique::GenericFamily; 3] = [
    fontique::GenericFamily::SansSerif,
    fontique::GenericFamily::SystemUi,
    fontique::GenericFamily::Monospace,
];

thread_local! {
    /// The system this thread owns, if it has one already.
    static CURRENT: RefCell<Option<TextSystem>> = const { RefCell::new(None) };
    /// The count of font changes on this thread, even before any tracked read.
    static FONT_GENERATION: Cell<u64> = const { Cell::new(0) };
    /// The last of these changes that concerned every text.
    static GENERATION_FOR_ALL: Cell<u64> = const { Cell::new(0) };
    /// The first tracked read creates a signal that outlives any one widget.
    static FONT_NOTIFIER: OnceCell<RwSignal<u64>> = const { OnceCell::new() };
    /// The same for fonts that a search on the machine found.
    static FOUND_NOTIFIER: OnceCell<RwSignal<u64>> = const { OnceCell::new() };
    /// Replacing the catalog updates inspector bindings without invalidating
    /// every mounted text layout in every app on this thread.
    static CATALOG_INSTALL_REVISION: RwSignal<u64> = new_font_generation(0);
}

/// Creates the font generation signal under a root owner that is never
/// cleaned up, because a cleanup at thread exit would reach the reactive
/// runtime after it is gone.
fn new_font_generation(initial: u64) -> RwSignal<u64> {
    let owner = Owner::root();
    let signal = owner.with(|| RwSignal::new(initial));
    std::mem::forget(owner);
    signal
}

/// Reads the signal in `notifier`, which the first call creates.
fn tracked(notifier: &'static std::thread::LocalKey<OnceCell<RwSignal<u64>>>) -> u64 {
    notifier.with(|notifier| {
        notifier
            .get_or_init(|| new_font_generation(FONT_GENERATION.get()))
            .get()
    })
}

/// Counts a change of this thread's fonts and wakes the text that reads it.
#[inline(never)]
fn bump_font_generation() {
    bump(&FONT_NOTIFIER);
    GENERATION_FOR_ALL.set(FONT_GENERATION.get());
}

/// Counts the discovery of fonts and wakes the text that may lack them.
fn bump_found() {
    bump(&FOUND_NOTIFIER);
}

fn bump(notifier: &'static std::thread::LocalKey<OnceCell<RwSignal<u64>>>) {
    let next = FONT_GENERATION.get() + 1;
    FONT_GENERATION.set(next);
    notifier.with(|notifier| {
        if let Some(signal) = notifier.get() {
            signal.set(next);
        }
    });
}

/// Runs `f` once with the current thread's system, creating one on first
/// use.
///
/// [`TextSystem::with`] is generic, so it is compiled in every crate that
/// calls it. It reaches the thread-local through this function, which is
/// neither generic nor inlined, so code compiled in an application crate
/// never addresses the thread-local itself. A hot patch is built from the
/// application's crates, and a patch that addressed it would carry a fresh,
/// empty copy of the text system instead of the running one.
///
/// # Panics
///
/// Panics if the thread's system is already handed out.
#[inline(never)]
fn with_current(f: &mut dyn FnMut(&mut TextSystem)) {
    CURRENT.with(|slot| {
        let mut slot = slot.try_borrow_mut().expect(
            "TextSystem::with cannot run inside another with call on the \
             same thread",
        );
        f(slot.get_or_insert_with(default_for_platform));
    });
}

/// The system a thread creates when nothing was installed.
fn default_for_platform() -> TextSystem {
    #[cfg(target_arch = "wasm32")]
    {
        TextSystem::bundled_only()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        TextSystem::with_system_fonts()
    }
}

/// Why a font could not be registered or chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontError {
    /// The data holds no face the text system can read.
    NoFace,
    /// No font the text system knows belongs to the family.
    UnknownFamily,
}

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FontError::NoFace => f.write_str("the data holds no font face"),
            FontError::UnknownFamily => f.write_str("no font belongs to the family"),
        }
    }
}

impl std::error::Error for FontError {}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
