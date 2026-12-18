use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use smudge_core::element::{AnyElement, Element, IntoElement, Value, show};
use smudge_core::reactive::{Memo, Owner, RwSignal, prelude::*};
use smudge_core::style::{ComputedText, Length, WritingDirection, lh, pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_text::{
    RichTextExt, RichTextWrapExt, SelectableExt, TextLayout, TextStyle, TextSystem, selection_scope,
};
use smudge_widgets::{LineHeights, virtual_lines};

use crate::highlight::{CodeLine, CodeSyntaxes, Highlighter};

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
/// A reactive `source` callback may read signals and memos but must not
/// write signals, flush, or clean up owners, even indirectly.
///
/// Pass a string or a reactive closure for `source`. The language name or
/// extension selects syntax colors when the `syntax-highlighting` feature
/// is enabled. An empty or unknown language displays plain monospace text.
/// Long lines scroll together horizontally unless [`CodeView::wrap`] is set.
/// Unseen lines use their unhighlighted width. As each line mounts, its
/// own computed font and any changes of advance from syntax styling can
/// widen the scrollable area.
/// Selection and copy use the source text, not the visual wrapping. Source
/// rows are delimited by LF or CRLF. A bare carriage return displays as a
/// space and is retained when copied.
///
/// The `code-view` root supplies a monospace font to its `rich-text` lines.
/// A stylesheet can change that family without replacing syntax colors.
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
                        let metrics = LineMetrics::new(!self.wrap && syntaxes.changes_metrics());
                        let observe = metrics.clone();
                        let state = Rc::new(RefCell::new(Highlights {
                            highlighter: Highlighter::new(Some(&language), &syntaxes),
                            source: None,
                            spans: Vec::new(),
                        }));
                        let text = source.clone();
                        let wrap = self.wrap;
                        let shapes = Rc::clone(&state);
                        let row = move |index| {
                            let text = text.clone();
                            let state = Rc::clone(&state);
                            CodeLine::paragraph(move || state.borrow_mut().line(text.get(), index))
                                .on_text_metrics(observe.observe(index, 0))
                                .overflow_wrap_anywhere(wrap)
                                .min_height(lh(1.0))
                                .selectable(index)
                        };
                        let width = (!wrap).then(|| {
                            let style = metrics.styles.clone();
                            let text = source.clone();
                            let widths = RefCell::new(Widths::default());
                            Value::from(move || {
                                style.with(|style| {
                                    px(style.as_ref().map_or(0.0, |style| {
                                        let source = text.get();
                                        let mut widths = widths.borrow_mut();
                                        let plain = widths.update(Rc::clone(&source), &style.base);
                                        let extra = widths.rich.measure(style, |index| {
                                            shapes.borrow_mut().line(Rc::clone(&source), index)
                                        });
                                        plain.max(extra)
                                    }))
                                })
                            })
                        });
                        let count = count.clone();
                        metrics.list(move || count.get(), width, row).grow(1.0)
                    },
                )
                .width(pct(100.0))
                .min_width(px(0.0))
                .min_height(px(0.0))
                .grow(1.0)
            },
        )
        .style_name("code-view")
        .default_stylesheet(crate::default_stylesheet())
        .column()
        .writing_direction(WritingDirection::LeftToRight)
        .width(self.width)
        .height(self.height)
        .min_width(px(0.0))
        .min_height(px(0.0))
        .into_any()
    }
}

/// The displayed font, including rules that apply inside a virtual row.
/// A common style estimates unmounted lines; the mounted window supplies
/// corrections for individual lines and the two number columns.
#[derive(Clone)]
pub(crate) struct LineMetrics {
    rows: RwSignal<Observed>,
    pub(crate) styles: Memo<Option<Rc<LineStyles>>>,
}

type Observed = BTreeMap<(usize, u8), ComputedText>;

#[derive(PartialEq)]
pub(crate) struct LineStyles {
    pub(crate) base: TextStyle,
    pub(crate) gutters: Vec<TextStyle>,
    rich: BTreeMap<usize, TextStyle>,
    heights: LineHeights,
    collapsed: bool,
}

impl LineStyles {
    fn observed(rows: &Observed, syntax: bool) -> Option<Self> {
        let mut bodies = rows
            .iter()
            .filter(|((_, column), _)| *column == 0)
            .map(|(_, text)| text);
        let mut base = bodies.next()?;
        let mut score = 1;
        for text in bodies {
            if score == 0 {
                base = text;
                score = 1;
            } else if text.same_metrics(base) {
                score += 1;
            } else {
                score -= 1;
            }
        }
        let collapsed = rows
            .values()
            .all(|text| text.size * text.line_height == 0.0);
        let stride = match base.size * base.line_height {
            0.0 => 1.0,
            stride => stride,
        };
        let mut heights = BTreeMap::<usize, f32>::new();
        let mut rich = BTreeMap::new();
        let mut gutters = Vec::new();
        for (&(row, column), text) in rows {
            let h = text.size * text.line_height;
            if column == 0 {
                if h != stride {
                    heights.insert(row, h);
                }
                if syntax || !text.same_metrics(base) {
                    rich.insert(row, TextStyle::from(text));
                }
            } else {
                if h > heights.get(&row).copied().unwrap_or(stride) {
                    heights.insert(row, h);
                }
                if !text.same_metrics(base) {
                    let style = TextStyle::from(text);
                    if !gutters.contains(&style) {
                        gutters.push(style);
                    }
                }
            }
        }
        Some(Self {
            base: TextStyle::from(base),
            heights: LineHeights::new(stride, heights),
            collapsed,
            rich,
            gutters,
        })
    }
}

