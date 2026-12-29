//! Host families for the characters that font matching leaves without a
//! glyph.
//!
//! parley falls back by script, and fontique answers each script with one
//! family. A symbol takes the script of the text around it, so an arrow or
//! a check mark beside Latin text is only looked up in the Latin fallback,
//! which often lacks it. A layout that drew the missing glyph has its
//! characters looked up here among every family the host offers, and a
//! family that maps one joins the end of the font stack for every layout
//! shaped afterwards.

use std::borrow::Cow;
use std::collections::HashSet;

use smudge_core::sort::sort_small;

use crate::machine::{Lacking, MachineFonts, SEARCHES};

/// The characters looked up so far and the families they were found in.
#[derive(Default)]
pub(crate) struct CharFallback {
    /// Characters already looked up, whether a family maps them or not, so
    /// that each costs at most one search of the host's families.
    looked_up: HashSet<char>,
    /// Families that map a character the stack lacked, in the order they
    /// were found.
    families: Vec<parley::FontFamilyName<'static>>,
}

impl CharFallback {
    /// Returns `family` with the families found so far after it, or
    /// `family` itself when none were found.
    pub(crate) fn stack(
        &self,
        family: &parley::FontFamily<'static>,
    ) -> parley::FontFamily<'static> {
        if self.families.is_empty() {
            return family.clone();
        }
        let mut names: Vec<parley::FontFamilyName<'static>> = match family {
            parley::FontFamily::Single(name) => vec![name.clone()],
            parley::FontFamily::List(names) => names.to_vec(),
            parley::FontFamily::Source(source) => parley::FontFamilyName::parse_css_list(source)
                .filter_map(Result::ok)
                .map(parley::FontFamilyName::into_owned)
                .collect(),
        };
        for found in &self.families {
            if !names.contains(found) {
                names.push(found.clone());
            }
        }
        parley::FontFamily::List(Cow::Owned(names))
    }

    /// Looks up the characters of `text` that `layout` drew as the missing
    /// glyph, and answers whether a family was found for any of them.
    ///
    /// A character that no known family maps is looked for on the `machine`,
    /// which may find one later.
    ///
    /// The layout's lines are broken without a width to reach its glyphs,
    /// so the caller breaks them again at the width it wants.
    pub(crate) fn find_missing<B: parley::Brush>(
        &mut self,
        layout: &mut parley::Layout<B>,
        text: &str,
        fonts: &mut parley::FontContext,
        mut machine: Option<&mut MachineFonts>,
    ) -> bool {
        layout.break_all_lines(None);
        let mut missing = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                let parley::PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                for cluster in glyph_run.run().clusters() {
                    if !cluster.glyphs().any(|glyph| glyph.id == 0) {
                        continue;
                    }
                    let chars = text.get(cluster.text_range()).unwrap_or_default().chars();
                    let emoji = SEARCHES && cluster.is_emoji();
                    for c in chars {
                        if self.looked_up.insert(c) {
                            missing.push(Lacking { c, emoji });
                        } else if SEARCHES && let Some(machine) = &mut machine {
                            machine.lacks(c);
                        }
                    }
                }
            }
        }
        let mut found = false;
        for lacking in missing {
            let c = lacking.c;
            if self.mapped_by_found(c, fonts) {
                continue;
            }
            if let Some(name) = family_mapping(c, fonts, machine.as_deref()) {
                self.families
                    .push(parley::FontFamilyName::Named(Cow::Owned(name)));
                found = true;
            } else if SEARCHES && let Some(machine) = &mut machine {
                machine.want_char(lacking, fonts);
            }
        }
        found
    }

    /// Adds the families `names`, which stand in for characters that the known
    /// ones lack.
    pub(crate) fn add(&mut self, names: Vec<String>) {
        for name in names {
            let name = parley::FontFamilyName::Named(Cow::Owned(name));
            if !self.families.contains(&name) {
                self.families.push(name);
            }
        }
    }

    /// Whether a family found earlier already maps `c`.
    fn mapped_by_found(&self, c: char, fonts: &mut parley::FontContext) -> bool {
        self.families.iter().any(|name| match name {
            parley::FontFamilyName::Named(name) => maps(name, c, fonts),
            parley::FontFamilyName::Generic(_) => false,
        })
    }
}

/// Finds a host family whose default face maps `c`, trying symbol families
/// first so a symbol draws in a face made for symbols where one exists. The
/// families of the `machine` are left to its own search, which knows the
/// language.
fn family_mapping(
    c: char,
    fonts: &mut parley::FontContext,
    machine: Option<&MachineFonts>,
) -> Option<String> {
    ordered_family_names(fonts).find(|name| {
        let brought = SEARCHES && machine.is_some_and(|machine| machine.brought(name));
        !brought && maps(name, c, fonts)
    })
}

/// Loaded family names in fallback order, with symbol faces first.
pub(crate) fn ordered_family_names(
    fonts: &mut parley::FontContext,
) -> impl Iterator<Item = String> + use<> {
    let names = fonts.collection.family_names();
    let mut names: Vec<(bool, String)> = names
        .map(|name| (!name.contains("Symbol"), name.to_owned()))
        .collect();
    sort_small(&mut names, |a, b| a < b);
    names.into_iter().map(|(_, name)| name)
}

/// Whether the face at `index` of the font file `data` maps all of `chars`.
pub(crate) fn face_maps(data: &[u8], index: u32, mut chars: impl Iterator<Item = char>) -> bool {
    skrifa::FontRef::from_index(data, index).is_ok_and(|face| {
        let charmap = skrifa::MetadataProvider::charmap(&face);
        chars.all(|c| charmap.map(c).is_some())
    })
}

/// Whether the default face of the family named `name` maps `c`.
pub(crate) fn maps(name: &str, c: char, fonts: &mut parley::FontContext) -> bool {
    let Some(family) = fonts.collection.family_by_name(name) else {
        return false;
    };
    let Some(font) = family.default_font() else {
        return false;
    };
    let Some(blob) = font.load(Some(&mut fonts.source_cache)) else {
        return false;
    };
    face_maps(blob.as_ref(), font.index(), std::iter::once(c))
}
