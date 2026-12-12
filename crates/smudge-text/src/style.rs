//! The text style that widgets inherit through reactive context.
//!
//! There is no cascade: a widget that wants something other than the ambient
//! style states it explicitly at mount. The style is provided under the
//! current reactive owner with [`provide_text_style`] and read by descendants
//! with [`current_text_style`].

use parley::FontWeight;
use smudge_core::reactive::{provide_context, use_context};
use smudge_core::theme::{ColorToken, ColorValue};

/// How a text widget lays out and paints its text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// The font family to resolve, named or generic.
    pub family: parley::FontFamily<'static>,
    /// The font size in logical pixels.
    pub size: f32,
    /// The weight the family is matched with.
    pub weight: FontWeight,
    /// The line height as a multiple of the font size.
    pub line_height: f32,
    /// The color the glyphs paint with, which may name a theme token and
    /// resolves when the widget paints.
    pub color: ColorValue,
}

/// The families text in the default style resolves through when the app's
/// own fonts are the build's only source: the bundled sans by name, as in
/// every build, then whatever serves sans serif, which is the first family
/// the app registered.
static APP_FONT_FAMILIES: std::sync::OnceLock<[parley::FontFamilyName<'static>; 2]> =
    std::sync::OnceLock::new();

// Hold private backing storage for the name chosen by the framework. A
// distinct allocation lets diagnostics ignore this default without ignoring
// an identical name explicitly set by the app.
static DEFAULT_SANS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn is_default_family(family: &parley::FontFamily<'_>) -> bool {
    match family {
        parley::FontFamily::Single(parley::FontFamilyName::Named(std::borrow::Cow::Borrowed(
            name,
        ))) => DEFAULT_SANS
            .get()
            .is_some_and(|default| std::ptr::eq(*name, default.as_str())),
        parley::FontFamily::List(std::borrow::Cow::Borrowed(names)) => APP_FONT_FAMILIES
            .get()
            .is_some_and(|defaults| std::ptr::eq(*names, defaults.as_slice())),
        _ => false,
    }
}

/// Whether a binding can keep a family without changing shaping or warnings.
pub(crate) fn same_family(
    a: &parley::FontFamily<'static>,
    b: &parley::FontFamily<'static>,
) -> bool {
    a == b && is_default_family(a) == is_default_family(b)
}

impl TextStyle {
    /// Like equality, but also preserves whether its family came from the default.
    pub(crate) fn same_for_layout(&self, other: &Self) -> bool {
        self == other && is_default_family(&self.family) == is_default_family(&other.family)
    }
}

/// The family of the default style. A build with fonts of its own names
/// the bundled sans alone, so the characters it lacks go to the host's
/// fallbacks for their script and to its emoji font. A build whose only
/// fonts are the app's has neither, so its default reaches the app's font
/// through sans serif, by the ordinary query that matches each span's
/// weight and style and covers characters across the family's files.
pub(crate) fn default_family(built_in_fonts: bool) -> parley::FontFamily<'static> {
    if built_in_fonts {
        parley::FontFamily::named(DEFAULT_SANS.get_or_init(|| crate::fonts::SANS_FAMILY.to_owned()))
    } else {
        let families = APP_FONT_FAMILIES.get_or_init(|| {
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
            family: default_family(crate::BUILT_IN_FONTS),
            size: 14.0,
            weight: FontWeight::NORMAL,
            line_height: 1.3,
            color: ColorValue::Token(ColorToken::TEXT),
        }
    }
}

/// Provides the text style that widgets created under the current owner read.
///
/// A later call on an ancestor does not reach widgets that already read the
/// style, because text styles are read once at mount.
pub fn provide_text_style(style: TextStyle) {
    provide_context(style);
}

/// Returns the text style of the closest ancestor that called
/// [`provide_text_style`], or [`TextStyle::default`] when none did.
pub fn current_text_style() -> TextStyle {
    use_context::<TextStyle>().unwrap_or_default()
}