impl LineMetrics {
    pub(crate) fn new(syntax: bool) -> Self {
        let rows = RwSignal::new(Observed::new());
        let read = rows.clone();
        let latest = RefCell::new(None);
        let styles = Memo::new(move || {
            if let Some(styles) = read.with(|rows| LineStyles::observed(rows, syntax)) {
                latest.replace(Some(Rc::new(styles)));
            }
            latest.borrow().clone()
        });
        Self { rows, styles }
    }

    pub(crate) fn observe(&self, index: usize, column: u8) -> impl Fn(&ComputedText) + use<> {
        let rows = self.rows.clone();
        let key = (index, column);
        Owner::on_cleanup(move || {
            rows.update(|rows| rows.remove(&key));
        });
        let rows = self.rows.clone();
        move |text| {
            if !rows.read(|rows| rows.get(&key).is_some_and(|old| old.same_metrics(text))) {
                let mut measured = text.clone();
                measured.color = smudge_core::geometry::Color::BLACK;
                rows.update(|rows| rows.insert(key, measured));
            }
        }
    }

    /// Keep one leaf listening while a sheet collapses all line heights;
    /// when the rule changes, the restored stride remounts the window.
    pub(crate) fn list<E: IntoElement>(
        self,
        count: impl Fn() -> usize + 'static,
        width: Option<Value<Length>>,
        row: impl Fn(usize) -> E + 'static,
    ) -> Element<Panel> {
        let styles = self.styles.clone();
        let collapsed = Memo::new(move || {
            styles.with(|known| known.as_ref().is_some_and(|style| style.collapsed))
        });
        let hidden = collapsed.clone();
        let count = move || {
            let len = count();
            if collapsed.get() { len.min(1) } else { len }
        };
        let height = move || {
            self.styles.with(|known| {
                known.as_ref().map_or_else(
                    || {
                        let seed = ComputedText::default();
                        LineHeights::from(seed.size * seed.line_height)
                    },
                    |style| style.heights.clone(),
                )
            })
        };
        panel()
            .column()
            .width(pct(100.0))
            .min_width(px(0.0))
            .min_height(px(0.0))
            .child(
                virtual_lines(count, height, width, row)
                    .hidden(move || hidden.get())
                    .width(pct(100.0))
                    .min_width(px(0.0))
                    .min_height(px(0.0))
                    .grow(1.0),
            )
    }
}

/// Highlighting stays lazy. Once shaped, a line with syntax-dependent
/// advances contributes its exact width even after leaving the viewport.
#[derive(Default)]
pub(crate) struct RichWidths {
    style: Option<TextStyle>,
    fonts: u64,
    known: BTreeMap<usize, f32>,
    widest: f32,
}

impl RichWidths {
    fn truncate(&mut self, keep: usize) {
        if self
            .known
            .last_key_value()
            .is_some_and(|(&index, _)| index >= keep)
        {
            self.known.split_off(&keep);
            self.widest = self.known.values().copied().fold(0.0, f32::max);
        }
    }

    pub(crate) fn measure(
        &mut self,
        styles: &LineStyles,
        mut row: impl FnMut(usize) -> CodeLine,
    ) -> f32 {
        let fonts = TextSystem::font_generation();
        if self.fonts != fonts || self.style.as_ref() != Some(&styles.base) {
            self.truncate(0);
            self.fonts = fonts;
            self.style = Some(styles.base.clone());
        }
        let mut extra = 0.0f32;
        for (&index, style) in &styles.rich {
            if style == &styles.base {
                let width = self.known.entry(index).or_insert_with(|| {
                    let spans = row(index);
                    if (style.italic && spans.upright.is_some())
                        || spans
                            .iter()
                            .any(|span| span.style.weight.is_some() || span.style.italic)
                    {
                        spans.width(style)
                    } else {
                        0.0
                    }
                });
                self.widest = self.widest.max(*width);
            } else {
                extra = extra.max(row(index).width(style));
            }
        }
        self.widest.max(extra)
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
    rich: RichWidths,
    style: Option<TextStyle>,
    fonts: u64,
}

impl Widths {
    fn update(&mut self, source: Rc<Source>, style: &TextStyle) -> f32 {
        let fonts = TextSystem::font_generation();
        let keep = if self.fonts == fonts && self.style.as_ref() == Some(style) {
            if self
                .source
                .as_ref()
                .is_some_and(|previous| Rc::ptr_eq(previous, &source))
            {
                return self.prefix_max.last().copied().unwrap_or_default();
            }
            self.source.as_ref().map_or(0, |previous| {
                source.unchanged_lines(previous, self.prefix_max.len())
            })
        } else {
            self.style = Some(style.clone());
            self.fonts = fonts;
            0
        };
        self.prefix_max.truncate(keep);
        self.rich.truncate(keep);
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
    spans: Vec<CodeLine>,
}

impl Highlights {
    fn line(&mut self, source: Rc<Source>, index: usize) -> CodeLine {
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
                return CodeLine::default();
            };
            self.spans.push(view_spans(self.highlighter.line(i, &line)));
        }
        self.spans[index].clone()
    }
}

/// Source views choose their default monospace family on the container so
/// each line can honor its actual computed font, including app overrides.
pub(crate) fn view_spans(mut spans: CodeLine) -> CodeLine {
    for span in Rc::make_mut(&mut spans.spans) {
        span.style.monospace = false;
    }
    spans
}

#[cfg(test)]
#[path = "code_view_tests.rs"]
mod tests;
