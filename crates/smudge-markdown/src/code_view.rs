use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use smudge_core::element::{AnyElement, IntoElement, Value, show};
use smudge_core::reactive::{Memo, prelude::*};
use smudge_core::style::{Length, WritingDirection, pct, px};
use smudge_text::{
    FontFamily, GenericFamily, RichTextWrapExt, SelectableExt, Span, TextLayout, TextStyle,
    current_text_style, rich_text, selection_scope,
};
use smudge_widgets::{virtual_list_keyed, virtual_list_with_width};

use crate::highlight::{CodeSyntaxes, Highlighter};

/// A selectable, read-only source viewer with virtualized lines.
///
/// Construct one with [`code_view`]. Give it a bounded size, either through
/// its parent or with [`Self::width`] and [`Self::height`].
#[must_use]
pub struct CodeView {
    source: Value<String>,
    language: String,
    wrap: bool,
    width: Value<Length>,
    height: Value<Length>,
}

/// Shows source code in a selectable, vertically virtualized view.
///
/// Pass a string or a reactive closure for `source`. The language name or
/// extension selects syntax colors when the `syntax-highlighting` feature
/// is enabled. An empty or unknown language displays plain monospace text.
/// Long lines scroll together horizontally unless [`CodeView::wrap`] is set.
/// Selection and copy use the source text, not the visual wrapping. Source
/// rows are delimited by LF or CRLF. A bare carriage return displays as a
/// space and is retained when copied.
///
/// ```
/// use smudge_core::style::px;
/// use smudge_markdown::code_view;
///
/// let view = code_view("let answer = 42;\n", "rust")
///     .wrap(true)
///     .height(px(240.0));
/// ```
pub fn code_view(source: impl Into<Value<String>>, language: impl Into<String>) -> CodeView {
    CodeView {
        source: source.into(),
        language: language.into(),
        wrap: false,
        width: pct(100.0).into(),
        height: pct(100.0).into(),
    }
}

impl CodeView {
    /// Wraps long lines within the viewport instead of scrolling horizontally.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Sets the viewer's width. The default fills the parent's width.
    pub fn width(mut self, width: impl Into<Value<Length>>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the viewer's height. The default fills the parent's height.
    pub fn height(mut self, height: impl Into<Value<Length>>) -> Self {
        self.height = height.into();
        self
    }
}

impl IntoElement for CodeView {
    fn into_any(self) -> AnyElement {
        show(
            || true,
            move || {
                let read = self.source.clone();
                let source = Memo::new(move || {
                    Rc::new(Source::new(match &read {
                        Value::Static(text) => text.clone(),
                        Value::Dynamic(read) => read(),
                    }))
                });
                let count = {
                    let source = source.clone();
                    Memo::new(move || source.with(|s| s.lines.len()))
                };
                let keys = {
                    let count = count.clone();
                    Memo::new(move || (0..count.get()).collect::<Rc<[usize]>>())
                };
                let copy = source.clone();
                let language = self.language.clone();
                let syntaxes = CodeSyntaxes::current();
                selection_scope(
                    {
                        let keys = keys.clone();
                        move || keys.get()
                    },
                    move |&index| copy.with(|s| s.raw_line(index).unwrap_or_default().to_owned()),
                    move || {
                        let mut style = current_text_style();
                        style.family = FontFamily::from(GenericFamily::Monospace);
                        let line_height = style.size * style.line_height;
                        let state = Rc::new(RefCell::new(Highlights {
                            highlighter: Highlighter::new(Some(&language), &syntaxes),
                            source: None,
                            spans: Vec::new(),
                        }));
                        let text = source.clone();
                        let wrap = self.wrap;
                        let row = move |index| {
                            let text = text.clone();
                            let state = Rc::clone(&state);
                            rich_text(move || state.borrow_mut().line(text.get(), index))
                                .overflow_wrap_anywhere(wrap)
                                .min_height(px(line_height))
                                .selectable(index)
                        };
                        let view = if self.wrap {
                            let keys = keys.clone();
                            virtual_list_keyed(
                                move || keys.get(),
                                |&index| index,
                                line_height,
                                move |&index| row(index),
                            )
                        } else {
                            let count = count.clone();
                            let text = source.clone();
                            let widths = RefCell::new(Widths::default());
                            let width =
                                Memo::new(move || widths.borrow_mut().update(text.get(), &style));
                            virtual_list_with_width(
                                move || count.get(),
                                line_height,
                                move || px(width.get()),
                                row,
                            )
                        };
                        view.width(pct(100.0))
                            .min_width(px(0.0))
                            .min_height(px(0.0))
                            .grow(1.0)
                    },
                )
                .width(pct(100.0))
                .min_width(px(0.0))
                .min_height(px(0.0))
                .grow(1.0)
            },
        )
        .column()
        .writing_direction(WritingDirection::LeftToRight)
        .width(self.width)
        .height(self.height)
        .min_width(px(0.0))
        .min_height(px(0.0))
        .into_any()
    }
}

#[derive(PartialEq)]
struct Source {
    text: String,
    lines: Vec<Range<usize>>,
}

impl Source {
    fn new(text: String) -> Self {
        let mut offset = 0;
        let lines = text
            .split('\n')
            .map(|line| {
                let start = offset;
                let end = start + line.len();
                offset = end + 1;
                start..end
            })
            .collect();
        Self { text, lines }
    }

