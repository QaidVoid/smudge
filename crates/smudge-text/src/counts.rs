//! How much text the thread shaped and broke, for tests.

use std::cell::Cell;

/// How much work the text of a frame took, which
/// [`TextSystem::frame_counts`](crate::TextSystem::frame_counts) reports.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameCounts {
    /// How many times a text was shaped, which looks up its fonts and glyphs.
    /// A text with a character that the fonts lack can be shaped twice.
    pub shapes: u32,
    /// How many times the lines of a shaped text were broken at a width.
    pub line_breaks: u32,
    /// How many times a label or a rich text answered for its size from what
    /// it had, without shaping or breaking.
    pub text_cache_hits: u32,
    /// How many runs of glyphs were made from laid out text, for painting. A
    /// text that only moves or changes its color keeps those it has.
    pub glyph_runs: u32,
}

thread_local! {
    /// The counts of the frame that a test counts.
    static COUNTS: Cell<Option<FrameCounts>> = const { Cell::new(None) };
}

/// Changes the counts, while something counts on this thread.
pub(crate) fn count(add: impl FnOnce(&mut FrameCounts)) {
    if let Some(mut counts) = COUNTS.get() {
        add(&mut counts);
        COUNTS.set(Some(counts));
    }
}

/// Runs `frame` and returns what it counted. An outer call counts that too.
pub(crate) fn during<R>(frame: impl FnOnce() -> R) -> (R, FrameCounts) {
    let outer = COUNTS.replace(Some(FrameCounts::default()));
    let result = frame();
    let counts = COUNTS.replace(outer).unwrap_or_default();
    count(|outer| {
        outer.shapes += counts.shapes;
        outer.line_breaks += counts.line_breaks;
        outer.text_cache_hits += counts.text_cache_hits;
        outer.glyph_runs += counts.glyph_runs;
    });
    (result, counts)
}

#[cfg(test)]
#[path = "counts_tests.rs"]
mod tests;
