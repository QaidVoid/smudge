//! The layouts that labels with the same text share.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::rc::Rc;

use smudge_core::geometry::Size;
use smudge_core::style::WritingDirection;

use crate::layout::TextLayout;
use crate::style::TextStyle;
use crate::system::TextSystem;

/// How many bytes the shared layouts take at most, as [`cost`] counts them.
const MAX_BYTES: usize = 512 * 1024;

/// The longest text in bytes that is shared. The texts that repeat on a screen
/// are those of cells.
const MAX_TEXT: usize = 256;

/// How many of the last texts are remembered to find one that repeats.
const REMEMBERED: usize = 128;

/// Everything that the lines and the smallest size of a label depend on,
/// besides the fonts.
#[derive(Clone, Copy)]
pub(crate) struct LayoutKey<'a> {
    pub(crate) text: &'a str,
    pub(crate) style: &'a TextStyle,
    pub(crate) direction: WritingDirection,
    pub(crate) max_lines: Option<u32>,
}

/// A layout that is never changed, with its text on lines as long as they get.
#[derive(Clone)]
pub(crate) struct SharedLayout {
    pub(crate) layout: Rc<TextLayout>,
    /// The size of the text wrapped at every opportunity.
    pub(crate) min_content: Size,
}

impl SharedLayout {
    /// Returns the layout for `key` when its text repeats.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`].
    pub(crate) fn find(key: LayoutKey<'_>) -> Option<SharedLayout> {
        let generation = TextSystem::generation_for_all();
        match TextSystem::with(|system| system.shared.find(key, generation)) {
            Lookup::Found(shared) => Some(shared),
            Lookup::Repeats => {
                let shared = SharedLayout::new(key);
                TextSystem::with(|system| system.shared.insert(key, shared.clone()));
                Some(shared)
            }
            Lookup::New => None,
        }
    }

    /// Lays the text of `key` out.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`].
    fn new(key: LayoutKey<'_>) -> SharedLayout {
        let mut layout = TextSystem::with(|system| {
            TextLayout::build(key.text, key.style, key.direction, system)
        });
        let min_content = layout.min_content(key.text, key.max_lines, key.style);
        layout.rebreak_to_share();
        SharedLayout {
            layout: Rc::new(layout),
            min_content,
        }
    }
}

/// What the shared layouts have for a text.
enum Lookup {
    /// Its layout.
    Found(SharedLayout),
    /// Nothing yet, but the text was laid out a short while ago.
    Repeats,
    /// Nothing.
    New,
}

struct Entry {
    text: Box<str>,
    style: TextStyle,
    direction: WritingDirection,
    max_lines: Option<u32>,
    shared: SharedLayout,
}

impl Entry {
    fn is_for(&self, key: LayoutKey<'_>) -> bool {
        *self.text == *key.text
            && self.direction == key.direction
            && self.max_lines == key.max_lines
            && self.style.shapes_like(key.style)
    }
}

/// The layouts of short texts that repeat, by a hash of the text
/// and its style.
///
/// They are kept in two generations. When the newer one takes half of
/// [`MAX_BYTES`], it becomes the older one, and what nothing asked for since
/// the last time goes.
#[derive(Default)]
pub(crate) struct SharedLayouts {
    hasher: RandomState,
    newer: HashMap<u64, Entry>,
    older: HashMap<u64, Entry>,
    newer_bytes: usize,
    /// The hashes of the last texts that had no layout here, each at a place
    /// that its hash tells.
    remembered: Vec<u64>,
    font_generation: u64,
}

impl SharedLayouts {
    /// Returns the layout for `key`, and remembers the text when there is none.
    fn find(&mut self, key: LayoutKey<'_>, font_generation: u64) -> Lookup {
        if key.text.is_empty() || key.text.len() > MAX_TEXT {
            return Lookup::New;
        }
        let hash = self.hash(key);
        self.find_hashed(hash, key, font_generation)
    }

    fn find_hashed(&mut self, hash: u64, key: LayoutKey<'_>, font_generation: u64) -> Lookup {
        if self.font_generation != font_generation {
            self.font_generation = font_generation;
            self.newer.clear();
            self.older.clear();
            self.newer_bytes = 0;
        }
        if let Some(entry) = self.newer.get(&hash).filter(|entry| entry.is_for(key)) {
            return Lookup::Found(entry.shared.clone());
        }
        if self.older.get(&hash).is_some_and(|entry| entry.is_for(key)) {
            let entry = self.older.remove(&hash).expect("the entry was just found");
            let shared = entry.shared.clone();
            self.insert_hashed(hash, entry);
            return Lookup::Found(shared);
        }
        self.remembered.resize(REMEMBERED, 0);
        let place = &mut self.remembered[hash as usize % REMEMBERED];
        if std::mem::replace(place, hash) == hash {
            Lookup::Repeats
        } else {
            Lookup::New
        }
    }

    /// Keeps `shared` for `key`.
    fn insert(&mut self, key: LayoutKey<'_>, shared: SharedLayout) {
        let entry = Entry {
            text: key.text.into(),
            style: key.style.clone(),
            direction: key.direction,
            max_lines: key.max_lines,
            shared,
        };
        self.insert_hashed(self.hash(key), entry);
    }

    /// Drops the layouts of text that lacked a font, after one was found.
    pub(crate) fn forget_waiting(&mut self) {
        let newer_bytes = &mut self.newer_bytes;
        self.newer.retain(|_, entry| {
            let waits = entry.shared.layout.waits;
            if waits {
                *newer_bytes -= cost(&entry.text);
            }
            !waits
        });
        self.older.retain(|_, entry| !entry.shared.layout.waits);
    }

    fn hash(&self, key: LayoutKey<'_>) -> u64 {
        let style = (key.style.size.to_bits(), key.style.weight.value().to_bits());
        self.hasher.hash_one((key.text, style, key.max_lines))
    }

    fn insert_hashed(&mut self, hash: u64, entry: Entry) {
        let bytes = cost(&entry.text);
        if self.newer_bytes + bytes > MAX_BYTES / 2 {
            self.older = std::mem::take(&mut self.newer);
            self.newer_bytes = 0;
        }
        self.newer_bytes += bytes;
        if let Some(replaced) = self.newer.insert(hash, entry) {
            self.newer_bytes -= cost(&replaced.text);
        }
    }
}

/// The most bytes that the layout of the short `text` and its key take.
fn cost(text: &str) -> usize {
    3 * 1024 + 64 * text.len()
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
