//! Markdown for Smudge, rendered from a source that grows while it shows,
//! as a streamed reply does.
//!
//! The source divides into top-level blocks. A block closes once a later
//! one starts, and keeps its widgets, its layout and its glyph runs from
//! then on, so an appended token parses and lays out the open block alone.
//! A token that changes a link definition also parses again the blocks
//! that cite its label. The finished document renders as a parse of the
//! whole document would, reference links included, short of the parser's
//! limit on how much text references may expand to, which each block
//! counts on its own.

use smudge_core::stylesheet::Stylesheet;

mod code_editor;
mod code_view;
mod diff_view;
mod document;
mod highlight;
mod model;
mod source;
mod split;
mod unified_diff;
mod view;

pub use code_editor::{CodeEditor, code_editor};
pub use code_view::{CodeView, code_view};
pub use diff_view::{DiffView, diff_view, diff_view_from_unified};
#[cfg(feature = "syntax-highlighting")]
pub use highlight::{
    CodeStyle, CodeTheme, InvalidSelector, provide_code_syntaxes, provide_code_theme,
};
pub use model::MathStyle;
pub use source::MarkdownSource;
pub use unified_diff::DiffParseError;
pub use view::{MarkdownOptions, MathImage, markdown, markdown_blocks};

/// The syntax highlighting crate whose `SyntaxSet` [`provide_code_syntaxes`]
/// takes, version 5.3. With the `syntax-highlighting` feature.
#[cfg(feature = "syntax-highlighting")]
pub use syntect;

/// Returns the default stylesheet registered by Markdown, code and diff views
/// and the code editor.
///
/// The sheet is parsed once per thread. Its shared rules can be overridden
/// with an app stylesheet.
///
/// # Panics
///
/// Panics during thread shutdown if this thread's sheet has begun to be destroyed.
///
/// # Examples
///
/// ```
/// let defaults = smudge_markdown::default_stylesheet();
/// assert!(defaults.diagnostics().is_empty());
/// ```
#[inline(never)]
pub fn default_stylesheet() -> Stylesheet {
    thread_local! {
        static DEFAULTS: Stylesheet =
            Stylesheet::parse_default("smudge-markdown/default.css", include_str!("default.css"));
    }
    DEFAULTS.with(Clone::clone)
}
