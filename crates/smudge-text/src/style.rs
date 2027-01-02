//! Shaping properties shared by the text widgets and low-level layouts.

use std::borrow::Cow;

use parley::{FontFamilyName, FontWeight, GenericFamily};
use smudge_core::style::{ComputedText, FontFamily};
use smudge_core::theme::{ColorToken, ColorValue};

/// Font and color settings for shaping and painting text.
///
/// Build these from a widget's inherited style with
/// `TextStyle::from(cx.text())`. An unset family uses the build's default
/// font stack, including registered application fonts in an app-only build.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// The font family to resolve, named or generic.
    pub family: parley::FontFamily<'static>,
    /// The font size in logical pixels.
    pub size: f32,
    /// The weight the family is matched with.
    pub weight: FontWeight,
    /// Whether to prefer an italic face.
    pub italic: bool,
    /// The line height as a multiple of the font size.
    pub line_height: f32,
    /// The space added after each letter in logical pixels, which can be
    /// negative.
    pub letter_spacing: f32,
    /// The color the glyphs paint with, which may name a theme token and
    /// resolves when the widget paints.
    pub color: ColorValue,
}

/// The families text in the default style resolves through in a build without
/// the bundled fonts: the bundled sans by name, as in every build, then
/// whatever serves sans serif, which is the host's choice or else the first
/// family the app registered.
static SANS_FAMILIES: std::sync::OnceLock<[parley::FontFamilyName<'static>; 2]> =
    std::sync::OnceLock::new();

static DEFAULT_SANS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn is_default_family(family: &parley::FontFamily<'_>) -> bool {
    match family {
        parley::FontFamily::Single(parley::FontFamilyName::Named(std::borrow::Cow::Borrowed(
            name,
        ))) => DEFAULT_SANS
            .get()
            .is_some_and(|default| std::ptr::eq(*name, default.as_str())),
        parley::FontFamily::List(std::borrow::Cow::Borrowed(names)) => SANS_FAMILIES
            .get()
            .is_some_and(|defaults| std::ptr::eq(*names, defaults.as_slice())),
        _ => false,
    }
}

fn family_name(family: &FontFamily) -> FontFamilyName<'_> {
    match family {
        FontFamily::Named(name) => FontFamilyName::named(name),
        FontFamily::Serif => GenericFamily::Serif.into(),
        FontFamily::SansSerif => GenericFamily::SansSerif.into(),
        FontFamily::Monospace => GenericFamily::Monospace.into(),
        FontFamily::SystemUi => GenericFamily::SystemUi.into(),
    }
}

pub(crate) fn resolved_family(families: Option<&[FontFamily]>) -> parley::FontFamily<'static> {
    match families {
        Some(families) => parley::FontFamily::List(Cow::Owned(
            families
                .iter()
                .map(|family| family_name(family).into_owned())
                .collect(),
        )),
        None => default_family(cfg!(feature = "bundled-fonts")),
    }
}

impl From<&ComputedText> for TextStyle {
    fn from(text: &ComputedText) -> Self {
        let mut style = Self::default();
        style.update(text);
        style
    }
}

impl TextStyle {
    /// The requested slant for face matching and synthetic styling.
    pub(crate) fn slant(&self) -> parley::FontStyle {
        if self.italic {
            parley::FontStyle::Italic
        } else {
            parley::FontStyle::Normal
        }
    }

    /// Whether text in this style has the same shape and lines as in `other`.
    pub(crate) fn shapes_like(&self, other: &TextStyle) -> bool {
        let TextStyle {
            family,
            size,
            weight,
            italic,
            line_height,
            letter_spacing,
            color: _,
        } = self;
        *size == other.size
            && *weight == other.weight
            && *italic == other.italic
            && *line_height == other.line_height
            && *letter_spacing == other.letter_spacing
            && *family == other.family
    }

    /// Takes a computed style, returning whether the text needs reshaping.
    /// A color change alone keeps the font stack and all measured geometry.
    pub(crate) fn update(&mut self, text: &ComputedText) -> bool {
        self.color = text.color.into();
        let weight = FontWeight::new(f32::from(text.weight));
        let same_family = match (&self.family, text.family.as_deref()) {
            (family, None) => is_default_family(family),
            (parley::FontFamily::List(Cow::Owned(names)), Some(families)) => {
                names.len() == families.len()
                    && names
                        .iter()
                        .zip(families)
                        .all(|(name, family)| *name == family_name(family))
            }
            _ => false,
        };
        if same_family
            && self.size == text.size
            && self.weight == weight
            && self.italic == text.italic
            && self.line_height == text.line_height
            && self.letter_spacing == text.letter_spacing
        {
            return false;
        }
        if !same_family {
            self.family = resolved_family(text.family.as_deref());
        }
        self.size = text.size;
        self.weight = weight;
        self.italic = text.italic;
        self.line_height = text.line_height;
        self.letter_spacing = text.letter_spacing;
        true
    }
}

/// The family of the default style. A build with the bundled fonts names the
/// bundled sans alone, so the characters it lacks go to the host's fallbacks
/// for their script and to its emoji font. Any other build reaches the app's
/// font or the host's through sans serif, by the ordinary query that matches
/// each span's weight and style and covers characters across the family's
/// files. That one stays ahead of the families found for single characters.
pub(crate) fn default_family(bundled: bool) -> parley::FontFamily<'static> {
    if bundled {
        parley::FontFamily::named(DEFAULT_SANS.get_or_init(|| crate::fonts::SANS_FAMILY.to_owned()))
    } else {
        let families = SANS_FAMILIES.get_or_init(|| {
            [
                parley::FontFamilyName::named(crate::fonts::SANS_FAMILY),
                parley::FontFamilyName::Generic(parley::GenericFamily::SansSerif),
            ]
        });
        parley::FontFamily::List(std::borrow::Cow::Borrowed(families))
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            family: default_family(cfg!(feature = "bundled-fonts")),
            size: 14.0,
            weight: FontWeight::NORMAL,
            italic: false,
            line_height: 1.3,
            letter_spacing: 0.0,
            color: ColorValue::Token(ColorToken::TEXT),
        }
    }
}
