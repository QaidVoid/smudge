//! Text layout for Smudge, backed by parley.
//!
//! This crate owns parley's font and layout contexts in a per-thread
//! [`TextSystem`], lays out text through [`TextLayout`], and converts
//! computed text properties to [`TextStyle`] for shaping.
//!
//! The fonts in this crate's `assets/fonts` directory are embedded by
//! default, so layout is deterministic and never depends on the fonts
//! installed on the host. System font discovery is opt-in through the
//! `system-fonts` feature and is unavailable on wasm.
//!
//! Without the `complex-scripts` feature, line and word breaks follow the
//! Unicode rules alone. Chinese and Japanese still wrap between characters,
//! but word selection treats each Han character as a word, and Thai, Lao,
//! Khmer and Burmese, which put no spaces between words, wrap only at
//! spaces. The feature compiles in the break dictionaries for those scripts,
//! at about 3 MB per binary and about 5 percent more layout time for other
//! text.
//!
//! One font source must reach this crate. A build in which none does fails
//! to compile, because every glyph would lay out as missing. Enable the
//! `bundled-fonts` feature, the default, on `smudge`, `smudge-widgets` or
//! this crate, or the `system-fonts` feature on `smudge` or this crate. The
//! system fonts count only where they can be found: on Linux, FreeBSD,
//! Windows, Android and Apple platforms, and not on the web. A static program
//! on Linux finds them only after its text lacked something, so it needs
//! another source beside them. An app that registers fonts of its own with
//! [`TextSystem::register_font`] can enable the `app-fonts` feature on
//! `smudge`, `smudge-widgets` or this crate instead, which makes those fonts
//! its source.
//!
//! ```
//! use smudge_text::{TextLayout, TextSystem, TextStyle};
//!
//! TextSystem::bundled_only().install();
//!
//! let style = TextStyle::default();
//! let layout = TextLayout::new("Hello, Smudge", &style, None);
//! assert!(layout.size().width > 0.0);
//! ```

mod a11y;
mod area_parts;
mod chrome;
mod counts;
mod document;
mod elide;
mod fallback;

/// Whether the fonts of the system are a font source, because the
/// `system-fonts` feature is on and the target is one where they can be found.
/// Elsewhere, the web included, text finds none. In a static program on Linux
/// they are none either. It cannot load fontconfig, which knows the fonts for
/// ordinary text, and looks for a font only when text lacks something.
pub const SYSTEM_FONTS: bool = cfg!(all(
    feature = "system-fonts",
    not(all(target_os = "linux", target_feature = "crt-static")),
    any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "android",
        target_vendor = "apple",
    ),
));

/// Whether the build carries a font source of its own: the bundled faces or
/// the system fonts.
const BUILT_IN_FONTS: bool = cfg!(feature = "bundled-fonts") || SYSTEM_FONTS;

// The build fails when no font source reaches this crate, because text
// would draw nothing: every glyph would lay out as missing. The app's own
// fonts count when it says it registers them, because the build cannot see
// a registration.
const _: () = assert!(
    BUILT_IN_FONTS || cfg!(feature = "app-fonts"),
    "smudge-text has no font source: enable the `bundled-fonts` feature \
     (the embedded fonts, on by default) on smudge, smudge-widgets or \
     smudge-text, the `system-fonts` feature on smudge or smudge-text \
     on Linux, FreeBSD, Windows, Android or an Apple platform, or the \
     `app-fonts` feature on smudge, smudge-widgets or smudge-text when the \
     app registers fonts of its own"
);

#[cfg(all(
    feature = "system-fonts",
    not(any(feature = "bundled-fonts", feature = "app-fonts")),
    target_os = "linux",
    target_feature = "crt-static"
))]
compile_error!(
    "a static program on Linux needs a font beside those of the system, because it cannot \
     load fontconfig and only looks for characters that its own fonts lack: enable the `bundled-fonts` feature on smudge, \
     smudge-widgets or smudge-text beside `system-fonts`, or the `app-fonts` \
     feature when the app registers fonts of its own"
);

mod fonts;
mod glyphs;
mod handles;
mod input;
mod input_index;
mod label;
mod layout;
mod line_breaks;
mod machine;
mod restore;
mod rich_text;
mod selection;
mod shared;
mod style;
mod system;
mod text_area;
mod text_input;
mod tooltip;

pub use area_parts::{Gutter, GutterPress, TextPainter};
pub use counts::FrameCounts;
pub use document::TextDocument;
pub use elide::Truncate;
pub use input::{CaretRange, Editor, EditorParagraph, ParagraphChange};
#[doc(hidden)]
pub use label::sign;
pub use label::{Label, LabelExt, label};
pub use layout::TextLayout;
pub use parley::FontFamily;
pub use parley::FontWeight;
pub use parley::GenericFamily;
#[doc(hidden)]
pub use rich_text::rich_sign;
pub use rich_text::{
    InlineImage, RichText, RichTextExt, RichTextWrapExt, Span, SpanStyle, rich_text,
};
#[doc(hidden)]
pub use selection::line_ranges;
pub use selection::{
    SelectableExt, SelectionKeys, begin_selection_scope_reveal, selectable_rich_text_with_reveal,
    selection_scope, selection_scope_appending, selection_scope_appending_revealing,
    selection_scope_revealing,
};
pub use smudge_core::style::TextAlign;
pub use style::TextStyle;
pub use system::{FontError, TextSystem};
pub use text_area::{TextArea, TextAreaExt, text_area, text_area_document};
pub use text_input::{PressHold, TextInput, TextInputExt, text_input};
#[doc(hidden)]
pub use text_input::{rewrite_by_digits, select_all_by_touch};
pub use tooltip::TooltipExt;

/// Returns the default stylesheet that text widgets register on mount.
///
/// The sheet is parsed once per thread. Its rules are shared by all
/// callers. An app stylesheet can override them.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's sheet
/// has started being destroyed.
///
/// ```
/// let defaults = smudge_text::default_stylesheet();
/// assert!(defaults.diagnostics().is_empty());
/// ```
#[inline(never)]
pub fn default_stylesheet() -> smudge_core::stylesheet::Stylesheet {
    use smudge_core::stylesheet::Stylesheet;

    thread_local! {
        static DEFAULTS: Stylesheet =
            Stylesheet::parse_default("smudge-text/default.css", include_str!("default.css"));
    }
    DEFAULTS.with(Clone::clone)
}

/// Creates a signal the library keeps for itself, such as a widget's own
/// state.
///
/// It passes no caller on, unlike the public constructors that call it, so
/// hot reload files the signal under this crate rather than under the
/// app's code, where it would take the place of one of the app's signals.
pub(crate) fn signal<T: 'static>(value: T) -> smudge_core::reactive::RwSignal<T> {
    smudge_core::reactive::RwSignal::new(value)
}
