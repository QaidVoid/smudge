//! An editor for source code, made of a text area and what an app can add to
//! one.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::geometry::{Corners, Point, Rect};
use smudge_core::input::{Handled, Key, KeyEvent};
use smudge_core::paint::{GlyphRun, PaintOp};
use smudge_core::reactive::RwSignal;
use smudge_core::style::WritingDirection;
use smudge_core::theme::{ColorToken, ColorValue};
use smudge_core::widget_text::WidgetText;
use smudge_text::{
    CaretRange, Editor, Gutter, TextArea, TextAreaExt, TextLayout, TextPainter, TextStyle,
    TextSystem, text_area,
};

/// The color of the line with the caret, which the default stylesheet sets.
const CARET_LINE: ColorValue = ColorValue::Token(ColorToken("caret-line"));

/// How many shaped line numbers are kept.
const KEPT_NUMBERS: usize = 512;

type OwnKey = Box<dyn FnMut(&Editor, &KeyEvent) -> Handled>;

/// An editor for source code. Construct one with [`code_editor`].
#[must_use]
pub struct CodeEditor {
    source: RwSignal<String>,
    language: String,
    wrap: bool,
    line_numbers: bool,
    indent_width: usize,
    own_key: Option<OwnKey>,
}

/// Creates an editor for the source code in `source`.
///
/// It is a [`text_area`] with line numbers, a background behind the line with
/// the caret and keys for code. The language name or extension selects syntax
/// colors when the `syntax-highlighting` feature is enabled. An empty or
/// unknown language has none.
///
/// * Tab indents the lines that the selection touches, and Shift and Tab takes
///   the indent back.
/// * Enter keeps the indent of the line.
/// * Home goes to the first character that is no space, and from there to the
///   start of the line.
/// * Escape followed by Tab, or by Shift and Tab, moves the focus out of the
///   editor. A screen reader says so, and nothing on the screen does.
/// * A press on a line number selects the line.
///
/// [`CodeEditor::into_area`] returns the text area, which takes a size, the
/// signal of the selection and everything else a text area takes. Give a long
/// text a height, so that only the lines in sight are laid out and colored.
///
/// The style name is `code-editor`, beside `text-area`. The numbers are in its
/// `text-gutter`, and the token `--caret-line` is the color behind the line
/// with the caret. [`provide_code_theme`](crate::provide_code_theme) and
/// [`provide_code_syntaxes`](crate::provide_code_syntaxes) reach an editor as
/// they reach a [`code_view`](crate::code_view), except that a rule can only
/// change colors here. The text always reads from the left.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::style::px;
/// use smudge_markdown::code_editor;
/// use smudge_text::{CaretRange, TextAreaExt};
///
/// let source = RwSignal::new(String::from("fn main() {}\n"));
/// let selection = RwSignal::new(CaretRange::at(0));
/// let editor = code_editor(source, "rust")
///     .indent_width(2)
///     .into_area()
///     .selection(selection)
///     .height(px(320.0));
/// ```
pub fn code_editor(source: RwSignal<String>, language: impl Into<String>) -> CodeEditor {
    CodeEditor {
        source,
        language: language.into(),
        wrap: false,
        line_numbers: true,
        indent_width: 4,
        own_key: None,
    }
}

impl CodeEditor {
    /// Wraps long lines at the width of the editor instead of scrolling
    /// sideways.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Sets whether the line numbers show, which they do until this turns them
    /// off.
    pub fn line_numbers(mut self, show: bool) -> Self {
        self.line_numbers = show;
        self
    }

    /// Sets how many spaces Tab indents with, which is four until this sets
    /// it. With zero Tab moves the focus, as it does in a text area.
    pub fn indent_width(mut self, spaces: usize) -> Self {
        self.indent_width = spaces;
        self
    }

