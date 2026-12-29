use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use similar::{Algorithm, ChangeTag, TextDiff, udiff::UnifiedHunkHeader};
use smudge_core::element::{AnyElement, IntoElement, Value, show};
use smudge_core::reactive::{Get, Memo, With};
use smudge_core::semantics::Role;
use smudge_core::style::{Align, Length, WritingDirection, lh, pct, px};
use smudge_core::widget::panel;
use smudge_core::widget_text::WidgetText;
use smudge_text::{RichTextExt, RichTextWrapExt, Span, SpanStyle, TextLayout, rich_text};
use smudge_widgets::row;

use crate::code_view::{LineMetrics, RichWidths, view_spans};
use crate::highlight::{CodeLine, CodeSyntaxes, Highlighter};
use crate::unified_diff::{DiffKind, DiffLine, DiffParseError, parse};

/// Shows a unified line diff with line numbers and one row per source line.
///
/// Creates hunks with three lines of unchanged context. Set a source
/// language with [`DiffView::language`] to color tokens. Unseen lines use
/// their plain width. If an individual font or syntax rule widens a line,
/// its measured width contributes to the scrollable area once it mounts.
///
/// The `diff-view` root contains `diff-line` rows marked `.added`, `.removed`,
/// `.context` or `.hunk`. Each has two `diff-line-number` gutters and a
/// `rich-text` body. A populated gutter also keeps its `rich-text` name.
///
/// ```
/// use smudge_core::style::px;
/// use smudge_markdown::diff_view;
///
/// let view = diff_view("let n = 1;\n", "let n = 2;\n")
///     .language("rust")
///     .height(px(200.0));
/// ```
pub fn diff_view(old: &str, new: &str) -> DiffView {
    let old: Vec<_> = old.split_inclusive('\n').collect();
    let new: Vec<_> = new.split_inclusive('\n').collect();
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .diff_slices(&old, &new);
    let mut lines = Vec::new();
    for hunk in diff.grouped_ops(3) {
        if hunk.is_empty() {
            continue;
        }
        lines.push(Line::from(DiffLine {
            kind: DiffKind::Hunk,
            text: &UnifiedHunkHeader::new(&hunk).to_string(),
            old: None,
            new: None,
            no_newline: false,
        }));
        lines.extend(
            hunk.iter()
                .flat_map(|op| diff.iter_changes(op))
                .map(|change| {
                    let raw = change.value();
                    let text = raw
                        .strip_suffix('\n')
                        .map_or(raw, |line| line.strip_suffix('\r').unwrap_or(line));
                    Line::from(DiffLine {
                        kind: match change.tag() {
                            ChangeTag::Equal => DiffKind::Context,
                            ChangeTag::Delete => DiffKind::Removed,
                            ChangeTag::Insert => DiffKind::Added,
                        },
                        text,
                        old: change.old_index().map(|i| i as u64 + 1),
                        new: change.new_index().map(|i| i as u64 + 1),
                        no_newline: !raw.ends_with('\n'),
                    })
                }),
        );
    }
    DiffView::new(lines)
}

/// Shows the hunks in a unified diff without comparing the original files.
///
/// File headers and hunk headings appear as their own rows. The extension of
/// the new file's name chooses the syntax grammar, or that of the old name when
/// the patch deletes the file. A timestamp after a tab is not part of the name.
/// [`DiffView::language`] overrides the choice.
/// The `diff-view`, `diff-line` and `diff-line-number` names and classes are
/// the same as for [`diff_view`], with `.file` for file header rows.
///
/// # Errors
///
/// Returns [`DiffParseError`] when a hunk is malformed or truncated.
///
/// ```
/// use smudge_markdown::diff_view_from_unified;
///
/// let view = diff_view_from_unified("@@ -1 +1 @@\n-old\n+new\n")?.wrap(true);
/// # Ok::<(), smudge_markdown::DiffParseError>(())
/// ```
pub fn diff_view_from_unified(patch: &str) -> Result<DiffView, DiffParseError> {
    Ok(DiffView::new(
        parse(patch)?.into_iter().map(Line::from).collect(),
    ))
}

/// A vertically virtualized unified diff.
///
/// Give the viewer a bounded size, through its parent or with
/// [`Self::width`] and [`Self::height`]. Long rows scroll sideways by
/// default. The wrap option keeps line numbers aligned with their source
/// rows without horizontal scrolling.
#[must_use]
pub struct DiffView {
    lines: Rc<[Line]>,
    language: Option<String>,
    wrap: bool,
    width: Value<Length>,
    height: Value<Length>,
}

impl DiffView {
    fn new(lines: Vec<Line>) -> Self {
        Self {
            lines: lines.into(),
            language: None,
            wrap: false,
            width: pct(100.0).into(),
            height: pct(100.0).into(),
        }
    }

