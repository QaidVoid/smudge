//! What the keys of a keyboard mean under the layout of the window system.
//!
//! A layout is the whole text of an XKB keymap. Another file that it names is not
//! read. A key means what an ordinary window reports for it.

#[cfg(feature = "wayland")]
use std::fmt;
#[cfg(feature = "wayland")]
use std::fs::File;
use std::ops::RangeInclusive;
#[cfg(feature = "wayland")]
use std::os::fd::OwnedFd;
#[cfg(feature = "wayland")]
use std::os::unix::fs::FileExt;
use std::path::Path;

use kbvm::lookup::LookupTable;
use kbvm::xkb::compose::{ComposeTable, FeedResult, State};
#[cfg(feature = "wayland")]
use kbvm::xkb::diagnostic::Diagnostic;
use kbvm::xkb::{Context, ContextBuilder};
use kbvm::{Components, GroupIndex, Keycode, Keysym, ModifierMask, syms};
use smudge_core::diagnostics::warn;
use smudge_core::input::{Key, Modifiers};

use crate::keysym;

#[cfg(feature = "wayland")]
/// How many bytes a keymap may have. Four layouts at once, which are the most
/// that XKB knows, have far fewer.
const LONGEST: u32 = 1 << 20;

#[cfg(feature = "wayland")]
/// How many steps the reader takes at most for a keymap. Four layouts at once
/// take far fewer.
const STEPS: u64 = 100_000;

#[cfg(feature = "wayland")]
/// Why a keymap gives no keys.
#[derive(Debug)]
pub(crate) enum BrokenKeymap {
    /// It is in a format of another kind.
    Format,
    /// It says that it has this many bytes, which is none or too many.
    Size(u32),
    /// It has fewer bytes than it says, or they cannot be read.
    Read(std::io::Error),
    /// Its text does not end where it says.
    Endless,
    /// Its text is no keymap.
    Text(Box<Diagnostic>),
}

#[cfg(feature = "wayland")]
impl fmt::Display for BrokenKeymap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BrokenKeymap::Format => f.write_str("it is no keymap of XKB"),
            BrokenKeymap::Size(size) => write!(f, "it has {size} bytes"),
            BrokenKeymap::Read(error) => write!(f, "it cannot be read: {error}"),
            BrokenKeymap::Endless => f.write_str("its text has no end"),
            BrokenKeymap::Text(error) => write!(f, "{error}"),
        }
    }
}

/// The meaning of every key of a keyboard.
pub(crate) struct Keymap(LookupTable);

impl Keymap {
    #[cfg(feature = "wayland")]
    /// Reads the keymap of `size` bytes from the start of `file`.
    ///
    /// The file belongs to somebody else, who can cut it short at any time, so
    /// it is read and never mapped.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the keymap.
    pub(crate) fn read(file: OwnedFd, size: u32) -> Result<Keymap, BrokenKeymap> {
        if !(1..=LONGEST).contains(&size) {
            return Err(BrokenKeymap::Size(size));
        }
        let mut text = vec![0; size as usize];
        let file = File::from(file);
        file.read_exact_at(&mut text, 0)
            .map_err(BrokenKeymap::Read)?;
        match text.split_last() {
            Some((0, text)) => Keymap::parse(text),
            _ => Err(BrokenKeymap::Endless),
        }
    }

    #[cfg(feature = "wayland")]
    /// Returns the keymap that `text` describes.
    ///
    /// # Errors
    ///
    /// Returns where `text` is wrong.
    pub(crate) fn parse(text: &[u8]) -> Result<Keymap, BrokenKeymap> {
        let mut context = context();
        context.enable_environment(false);
        context.max_includes(0);
        context.max_runtime(STEPS);
        let context = context.build();
        let mut ignored = Vec::new();
        let keymap = context.keymap_from_bytes(&mut ignored, None, text);
        let keymap = keymap.map_err(|error| BrokenKeymap::Text(Box::new(error)))?;
        Ok(Keymap(keymap.to_builder().build_lookup_table()))
    }

    /// Takes a keymap that is read already.
    #[cfg(any(feature = "x11", feature = "kms"))]
    pub(crate) fn of(keymap: &kbvm::xkb::Keymap) -> Keymap {
        Keymap(keymap.to_builder().build_lookup_table())
    }

    /// Returns what the key that Linux numbers `code` means while `held` is in
    /// force, or nothing if it means nothing or several things at once.
    pub(crate) fn keysym(&self, code: u32, held: &Held) -> Keysym {
        let Held(held) = held;
        let found = self
            .0
            .lookup(held.group, held.mods, Keycode::from_evdev(code));
        let found = found.with_ctrl_transform(false).with_ctrl_fallback(false);
        let mut keysyms = found.into_iter();
        match (keysyms.next(), keysyms.next()) {
            (Some(one), None) => one.keysym(),
            _ => Keysym::default(),
        }
    }

    #[cfg(any(feature = "wayland", feature = "kms"))]
    /// Returns whether the key that Linux numbers `code` repeats while it is
    /// held. A key that the keymap does not name never does.
    pub(crate) fn repeats(&self, code: u32) -> bool {
        let code = Keycode::from_evdev(code);
        let named = self.0.effective_group(GroupIndex(0), code).is_some();
        named && self.0.repeats(code)
    }
}

