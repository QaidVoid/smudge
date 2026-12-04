use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use similar::{Algorithm, ChangeTag, TextDiff, udiff::UnifiedHunkHeader};
use smudge_core::element::{AnyElement, IntoElement, Value, show};
use smudge_core::reactive::{Get, Memo};
use smudge_core::semantics::Role;
use smudge_core::style::{Align, Length, WritingDirection, pct, px};
use smudge_core::theme::ColorToken;
use smudge_core::widget::panel;
use smudge_text::{
    FontFamily, GenericFamily, RichTextWrapExt, Span, SpanStyle, TextLayout, current_text_style,
    rich_text,
};
use smudge_widgets::{row, virtual_list_keyed, virtual_list_with_width};

use crate::highlight::{CodeSyntaxes, Highlighter};
use crate::unified_diff::{DiffKind, DiffLine, DiffParseError, parse};

/// Shows a unified line diff with line numbers and one row per source line.
///
/// Creates hunks with three lines of unchanged context. Set a source
/// language with [`DiffView::language`] to color tokens.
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
/// File headers and hunk headings appear as their own rows. When a file
/// header includes a recognized extension, it chooses the syntax grammar.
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
                let mut style = current_text_style();
                style.family = FontFamily::from(GenericFamily::Monospace);
                let height = style.size * style.line_height;
                let lines = Rc::clone(&self.lines);
                let wrap = self.wrap;
                let syntax = RefCell::new(SyntaxRows::new(&lines, self.language.as_deref()));
                let digits = lines
                    .iter()
                    .flat_map(|line| [line.old, line.new])
                    .flatten()
                    .max()
                    .unwrap_or(0)
                    .to_string()
                    .len();
                let sizes = Memo::new({
                    let lines = Rc::clone(&lines);
                    move || {
                        let gutter = TextLayout::new(&"0".repeat(digits), &style, None)
                            .size()
                            .width
                            .ceil()
                            + 12.0;
                        let content = if wrap {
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
                                    TextLayout::new(&text, &style, None).size().width
                                })
                                .fold(0.0f32, f32::max)
                        };
                        (gutter, content + 2.0 * gutter + 2.0)
                    }
                });
                let gutter = sizes.clone();
                let count = lines.len();
                let build = move |index: usize| {
                    let line = &lines[index];
                    let fill = match line.kind {
                        DiffKind::Added => ColorToken::DIFF_ADDED,
                        DiffKind::Removed => ColorToken::DIFF_REMOVED,
                        DiffKind::File | DiffKind::Hunk => ColorToken::SURFACE_HOVER,
                        DiffKind::Context => ColorToken::SURFACE,
                    };
                    let gutter = Value::from({
                        let gutter = gutter.clone();
                        move || px(gutter.get().0)
                    });
                    row()
                        .background(fill)
                        .min_height(px(height))
                        .align_items(Align::Start)
                        .child(line_number(line.old, gutter.clone(), "Old line"))
                        .child(line_number(line.new, gutter, "New line"))
                        .child(
                            rich_text(syntax.borrow_mut().row(&lines, index))
                                .overflow_wrap_anywhere(wrap)
                                .min_width(px(0.0))
                                .grow(1.0),
                        )
                };
                let view = if wrap {
                    let keys: Rc<[usize]> = (0..count).collect();
                    virtual_list_keyed(move || Rc::clone(&keys), |&i| i, height, move |&i| build(i))
                } else {
                    let sizes = sizes.clone();
                    virtual_list_with_width(move || count, height, move || px(sizes.get().1), build)
                };
                view.width(pct(100.0))
                    .height(pct(100.0))
                    .min_width(px(0.0))
                    .min_height(px(0.0))
            },
        )
        .role(Role::Group)
        .accessible_label("Unified diff")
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

    fn decorate(&self, spans: Rc<[Span]>) -> Rc<[Span]> {
        let prefix = self.prefix();
        let suffix = self.suffix();
        if prefix.is_empty() && suffix.is_empty() {
            spans
        } else {
            std::iter::once(mono_span(prefix))
                .chain(spans.iter().cloned())
                .chain((!suffix.is_empty()).then(|| mono_span(suffix)))
                .collect()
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
                    if let Some(path) = line
                        .text
                        .strip_prefix("+++ ")
                        .filter(|p| *p != "/dev/null")
                        .or_else(|| line.text.strip_prefix("--- "))
                    {
                        let path = path.split_once('\t').map_or(path, |(path, _)| path);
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

    fn row(&mut self, lines: &[Line], index: usize) -> Rc<[Span]> {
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
                    return Rc::clone(&cursor.rows[offset]);
                }
            }
        }
        line.decorate(mono(line.display().into_owned()))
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
    rows: Vec<Rc<[Span]>>,
}

impl SyntaxCursor {
    fn new(language: Option<&str>, syntaxes: &CodeSyntaxes) -> Self {
        Self {
            old: Highlighter::new(language, syntaxes),
            new: Highlighter::new(language, syntaxes),
            rows: Vec::new(),
        }
    }

    fn advance(&mut self, line: &Line) -> Rc<[Span]> {
        let text = line.display();
        let spans = match line.kind {
            DiffKind::Removed => self.old.advance(&text),
            DiffKind::Added => self.new.advance(&text),
            DiffKind::Context => {
                self.old.advance(&text);
                self.new.advance(&text)
            }
            DiffKind::File | DiffKind::Hunk => mono(text.into_owned()),
        };
        line.decorate(spans)
    }
}

fn mono_span(text: impl Into<String>) -> Span {
    Span::new(
        text,
        SpanStyle {
            monospace: true,
            ..SpanStyle::default()
        },
    )
}

fn mono(text: impl Into<String>) -> Rc<[Span]> {
    Rc::from([mono_span(text)])
}

fn line_number(value: Option<u64>, width: Value<Length>, side: &str) -> AnyElement {
    match value {
        Some(n) => rich_text(mono(n.to_string()))
            .width(width)
            .shrink(0.0)
            .text_color(ColorToken::TEXT_MUTED)
            .accessible_label(format!("{side} {n}"))
            .into_any(),
        None => panel().width(width).shrink(0.0).into_any(),
    }
}

#[cfg(test)]
#[path = "diff_view_tests.rs"]
mod tests;
