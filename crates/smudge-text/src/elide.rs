//! Leaving out the start or the middle of a text that does not fit on a line.

use std::borrow::Cow;

use icu_segmenter::GraphemeClusterSegmenter;
use parley::PositionedLayoutItem;
use smudge_core::element::Value;
use smudge_core::style::WritingDirection;

use crate::layout::{TextLayout, style_ellipsis};
use crate::style::TextStyle;

/// Which part of a text a [`label`](crate::label()) leaves out when it does not
/// fit. An ellipsis takes its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Truncate {
    /// The start, so that the end shows. This suits a path whose last part
    /// matters most.
    Start,
    /// The middle, so that both ends show. This suits an identifier or an
    /// address.
    Middle,
    /// The end.
    #[default]
    End,
}

impl Truncate {
    /// Returns how many of the `kept` graphemes come from the start and how
    /// many from the end of the text.
    fn split(self, kept: usize) -> (usize, usize) {
        match self {
            Truncate::Start => (0, kept),
            Truncate::Middle => (kept - kept / 2, kept / 2),
            Truncate::End => (kept, 0),
        }
    }
}

impl From<Truncate> for Value<Truncate> {
    fn from(truncate: Truncate) -> Self {
        Value::Static(truncate)
    }
}

/// Returns `text` with a space for every line break.
fn on_one_line(text: &str) -> Cow<'_, str> {
    let breaks = |c: char| {
        matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    if text.contains(breaks) {
        text.replace("\r\n", " ").replace(breaks, " ").into()
    } else {
        text.into()
    }
}

/// Lays `text` out on one line, without the part that `truncate` names when all
/// of it is wider than `width`.
///
/// What is left is shaped anew, so letters that join end properly at the
/// ellipsis. Neither side of it has whitespace.
///
/// # Panics
///
/// Panics under the conditions of [`TextSystem::with`](crate::TextSystem::with).
pub(crate) fn elided(
    text: &str,
    style: &TextStyle,
    direction: WritingDirection,
    width: Option<f32>,
    truncate: Truncate,
) -> TextLayout {
    let lay_out = |text: &str, direction| TextLayout::new_directed(text, style, None, direction);
    let text = on_one_line(text);
    let whole = lay_out(&text, direction);
    let width = width.unwrap_or(f32::INFINITY);
    if whole.size().width <= width {
        return whole;
    }
    let rtl = whole.layout.is_rtl();
    let marker = style_ellipsis(style);
    let (mark, room) = marker.map_or(("", 0.0), |marker| {
        let mark = if marker.dots == 1 { "\u{2026}" } else { "..." };
        (mark, marker.width())
    });
    let mut widths = vec![0.0; text.len() + 1];
    for line in whole.layout.lines() {
        for item in line.items() {
            if let PositionedLayoutItem::GlyphRun(run) = item {
                for cluster in run.run().clusters() {
                    widths[cluster.text_range().end] = cluster.advance();
                }
            }
        }
    }
    let ends: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(&text).collect();
    let mut sum = 0.0;
    for width in &mut widths {
        sum += *width;
        *width = sum;
    }
    let last = ends.len() - 1;
    let sides = |kept| {
        let (head, tail) = truncate.split(kept);
        let (head, tail) = (&text[..ends[head]], &text[ends[last - tail]..]);
        (head.trim_end(), tail.trim_start())
    };
    let fits = |kept: &usize| {
        let (start, end) = sides(*kept);
        widths[start.len()] + sum - widths[text.len() - end.len()] + room <= width
    };
    let counts: Vec<usize> = (1..last).collect();
    let mut kept = counts.partition_point(fits);
    loop {
        let (start, end) = sides(kept);
        let line = format!("{start}{mark}{end}");
        let mut layout = if rtl {
            lay_out(&line, WritingDirection::RightToLeft)
        } else {
            lay_out(&line, direction)
        };
        if layout.layout.is_rtl() != rtl {
            layout = lay_out(&format!("\u{200e}{line}"), direction);
        }
        if kept == 0 || layout.size().width <= width {
            return layout;
        }
        kept -= 1;
    }
}

#[cfg(test)]
#[path = "elide_tests.rs"]
mod tests;