    /// Runs `handler` with the editor before the editor handles a key itself,
    /// under the rules of [`TextAreaExt::on_editor_key`].
    ///
    /// ```
    /// use smudge_core::input::{Handled, Key};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_markdown::code_editor;
    ///
    /// let source = RwSignal::new(String::new());
    /// let saved = RwSignal::new(String::new());
    /// let editor = code_editor(source, "rust").on_editor_key(move |editor, event| {
    ///     let save = matches!(&event.key, Key::Character(key) if key == "s");
    ///     if event.pressed && event.modifiers.control && save {
    ///         saved.set(editor.text());
    ///         return Handled::Yes;
    ///     }
    ///     Handled::No
    /// });
    /// ```
    pub fn on_editor_key(
        mut self,
        handler: impl FnMut(&Editor, &KeyEvent) -> Handled + 'static,
    ) -> Self {
        self.own_key = Some(Box::new(smudge_core::hot::wrap2_refs_mut(handler)));
        self
    }

    /// Returns the text area of the editor, to give it a size or anything else
    /// a text area takes.
    ///
    /// The caret is at the start of the text at first, and keeps its place
    /// when `source` is written from outside. A signal of the app with
    /// [`TextAreaExt::selection`] can tell it otherwise.
    ///
    /// The editor uses the key handler, the gutter, the drawing behind the
    /// text, the paragraph highlights and the handler of paragraph changes of
    /// the area. Setting one of these again takes away what the editor does
    /// with it.
    pub fn into_area(self) -> Element<TextArea> {
        let mut keys = Keys {
            indent_width: self.indent_width,
            own: self.own_key,
            leaves: Cell::new(None),
        };
        let area = text_area(self.source)
            .style_slot("code-editor")
            .default_stylesheet(crate::default_stylesheet())
            .writing_direction(WritingDirection::LeftToRight)
            .selection(RwSignal::new(CaretRange::at(0)))
            .wrap_lines(self.wrap)
            .paint_behind(paint_caret_line)
            .on_editor_key(move |editor, event| keys.handle(editor, event));
        let area = if self.indent_width > 0 {
            area.default_accessible_description(|| WidgetText::CODE_EDITOR_HELP.get())
        } else {
            area
        };
        let area = if self.line_numbers {
            area.gutter(line_numbers())
        } else {
            area
        };
        colored(area, &self.language)
    }
}

/// Builds the gutter with the line numbers, whose presses select the lines.
fn line_numbers() -> Gutter {
    let numbers = Rc::new(RefCell::new(Numbers::default()));
    let measured = Rc::clone(&numbers);
    Gutter::new(
        move |editor, style| {
            let mut numbers = measured.borrow_mut();
            numbers.follow(style);
            numbers.width(editor.paragraph_count())
        },
        move |painter| {
            paint_caret_line(painter);
            numbers.borrow_mut().paint(painter);
        },
    )
    .on_press(|editor, press| {
        let Some(line) = press.paragraph else {
            return Handled::No;
        };
        let range = editor.paragraph_range(line);
        let end = if line + 1 < editor.paragraph_count() {
            editor.paragraph_range(line + 1).start
        } else {
            range.end
        };
        editor.set_caret_range(CaretRange::new(range.start, end));
        Handled::Yes
    })
}

impl IntoElement for CodeEditor {
    fn into_any(self) -> AnyElement {
        self.into_area().into_any()
    }
}

/// Gives `area` the syntax colors of `language`, if there is a grammar for it.
fn colored(area: Element<TextArea>, language: &str) -> Element<TextArea> {
    #[cfg(feature = "syntax-highlighting")]
    {
        use crate::highlight::{CodeSyntaxes, LineColors};

        let Some(colors) = LineColors::new(language, &CodeSyntaxes::current()) else {
            return area;
        };
        let colors = Rc::new(RefCell::new(colors));
        let changed = Rc::clone(&colors);
        area.on_paragraphs_changed(move |_, change| {
            let mut colors = changed.borrow_mut();
            colors.replace(change.first, change.removed, change.inserted);
        })
        .paragraph_highlights(move |editor, line, out| {
            let mut colors = colors.borrow_mut();
            let text = |line| editor.text_in(editor.paragraph_range(line));
            out.extend_from_slice(colors.line(line, text));
        })
    }
    #[cfg(not(feature = "syntax-highlighting"))]
    {
        let _ = language;
        area
    }
}