    /// Uses this grammar for every hunk instead of looking at file names.
    /// An empty or unknown name keeps the source text monochrome.
    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    /// Wraps long source lines to the available width when enabled.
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

impl IntoElement for DiffView {
    fn into_any(self) -> AnyElement {
        show(
            || true,
            move || {
                let lines = Rc::clone(&self.lines);
                let wrap = self.wrap;
                let syntax = Rc::new(RefCell::new(SyntaxRows::new(
                    &lines,
                    self.language.as_deref(),
                )));
                let metrics = LineMetrics::new(!wrap && syntax.borrow().syntaxes.changes_metrics());
                let observe = metrics.clone();
                let styles = metrics.styles.clone();
                let style = Memo::new({
                    let styles = styles.clone();
                    move || styles.with(|known| known.as_ref().map(|s| s.base.clone()))
                });
                let digits = lines
                    .iter()
                    .flat_map(|line| [line.old, line.new])
                    .flatten()
                    .max()
                    .unwrap_or(0)
                    .to_string()
                    .len();
                let widths = Memo::new({
                    let lines = Rc::clone(&lines);
                    move || {
                        style.with(|style| {
                            let Some(style) = style else {
                                return 0.0;
                            };
                            if wrap {
                                0.0
                            } else {
                                lines
                                    .iter()
                                    .map(|line| {
                                        let text = format!(
                                            "{}{}{}",
                                            line.prefix(),
                                            line.display(),
                                            line.suffix()
                                        );
                                        TextLayout::new(&text, style, None).size().width
                                    })
                                    .fold(0.0f32, f32::max)
                            }
                        })
                    }
                });
                let sizes = Memo::new({
                    let syntax = Rc::clone(&syntax);
                    let lines = Rc::clone(&lines);
                    let rich = RefCell::new(RichWidths::default());
                    move || {
                        styles.with(|known| {
                            let Some(styles) = known else {
                                return (0.0, 0.0);
                            };
                            let gutter = std::iter::once(&styles.base)
                                .chain(&styles.gutters)
                                .map(|style| {
                                    TextLayout::new(&"0".repeat(digits), style, None)
                                        .size()
                                        .width
                                })
                                .fold(0.0f32, f32::max)
                                .ceil()
                                + 12.0;
                            let extra = if wrap {
                                0.0
                            } else {
                                rich.borrow_mut()
                                    .measure(styles, |index| syntax.borrow_mut().row(&lines, index))
                            };
                            (gutter, widths.get().max(extra) + 2.0 * gutter + 2.0)
                        })
                    }
                });
                let gutter = sizes.clone();
                let count = lines.len();
                let build = move |index: usize| {
                    let line = &lines[index];
                    let class = match line.kind {
                        DiffKind::Added => "added",
                        DiffKind::Removed => "removed",
                        DiffKind::File => "file",
                        DiffKind::Hunk => "hunk",
                        DiffKind::Context => "context",
                    };
                    let gutter = Value::from({
                        let gutter = gutter.clone();
                        move || px(gutter.get().0)
                    });
                    let body = syntax.borrow_mut().row(&lines, index);
                    let body = if body.upright.is_some() {
                        CodeLine::paragraph(move || body.clone())
                    } else {
                        rich_text(body.spans)
                    };
                    row()
                        .style_name("diff-line")
                        .class(class)
                        .align_items(Align::Start)
                        .child(line_number(
                            line.old,
                            gutter.clone(),
                            WidgetText::OLD_LINE,
                            &observe,
                            index,
                            1,
                        ))
                        .child(line_number(
                            line.new,
                            gutter,
                            WidgetText::NEW_LINE,
                            &observe,
                            index,
                            2,
                        ))
                        .child(
                            body.on_text_metrics(observe.observe(index, 0))
                                .min_height(lh(1.0))
                                .overflow_wrap_anywhere(wrap)
                                .min_width(px(0.0))
                                .grow(1.0),
                        )
                };
                let width = (!wrap).then(|| Value::from(move || px(sizes.get().1)));
                metrics.list(move || count, width, build).height(pct(100.0))
            },
        )
        .style_name("diff-view")
        .default_stylesheet(crate::default_stylesheet())
        .role(Role::Group)
        .accessible_label(|| WidgetText::DIFF.get())
        .writing_direction(WritingDirection::LeftToRight)
        .width(self.width)
        .height(self.height)
        .min_width(px(0.0))
        .min_height(px(0.0))
        .into_any()
    }
}

struct Line {
    kind: DiffKind,
    text: String,
    old: Option<u64>,
    new: Option<u64>,
    no_newline: bool,
}

impl From<DiffLine<'_>> for Line {
    fn from(line: DiffLine<'_>) -> Self {
        Self {
            kind: line.kind,
            text: line.text.to_owned(),
            old: line.old,
            new: line.new,
            no_newline: line.no_newline,
        }
    }
}