    fn raw_line(&self, index: usize) -> Option<&str> {
        self.lines.get(index).map(|range| &self.text[range.clone()])
    }

    fn unchanged_lines(&self, previous: &Self, limit: usize) -> usize {
        (0..limit.min(self.lines.len()))
            .take_while(|&index| {
                self.raw_line(index) == previous.raw_line(index)
                    && self.line_ends_with_feed(index) == previous.line_ends_with_feed(index)
            })
            .count()
    }

    fn line_ends_with_feed(&self, index: usize) -> bool {
        self.raw_line(index)
            .is_some_and(|line| line.ends_with('\r'))
            && index + 1 < self.lines.len()
    }

    fn line(&self, index: usize) -> Option<Cow<'_, str>> {
        let line = self.raw_line(index)?;
        let line = if index + 1 < self.lines.len() {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        };
        Some(if line.contains('\r') {
            Cow::Owned(line.replace('\r', " "))
        } else {
            Cow::Borrowed(line)
        })
    }
}

/// Widths accumulated by prefix leave a valid maximum after a suffix edit.
#[derive(Default)]
struct Widths {
    source: Option<Rc<Source>>,
    prefix_max: Vec<f32>,
}

impl Widths {
    fn update(&mut self, source: Rc<Source>, style: &TextStyle) -> f32 {
        let keep = self.source.as_ref().map_or(0, |previous| {
            source.unchanged_lines(previous, self.prefix_max.len())
        });
        self.prefix_max.truncate(keep);
        let mut max = self.prefix_max.last().copied().unwrap_or_default();
        for line in (keep..source.lines.len()).filter_map(|i| source.line(i)) {
            #[cfg(test)]
            MEASURED_LINES.set(MEASURED_LINES.get() + 1);
            max = max.max(TextLayout::new(&line, style, None).size().width);
            self.prefix_max.push(max);
        }
        self.source = Some(source);
        max
    }
}

#[cfg(test)]
thread_local! {
    static MEASURED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Highlights {
    highlighter: Highlighter,
    source: Option<Rc<Source>>,
    spans: Vec<Rc<[Span]>>,
}

impl Highlights {
    fn line(&mut self, source: Rc<Source>, index: usize) -> Rc<[Span]> {
        if let Some(old) = &self.source
            && !Rc::ptr_eq(old, &source)
        {
            let prefix = source.unchanged_lines(old, self.spans.len());
            self.spans.truncate(prefix);
        }
        self.source = Some(Rc::clone(&source));
        while self.spans.len() <= index {
            let i = self.spans.len();
            let Some(line) = source.line(i) else {
                return Rc::from([]);
            };
            self.spans.push(self.highlighter.line(i, &line));
        }
        Rc::clone(&self.spans[index])
    }
}

#[cfg(test)]
#[path = "code_view_tests.rs"]
mod tests;