/// Fills the line with the caret, in the area and in its gutter, while the
/// editor has the focus.
fn paint_caret_line(painter: &TextPainter) {
    if !painter.is_active() {
        return;
    }
    let editor = painter.editor();
    let line = editor.paragraph_at(editor.caret_range().caret);
    let (area, top) = (painter.area(), painter.origin().y);
    painter.paragraphs(|paragraph| {
        if paragraph.index() == line {
            let y0 = top + paragraph.offset().y;
            let y1 = y0 + paragraph.size().height;
            painter.push(PaintOp::FillRect {
                rect: Rect::new(area.x0, y0, area.x1, y1),
                radius: Corners::ZERO,
                brush: CARET_LINE.resolve(painter.theme()).into(),
            });
        }
    });
}

/// The shaped line numbers.
#[derive(Default)]
struct Numbers {
    style: TextStyle,
    fonts: u64,
    /// The width of one digit.
    digit: f32,
    shaped: HashMap<usize, Number>,
}

struct Number {
    width: f32,
    baseline: f32,
    runs: Vec<Arc<GlyphRun>>,
}

impl Numbers {
    /// Drops what was shaped with another font.
    fn follow(&mut self, style: &TextStyle) {
        let fonts = TextSystem::font_generation();
        if self.digit == 0.0 || self.style != *style || self.fonts != fonts {
            self.style = style.clone();
            self.fonts = fonts;
            self.digit = TextLayout::new("0", style, None).size().width;
            self.shaped.clear();
        }
    }

    /// Returns the width of the numbers of `lines` lines. Two digits have room
    /// in any case, so that a short text does not move in its tenth line.
    fn width(&self, lines: usize) -> f32 {
        let digits = lines.max(10).ilog10() + 1;
        (self.digit * digits as f32).ceil()
    }

    fn paint(&mut self, painter: &TextPainter) {
        self.follow(&TextStyle::from(painter.text()));
        if self.shaped.len() > KEPT_NUMBERS {
            self.shaped.clear();
        }
        let (end, top) = (painter.content().x1, painter.origin().y);
        painter.paragraphs(|paragraph| {
            let number = paragraph.index() + 1;
            let style = &self.style;
            let shaped = self.shaped.entry(number).or_insert_with(|| {
                let layout = TextLayout::new(&number.to_string(), style, None);
                let baseline = layout.glyph_runs().next().map_or(0.0, |run| run.baseline());
                Number {
                    width: layout.size().width,
                    baseline,
                    runs: layout.paint_runs().into_iter().map(Arc::new).collect(),
                }
            });
            let origin = Point {
                x: end - shaped.width,
                y: top + paragraph.offset().y + paragraph.baseline() - shaped.baseline,
            };
            for run in &shaped.runs {
                painter.push(PaintOp::Glyphs {
                    origin,
                    brush: painter.text().color.into(),
                    run: Arc::clone(run),
                });
            }
        });
    }
}

/// What the keys do that are other ones than in a text area.
struct Keys {
    indent_width: usize,
    own: Option<OwnKey>,
    /// Where the caret was when Escape let the next Tab leave the editor.
    leaves: Cell<Option<CaretRange>>,
}