/// The modifiers and the layout of the keymap that are in force.
#[derive(Clone, Copy, Default)]
pub(crate) struct Held(Components);

impl Held {
    /// Takes the bits of the modifiers that are pressed, latched and locked, and
    /// the number of the layout, as a compositor tells them.
    pub(crate) fn new(pressed: u32, latched: u32, locked: u32, layout: u32) -> Held {
        let mut held = Components::default();
        held.mods_pressed = ModifierMask(pressed);
        held.mods_latched = ModifierMask(latched);
        held.mods_locked = ModifierMask(locked);
        held.group_locked = GroupIndex(layout);
        held.update_effective();
        Held(held)
    }

    /// Returns the modifiers that an app knows.
    pub(crate) fn modifiers(&self) -> Modifiers {
        let has = |modifier| self.0.mods.contains(modifier);
        Modifiers {
            shift: has(ModifierMask::SHIFT),
            control: has(ModifierMask::CONTROL),
            alt: has(ModifierMask::ALT),
            meta: has(ModifierMask::SUPER),
        }
    }
}

/// The keys that make one character together, such as a dead key and a letter. The
/// file that lists them is read for the first key that can be one of them.
#[derive(Default)]
pub(crate) enum Compose {
    /// No such key was pressed yet.
    #[default]
    Unread,
    /// No file can be read.
    Missing,
    /// What the file says, and the keys that wait for another one.
    Read(ComposeTable, State),
}

impl Compose {
    /// Takes the press of a key that means `keysym`, and returns what it makes with
    /// those before it, or nothing where it stands alone.
    fn feed(&mut self, keysym: Keysym) -> Option<FeedResult<'_>> {
        if matches!(self, Compose::Unread) && begins(keysym) {
            *self = Compose::from_environment();
        }
        match self {
            Compose::Read(table, state) => table.feed(state, keysym),
            Compose::Unread | Compose::Missing => None,
        }
    }

    /// Finds the file that the person chose, or the one of their language.
    fn from_environment() -> Compose {
        let context = context().build();
        let mut ignored = Vec::new();
        let Some(table) = context.compose_table_builder().build(&mut ignored) else {
            warn("dead keys type nothing, because no compose file could be read");
            return Compose::Missing;
        };
        let state = table.create_state();
        Compose::Read(table, state)
    }

    /// Forgets the keys that wait for another one.
    pub(crate) fn reset(&mut self) {
        if let Compose::Read(table, state) = self {
            *state = table.create_state();
        }
    }
}

/// Returns whether a key that means `keysym` can be the first of several that make
/// one character. In a file of the person's own that is any key.
fn begins(keysym: Keysym) -> bool {
    !keysym.is_modifier() && (begins_in_a_language(keysym) || has_own_file())
}

/// Returns whether the file of some language begins with `keysym`. Those are the
/// compose key, the dead keys and the letters of several signs, whose numbers are
/// beside each other, the backslash, and characters after the Latin ones.
fn begins_in_a_language(keysym: Keysym) -> bool {
    const DEAD: RangeInclusive<u32> = 0xfe50..=0xfea5;
    keysym == syms::Multi_key
        || DEAD.contains(&keysym.0)
        || keysym.char().is_some_and(|one| one == '\\' || one > 'ÿ')
}

/// Returns whether the person may have a file of their own.
fn has_own_file() -> bool {
    let at = |variable, file| {
        let folder = std::env::var_os(variable);
        folder.is_some_and(|folder| Path::new(&folder).join(file).exists())
    };
    let named = std::env::var_os("XCOMPOSEFILE");
    named.is_some_and(|file| Path::new(&file).exists())
        || at("XDG_CONFIG_HOME", "XCompose")
        || at("HOME", ".config/XCompose")
        || at("HOME", ".XCompose")
}

/// Returns what builds a reader that looks into no folder for the parts of a
/// keymap.
fn context() -> ContextBuilder {
    let mut context = Context::builder();
    context.enable_default_includes(false);
    context
}

/// Returns the key and the text of a press that means `keysym`, which goes
/// through `compose` first.
pub(crate) fn press(keysym: Keysym, compose: &mut Compose) -> (Key, Option<String>) {
    let text = match compose.feed(keysym) {
        None => return plain(keysym),
        Some(FeedResult::Pending | FeedResult::Aborted) => None,
        Some(FeedResult::Composed {
            string: Some(text), ..
        }) => Some(text.to_owned()),
        Some(FeedResult::Composed { keysym, .. }) => {
            keysym.and_then(Keysym::char).map(String::from)
        }
    };
    let key = match plain(keysym).0 {
        Key::Character(_) | Key::Other => text.clone().map_or(Key::Other, Key::Character),
        named => named,
    };
    (key, text)
}

/// Returns the key and the text of `keysym` alone, as a release and a repeat
/// have them.
pub(crate) fn plain(keysym: Keysym) -> (Key, Option<String>) {
    let text = keysym.char().map(String::from);
    let key = keysym::key(keysym.0, text.as_deref());
    (key.unwrap_or(Key::Other), text)
}

#[cfg(all(test, feature = "wayland"))]
#[path = "keymap_tests.rs"]
mod tests;