impl Line {
    fn display(&self) -> Cow<'_, str> {
        let breaks = ['\r', '\x0b', '\x0c', '\u{85}', '\u{2028}', '\u{2029}'];
        if self.text.contains(breaks) {
            Cow::Owned(self.text.replace(breaks, " "))
        } else {
            Cow::Borrowed(&self.text)
        }
    }

    fn prefix(&self) -> &'static str {
        match self.kind {
            DiffKind::Removed => "− ",
            DiffKind::Added => "+ ",
            DiffKind::Context => "  ",
            DiffKind::Hunk | DiffKind::File => "",
        }
    }

    fn suffix(&self) -> &'static str {
        if self.no_newline { "  ⏎ missing" } else { "" }
    }

    fn decorate(&self, line: CodeLine) -> CodeLine {
        let prefix = self.prefix();
        let suffix = self.suffix();
        if prefix.is_empty() && suffix.is_empty() {
            line
        } else {
            let spans = std::iter::once(plain_span(prefix))
                .chain(line.iter().cloned())
                .chain((!suffix.is_empty()).then(|| plain_span(suffix)))
                .collect();
            let upright = line.upright.map(|mask| {
                std::iter::once(false)
                    .chain(mask.iter().copied())
                    .chain((!suffix.is_empty()).then_some(false))
                    .collect()
            });
            CodeLine { spans, upright }
        }
    }
}

struct SyntaxRows {
    syntaxes: CodeSyntaxes,
    hunks: Vec<HunkSyntax>,
}

impl SyntaxRows {
    fn new(lines: &[Line], language: Option<&str>) -> Self {
        let mut inferred = None;
        let mut hunks = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            match line.kind {
                DiffKind::File if language.is_none() => {
                    let path = |mark| {
                        let path = line.text.strip_prefix(mark)?;
                        Some(path.split_once('\t').map_or(path, |(path, _)| path))
                    };
                    if let Some(path) = path("+++ ")
                        .filter(|path| *path != "/dev/null")
                        .or_else(|| path("--- "))
                    {
                        inferred = std::path::Path::new(path)
                            .extension()
                            .and_then(|ext| ext.to_str());
                    }
                }
                DiffKind::Hunk => hunks.push(HunkSyntax {
                    start: index + 1,
                    language: language.or(inferred).map(str::to_owned),
                    cursor: None,
                }),
                _ => {}
            }
        }
        Self {
            syntaxes: CodeSyntaxes::current(),
            hunks,
        }
    }

    fn row(&mut self, lines: &[Line], index: usize) -> CodeLine {
        let line = &lines[index];
        if !matches!(line.kind, DiffKind::File | DiffKind::Hunk) {
            let hunk = self.hunks.partition_point(|hunk| hunk.start <= index);
            if let Some(hunk) = hunk.checked_sub(1).and_then(|i| self.hunks.get_mut(i))
                && hunk.language.is_some()
            {
                let cursor = hunk.cursor.get_or_insert_with(|| {
                    SyntaxCursor::new(hunk.language.as_deref(), &self.syntaxes)
                });
                if cursor.new.is_active() {
                    let offset = index - hunk.start;
                    while cursor.rows.len() <= offset {
                        let line = &lines[hunk.start + cursor.rows.len()];
                        let spans = cursor.advance(line);
                        cursor.rows.push(spans);
                    }
                    return cursor.rows[offset].clone();
                }
            }
        }
        line.decorate(CodeLine::single(plain_span(line.display().into_owned())))
    }
}

struct HunkSyntax {
    start: usize,
    language: Option<String>,
    cursor: Option<SyntaxCursor>,
}

struct SyntaxCursor {
    old: Highlighter,
    new: Highlighter,
    rows: Vec<CodeLine>,
}

impl SyntaxCursor {
    fn new(language: Option<&str>, syntaxes: &CodeSyntaxes) -> Self {
        Self {
            old: Highlighter::new(language, syntaxes),
            new: Highlighter::new(language, syntaxes),
            rows: Vec::new(),
        }
    }

    fn advance(&mut self, line: &Line) -> CodeLine {
        let text = line.display();
        let spans = match line.kind {
            DiffKind::Removed => self.old.advance(&text),
            DiffKind::Added => self.new.advance(&text),
            DiffKind::Context => {
                self.old.advance(&text);
                self.new.advance(&text)
            }
            DiffKind::File | DiffKind::Hunk => CodeLine::single(plain_span(text.into_owned())),
        };
        line.decorate(view_spans(spans))
    }
}

fn plain_span(text: impl Into<String>) -> Span {
    Span::new(text, SpanStyle::default())
}

fn plain(text: impl Into<String>) -> Rc<[Span]> {
    Rc::from([plain_span(text)])
}

fn line_number(
    value: Option<u64>,
    width: Value<Length>,
    side: WidgetText,
    observe: &LineMetrics,
    index: usize,
    column: u8,
) -> AnyElement {
    match value {
        Some(n) => rich_text(plain(n.to_string()))
            .on_text_metrics(observe.observe(index, column))
            .width(width)
            .shrink(0.0)
            .style_slot("diff-line-number")
            .accessible_label(move || side.with(&[("line", &n.to_string())]))
            .into_any(),
        None => panel()
            .style_name("diff-line-number")
            .width(width)
            .shrink(0.0)
            .into_any(),
    }
}

#[cfg(test)]
#[path = "diff_view_tests.rs"]
mod tests;