impl Keys {
    fn handle(&mut self, editor: &Editor, event: &KeyEvent) -> Handled {
        if let Some(own) = &mut self.own
            && own(editor, event) == Handled::Yes
        {
            return Handled::Yes;
        }
        let modifiers = event.modifiers;
        if !event.pressed || event.key == Key::Other {
            return Handled::No;
        }
        let here = Some(editor.caret_range());
        let leaves = self.leaves.take() == here;
        if modifiers.control || modifiers.alt || modifiers.meta {
            return Handled::No;
        }
        match event.key {
            Key::Escape if self.indent_width > 0 && (!leaves || event.repeat) => {
                self.leaves.set(here);
                Handled::Yes
            }
            Key::Tab if self.indent_width > 0 && !leaves => {
                if modifiers.shift {
                    outdent(editor, self.indent_width);
                } else {
                    indent(editor, self.indent_width);
                }
                Handled::Yes
            }
            Key::Enter => {
                let start = editor.selection().start;
                let line = editor.paragraph_range(editor.paragraph_at(start));
                let mut text = String::from("\n");
                text.push_str(&editor.text_in(leading_space(editor, line.start..start)));
                editor.insert(&text);
                Handled::Yes
            }
            Key::Home => {
                go_home(editor, modifiers.shift);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

/// Returns the spaces and tabs that `range` begins with.
fn leading_space(editor: &Editor, range: Range<usize>) -> Range<usize> {
    let text = editor.text_in(range.clone());
    let rest = text.trim_start_matches([' ', '\t']);
    range.start..range.start + text.len() - rest.len()
}

/// Moves the caret to the first character of its line that is no space, or to
/// the start of the line when it is there already. In the later rows of a line
/// that wraps it goes to the start of the row.
fn go_home(editor: &Editor, extend: bool) {
    let before = editor.caret_range();
    if extend {
        editor.extend_to_line_start();
    } else {
        editor.move_to_line_start();
    }
    let row = editor.caret_range().caret;
    let line = editor.paragraph_range(editor.paragraph_at(row));
    let first = leading_space(editor, line.clone()).end;
    if row == line.start && before.caret != first {
        let anchor = if extend { before.anchor } else { first };
        editor.set_caret_range(CaretRange::new(anchor, first));
    }
}

/// Returns the lines that the selection touches. One in which it only ends at
/// the start is none of them.
fn touched(editor: &Editor) -> Range<usize> {
    let selection = editor.selection();
    let (first, last) = (
        editor.paragraph_at(selection.start),
        editor.paragraph_at(selection.end),
    );
    let ends_before = last > first && editor.paragraph_range(last).start == selection.end;
    first..last + usize::from(!ends_before)
}

/// Puts `width` spaces before each touched line. Empty lines among several
/// stay empty.
fn indent(editor: &Editor, width: usize) {
    let space = " ".repeat(width);
    let lines = touched(editor);
    let several = lines.len() > 1;
    let edits: Vec<_> = lines
        .map(|line| editor.paragraph_range(line))
        .filter(|line| !several || !line.is_empty())
        .map(|line| (line.start..line.start, space.as_str()))
        .collect();
    let range = editor.caret_range();
    let empty = range.anchor == range.caret;
    let moved = |at: usize| {
        let before = edits
            .iter()
            .filter(|(line, _)| line.start < at || (empty && line.start == at));
        at + before.count() * width
    };
    let selection = CaretRange::new(moved(range.anchor), moved(range.caret));
    editor.replace_ranges(&edits, selection);
}

/// Takes up to `width` spaces or one tab from the start of each touched line.
fn outdent(editor: &Editor, width: usize) {
    let edits: Vec<_> = touched(editor)
        .filter_map(|line| {
            let space = leading_space(editor, editor.paragraph_range(line));
            let text = editor.text_in(space.clone());
            let spaces = text.bytes().take(width).take_while(|byte| *byte == b' ');
            let gone = match spaces.count() {
                0 => usize::from(text.starts_with('\t')),
                spaces => spaces,
            };
            (gone > 0).then_some((space.start..space.start + gone, ""))
        })
        .collect();
    if edits.is_empty() {
        return;
    }
    let range = editor.caret_range();
    let moved = |at: usize| {
        let gone = edits
            .iter()
            .map(|(gone, _)| at.clamp(gone.start, gone.end) - gone.start);
        at - gone.sum::<usize>()
    };
    let selection = CaretRange::new(moved(range.anchor), moved(range.caret));
    editor.replace_ranges(&edits, selection);
}

#[cfg(all(test, feature = "syntax-highlighting"))]
#[path = "code_editor_tests.rs"]
mod tests;
