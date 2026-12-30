//! The editing engine behind a text input and a text area.
//!
//! [`Editor`] keeps the bound signal in step with every edit and turns its
//! layouts into the glyph runs and geometry a widget paints. It stores
//! text in a rope indexed by its line breaks, and each paragraph
//! is laid out on its own: an edit re-lays out the paragraphs it touched
//! and leaves the rest of a large document shaped as it was, so typing
//! stays cheap in a document far larger than the screen. All of parley
//! stays behind this wrapper, so a widget and a test drive the same edits
//! without touching parley types for anything but geometry.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::{Deref, Range};
use std::rc::Rc;
use std::sync::Arc;

use crop::{Rope, RopeSlice};

use parley::Cluster;
use parley::editing::Cursor;
use parley::editing::Selection as ParagraphSelection;
use parley::layout::Affinity;

use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorLink, EditorSpan, EditorState, RangeRect, editor_change,
};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::paint::GlyphRun;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{TEXT_RUN_CAP, TextAffinity, TextOffset, TextRun, TextSelection};
use smudge_core::style::WritingDirection;

use crate::a11y::text_runs;
use crate::document::TextDocument;
use crate::glyphs::highlighted_glyph_runs;
use crate::handles::copied;
use crate::input_index::{Metrics, ParagraphIndex};
use crate::layout::{
    TextLayout, caret_rect, cursor_at_point, rtl_caret_cluster, rtl_cluster_edge, rtl_line_index,
    rtl_logical_end,
};
use crate::line_breaks::flatten_line_breaks;
use crate::style::TextStyle;
use crate::system::TextSystem;
use icu_segmenter::GraphemeClusterSegmenter;

#[path = "input_touch.rs"]
mod touch;

pub(crate) use touch::{Beside, Held, Laid, Lead, beside_in, find_word, word_end_in};

/// How many bytes the undo and redo steps of one editor may hold together.
/// Older undo steps are forgotten past this, but the newest one is always
/// kept, so a text larger than the bound can still undo once.
///
/// Steps keep only the bytes the edits inserted or removed. The logical
/// limit also charges each step by the size of the text it restores, so
/// large documents keep their previous undo depth without copying text.
const HISTORY_BYTES: usize = 8 << 20;

/// Whether input methods read and edit the fields by offset. A browser gives
/// the page finished text and preedits alone, so a web build leaves the code
/// for it out.
pub(crate) const READ_BY_INPUT_METHODS: bool = cfg!(not(target_family = "wasm"));

/// How wide the highlight of a selected line break is, in font sizes.
const NEWLINE_WIDTH: f32 = 0.3;

/// How far below the baseline the composing text is underlined, in logical
/// pixels.
const UNDERLINE_OFFSET: f32 = 1.0;

/// How thick the underline under the composing text is, in logical pixels.
const UNDERLINE_THICKNESS: f32 = 1.0;

/// How far the input method area inflates around the text it bounds, in
/// font sizes, so a candidate window does not jump while the user types.
/// This assumes an average glyph advance of a bit over half a font size
/// and pads three advances.
const IME_INFLATE: f32 = 1.8;

/// A selection's fixed anchor and moving caret, as byte offsets into text.
///
/// The ends retain their direction. Use [`CaretRange::range`] when an ordered
/// range is needed. In an [`Editor`], offsets refer to [`Editor::raw_text`],
/// including any composing preedit or masking bullets.
///
/// ```
/// use smudge_text::CaretRange;
///
/// let selection = CaretRange::new(8, 3);
/// assert_eq!(selection.range(), 3..8);
/// assert_eq!(CaretRange::at(4).range(), 4..4);
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct CaretRange {
    /// The fixed end from which the selection extends, in bytes.
    pub anchor: usize,
    /// The moving end of the selection, in bytes.
    pub caret: usize,
    /// The visual side of the moving caret at a shared boundary.
    pub affinity: TextAffinity,
}

impl CaretRange {
    /// Creates a directed selection with a downstream moving caret.
    pub const fn new(anchor: usize, caret: usize) -> Self {
        Self::with_affinity(anchor, caret, TextAffinity::Downstream)
    }

    /// Creates a directed selection with the given visual side of the caret.
    pub const fn with_affinity(anchor: usize, caret: usize, affinity: TextAffinity) -> Self {
        Self {
            anchor,
            caret,
            affinity,
        }
    }

    /// Returns a collapsed caret at the byte `offset`.
    ///
    /// ```
    /// use smudge_text::CaretRange;
    /// assert_eq!(CaretRange::at(3), CaretRange::new(3, 3));
    /// ```
    pub fn at(offset: usize) -> Self {
        Self::new(offset, offset)
    }

    /// Returns the selected byte range in text order.
    ///
    /// ```
    /// use smudge_text::CaretRange;
    /// assert_eq!(CaretRange::new(8, 3).range(), 3..8);
    /// ```
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

/// One text buffer bound to a signal, over any number of paragraphs.
///
/// The editor holds the text and the selection; the signal mirrors the text
/// without any composing preedit. Every mutating method writes the signal,
/// so [`Editor::text`] and the signal always agree. A write to the signal
/// from outside is applied with [`Editor::set_text`], which replaces the
/// text and moves the caret to the end.
///
/// The editor lays out lazily and per paragraph: an edit drops the layouts
/// of the paragraphs it touched, and the next call that needs geometry
/// rebuilds them, alone. A document far larger than the screen costs an
/// edit only the work its own lines take.
///
/// # Panics
///
/// Every method that edits the text, moves the caret or reads geometry can
/// build layouts, so it runs the thread's [`TextSystem`] and panics under
/// the conditions of [`TextSystem::with`], in particular when called from
/// inside another `with` call on the same thread. No input text or edit
/// sequence panics.
pub struct Editor {
    /// The signal the text is bound to.
    value: Binding,
    /// The text of the editor, including any composing preedit.
    buffer: RefCell<Rope>,
    /// The paragraphs the buffer is cut into, with their layout caches.
    paragraphs: RefCell<ParagraphTable>,
    /// Where the selection sits.
    selection: RefCell<Selection>,
    /// The preedit an input method is composing, if one is.
    compose: RefCell<Option<Compose>>,
    /// The range of the text an input method marked as still composing,
    /// which is part of the text, unlike a preedit.
    mark: RefCell<Option<Range<usize>>>,
    /// Reports the editor's changes to a reader of the focused editor.
    link: EditorLink,
    /// Where the widget draws the text in its content box, once it has.
    drawn_at: Cell<Option<Point>>,
    /// How wide the widget draws the caret.
    caret_width: Cell<f32>,
    /// The steps undo and redo walk through.
    history: RefCell<History>,
    /// The font style the paragraphs lay out with.
    style: RefCell<TextStyle>,
    font_generation: Cell<u64>,
    /// Saved caret columns are pixels in one set of font metrics.
    metrics_revision: Cell<u32>,
    /// The width paragraphs wrap at, in logical pixels, or `None` to lay
    /// each out as one unbroken line.
    width: Cell<Option<f32>>,
    direction: Cell<WritingDirection>,
    alignment_width: Cell<Option<f32>>,
    /// How many times the editor has built or wrapped a paragraph layout,
    /// which paragraph stamps are counted against.
    builds: Cell<u64>,
    /// Whether the editor holds one line, turning every line break that
    /// reaches it into a space.
    single_line: bool,
    /// The text while the editor masks it, when it does. The buffer then
    /// holds one [`MASK`] per grapheme of it instead, which every layout,
    /// caret, selection and accessibility text runs on, so nothing but the
    /// bound signal sees the text.
    secret: RefCell<Option<String>>,
    /// Whether the editor keeps its text from the input method.
    sensitive: Cell<bool>,
    /// How many characters an edit of a person can make the text long.
    max_length: Cell<usize>,
    /// How many changes of the text, the selection or the mark there were.
    changes: Cell<u64>,
}

/// The character a masked editor shows in place of each grapheme.
const MASK: char = '\u{2022}';

/// Returns one [`MASK`] for each grapheme of `text`.
fn mask_of(text: &str) -> String {
    let count = GraphemeClusterSegmenter::new()
        .segment_str(text)
        .count()
        .saturating_sub(1);
    std::iter::repeat_n(MASK, count).collect()
}

/// Returns the byte offset in `text` where its grapheme `index` starts, or
/// the end of `text` past its last grapheme.
fn grapheme_offset(text: &str, index: usize) -> usize {
    GraphemeClusterSegmenter::new()
        .segment_str(text)
        .nth(index)
        .unwrap_or(text.len())
}

/// Returns the longest start of `text` that has no more than `room`
/// characters and cuts no grapheme.
fn fitting(text: &str, room: usize) -> &str {
    if text.len() <= room {
        return text;
    }
    let Some((end, _)) = text.char_indices().nth(room) else {
        return text;
    };
    let kept = GraphemeClusterSegmenter::new()
        .segment_str(text)
        .take_while(|&boundary| boundary <= end)
        .last();
    &text[..kept.unwrap_or(0)]
}

/// Returns how many characters `text` has.
fn characters(text: RopeSlice<'_>) -> usize {
    text.chunks().map(|chunk| chunk.chars().count()).sum()
}

/// Returns how many graphemes of `text` start before `byte`.
fn grapheme_index(text: &str, byte: usize) -> usize {
    GraphemeClusterSegmenter::new()
        .segment_str(text)
        .take_while(|&boundary| boundary < byte)
        .count()
}

/// A binding publishes either a complete string or a shared document revision.
enum Binding {
    String(RwSignal<String>),
    Document {
        signal: RwSignal<TextDocument>,
        applied: RefCell<Option<TextDocument>>,
    },
}

/// A byte-range replacement, in the real text even when it is masked.
struct Delta {
    start: usize,
    removed: String,
    inserted: String,
}

/// The selection to restore in the text on one side of an undo step.
#[derive(Clone, Copy)]
struct HistorySelection {
    selection: Selection,
    masked: bool,
    metrics_revision: u32,
}

/// One undo step, possibly containing several consecutive edits.
struct Step {
    deltas: Vec<Delta>,
    before: HistorySelection,
    after: HistorySelection,
    bytes: usize,
    logical_bytes: usize,
}

impl Delta {
    fn cost(&self) -> usize {
        size_of::<Self>() + self.removed.len() + self.inserted.len()
    }
}

impl Step {
    /// Adds a replacement after the others. One of just what the last one
    /// inserted becomes one with it, so a word that was composed letter by
    /// letter is kept once.
    fn add(&mut self, delta: Delta) {
        let last = self.deltas.pop_if(|last| {
            !delta.removed.is_empty() && last.start == delta.start && last.inserted == delta.removed
        });
        self.bytes -= last.as_ref().map_or(0, Delta::cost);
        let delta = match last {
            Some(last) => Delta {
                inserted: delta.inserted,
                ..last
            },
            None => delta,
        };
        if delta.inserted != delta.removed {
            self.bytes += delta.cost();
            self.deltas.push(delta);
        }
    }
}

/// What came of an edit of several ranges.
struct PutIn<'a> {
    deltas: Vec<Delta>,
    /// Where each text was asked to start, the text, and how many bytes of it
    /// the editor took.
    taken: Vec<(usize, &'a str, usize)>,
    /// Whether the longest text of the field cut one of them.
    cut: bool,
}

/// What kind of change an edit made, which decides the edits it groups with.
#[derive(Clone, Copy, PartialEq)]
enum EditKind {
    /// Text was typed or inserted.
    Insert,
    /// Text was deleted.
    Delete,
    /// An input method changed the text it is composing.
    Compose,
}

/// How one edit groups with the edits around it in the undo history.
#[derive(Clone, Copy, PartialEq)]
enum Grouping {
    /// Extends the open step of the same kind, and stays open.
    Joins,
    /// Starts a step that the next edit of the same kind can join, as a
    /// typed space starts the step of the word after it.
    Starts,
    /// Is a step of its own, which nothing joins.
    Alone,
}

impl Grouping {
    /// Returns how an insertion groups whose text starts with `first` and
    /// `second`.
    fn of_insert(first: Option<char>, second: Option<char>) -> Grouping {
        match (first, second) {
            (Some(single), None) if single.is_whitespace() => Grouping::Starts,
            (Some(_), None) => Grouping::Joins,
            _ => Grouping::Alone,
        }
    }
}

/// The undo and redo steps of one editor.
#[derive(Default)]
struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    bytes: usize,
    logical_bytes: usize,
    open: Option<(EditKind, Range<usize>)>,
    /// Whether the last step holds what the last input method's edit did, so
    /// that the next one can continue it.
    continues: bool,
}

impl History {
    fn close(&mut self) {
        self.open = None;
        self.continues = false;
    }

    /// Records the replacements of one edit, in the step before them when it
    /// `continues` that, and returns whether the step still changes
    /// anything.
    fn record(
        &mut self,
        deltas: impl IntoIterator<Item = Delta>,
        before: HistorySelection,
        after: HistorySelection,
        continues: bool,
        previous_len: usize,
    ) -> bool {
        for step in self.redo.drain(..) {
            self.bytes -= step.bytes;
            self.logical_bytes -= step.logical_bytes;
        }
        if continues && let Some(step) = self.undo.back_mut() {
            self.bytes -= step.bytes;
            deltas.into_iter().for_each(|delta| step.add(delta));
            step.after = after;
            if step.deltas.is_empty() {
                self.logical_bytes -= step.logical_bytes;
                self.undo.pop_back();
                return false;
            }
            self.bytes += step.bytes;
        } else {
            let logical_bytes = History::logical_cost(previous_len);
            self.logical_bytes += logical_bytes;
            let deltas: Vec<_> = deltas.into_iter().collect();
            let bytes = size_of::<Step>() + deltas.iter().map(Delta::cost).sum::<usize>();
            self.bytes += bytes;
            self.undo.push_back(Step {
                deltas,
                before,
                after,
                bytes,
                logical_bytes,
            });
            #[cfg(test)]
            SNAPSHOTS.with(|steps| steps.set(steps.get() + 1));
        }
        self.evict();
        true
    }

    fn logical_cost(len: usize) -> usize {
        len + size_of::<(String, HistorySelection)>()
    }

    fn evict(&mut self) {
        while (self.bytes > HISTORY_BYTES || self.logical_bytes > HISTORY_BYTES)
            && self.undo.len() > 1
        {
            if let Some(oldest) = self.undo.pop_front() {
                self.bytes -= oldest.bytes;
                self.logical_bytes -= oldest.logical_bytes;
            }
        }
    }
}

/// One end of a selection: a paragraph and a byte offset into its text.
///
/// The affinity says which side of the cluster at the offset the caret
/// sits on. Two anchors at the same visual boundary can carry different
/// offsets when a line break lies between them: the end of one paragraph
/// and the start of the next name the break's two sides.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Anchor {
    /// The paragraph the anchor sits in.
    paragraph: usize,
    /// The byte offset into the paragraph's text.
    index: usize,
    /// Which side of the cluster the caret sits on.
    affinity: Affinity,
}

/// The granularity a shift click extends a selection with.
///
/// A plain click, a caret move or an edit resets this to clusters. A double
/// click sets it to words, so the shift clicks that follow extend a word at
/// a time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Base {
    /// Extends by cluster.
    #[default]
    Cluster,
    /// Extends to word boundaries, with the two ends the double click made.
    Word([Anchor; 2]),
}

/// Where a selection sits, in paragraph-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Selection {
    /// The end the selection extends from.
    anchor: Anchor,
    /// The end the selection extends to.
    focus: Anchor,
    /// The granularity a shift click extends with.
    base: Base,
    /// The horizontal position the focus keeps across vertical moves, in
    /// logical pixels.
    h_pos: Option<f32>,
}

/// The preedit an input method is composing into the buffer.
struct Compose {
    /// The byte range of the buffer the preedit occupies.
    range: Range<usize>,
    /// The byte range of the input method's cursor inside the preedit,
    /// relative to its start, or `None` when the input method hides it.
    cursor: Option<(usize, usize)>,
    /// The caret affinity to restore when the input method cancels.
    insertion_affinity: Affinity,
}

/// One paragraph of an editor's buffer, with its layout cache.
struct Paragraph {
    len: usize,
    break_after: bool,
    /// Shared so a visitor can hold the layout while the table is free.
    layout: Option<Rc<TextLayout>>,
    stamp: u64,
}

impl Paragraph {
    fn entry(len: usize, break_after: bool) -> (Self, Metrics) {
        let paragraph = Self {
            len,
            break_after,
            layout: None,
            stamp: 0,
        };
        let metrics = paragraph.metrics();
        (paragraph, metrics)
    }

    fn metrics(&self) -> Metrics {
        let mut metrics = Metrics {
            bytes: self.len + usize::from(self.break_after),
            ..Metrics::default()
        };
        if let Some(layout) = &self.layout {
            let size = layout.size();
            metrics.height = f64::from(size.height);
            metrics.width = size.width;
            metrics.full_width = layout.layout.full_width();
        } else {
            metrics.missing = 1;
        }
        metrics
    }
}

/// A paragraph visited with its byte and vertical offsets.
struct PositionedParagraph<'a> {
    start: usize,
    y: f32,
    paragraph: &'a Paragraph,
}

impl Deref for PositionedParagraph<'_> {
    type Target = Paragraph;

    fn deref(&self) -> &Paragraph {
        self.paragraph
    }
}

#[derive(Default)]
struct Paragraphs(ParagraphIndex<Paragraph>);

impl Deref for Paragraphs {
    type Target = ParagraphIndex<Paragraph>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Paragraphs {
    fn iter(&self) -> impl Iterator<Item = PositionedParagraph<'_>> {
        self.positioned_from(0)
    }

    fn positioned_from(&self, index: usize) -> impl Iterator<Item = PositionedParagraph<'_>> {
        let prefix = self.prefix(index);
        let mut start = prefix.bytes;
        let mut y = prefix.height;
        self.iter_from(index).map(move |paragraph| {
            let entry = PositionedParagraph {
                start,
                y: y as f32,
                paragraph,
            };
            let metrics = paragraph.metrics();
            start += metrics.bytes;
            y += metrics.height;
            entry
        })
    }
}

/// The paragraphs that an edit replaced, for a caller that keeps something
/// for each paragraph, such as its colors or a mark beside it.
///
/// [`TextAreaExt::on_paragraphs_changed`](crate::TextAreaExt::on_paragraphs_changed)
/// reports them. `removed` paragraphs from `first` on are gone, and
/// `inserted` ones stand in their place. The paragraphs around them have the
/// same text as before, and those after them may have another index.
///
/// ```
/// use smudge_text::ParagraphChange;
///
/// fn follow(marks: &mut Vec<bool>, change: ParagraphChange) {
///     let gone = change.first..change.first + change.removed;
///     marks.splice(gone, std::iter::repeat_n(false, change.inserted));
/// }
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphChange {
    /// The index of the first paragraph that was replaced.
    pub first: usize,
    /// How many paragraphs are gone, counted before the change.
    pub removed: usize,
    /// How many paragraphs stand in their place.
    pub inserted: usize,
}

impl ParagraphChange {
    /// Returns the one change that covers this one and the `next`, which
    /// counts in the paragraphs this one left.
    fn then(self, next: ParagraphChange) -> ParagraphChange {
        let end = self.first + self.inserted;
        let reached = end.max(next.first + next.removed);
        let first = self.first.min(next.first);
        ParagraphChange {
            first,
            removed: self.first + self.removed + (reached - end) - first,
            inserted: reached - first - next.removed + next.inserted,
        }
    }
}

/// The paragraphs an editor's buffer is cut into, in text order.
#[derive(Default)]
struct ParagraphTable {
    paragraphs: Paragraphs,
    /// What was replaced since the last [`Editor::take_paragraph_change`].
    change: Option<ParagraphChange>,
}

impl ParagraphTable {
    fn start(&self, index: usize) -> usize {
        self.paragraphs.prefix(index).bytes
    }

    fn global(&self, anchor: Anchor) -> usize {
        self.start(anchor.paragraph) + anchor.index
    }

    fn locate(&self, byte: usize) -> (usize, usize) {
        let paragraph = self.index_at(byte);
        (paragraph, byte - self.start(paragraph))
    }

    fn index_at(&self, byte: usize) -> usize {
        self.paragraphs.at_byte(byte)
    }

    #[cfg(test)]
    fn rebuild(&mut self, buffer: &str) {
        self.rebuild_rope(&Rope::from(buffer));
    }

    fn rebuild_rope(&mut self, buffer: &Rope) {
        let mut entries = Vec::new();
        let mut len = 0;
        for chunk in buffer.chunks() {
            let mut rest = chunk;
            while let Some(at) = rest.find('\n') {
                entries.push(Paragraph::entry(len + at, true));
                len = 0;
                rest = &rest[at + 1..];
            }
            len += rest.len();
        }
        entries.push(Paragraph::entry(len, false));
        let previous = self.paragraphs.len();
        self.changed(0..previous, entries.len());
        self.paragraphs.0.splice(0..previous, entries.into_iter());
    }

    fn changed(&mut self, removed: Range<usize>, inserted: usize) {
        let next = ParagraphChange {
            first: removed.start,
            removed: removed.len(),
            inserted,
        };
        self.change = Some(self.change.map_or(next, |change| change.then(next)));
    }

    fn splice(&mut self, range: Range<usize>, replacement: &str) {
        let first = self.index_at(range.start);
        let last = self.index_at(range.end);
        let head = range.start - self.start(first);
        let paragraph = &self.paragraphs[last];
        let tail = (self.start(last) + paragraph.len).saturating_sub(range.end);
        let break_after = paragraph.break_after;
        let count = replacement.bytes().filter(|&byte| byte == b'\n').count() + 1;
        let mut pieces = replacement.split('\n');
        let entries = (0..count).map(|index| {
            let piece = pieces.next().expect("piece count matches iteration");
            let ending = index + 1 == count;
            let len =
                piece.len() + if index == 0 { head } else { 0 } + if ending { tail } else { 0 };
            Paragraph::entry(len, !ending || break_after)
        });
        self.changed(first..last + 1, count);
        self.paragraphs.0.splice(first..last + 1, entries);
    }
}

impl Editor {
    /// Creates an editor bound to `value`, starting empty.
    ///
    /// The text the signal holds is not read: an editor starts empty and
    /// fills when its widget applies the signal's current value. Binding
    /// `value` through a widget does that on mount.
    pub fn new(value: RwSignal<String>) -> Editor {
        Editor::with_lines(Binding::String(value), false)
    }

    /// Creates an editor of one line bound to `value`, starting empty.
    ///
    /// The editor works as [`Editor::new`] makes it, except that every line
    /// break in text that reaches it becomes one space: typed or committed
    /// text, a paste and a write through [`Editor::set_text`] alike, with a
    /// carriage return and line feed pair counted as one break. The bound
    /// signal is written with the line the editor kept. A preedit an input
    /// method is composing is shown as the method sends it, since it is not
    /// the editor's text until it commits.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{Editor, TextSystem};
    ///
    /// TextSystem::bundled_only().install();
    /// let value = RwSignal::new(String::new());
    /// let editor = Editor::single_line(value.clone());
    /// editor.paste("one\ntwo");
    /// assert_eq!(value.get(), "one two");
    /// ```
    pub fn single_line(value: RwSignal<String>) -> Editor {
        Editor::with_lines(Binding::String(value), true)
    }

    /// Creates the editor used by a document-bound area.
    pub(crate) fn document(signal: RwSignal<TextDocument>) -> Editor {
        Editor::with_lines(
            Binding::Document {
                signal,
                applied: RefCell::new(None),
            },
            false,
        )
    }

    /// Creates an empty editor bound to `value`, of one line when
    /// `single_line` is set.
    fn with_lines(value: Binding, single_line: bool) -> Editor {
        let buffer = Rope::new();
        let mut paragraphs = ParagraphTable::default();
        paragraphs.rebuild_rope(&buffer);
        Editor {
            value,
            buffer: RefCell::new(buffer),
            paragraphs: RefCell::new(paragraphs),
            selection: RefCell::new(Selection {
                anchor: START,
                focus: START,
                base: Base::Cluster,
                h_pos: None,
            }),
            compose: RefCell::new(None),
            mark: RefCell::new(None),
            link: EditorLink::default(),
            drawn_at: Cell::new(None),
            caret_width: Cell::new(0.0),
            history: RefCell::new(History::default()),
            style: RefCell::new(TextStyle::default()),
            font_generation: Cell::new(TextSystem::font_generation_untracked()),
            metrics_revision: Cell::new(0),
            width: Cell::new(None),
            direction: Cell::new(WritingDirection::default()),
            alignment_width: Cell::new(None),
            builds: Cell::new(0),
            single_line,
            secret: RefCell::new(None),
            sensitive: Cell::new(false),
            max_length: Cell::new(usize::MAX),
            changes: Cell::new(0),
        }
    }

    /// Keeps the text from the input method, or lets it read the text.
    pub(crate) fn set_sensitive(&self, sensitive: bool) {
        self.sensitive.set(sensitive);
    }

    /// Whether the text is a secret, also while a password field shows it.
    pub(crate) fn is_sensitive(&self) -> bool {
        self.sensitive.get()
    }

    /// Keeps edits of a person from making the text longer than this many
    /// characters. A text that is longer already stays, and then an edit can
    /// only make it shorter.
    pub(crate) fn set_max_length(&self, characters: usize) {
        self.max_length.set(characters);
    }

    /// Masks the text, showing one bullet per grapheme in its place, or
    /// shows it again, keeping the caret and the selection on the same
    /// graphemes.
    ///
    /// While masked, the layout, the caret, the selection and the
    /// accessibility text all hold the bullets alone, and only
    /// [`Editor::text`] and the bound signal hold the text. Copying finds
    /// nothing to copy, a word step goes to the start or the end, and word
    /// deletion takes everything before or after the caret, since a word
    /// would tell where the text breaks, and a paste and undo
    /// work as before, though a backspace takes a whole grapheme, accent and
    /// all, as there is nothing to show which part it took. A composing
    /// preedit shows as bullets too. Switching resets word-drag granularity
    /// and ends the open undo step. A multi-line editor ignores this.
    pub fn set_masked(&self, masked: bool) {
        if !self.single_line || self.is_masked() == masked {
            return;
        }
        self.change(EditorChangeKind::Selection, || self.mask(masked));
    }

    fn mask(&self, masked: bool) {
        self.cancel_compose();
        let text = self.text();
        let (anchor, focus) = {
            let selection = self.selection.borrow();
            (selection.anchor, selection.focus)
        };
        let shown = if masked { mask_of(&text) } else { text.clone() };
        let convert = |anchor: Anchor| {
            let index = if masked {
                grapheme_index(&text, anchor.index) * MASK.len_utf8()
            } else {
                grapheme_offset(&text, anchor.index / MASK.len_utf8())
            };
            Anchor { index, ..anchor }
        };
        let (anchor, focus) = (convert(anchor), convert(focus));
        *self.secret.borrow_mut() = masked.then_some(text);
        self.session(|session| {
            *session.buffer = Rope::from(shown.as_ref());
            session.table.rebuild_rope(session.buffer);
            session.selection = Selection {
                anchor,
                focus,
                base: Base::Cluster,
                h_pos: None,
            };
        });
        self.history.borrow_mut().close();
    }

    /// Returns whether the editor masks its text.
    pub fn is_masked(&self) -> bool {
        self.secret.borrow().is_some()
    }

    /// Returns the text as the editor shows it, without any composing
    /// preedit: the mask while it masks, and the text otherwise.
    pub fn shown_text(&self) -> String {
        if self.is_masked() {
            let buffer = self.buffer.borrow();
            match self.compose.borrow().as_ref() {
                Some(compose) => {
                    let mut text = String::new();
                    append_slice(&mut text, &buffer, 0..compose.range.start);
                    append_slice(&mut text, &buffer, compose.range.end..buffer.byte_len());
                    text
                }
                None => buffer.to_string(),
            }
        } else {
            self.text()
        }
    }

    /// Returns the signal the text is bound to.
    ///
    /// # Panics
    ///
    /// Panics for the editor of a
    /// [`text_area_document`](crate::text_area_document), which is bound to a
    /// document. [`Editor::text`] returns the text of either.
    pub fn value(&self) -> RwSignal<String> {
        let Binding::String(value) = &self.value else {
            panic!("the editor of a document area is bound to no string");
        };
        value.clone()
    }

    /// Applies `style` to the text the editor lays out.
    ///
    /// The next layout rebuild picks the style up. Changing the font size
    /// changes what the editor measures, so a widget applies this before it
    /// measures. When font metrics change, vertical movement resumes from
    /// the reshaped caret rather than its former horizontal position.
    pub fn set_style(&self, style: &TextStyle) {
        let mut previous = self.style.replace(style.clone());
        previous.color = style.color;
        let fonts = TextSystem::font_generation_untracked();
        let since = self.font_generation.replace(fonts);
        let found = since != fonts && (TextSystem::changed_for_all(since) || self.waits());
        let changed = found || previous != *style;
        self.invalidate_layouts(changed);
    }

    /// Whether a search looks for a font that the text lacks.
    pub(crate) fn waits(&self) -> bool {
        let table = self.paragraphs.borrow();
        (0..table.paragraphs.len()).any(|index| {
            let layout = table.paragraphs[index].layout.as_ref();
            layout.is_some_and(|layout| layout.waits)
        })
    }

    /// Returns the writing direction of the field that owns the editor.
    pub(crate) fn direction(&self) -> WritingDirection {
        self.direction.get()
    }

    /// Changes the paragraph base without touching the edit history or selection.
    pub(crate) fn set_direction(&self, direction: WritingDirection) -> bool {
        if self.direction.replace(direction) == direction {
            return false;
        }
        if direction == WritingDirection::LeftToRight {
            self.alignment_width.set(None);
        }
        self.invalidate_layouts(true);
        true
    }

    /// Aligns RTL paragraphs to the field width independently of wrapping.
    pub(crate) fn set_view_width(&self, width: f32, wrap: bool) {
        let width = width.max(0.0);
        let alignment = (self.direction() == WritingDirection::RightToLeft).then_some(width);
        self.set_widths(wrap.then_some(width), alignment);
    }

    /// Sets the width the editor wraps its lines to, in logical pixels, or
    /// `None` to lay each paragraph out as one unbroken line.
    ///
    /// An editor starts unwrapped. The paragraphs already laid out break
    /// their lines again at the new width without shaping their text again,
    /// and the caret and selection geometry follow. The same width again
    /// does nothing.
    pub fn set_wrap_width(&self, width: Option<f32>) {
        self.set_widths(width, self.alignment_width.get());
    }

    fn set_widths(&self, width: Option<f32>, alignment: Option<f32>) {
        let old_width = self.width.replace(width);
        let old_alignment = self.alignment_width.replace(alignment);
        if old_width == width && old_alignment == alignment {
            return;
        }
        self.paragraphs
            .borrow_mut()
            .paragraphs
            .0
            .update_all(|paragraph| {
                if let Some(layout) = paragraph.layout.as_mut().and_then(Rc::get_mut) {
                    layout.rebreak_editor(width, alignment);
                    self.builds.set(self.builds.get() + 1);
                    paragraph.stamp = self.builds.get();
                } else {
                    paragraph.layout = None;
                }
                paragraph.metrics()
            });
    }

    /// Returns the text of the editor, without any composing preedit.
    pub fn text(&self) -> String {
        let mut text = String::new();
        self.write_text(&mut text);
        text
    }

    /// Replaces `text` with the text of the editor, and keeps its memory, so
    /// that an edit of a long text needs no new memory for the copy.
    fn write_text(&self, text: &mut String) {
        text.clear();
        if let Some(secret) = self.secret.borrow().as_ref() {
            text.push_str(secret);
            return;
        }
        let buffer = self.buffer.borrow();
        let len = buffer.byte_len();
        let preedit = match self.compose.borrow().as_ref() {
            Some(compose) => compose.range.clone(),
            None => len..len,
        };
        text.reserve(len - preedit.len());
        append_slice(text, &buffer, 0..preedit.start);
        append_slice(text, &buffer, preedit.end..len);
    }

    /// Returns whether the editor holds no text.
    pub fn is_empty(&self) -> bool {
        let preedit = self
            .compose
            .borrow()
            .as_ref()
            .map_or(0, |compose| compose.range.len());
        self.buffer.borrow().byte_len() == preedit
    }

    /// Returns whether the editor holds exactly `text`.
    pub fn has_text(&self, text: &str) -> bool {
        if let Some(secret) = self.secret.borrow().as_ref() {
            return secret == text;
        }
        let buffer = self.buffer.borrow();
        match self.compose.borrow().as_ref() {
            Some(compose) => {
                let head = compose.range.start;
                let tail = buffer.byte_len() - compose.range.end;
                text.len() == head + tail
                    && text.is_char_boundary(head)
                    && buffer.byte_slice(..head) == text[..head]
                    && buffer.byte_slice(compose.range.end..) == text[head..]
            }
            None => *buffer == text,
        }
    }

    /// Returns the text the editor lays out, including any composing
    /// preedit: its text, or its bullets while it
    /// [masks](Editor::set_masked) them.
    pub fn raw_text(&self) -> String {
        self.buffer.borrow().to_string()
    }

    /// Returns the part `range` of [`Editor::raw_text`], without copying the
    /// rest. Both ends clamp to the text and down to character boundaries.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::Editor;
    ///
    /// let editor = Editor::new(RwSignal::new(String::new()));
    /// editor.set_text("one\ntwo");
    /// assert_eq!(editor.paragraph_count(), 2);
    /// assert_eq!(editor.paragraph_at(5), 1);
    /// assert_eq!(editor.text_in(editor.paragraph_range(1)), "two");
    /// ```
    pub fn text_in(&self, range: Range<usize>) -> String {
        let buffer = self.buffer.borrow();
        let end = rope_boundary(&buffer, range.end);
        let start = rope_boundary(&buffer, range.start).min(end);
        slice_text(buffer.byte_slice(start..end)).into_owned()
    }

    /// Returns how many paragraphs the text has. Each line break ends one, so
    /// there is always at least one.
    pub fn paragraph_count(&self) -> usize {
        self.paragraphs.borrow().paragraphs.len()
    }

    /// Returns the index of the paragraph that holds the byte `offset` of
    /// [`Editor::raw_text`], or of the last one for an offset past the text.
    pub fn paragraph_at(&self, offset: usize) -> usize {
        self.paragraphs.borrow().index_at(offset)
    }

    /// Returns where the paragraph `index` stands in [`Editor::raw_text`],
    /// without its line break. An index past the last paragraph gives the
    /// last one.
    pub fn paragraph_range(&self, index: usize) -> Range<usize> {
        let table = self.paragraphs.borrow();
        let index = index.min(table.paragraphs.len().saturating_sub(1));
        let start = table.start(index);
        start..start + table.paragraphs[index].len
    }

    /// Returns the paragraph at the height `y` of the text, or `None` above
    /// and below the text.
    pub(crate) fn paragraph_under(&self, y: f32) -> Option<usize> {
        let height = self.layout_size().height;
        (0.0..height)
            .contains(&y)
            .then(|| self.session(|session| session.paragraph_at_y(y).0))
    }

    /// Returns which paragraphs were replaced since the last call. The first
    /// call reports all of them as new.
    pub(crate) fn take_paragraph_change(&self) -> Option<ParagraphChange> {
        self.paragraphs.borrow_mut().change.take()
    }

    /// Returns a number that is another one after every change of the text or
    /// the selection.
    pub(crate) fn changes(&self) -> u64 {
        self.changes.get()
    }

    /// Compares displayed text, including preedit or masking bullets, without copying.
    pub(crate) fn has_raw_text(&self, text: &str) -> bool {
        *self.buffer.borrow() == text
    }

    /// Returns the byte range of the selection, into [`Editor::raw_text`].
    ///
    /// The range is empty and both ends equal when the caret is collapsed.
    pub fn selection(&self) -> Range<usize> {
        let paragraphs = self.paragraphs.borrow();
        let selection = self.selection.borrow();
        let anchor = paragraphs.global(selection.anchor);
        let focus = paragraphs.global(selection.focus);
        anchor.min(focus)..anchor.max(focus)
    }

    /// Returns the selection's anchor and moving caret without ordering them.
    ///
    /// Both are byte offsets into [`Editor::raw_text`], including any
    /// composing preedit or masking bullets.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{CaretRange, Editor};
    ///
    /// let editor = Editor::new(RwSignal::new(String::new()));
    /// editor.set_text("hello");
    /// editor.set_caret_range(CaretRange::new(4, 1));
    /// assert_eq!(editor.caret_range(), CaretRange::new(4, 1));
    /// ```
    pub fn caret_range(&self) -> CaretRange {
        let paragraphs = self.paragraphs.borrow();
        let selection = self.selection.borrow();
        CaretRange::with_affinity(
            paragraphs.global(selection.anchor),
            paragraphs.global(selection.focus),
            match selection.focus.affinity {
                Affinity::Upstream => TextAffinity::Upstream,
                Affinity::Downstream => TextAffinity::Downstream,
            },
        )
    }

    /// Sets the selection's fixed anchor and moving caret, preserving direction.
    ///
    /// Cancels any composing preedit before applying the offsets. Each offset
    /// is clamped to the resulting [`Editor::raw_text`] and moved down to a
    /// UTF-8 character boundary. Offsets in a masked editor count bytes of its
    /// bullets, not of the underlying text. This ends the open undo group
    /// without changing the text or adding an undo step of its own.
    /// Affinity selects the caret's visual side at a soft wrap or a change
    /// in direction; the start and end of the text use their only side.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{CaretRange, Editor};
    ///
    /// let editor = Editor::new(RwSignal::new(String::new()));
    /// editor.set_text("aéz");
    /// editor.set_caret_range(CaretRange::new(usize::MAX, 2));
    /// assert_eq!(editor.caret_range(), CaretRange::new(4, 1));
    /// ```
    pub fn set_caret_range(&self, range: CaretRange) {
        self.set_caret_affinities(range, TextAffinity::Downstream);
    }

    fn set_caret_affinities(&self, range: CaretRange, anchor_affinity: TextAffinity) {
        self.change(EditorChangeKind::Selection, || {
            self.cancel_compose();
            self.caret_move(|session| {
                session.select(range, anchor_affinity);
            });
        });
    }

    pub(crate) fn set_accessible_selection(&self, selection: TextSelection) -> bool {
        if self.is_composing() {
            return false;
        }
        self.set_caret_affinities(
            CaretRange::with_affinity(
                selection.anchor.byte,
                selection.focus.byte,
                selection.focus.affinity,
            ),
            selection.anchor.affinity,
        );
        true
    }

    /// Applies a reader's replacement as one undo step without using the
    /// clipboard or moving the original selection before recording undo.
    pub(crate) fn replace_accessible_text(&self, text: &str, whole: bool) -> bool {
        if self.is_composing() {
            return false;
        }
        let text = self.incoming(text);
        let text = text.as_ref();
        self.edit(EditKind::Insert, Grouping::Alone, |session| {
            let range = if whole {
                0..session.buffer.byte_len()
            } else {
                session.selection_range()
            };
            if range.is_empty() && text.is_empty() {
                return false;
            }
            session.put_in(range, text)
        });
        true
    }

    /// Returns whether an input method is composing text in the editor.
    pub fn is_composing(&self) -> bool {
        self.compose.borrow().is_some()
    }

    /// Returns the area the input method should anchor to, in the editor's
    /// own coordinates.
    ///
    /// This bounds the preedit while one is being composed, and the selected
    /// part of the focused line otherwise, inflated a little so a candidate
    /// window does not jump while the user types.
    pub fn ime_area(&self) -> Rect {
        let preedit = self
            .compose
            .borrow()
            .as_ref()
            .map(|compose| compose.range.clone());
        self.session(|session| {
            session.refresh_all();
            let mut area: Option<Rect> = None;
            let mut add = |rect: Rect| area = Some(area.map_or(rect, |area| area.union(rect)));
            match preedit {
                Some(range) => {
                    session.range_rects(range, EVERYWHERE, &mut add);
                    if area.is_none() {
                        // A preedit of only line breaks holds no glyphs, so
                        // the caret anchors the area instead.
                        let focus = session.selection.focus;
                        let (caret, y) = session.caret_box(focus, 0.0);
                        area = Some(Rect::new(caret.x0, caret.y0 + y, caret.x1, caret.y1 + y));
                    }
                }
                None => {
                    // Bound the selected parts of the line the focus sits
                    // on only, starting from its caret so a collapsed
                    // selection still gives the area some width.
                    let focus = session.selection.focus;
                    let (caret, y) = session.caret_box(focus, 0.0);
                    let caret = Rect::new(caret.x0, caret.y0 + y, caret.x1, caret.y1 + y);
                    let range = session.selection_range();
                    session.range_rects(range, EVERYWHERE, |rect| {
                        if rect.y0 == caret.y0 {
                            add(rect);
                        }
                    });
                    add(caret);
                }
            }
            let area = area.expect("the caret always gives the area a rectangle");
            // The caret and selection boxes span the font's content box,
            // which a small line height can push past the text's own top
            // and bottom, and an anchor outside the text means nothing to
            // an input method.
            let height = session.table.paragraphs.total().height as f32;
            let style = self.style.borrow();
            let inflate = IME_INFLATE * style.size;
            let (left, right) = match session.alignment_width {
                Some(_) => (f32::NEG_INFINITY, f32::INFINITY),
                None => (0.0, session.width.unwrap_or(f32::INFINITY)),
            };
            Rect::new(
                (area.x0 - inflate).max(left),
                area.y0.max(0.0),
                (area.x1 + inflate).min(right),
                area.y1.min(height),
            )
        })
    }

    /// Returns one rectangle per piece of the text an input method is
    /// composing, in the editor's own coordinates, for the underline drawn
    /// beneath it.
    ///
    /// The rectangles sit just below the baseline of each piece, in visual
    /// order, and the list is empty while no input method is composing.
    pub fn compose_geometry(&self) -> Vec<Rect> {
        let preedit = self
            .compose
            .borrow()
            .as_ref()
            .map(|compose| compose.range.clone());
        let Some(range) = preedit.or_else(|| self.shown_mark()) else {
            return Vec::new();
        };
        self.session(|session| {
            session.refresh_all();
            let mut rects = Vec::new();
            let first = session.table.index_at(range.start);
            for paragraph in session.table.paragraphs.positioned_from(first) {
                let start = paragraph.start;
                if start >= range.end {
                    break;
                }
                let y = paragraph.y;
                let len = paragraph.len;
                let layout = paragraph
                    .layout
                    .as_ref()
                    .expect("refresh built every layout");
                if range.start < start + len && range.end > start {
                    let mut index = range.start.max(start) - start;
                    let end = range.end.min(start + len) - start;
                    while index < end {
                        let Some(cluster) = Cluster::from_byte_index(&layout.layout, index) else {
                            break;
                        };
                        // A cluster can hold more than the byte the loop
                        // advanced to, so the next index is always at least
                        // one past the current one.
                        index = cluster.text_range().end.max(index + 1);
                        let Some(offset) = cluster.visual_offset() else {
                            continue;
                        };
                        let baseline = cluster.line().metrics().baseline;
                        let top = baseline + UNDERLINE_OFFSET;
                        rects.push(Rect::new(
                            offset,
                            top + y,
                            offset + cluster.advance(),
                            top + UNDERLINE_THICKNESS + y,
                        ));
                    }
                }
            }
            rects
        })
    }

    /// Replaces the whole text and moves the caret to the end.
    ///
    /// This is how an outside write to the bound signal reaches the editor:
    /// the user typed somewhere else, or the application replaced the value.
    /// The selection collapses at the end, because a selection into text the
    /// editor no longer has means nothing. The undo history is cleared, so
    /// undo never brings back text the application replaced, and any
    /// composition stops, because the text it was composing into is gone.
    ///
    /// Every carriage return and line feed pair, and every lone carriage
    /// return, becomes one line feed, or every line break one space in a
    /// [single-line](Editor::single_line) editor, and the bound signal is
    /// written with the text the editor kept.
    pub fn set_text(&self, text: &str) {
        let text = self.incoming(text);
        let text = text.as_ref();
        self.replace_whole(|| {
            let shown = if self.is_masked() {
                *self.secret.borrow_mut() = Some(text.to_owned());
                Cow::Owned(mask_of(text))
            } else {
                Cow::Borrowed(text)
            };
            self.reset_buffer(Rope::from(shown.as_ref()));
            self.sync_text();
        });
    }

    fn reset_buffer(&self, buffer: Rope) {
        self.session(|session| {
            *session.buffer = buffer;
            session.table.rebuild_rope(session.buffer);
            let end = session.document_end();
            session.selection = Selection {
                anchor: end,
                focus: end,
                base: Base::Cluster,
                h_pos: None,
            };
        });
        *self.history.borrow_mut() = History::default();
        *self.compose.borrow_mut() = None;
        *self.mark.borrow_mut() = None;
    }

    /// Inserts `text` at the caret, replacing the selection.
    ///
    /// Typed characters group into one undo step until the caret moves, a
    /// different edit runs, or a whitespace character starts the next step,
    /// so undo removes text a word at a time. Inserting more than one
    /// character at once, as a paste does, is a step of its own. The text
    /// may hold line breaks, which cut the document into more paragraphs. A
    /// carriage return and line feed pair, or a lone carriage return, is
    /// inserted as one line feed. A [single-line](Editor::single_line)
    /// editor inserts every line break as one space instead.
    pub fn insert(&self, text: &str) {
        let text = self.incoming(text);
        let text = text.as_ref();
        let mut chars = text.chars();
        let grouping = Grouping::of_insert(chars.next(), chars.next());
        self.edit(EditKind::Insert, grouping, |session| {
            session.put_in(session.selection_range(), text)
        });
    }

    /// Inserts `text` from a clipboard, replacing the selection, as one undo
    /// step.
    ///
    /// Line breaks in the text cut the document into more paragraphs, with
    /// a carriage return and line feed pair, or a lone carriage return,
    /// taken as one line feed. A [single-line](Editor::single_line) editor
    /// pastes every line break as one space instead, so a paste from a
    /// multi-line source lands on its one line. An empty paste inserts
    /// nothing.
    pub fn paste(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let text = self.incoming(text);
        let text = text.as_ref();
        self.edit(EditKind::Insert, Grouping::Alone, |session| {
            session.put_in(session.selection_range(), text)
        });
    }

    /// Deletes the selected text, or nothing when the caret is collapsed.
    ///
    /// This is the deletion a cut pairs with the copy, and it is an undo
    /// step of its own.
    pub fn delete_selection(&self) {
        self.edit(EditKind::Delete, Grouping::Alone, |session| {
            let range = session.selection_range();
            if range.is_empty() {
                return false;
            }
            let byte = range.start;
            session.replace(range, "", byte, true)
        });
    }

    /// Returns the selected text, or `None` when the selection is collapsed
    /// or the editor masks its text, so a copy or a cut of a masked field
    /// finds nothing.
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selection();
        if range.is_empty() || self.is_masked() {
            return None;
        }
        Some(self.buffer.borrow().byte_slice(range).to_string())
    }

    /// Shows, updates or clears the text an input method is composing.
    ///
    /// Non-empty `text` becomes the preedit, which replaces the previous
    /// preedit, and `cursor`, the byte range of the input method's cursor
    /// inside `text`, moves the caret into the preedit, or hides it when
    /// `None`. A composition that starts over a selection deletes the
    /// selection first, the way typing over it would, and that deletion is an
    /// undo step of its own. Empty `text` removes the preedit and leaves the
    /// caret where the preedit started.
    ///
    /// The preedit is not the editor's text: [`Editor::text`] leaves it out
    /// and the bound signal is not written, so a canceled or lost
    /// composition leaves the value as it was. Only [`Editor::commit`] makes
    /// composing text stick. A preedit that is shown already changes nothing, because
    /// an input method can send it again after every change that it hears of.
    ///
    /// Cursor offsets past the end of `text`, or inside one of its
    /// characters, which a broken input method could report, are clamped or
    /// snapped to the text.
    pub fn compose(&self, text: &str, cursor: Option<(usize, usize)>) {
        if text.is_empty() {
            self.cancel_compose();
            return;
        }
        let (text, cursor) = self.shown_preedit(text, cursor);
        if self.shows_preedit(&text, cursor) {
            return;
        }
        let kind = if self.is_composing() || self.selection().is_empty() {
            EditorChangeKind::Selection
        } else {
            EditorChangeKind::Text
        };
        self.change(kind, || self.show_preedit(&text, cursor));
    }

    /// Returns `text` as the editor shows it while it is composed, with `cursor` on
    /// whole characters of that. A masked editor shows a bullet for each grapheme.
    fn shown_preedit<'a>(
        &self,
        text: &'a str,
        cursor: Option<(usize, usize)>,
    ) -> (Cow<'a, str>, Option<(usize, usize)>) {
        let cursor =
            cursor.map(|(anchor, focus)| (char_boundary(text, anchor), char_boundary(text, focus)));
        if !self.is_masked() {
            return (Cow::Borrowed(text), cursor);
        }
        let bullets = |byte| grapheme_index(text, byte) * MASK.len_utf8();
        (
            Cow::Owned(mask_of(text)),
            cursor.map(|(anchor, focus)| (bullets(anchor), bullets(focus))),
        )
    }

    /// Returns whether the composition already shows `text` and `cursor`.
    fn shows_preedit(&self, text: &str, cursor: Option<(usize, usize)>) -> bool {
        self.compose.borrow().as_ref().is_some_and(|compose| {
            let buffer = self.buffer.borrow();
            compose.cursor == cursor && buffer.byte_slice(compose.range.clone()) == *text
        })
    }

    fn show_preedit(&self, text: &str, cursor: Option<(usize, usize)>) {
        *self.mark.borrow_mut() = None;
        if !self.is_composing() {
            self.history.borrow_mut().continues = false;
            // The platform clears the preedit with an empty text right
            // before it commits, so the selection has to go when the
            // composition starts: a selection kept for a cancel to restore
            // would come back right before the commit and stay next to the
            // committed text.
            self.delete_selection();
        }
        self.session(|session| {
            let (replaced, start, insertion_affinity) =
                if let Some(previous) = self.compose.borrow_mut().as_ref() {
                    let range = previous.range.clone();
                    session.buffer.replace(range.clone(), text);
                    let start = range.start;
                    (range, start, previous.insertion_affinity)
                } else {
                    let start = session.selection_range().start;
                    session.buffer.replace(start..start, text);
                    (start..start, start, session.selection.focus.affinity)
                };
            let range = start..start + text.len();
            *self.compose.borrow_mut() = Some(Compose {
                range: range.clone(),
                cursor,
                insertion_affinity,
            });
            session.table.splice(replaced, text);
            let (anchor, focus) = match cursor {
                Some((anchor, focus)) => (start + anchor, start + focus),
                None => (start, start),
            };
            let anchor = session.cursor_anchor(anchor);
            let focus = session.cursor_anchor(focus);
            session.selection = Selection {
                anchor,
                focus,
                base: Base::Cluster,
                h_pos: None,
            };
        });
    }

    /// Removes the preedit of the running composition, if there is one.
    fn cancel_compose(&self) {
        if !self.is_composing() {
            return;
        }
        self.change(EditorChangeKind::Selection, || {
            self.session(|session| {
                let Some(compose) = self.compose.borrow_mut().take() else {
                    return;
                };
                let range = compose.range;
                session.buffer.replace(range.clone(), "");
                session.table.splice(range.clone(), "");
                let caret = session.anchor_at(
                    range.start,
                    compose.insertion_affinity == Affinity::Upstream,
                );
                session.selection = Selection {
                    anchor: caret,
                    focus: caret,
                    base: Base::Cluster,
                    h_pos: None,
                };
            });
        });
    }

    /// Ends whatever an input method is composing: a preedit goes, and
    /// marked text stays as ordinary text.
    pub(crate) fn end_composition(&self) {
        self.cancel_compose();
        if self.mark.borrow().is_some() {
            self.change(EditorChangeKind::Selection, || {
                *self.mark.borrow_mut() = None;
            });
        }
    }

    /// Applies an input method's edit as one change, whose offsets fit the
    /// text, as the app has checked.
    ///
    /// The edits from the start of a composition to its end are one undo
    /// step. An edit outside one groups the way typing and deleting do.
    pub(crate) fn apply_edit(&self, edit: &EditorEdit) {
        let kind = if edit.replace.is_empty() {
            EditorChangeKind::Selection
        } else {
            EditorChangeKind::Text
        };
        self.change(kind, || {
            self.cancel_compose();
            let selected = self.editor_span().selection();
            let before = self.history_selection();
            let starts = self.selection();
            let previous_len = self.committed_len();
            let marked = self.mark.take();

            let PutIn { deltas, taken, cut } = self.put_in_all(&edit.replace);
            let place = |at| self.placed(&taken, at);
            let mark = edit
                .composing
                .as_ref()
                .map(|mark| place(mark.start)..place(mark.end))
                .filter(|_| !cut);
            let selection = (place(edit.selection.0), place(edit.selection.1));
            let moved = selection != selected || !edit.replace.is_empty();
            if moved {
                self.select_text(selection, &edit.replace);
            }

            for delta in &deltas {
                self.report(delta, true);
            }
            let mut history = self.history.borrow_mut();
            let batch = edit.continues && history.continues;
            history.continues = batch;
            let open = history.open.clone();
            let composing = matches!(open, Some((EditKind::Compose, _)));
            if deltas.is_empty() {
                let ends = if composing { mark != marked } else { moved };
                if ends {
                    history.open = None;
                }
                *self.mark.borrow_mut() = mark;
                return;
            }
            let (kind, mut grouping) = if marked.is_some() || mark.is_some() {
                (EditKind::Compose, Grouping::Joins)
            } else if deltas.iter().all(|delta| delta.inserted.is_empty()) {
                (EditKind::Delete, Grouping::Joins)
            } else {
                let mut inserted = deltas.iter().flat_map(|delta| delta.inserted.chars());
                (
                    EditKind::Insert,
                    Grouping::of_insert(inserted.next(), inserted.next()),
                )
            };
            if edit.alone {
                grouping = Grouping::Alone;
            }
            let joins = grouping == Grouping::Joins
                && match kind {
                    EditKind::Compose => composing && marked.is_some(),
                    _ => open == Some((kind, starts)),
                };
            let kept = history.record(
                deltas,
                before,
                self.history_selection(),
                batch || joins,
                previous_len,
            );
            let open = match kind {
                EditKind::Compose => mark.is_some(),
                _ => true,
            };
            let open = open && grouping != Grouping::Alone;
            history.open = (kept && open).then(|| (kind, self.selection()));
            history.continues = kept;
            drop(history);
            *self.mark.borrow_mut() = mark;
            self.sync_text();
        });
    }

    /// Puts as much of each text as the editor still takes in the place of its
    /// range. The ranges are of the text itself, in order and without overlap.
    fn put_in_all<'a>(&self, replace: &'a [(Range<usize>, impl AsRef<str>)]) -> PutIn<'a> {
        let mut cut = false;
        let mut taken = Vec::with_capacity(replace.len());
        let deltas = self.session(|session| {
            let mut deltas = Vec::new();
            let new = replace.iter().map(|(_, new)| new.as_ref().len()).sum();
            let mut room = session.room(replace.iter().map(|(range, _)| range.clone()), new);
            let (mut asked, mut landed, mut kept) = (0, 0, 0);
            for (range, new) in replace {
                let new = new.as_ref();
                asked += range.start - kept;
                landed += range.start - kept;
                kept = range.end;
                let incoming = self.incoming(new);
                let text = fitting(&incoming, room);
                cut |= text.len() < incoming.len();
                if room < usize::MAX {
                    room -= text.chars().count();
                }
                deltas.extend(session.replace_text(landed..landed + range.len(), text));
                taken.push((asked, new, text.len()));
                asked += new.len();
                landed += text.len();
            }
            deltas
        });
        PutIn { deltas, taken, cut }
    }

    /// Returns where the byte `at` of the text that was asked for stands in
    /// the text that came of it.
    fn placed(&self, taken: &[(usize, &str, usize)], at: usize) -> usize {
        taken.iter().fold(at, |placed, &(start, new, len)| {
            let inside = at.saturating_sub(start).min(new.len());
            let kept = if inside == new.len() {
                len
            } else {
                let before = &new[..char_boundary(new, inside)];
                self.incoming(before).len().min(len)
            };
            placed - inside + kept
        })
    }

    /// Replaces several ranges of the text at once and then selects
    /// `selection`, as one undo step of its own.
    ///
    /// The ranges count in [`Editor::raw_text`] as it is before the call, and
    /// the selection in the text as it is with all of `edits` in it. Undo
    /// brings back the text and the selection from before.
    ///
    /// The other rules are those of every edit. A composing preedit goes
    /// first, so the ranges count without it. Line breaks are kept as
    /// [`Editor::insert`] keeps them. A field with a longest text takes the
    /// texts in order, as far as they fit, and the selection keeps its place
    /// beside what came of them. In a masked editor all offsets count bytes
    /// of the bullets.
    ///
    /// No range is invalid. Offsets clamp to the text and down to character
    /// boundaries, the order of the ranges does not matter, and one that
    /// begins inside another begins where that one ends. Texts that go to the
    /// same place keep the order of `edits`.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{CaretRange, Editor};
    ///
    /// let list = RwSignal::new(String::new());
    /// let editor = Editor::new(list.clone());
    /// editor.set_text("milk\nbread");
    /// editor.replace_ranges(&[(0..0, "- "), (5..5, "- ")], CaretRange::new(0, 6));
    /// assert_eq!(list.get(), "- milk\n- bread");
    /// assert_eq!(editor.selected_text().as_deref(), Some("- milk"));
    ///
    /// editor.undo();
    /// assert_eq!(list.get(), "milk\nbread");
    /// ```
    pub fn replace_ranges(&self, edits: &[(Range<usize>, &str)], selection: CaretRange) {
        let kind = if edits.is_empty() {
            EditorChangeKind::Selection
        } else {
            EditorChangeKind::Text
        };
        self.change(kind, || {
            self.cancel_compose();
            let before = self.history_selection();
            let previous_len = self.committed_len();
            let edits = self.edits_of_text(edits);
            let ends = self.ends_in_text(&edits, selection);
            let PutIn { deltas, taken, .. } = self.put_in_all(&edits);
            let [anchor, caret] = ends.map(|at| self.shown_offset(self.placed(&taken, at)));
            let selection = CaretRange::with_affinity(anchor, caret, selection.affinity);
            self.session(|session| session.select(selection, TextAffinity::Downstream));
            for delta in &deltas {
                self.move_mark(delta, true);
                self.report(delta, true);
            }
            let changed = !deltas.is_empty();
            let mut history = self.history.borrow_mut();
            if changed {
                let after = self.history_selection();
                history.record(deltas, before, after, false, previous_len);
            }
            history.close();
            drop(history);
            if changed {
                self.sync_text();
            }
        });
    }

    /// Returns `edits` of the buffer as edits of the text itself, in order
    /// and without overlap.
    fn edits_of_text<'a>(&self, edits: &[(Range<usize>, &'a str)]) -> Vec<(Range<usize>, &'a str)> {
        self.session(|session| {
            let mut edits: Vec<_> = edits
                .iter()
                .map(|(range, new)| {
                    let start = rope_boundary(session.buffer, range.start);
                    let end = rope_boundary(session.buffer, range.end);
                    (start..end, *new)
                })
                .collect();
            edits.sort_by_key(|(range, _)| range.start);
            let mut kept = 0;
            for (range, _) in &mut edits {
                let start = range.start.max(kept);
                kept = range.end.max(start);
                *range = session.real_range(start..kept);
            }
            edits
        })
    }

    /// Returns the ends of `selection` as bytes of the text itself with
    /// `edits` in it. The selection of a masked editor counts in bullets.
    fn ends_in_text(&self, edits: &[(Range<usize>, &str)], selection: CaretRange) -> [usize; 2] {
        let ends = [selection.anchor, selection.caret];
        let Some(mut text) = self.secret.borrow().clone() else {
            return ends;
        };
        for (range, new) in edits.iter().rev() {
            text.replace_range(range.clone(), new);
        }
        ends.map(|at| grapheme_offset(&text, at / MASK.len_utf8()))
    }

    /// Selects from the first to the second byte of `selection` in the text.
    /// A caret at the end of a text `replaced` put in stays on the line of
    /// that text.
    fn select_text(&self, selection: (usize, usize), replaced: &[(Range<usize>, String)]) {
        let (anchor, focus) = (
            self.shown_offset(selection.0),
            self.shown_offset(selection.1),
        );
        let typed = replaced.iter().any(|(_, new)| !new.is_empty());
        self.session(|session| {
            let upstream = typed
                && focus > 0
                && !session
                    .buffer
                    .byte_slice(..focus)
                    .chars()
                    .next_back()
                    .is_some_and(crate::line_breaks::is_line_break);
            let focus_at = session.anchor_at(focus, upstream);
            session.selection = Selection {
                anchor: if anchor == focus {
                    focus_at
                } else {
                    session.anchor_at(anchor, false)
                },
                focus: focus_at,
                base: Base::Cluster,
                h_pos: None,
            };
        });
    }

    /// Commits `text` from an input method, replacing any preedit with it.
    ///
    /// A commit can arrive while the preedit is still showing, in which case
    /// the committed text takes its place, or after the platform already
    /// cleared it, in which case it is inserted at the caret. The committed
    /// text groups for undo like typed text: one character joins the word
    /// around it, and longer text is a step of its own. An empty commit only
    /// removes the preedit.
    pub fn commit(&self, text: &str) {
        if text.is_empty() {
            self.cancel_compose();
            return;
        }
        self.insert(text);
    }

    /// Deletes one grapheme before the caret, or the selection.
    ///
    /// A backspace before a combining mark takes the mark off first, and one
    /// after a line break joins the two lines. Repeated deletes group into
    /// one undo step until the caret moves or a different edit runs.
    pub fn backspace(&self) {
        self.edit(EditKind::Delete, Grouping::Joins, |session| {
            let range = session.selection_range();
            if !range.is_empty() {
                let byte = range.start;
                return session.replace(range, "", byte, true);
            }
            let focus = session.selection.focus;
            let Some(range) = session.backspace_range(focus) else {
                return false;
            };
            let byte = range.start;
            session.replace(range, "", byte, false)
        });
    }

    /// Deletes one word before the caret, or the selection, as one undo step.
    pub fn backspace_word(&self) {
        self.edit(EditKind::Delete, Grouping::Alone, |session| {
            let range = session.selection_range();
            if !range.is_empty() {
                let byte = range.start;
                return session.replace(range, "", byte, true);
            }
            let focus = session.selection.focus;
            let Some(start) = session.word_before(focus) else {
                return false;
            };
            let end = session.table.global(focus);
            if start >= end {
                return false;
            }
            let byte = start;
            session.replace(byte..end, "", byte, false)
        });
    }

    /// Deletes one grapheme after the caret, or the selection.
    ///
    /// A delete before a line break joins the two lines. Repeated deletes
    /// group into one undo step until the caret moves or a different edit
    /// runs.
    pub fn delete(&self) {
        self.edit(EditKind::Delete, Grouping::Joins, |session| {
            let range = session.selection_range();
            if !range.is_empty() {
                let byte = range.start;
                return session.replace(range, "", byte, true);
            }
            let focus = session.selection.focus;
            let Some(range) = session.forward_delete_range(focus) else {
                return false;
            };
            let byte = range.start;
            session.replace(range, "", byte, false)
        });
    }

    /// Deletes one word after the caret, or the selection, as one undo step.
    pub fn delete_word(&self) {
        self.edit(EditKind::Delete, Grouping::Alone, |session| {
            let range = session.selection_range();
            if !range.is_empty() {
                let byte = range.start;
                return session.replace(range, "", byte, true);
            }
            let focus = session.selection.focus;
            let start = session.table.global(focus);
            let Some(end) = session.word_after(focus) else {
                return false;
            };
            if start >= end {
                return false;
            }
            let byte = start;
            session.replace(byte..end, "", byte, false)
        });
    }

    /// Undoes the last undo step, restoring the text and the selection from
    /// before it, or does nothing when there is none.
    ///
    /// Nothing is undone while an input method is composing, because the
    /// composition owns the text around the caret until it commits, and also
    /// not where it would make the text longer than the field takes.
    pub fn undo(&self) {
        if self.is_composing() {
            return;
        }
        if !self.leads_within(self.history.borrow().undo.back(), false) {
            return;
        }
        self.change(EditorChangeKind::Text, || {
            let Some(mut step) = self.history.borrow_mut().undo.pop_back() else {
                return;
            };
            step.after = self.history_selection();
            let replaced = History::logical_cost(self.committed_len());
            self.restore(&step, false);
            let mut history = self.history.borrow_mut();
            history.logical_bytes = history.logical_bytes - step.logical_bytes + replaced;
            step.logical_bytes = replaced;
            history.redo.push(step);
            history.close();
            drop(history);
            self.sync_text();
        });
    }

    /// Redoes the last undone step, or does nothing when there is none.
    ///
    /// Any edit after an undo discards the steps it could have redone.
    pub fn redo(&self) {
        if self.is_composing() {
            return;
        }
        if !self.leads_within(self.history.borrow().redo.last(), true) {
            return;
        }
        self.change(EditorChangeKind::Text, || {
            let Some(mut step) = self.history.borrow_mut().redo.pop() else {
                return;
            };
            step.before = self.history_selection();
            let replaced = History::logical_cost(self.committed_len());
            self.restore(&step, true);
            let mut history = self.history.borrow_mut();
            history.logical_bytes = history.logical_bytes - step.logical_bytes + replaced;
            step.logical_bytes = replaced;
            history.undo.push_back(step);
            history.close();
            history.evict();
            drop(history);
            self.sync_text();
        });
    }

    /// Returns whether there is a `step` whose text the field still takes.
    fn leads_within(&self, step: Option<&Step>, forward: bool) -> bool {
        let Some(step) = step else { return false };
        let most = self.max_length.get();
        if most == usize::MAX {
            return true;
        }
        let characters = |text: &String| text.chars().count();
        let removed: usize = step.deltas.iter().map(|it| characters(&it.removed)).sum();
        let inserted: usize = step.deltas.iter().map(|it| characters(&it.inserted)).sum();
        let (goes, comes) = if forward {
            (removed, inserted)
        } else {
            (inserted, removed)
        };
        comes <= goes || self.session(|session| session.characters()) + comes - goes <= most
    }

    /// Moves the caret one grapheme to the left, in visual order.
    pub fn move_left(&self) {
        self.caret_move(|session| session.move_horizontally(false, false));
    }

    /// Moves the caret one grapheme to the right, in visual order.
    pub fn move_right(&self) {
        self.caret_move(|session| session.move_horizontally(true, false));
    }

    /// Moves the caret one word to the left, in visual order.
    pub fn move_word_left(&self) {
        self.caret_move(|session| session.move_word(false, false));
    }

    /// Moves the caret one word to the right, in visual order.
    pub fn move_word_right(&self) {
        self.caret_move(|session| session.move_word(true, false));
    }

    /// Moves the caret one visual line up, keeping its horizontal position.
    pub fn move_up(&self) {
        self.caret_move(|session| session.move_lines(-1, false));
    }

    /// Moves the caret one visual line down, keeping its horizontal position.
    pub fn move_down(&self) {
        self.caret_move(|session| session.move_lines(1, false));
    }

    /// Moves the caret `lines` visual lines down, or up when negative,
    /// keeping its horizontal position where the move can.
    pub fn move_lines(&self, lines: isize) {
        self.caret_move(|session| session.move_lines(lines, false));
    }

    /// Moves the caret to the start of the text.
    pub fn move_to_start(&self) {
        self.caret_move(|session| session.move_to_edge(false, false));
    }

    /// Moves the caret to the end of the text.
    pub fn move_to_end(&self) {
        self.caret_move(|session| session.move_to_edge(true, false));
    }

    /// Moves the caret to the start of the visual line it sits on.
    ///
    /// A paragraph wrapped over several lines moves within the wrapped line,
    /// not to the start of the paragraph.
    pub fn move_to_line_start(&self) {
        self.caret_move(|session| session.move_to_line_edge(false, false));
    }

    /// Moves the caret to the end of the visual line it sits on.
    ///
    /// The end of a wrapped line sits after the space the line broke at, on
    /// the same line.
    pub fn move_to_line_end(&self) {
        self.caret_move(|session| session.move_to_line_edge(true, false));
    }

    /// Moves the selection focus one grapheme to the left.
    pub fn extend_left(&self) {
        self.caret_move(|session| session.move_horizontally(false, true));
    }

    /// Moves the selection focus one grapheme to the right.
    pub fn extend_right(&self) {
        self.caret_move(|session| session.move_horizontally(true, true));
    }

    /// Moves the selection focus one word to the left.
    pub fn extend_word_left(&self) {
        self.caret_move(|session| session.move_word(false, true));
    }

    /// Moves the selection focus one word to the right.
    pub fn extend_word_right(&self) {
        self.caret_move(|session| session.move_word(true, true));
    }

    /// Moves the selection focus one visual line up.
    pub fn extend_up(&self) {
        self.caret_move(|session| session.move_lines(-1, true));
    }

    /// Moves the selection focus one visual line down.
    pub fn extend_down(&self) {
        self.caret_move(|session| session.move_lines(1, true));
    }

    /// Moves the selection focus `lines` visual lines down, or up when
    /// negative.
    pub fn extend_lines(&self, lines: isize) {
        self.caret_move(|session| session.move_lines(lines, true));
    }

    /// Moves the selection focus to the start of the text.
    pub fn extend_to_start(&self) {
        self.caret_move(|session| session.move_to_edge(false, true));
    }

    /// Moves the selection focus to the end of the text.
    pub fn extend_to_end(&self) {
        self.caret_move(|session| session.move_to_edge(true, true));
    }

    /// Moves the selection focus to the start of the visual line it sits
    /// on.
    pub fn extend_to_line_start(&self) {
        self.caret_move(|session| session.move_to_line_edge(false, true));
    }

    /// Moves the selection focus to the end of the visual line it sits on.
    pub fn extend_to_line_end(&self) {
        self.caret_move(|session| session.move_to_line_edge(true, true));
    }

    /// Selects the whole text.
    pub fn select_all(&self) {
        self.caret_move(|session| {
            let end = session.document_end();
            session.selection = Selection {
                anchor: START,
                focus: end,
                base: Base::Cluster,
                h_pos: None,
            };
        });
    }

    /// Places the caret at the point, in the editor's own coordinates.
    ///
    /// The coordinates are relative to the top left of the text, which a
    /// widget gets by subtracting where it draws the text from the pointer
    /// position. A point below the last line places the caret at the end of
    /// its paragraph, and one past a line's end places it at that line's
    /// end.
    pub fn move_to_point(&self, x: f32, y: f32) {
        self.caret_move(|session| {
            let target = session.point_anchor(x, y);
            session.set_focus(target, false);
        });
    }

    /// Moves the selection focus to the point, in the editor's own
    /// coordinates, keeping the anchor where it was.
    ///
    /// The extension follows the granularity a double or triple click left
    /// the selection at: by cluster after a plain drag, and by word after a
    /// double click.
    pub fn extend_to_point(&self, x: f32, y: f32) {
        self.caret_move(|session| session.extend_to_point(x, y));
    }

    /// Selects the word under the point, in the editor's own coordinates.
    pub fn select_word_at_point(&self, x: f32, y: f32) {
        self.caret_move(|session| session.select_word_at_point(x, y));
    }

    /// Returns the rectangle of the caret, `width` logical pixels wide, in
    /// the editor's own coordinates, or `None` when there is no caret.
    ///
    /// A caret an input method hid, by composing without a cursor, is none.
    pub fn cursor_geometry(&self, width: f32) -> Option<Rect> {
        self.caret_layout(width, false).map(|(caret, _, _)| caret)
    }

    /// Returns the caret rectangle, the line's left edge, and whether to
    /// draw the caret. A hidden RTL preedit supplies a scroll target without
    /// drawing a caret there.
    pub(crate) fn field_caret(&self, width: f32) -> Option<(Rect, f32, bool)> {
        self.caret_layout(width, self.direction() == WritingDirection::RightToLeft)
    }

    fn caret_layout(&self, width: f32, follow_hidden: bool) -> Option<(Rect, f32, bool)> {
        let hidden = self
            .compose
            .borrow()
            .as_ref()
            .filter(|compose| compose.cursor.is_none())
            .map(|compose| compose.range.clone());
        if hidden.is_some() && !follow_hidden {
            return None;
        }
        self.session(|session| {
            if let Some(range) = hidden.as_ref() {
                let mut last = None;
                session.range_rects(range.clone(), EVERYWHERE, |piece| last = Some(piece));
                if let Some(piece) = last {
                    let x = (piece.x0 + piece.x1) * 0.5;
                    let middle = (piece.y0 + piece.y1) * 0.5;
                    let (paragraph, y) = session.paragraph_at_y(middle);
                    let left = session.line_left(paragraph, middle - y);
                    return Some((Rect::new(x, piece.y0, x, piece.y1), left, false));
                }
            }
            let focus = session.selection.focus;
            let (caret, y) = session.caret_box(focus, width);
            let left = session.line_left(focus.paragraph, (caret.y0 + caret.y1) * 0.5);
            Some((
                Rect::new(caret.x0, caret.y0 + y, caret.x1, caret.y1 + y),
                left,
                hidden.is_none(),
            ))
        })
    }

    /// Returns one rectangle per selected piece of a line, in the editor's
    /// own coordinates.
    ///
    /// A collapsed selection yields no rectangles.
    pub fn selection_geometry(&self) -> Vec<Rect> {
        let mut rects = Vec::new();
        self.selection_rects(EVERYWHERE, &mut rects);
        rects
    }

    /// Fills `out` with the rectangles of [`Editor::selection_geometry`]
    /// that meet the vertical range `visible`, in the editor's own
    /// coordinates, after clearing it.
    ///
    /// A painter that shows part of a tall document passes the range it
    /// shows and keeps `out` between frames, so a selection over the whole
    /// document neither walks nor allocates past what is on screen.
    pub(crate) fn selection_rects(&self, visible: (f32, f32), out: &mut Vec<Rect>) {
        out.clear();
        self.session(|session| {
            let range = session.selection_range();
            if !range.is_empty() {
                session.range_rects(range, visible, |rect| out.push(rect));
            }
        });
    }

    /// Returns the width and height of the laid out text.
    ///
    /// The width is the longest paragraph, and the height is the sum of
    /// every paragraph's lines.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`].
    pub fn layout_size(&self) -> Size {
        self.size(false)
    }

    /// Measures scrolling extent, including hanging spaces and selected
    /// paragraph breaks in RTL fields.
    pub(crate) fn scroll_size(&self) -> Size {
        self.size(self.alignment_width.get().is_some())
    }

    fn size(&self, include_whitespace: bool) -> Size {
        self.session(|session| {
            session.refresh_all();
            let paragraphs = &session.table.paragraphs;
            let total = paragraphs.total();
            let mut size = Size {
                width: total.width,
                height: total.height as f32,
            };
            if !include_whitespace {
                return size;
            }
            size.width = size.width.max(total.full_width);
            let range = session.selection_range();
            if range.is_empty() {
                return size;
            }
            let first = session.table.index_at(range.start);
            for paragraph in paragraphs.positioned_from(first) {
                let start = paragraph.start;
                if start >= range.end {
                    break;
                }
                let end = start + paragraph.len;
                let layout = paragraph
                    .layout
                    .as_ref()
                    .expect("refresh built every layout");
                if paragraph.break_after
                    && range.contains(&end)
                    && let Some(line) = layout.layout.lines().next_back()
                {
                    size.width = size
                        .width
                        .max(line.metrics().advance + session.style.size * NEWLINE_WIDTH);
                }
                if range.start < end {
                    let local = range.start.saturating_sub(start)..range.end.min(end) - start;
                    for line in layout
                        .layout
                        .lines()
                        .take_while(|line| line.text_range().start < local.end)
                    {
                        let cue = crate::layout::rtl_break_cue(&line, &local);
                        size.width = size.width.max(line.metrics().advance + cue);
                    }
                }
            }
            size
        })
    }

    /// Converts the laid out text into glyph runs, in paint order, that count
    /// from the top left corner of the text box.
    ///
    /// A widget that paints a large document walks [`Editor::paragraphs`]
    /// instead and builds the runs of the paragraphs it shows, so an edit
    /// elsewhere does not rebuild them.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`], in particular
    /// when called from inside another `with` call on the same thread.
    pub fn paint_runs(&self) -> Vec<GlyphRun> {
        self.session(|session| {
            session.refresh_all();
            let mut runs = Vec::new();
            for paragraph in session.table.paragraphs.iter() {
                let layout = paragraph
                    .layout
                    .as_ref()
                    .expect("refresh built every layout");
                let y = paragraph.y;
                runs.extend(layout.paint_runs().into_iter().map(|mut run| {
                    run.glyphs.iter_mut().for_each(|glyph| glyph.y += y);
                    run.ink_bounds = run.ink_bounds.translated(Point { x: 0.0, y });
                    run
                }));
            }
            runs
        })
    }

    /// Walks the editor's laid out paragraphs, top to bottom, handing each
    /// to `f`.
    ///
    /// A painter walks these to build its glyph runs one paragraph at a
    /// time: each paragraph carries a stamp that changes when its layout
    /// does, so a cache keyed on the stamp rebuilds only the paragraphs an
    /// edit touched, and a painter that shows part of the text builds the
    /// paragraphs it shows alone.
    ///
    /// `f` may read the editor, including [`Editor::layout_size`],
    /// [`Editor::selection_geometry`] and a nested walk, and gets the
    /// answers it would get outside the walk. It must not change the text,
    /// the style or the wrap width, because the paragraphs the rest of the
    /// walk visits are then unspecified.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`]. `f` runs
    /// outside that call, so it may use the text system itself.
    pub fn paragraphs(&self, f: impl FnMut(EditorParagraph<'_>)) {
        self.visible_paragraphs(EVERYWHERE, f);
    }

    /// Walks paragraphs whose vertical extents meet the visible rows.
    pub(crate) fn visible_paragraphs(
        &self,
        visible: (f32, f32),
        mut f: impl FnMut(EditorParagraph<'_>),
    ) {
        let (mut index, mut before) = self.session(|session| {
            session.refresh_all();
            let paragraphs = &session.table.paragraphs;
            let first = paragraphs.at_y(visible.0).saturating_sub(1);
            (first, paragraphs.prefix(first))
        });
        loop {
            let table = self.paragraphs.borrow();
            let y = before.height as f32;
            if index >= table.paragraphs.len() || y > visible.1 {
                break;
            }
            let paragraph = &table.paragraphs[index];
            let Some(layout) = paragraph.layout.clone() else {
                break;
            };
            let stamp = paragraph.stamp;
            let metrics = paragraph.metrics();
            drop(table);
            let start = before.bytes;
            let at = index;
            index += 1;
            before.bytes += metrics.bytes;
            before.height += metrics.height;
            if y + layout.size().height < visible.0 {
                continue;
            }
            f(EditorParagraph {
                layout: &layout,
                aligned: self.alignment_width.get().is_some(),
                index: at,
                start,
                stamp,
                y,
            });
        }
    }

    /// Returns the editor's text as a screen reader reads it: its runs, a
    /// run per stretch of each laid out line with the paragraphs stacked
    /// from `origin` in the widget's content box, and the selection as
    /// places in the text the runs hold, which is the buffer, preedit
    /// included. Affinity distinguishes visual positions at bidi boundaries
    /// and wrapped lines.
    ///
    /// Every paragraph break contributes one zero-width line feed. RTL
    /// fields place it in its own run at the selected break's painted edge.
    /// A paragraph with no text has a run of its own for its caret.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`].
    pub(crate) fn accessible_text(&self, origin: Point) -> (Vec<TextRun>, TextSelection) {
        self.session(|session| session.refresh_all());
        let buffer = self.buffer.borrow();
        let table = self.paragraphs.borrow();
        let selection = self.selection.borrow();
        let mut runs = Vec::new();
        let count = table.paragraphs.len();
        let alignment = self.alignment_width.get();
        for (index, paragraph) in table.paragraphs.iter().enumerate() {
            let layout = paragraph
                .layout
                .as_ref()
                .expect("refresh built every layout");
            let end = paragraph.start + paragraph.len;
            let top = origin.y + paragraph.y;
            let first = runs.len();
            runs.extend(
                text_runs(
                    &layout.layout,
                    &slice_text(buffer.byte_slice(paragraph.start..end)),
                    Point {
                        x: origin.x,
                        y: top,
                    },
                    None,
                    &[],
                )
                .into_iter()
                .map(|run| TextRun {
                    start: run.start + paragraph.start,
                    ..run
                }),
            );
            let height = layout.size().height;
            let last = index + 1 == count;
            let has_text = runs.len() > first;
            let room = runs
                .last()
                .is_some_and(|run| run.character_lengths.len() < TEXT_RUN_CAP);
            if !last && has_text && room && alignment.is_none() {
                let run = runs.last_mut().expect("the paragraph made a run");
                let width = run.bounds.width();
                run.text.push('\n');
                run.character_lengths.push(1);
                run.character_positions.push(width);
                run.character_widths.push(0.0);
            } else if !(last && has_text) {
                let before = runs[first..].last();
                let left = if let Some(width) = alignment
                    && let Some(line) = layout.layout.lines().next_back()
                {
                    origin.x + rtl_paragraph_break_x(line.metrics(), width, paragraph.len == 0)
                } else {
                    before.map_or(origin.x + alignment.unwrap_or(0.0), |run| {
                        if run.right_to_left {
                            run.bounds.x0
                        } else {
                            run.bounds.x1
                        }
                    })
                };
                let (row_top, row_bottom) =
                    before.map_or((top, top + height), |run| (run.bounds.y0, run.bounds.y1));
                let (text, characters) = if last {
                    (String::new(), Vec::new())
                } else {
                    (String::from("\n"), vec![1])
                };
                let count = characters.len();
                runs.push(TextRun {
                    start: end,
                    text,
                    character_lengths: characters,
                    word_starts: if has_text || count == 0 {
                        Vec::new()
                    } else {
                        vec![0]
                    },
                    character_positions: vec![0.0; count],
                    character_widths: vec![0.0; count],
                    bounds: Rect::new(left, row_top, left, row_bottom),
                    right_to_left: alignment.is_some()
                        || (!has_text && self.direction() == WritingDirection::RightToLeft),
                    continues_line: has_text,
                });
            }
        }
        let offset = |mut anchor: Anchor| {
            if alignment.is_some() {
                let paragraph = &table.paragraphs[anchor.paragraph];
                let layout = paragraph
                    .layout
                    .as_ref()
                    .expect("refresh built every layout");
                let cursor = Cursor::from_byte_index(&layout.layout, anchor.index, anchor.affinity);
                anchor.index = cursor.index();
                anchor.affinity = cursor.affinity();
            }
            TextOffset {
                byte: table.global(anchor),
                affinity: match anchor.affinity {
                    Affinity::Upstream => TextAffinity::Upstream,
                    Affinity::Downstream => TextAffinity::Downstream,
                },
            }
        };
        let ends = TextSelection {
            anchor: offset(selection.anchor),
            focus: offset(selection.focus),
        };
        (runs, ends)
    }

    /// Returns `text` with its line breaks as the editor keeps them: every
    /// break one space in a single-line editor, and every carriage return
    /// turned into a line feed otherwise.
    fn incoming<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.single_line {
            if text.contains(crate::line_breaks::is_line_break) {
                Cow::Owned(flatten_line_breaks(text))
            } else {
                Cow::Borrowed(text)
            }
        } else {
            normalize_breaks(text)
        }
    }

    /// Subscribes to external replacement without tracking the writeback.
    pub(crate) fn track_binding(&self) {
        match &self.value {
            Binding::String(value) => value.with(|_| ()),
            Binding::Document { signal, .. } => signal.with(|_| ()),
        }
    }

    /// Applies a binding replacement, ignoring the editor's own writeback.
    pub(crate) fn synchronize_binding(&self) -> bool {
        match &self.value {
            Binding::String(value) => {
                let replacement = value.read(|text| (!self.has_text(text)).then(|| text.clone()));
                let Some(replacement) = replacement else {
                    return false;
                };
                self.set_text(&replacement);
            }
            Binding::Document { signal, applied } => {
                let replacement = signal.read(|document| {
                    (applied.borrow().as_ref() != Some(document)).then(|| document.clone())
                });
                let Some(mut replacement) = replacement else {
                    return false;
                };
                if replacement.has_cr {
                    let normalized = normalize_breaks(&replacement.to_string()).into_owned();
                    replacement = TextDocument::normalized(Rope::from(normalized.as_str()));
                    signal.set(replacement.clone());
                }
                self.replace_whole(|| self.reset_buffer(replacement.rope.clone()));
                *applied.borrow_mut() = Some(replacement);
            }
        }
        true
    }

    /// Publishes a committed edit. A document revision shares the rope root.
    fn sync_text(&self) {
        match &self.value {
            Binding::String(value) => {
                if !value.read(|current| self.has_text(current)) {
                    value.update(|text| self.write_text(text));
                }
            }
            Binding::Document { signal, applied } => {
                let document = TextDocument::normalized(self.buffer.borrow().clone());
                *applied.borrow_mut() = Some(document.clone());
                signal.set(document);
            }
        }
    }

    /// Records one replacement, joining the open undo step when appropriate.
    fn edit(&self, kind: EditKind, grouping: Grouping, f: impl FnOnce(&mut Session<'_>) -> bool) {
        let mut f = Some(f);
        self.edit_dyn(kind, grouping, &mut |session| {
            f.take().is_some_and(|f| f(session))
        });
    }

    /// The part of [`Editor::edit`] that is compiled once for every edit.
    fn edit_dyn(
        &self,
        kind: EditKind,
        grouping: Grouping,
        f: &mut dyn FnMut(&mut Session<'_>) -> bool,
    ) {
        self.change(EditorChangeKind::Text, || {
            self.cancel_compose();
            let starts = self.selection();
            let before = self.history_selection();
            let previous_len = self.committed_len();
            let continues = grouping == Grouping::Joins
                && self
                    .history
                    .borrow()
                    .open
                    .as_ref()
                    .is_some_and(|(open, ended)| *open == kind && *ended == starts);
            let (_, delta) = self.in_session(f);
            let Some(delta) = delta else { return };
            self.move_mark(&delta, true);
            self.report(&delta, true);
            let mut history = self.history.borrow_mut();
            history.record(
                [delta],
                before,
                self.history_selection(),
                continues,
                previous_len,
            );
            history.open = (grouping != Grouping::Alone).then(|| (kind, self.selection()));
            history.continues = false;
            drop(history);
            self.sync_text();
        });
    }

    /// Runs `mutate` as one change that a reader of the focused editor hears
    /// about. Every change of the text, the selection or the mark runs in
    /// one. The reader can edit before `mutate` runs, and then an input
    /// method's edit does not run at all.
    fn change(&self, kind: EditorChangeKind, mutate: impl FnOnce()) {
        self.changes.set(self.changes.get().wrapping_add(1));
        if READ_BY_INPUT_METHODS {
            editor_change(&mut &*self, kind, |_| {
                if kind == EditorChangeKind::Text {
                    self.link.replaced(0..0, 0);
                }
                mutate();
            });
        } else {
            mutate();
        }
    }

    /// Tells a reader of the focused editor what one replacement changed. A
    /// tap no longer offers to paste what was copied before it.
    fn report(&self, delta: &Delta, forward: bool) {
        copied(false);
        if READ_BY_INPUT_METHODS {
            let (removed, inserted) = if forward {
                (&delta.removed, &delta.inserted)
            } else {
                (&delta.inserted, &delta.removed)
            };
            let range = delta.start..delta.start + removed.len();
            self.link.replaced(range, inserted.len());
        }
    }

    /// Runs `replace`, which puts another text in the place of the whole one,
    /// and tells a reader of the focused editor where the two differ.
    fn replace_whole(&self, replace: impl FnOnce()) {
        self.change(EditorChangeKind::Text, || {
            let before = (READ_BY_INPUT_METHODS && self.link.is_read()).then(|| self.text());
            replace();
            if let Some(before) = before {
                let (range, len) = difference(&before, &self.text());
                self.link.replaced(range, len);
            }
        });
    }

    /// Moves the mark along with a replacement of the text. Text put in at
    /// one of its ends stays outside it, and it ends when all of its text is
    /// replaced.
    fn move_mark(&self, delta: &Delta, forward: bool) {
        let (removed, inserted) = if forward {
            (delta.removed.len(), delta.inserted.len())
        } else {
            (delta.inserted.len(), delta.removed.len())
        };
        let replaced = delta.start..delta.start + removed;
        let after = replaced.start + inserted;
        let mut mark = self.mark.borrow_mut();
        *mark = mark.take().and_then(|mark| {
            let covered =
                !replaced.is_empty() && replaced.start <= mark.start && mark.end <= replaced.end;
            if covered {
                return None;
            }
            let start = if mark.start < replaced.start
                || (mark.start == replaced.start && !replaced.is_empty())
            {
                mark.start
            } else if mark.start <= replaced.end {
                after
            } else {
                mark.start - removed + inserted
            };
            let end = if mark.end <= replaced.start {
                mark.end
            } else if mark.end < replaced.end {
                replaced.start
            } else {
                mark.end - removed + inserted
            };
            (start < end).then_some(start..end)
        });
    }

    /// Returns where the byte `at` of the text stands in the buffer, which
    /// may hold bullets for it and a preedit beside it.
    fn shown_offset(&self, at: usize) -> usize {
        let at = match self.secret.borrow().as_ref() {
            Some(secret) => grapheme_index(secret, at) * MASK.len_utf8(),
            None => at,
        };
        match self.compose.borrow().as_ref() {
            Some(compose) if at > compose.range.start => at.saturating_add(compose.range.len()),
            _ => at,
        }
    }

    /// Returns the byte of the text that stands at `shown` in the buffer. A
    /// place inside a preedit is the byte the preedit starts at.
    pub(crate) fn text_offset(&self, shown: usize) -> usize {
        let at = match self.compose.borrow().as_ref() {
            Some(compose) if shown >= compose.range.end => shown - compose.range.len(),
            Some(compose) => shown.min(compose.range.start),
            None => shown,
        };
        match self.secret.borrow().as_ref() {
            Some(secret) => grapheme_offset(secret, at / MASK.len_utf8()),
            None => at,
        }
    }

    /// Records where the widget draws the text in its content box, which its
    /// scrolling and its alignment decide.
    pub(crate) fn caret_width(&self) -> f32 {
        self.caret_width.get()
    }

    pub(crate) fn set_caret_width(&self, width: f32) {
        self.caret_width.set(width);
    }

    pub(crate) fn draw_at(&self, origin: Point) {
        self.drawn_at.set(Some(origin));
    }

    fn shown_mark(&self) -> Option<Range<usize>> {
        let mark = self.mark.borrow().clone()?;
        let [mark, _] = self.shown_ranges(mark);
        Some(mark)
    }

    /// Returns where a range of the text that is not empty stands in the
    /// buffer, with every bullet it has a part of. It stands in two places
    /// when a preedit cuts it, and one of them is empty when none does.
    fn shown_ranges(&self, range: Range<usize>) -> [Range<usize>; 2] {
        let Range { start, end } = match self.secret.borrow().as_ref() {
            Some(secret) => {
                let first = grapheme_index(secret, range.start + 1).saturating_sub(1);
                let last = grapheme_index(secret, range.end);
                first * MASK.len_utf8()..last * MASK.len_utf8()
            }
            None => range,
        };
        match self.compose.borrow().as_ref() {
            Some(compose) => {
                let (at, len) = (compose.range.start, compose.range.len());
                [
                    start.min(at)..end.min(at),
                    start.max(at) + len..end.max(at) + len,
                ]
            }
            None => [start..end, end..end],
        }
    }

    fn committed_len(&self) -> usize {
        self.secret
            .borrow()
            .as_ref()
            .map_or_else(|| self.buffer.borrow().byte_len(), String::len)
    }

    fn history_selection(&self) -> HistorySelection {
        HistorySelection {
            selection: *self.selection.borrow(),
            masked: self.is_masked(),
            metrics_revision: self.metrics_revision.get(),
        }
    }

    /// Replays one step in forward order for redo or backward order for undo.
    fn restore(&self, step: &Step, forward: bool) {
        self.session(|session| {
            if forward {
                for delta in &step.deltas {
                    session.replay(delta, true);
                    self.move_mark(delta, true);
                    self.report(delta, true);
                }
            } else {
                for delta in step.deltas.iter().rev() {
                    session.replay(delta, false);
                    self.move_mark(delta, false);
                    self.report(delta, false);
                }
            }
            let saved = if forward { step.after } else { step.before };
            session.selection = session.convert_selection(saved);
            if saved.metrics_revision != self.metrics_revision.get() {
                session.selection.h_pos = None;
            }
        });
    }

    /// Lets `f` act on the editor's text, paragraph table and selection.
    fn session<R>(&self, f: impl FnOnce(&mut Session<'_>) -> R) -> R {
        self.in_session(f).0
    }

    fn in_session<R>(&self, f: impl FnOnce(&mut Session<'_>) -> R) -> (R, Option<Delta>) {
        let mut buffer = self.buffer.borrow_mut();
        let mut table = self.paragraphs.borrow_mut();
        let style = self.style.borrow();
        let mut secret = self.secret.borrow_mut();
        let mut session = Session {
            secret: secret.as_mut(),
            buffer: &mut buffer,
            table: &mut table,
            style: &style,
            width: self.width.get(),
            direction: self.direction.get(),
            alignment_width: self.alignment_width.get(),
            builds: &self.builds,
            max_length: self.max_length.get(),
            selection: *self.selection.borrow(),
            delta: None,
        };
        let result = f(&mut session);
        *self.selection.borrow_mut() = session.selection;
        (result, session.delta)
    }

    /// Runs a caret move, which ends the open undo step: text typed after
    /// the caret moved is a step of its own, even where the caret came back
    /// to.
    fn caret_move(&self, f: impl FnOnce(&mut Session<'_>)) {
        let mut f = Some(f);
        self.caret_move_dyn(&mut |session| {
            if let Some(f) = f.take() {
                f(session);
            }
        });
    }

    /// The part of [`Editor::caret_move`] that is compiled once for every move.
    fn caret_move_dyn(&self, f: &mut dyn FnMut(&mut Session<'_>)) {
        self.change(EditorChangeKind::Selection, || {
            self.session(f);
            self.history.borrow_mut().close();
        });
    }

    /// A new coordinate system invalidates the horizontal target, including
    /// targets saved before an undo or redo, without walking the history.
    fn invalidate_layouts(&self, metrics_changed: bool) {
        if metrics_changed {
            self.metrics_revision
                .set(self.metrics_revision.get().wrapping_add(1));
            self.selection.borrow_mut().h_pos = None;
        }
        self.paragraphs
            .borrow_mut()
            .paragraphs
            .0
            .update_all(|paragraph| {
                paragraph.layout = None;
                paragraph.metrics()
            });
    }
}

/// The text as an input method edits it: what the bound signal holds, also
/// while the editor masks it, without a preedit and with the marked text.
impl EditorState for Editor {
    fn editor_link(&self) -> &EditorLink {
        &self.link
    }

    fn editor_span(&self) -> EditorSpan {
        let preedit = self
            .compose
            .borrow()
            .as_ref()
            .map_or(0, |compose| compose.range.len());
        let len = match self.secret.borrow().as_ref() {
            Some(secret) => secret.len(),
            None => self.buffer.borrow().byte_len() - preedit,
        };
        let shown = self.caret_range();
        let selection = (
            self.text_offset(shown.anchor),
            self.text_offset(shown.caret),
        );
        EditorSpan::new(len, selection, self.mark.borrow().clone()).unwrap_or_default()
    }

    fn editor_boundary(&self, byte: usize) -> bool {
        if let Some(secret) = self.secret.borrow().as_ref() {
            return secret.is_char_boundary(byte);
        }
        let shown = self.shown_offset(byte);
        let buffer = self.buffer.borrow();
        shown <= buffer.byte_len() && buffer.is_char_boundary(shown)
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        if range.start > range.end
            || !self.editor_boundary(range.start)
            || !self.editor_boundary(range.end)
        {
            return;
        }
        if let Some(secret) = self.secret.borrow().as_ref() {
            visit(&secret[range]);
            return;
        }
        let buffer = self.buffer.borrow();
        let mut read = |range: Range<usize>| {
            buffer.byte_slice(range).chunks().for_each(&mut *visit);
        };
        match self.compose.borrow().as_ref() {
            Some(compose) => {
                let (start, len) = (compose.range.start, compose.range.len());
                read(range.start.min(start)..range.end.min(start));
                read(range.start.max(start) + len..range.end.max(start) + len);
            }
            None => read(range),
        }
    }

    fn editor_multiline(&self) -> bool {
        !self.single_line
    }

    fn editor_sensitive(&self) -> bool {
        self.sensitive.get()
    }

    fn editor_max_length(&self) -> Option<usize> {
        let most = self.max_length.get();
        (most < usize::MAX).then_some(most)
    }

    fn caret_affinity(&self) -> TextAffinity {
        match self.selection.borrow().focus.affinity {
            Affinity::Upstream => TextAffinity::Upstream,
            Affinity::Downstream => TextAffinity::Downstream,
        }
    }

    fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
        let origin = self.drawn_at.get()?;
        let upstream = at.affinity == TextAffinity::Upstream;
        let shown = self.shown_offset(at.byte);
        let width = self.caret_width.get();
        let (caret, y) = self.session(|session| {
            let anchor = session.anchor_at(shown, upstream);
            session.caret_box(anchor, width)
        });
        let left = caret_left(
            caret.x0 + origin.x,
            width,
            self.direction() == WritingDirection::RightToLeft,
        );
        Some(Rect::new(
            left,
            caret.y0 + y + origin.y,
            left + width,
            caret.y1 + y + origin.y,
        ))
    }

    fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
        let Some(origin) = self.drawn_at.get() else {
            return;
        };
        let [before, after] = self.shown_ranges(range);
        let whole = before.is_empty() || after.is_empty();
        self.session(|session| {
            for (shown, first) in [(before, true), (after, false)] {
                if shown.is_empty() {
                    continue;
                }
                session.directed_rects(shown, |mut piece| {
                    piece.rect = piece.rect.translated(origin);
                    piece.contains_start &= whole || first;
                    piece.contains_end &= whole || !first;
                    out.push(piece);
                });
            }
        });
    }

    fn offset_at(&self, point: Point) -> Option<TextOffset> {
        let origin = self.drawn_at.get()?;
        let (shown, affinity) = self.session(|session| {
            let anchor = session.point_anchor(point.x - origin.x, point.y - origin.y);
            (session.table.global(anchor), anchor.affinity)
        });
        Some(TextOffset {
            byte: self.text_offset(shown),
            affinity: match affinity {
                Affinity::Upstream => TextAffinity::Upstream,
                Affinity::Downstream => TextAffinity::Downstream,
            },
        })
    }
}

/// Returns the part of `old` that has to go, and the length of what comes in
/// its place, to make it `new`.
fn difference(old: &str, new: &str) -> (Range<usize>, usize) {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut start = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    let ends = a[start..].iter().rev().zip(b[start..].iter().rev());
    let mut same = ends.take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - same) {
        same -= 1;
    }
    (start..old.len() - same, new.len() - same - start)
}

/// Returns the bytes of the character that ends `line` and starts another
/// line in the same paragraph, when one does, and how wide the selection
/// paints it.
fn separator<B: parley::Brush>(line: &parley::Line<'_, B>) -> Option<(Range<usize>, f32)> {
    line.runs().find_map(|run| {
        let mut clusters = run.visual_clusters();
        let bytes = clusters
            .find(|cluster| cluster.is_hard_line_break())?
            .text_range();
        let metrics = run.font_metrics();
        Some((bytes, (metrics.ascent + metrics.descent) * 0.25))
    })
}

/// Returns the left edge of a caret of `width` drawn at the text position `x` of the
/// content box. Right-to-left text runs away from the caret to the left, so
/// there it stands before the position, but never outside the box.
pub(crate) fn caret_left(x: f32, width: f32, rtl: bool) -> f32 {
    if rtl && x > 0.0 {
        (x - width).max(0.0)
    } else {
        x
    }
}

/// A vertical range that every rectangle meets.
const EVERYWHERE: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);

/// The anchor the caret starts at in an empty document.
const START: Anchor = Anchor {
    paragraph: 0,
    index: 0,
    affinity: Affinity::Downstream,
};

/// One laid out paragraph of an editor.
pub struct EditorParagraph<'a> {
    /// The paragraph's layout.
    layout: &'a TextLayout,
    /// Whether the lines are aligned to the width of a right-to-left field.
    aligned: bool,
    /// How many paragraphs come before this one.
    index: usize,
    /// The paragraph's first byte offset in the editor's raw text.
    start: usize,
    /// The editor's build count when the layout was built, which changes
    /// when the paragraph is laid out again.
    stamp: u64,
    /// The paragraph's offset from the top of the text, in logical pixels.
    y: f32,
}

impl EditorParagraph<'_> {
    /// Returns how many paragraphs come before this one.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Returns where the paragraph stands in [`Editor::raw_text`], without
    /// its line break.
    pub fn byte_range(&self) -> Range<usize> {
        self.start..self.start + self.layout.layout.text_len()
    }

    /// Hands `visit` the rectangles that cover the text of `range` in this
    /// paragraph, one or more for each line it wraps into, relative to the
    /// top left of the text as [`EditorParagraph::offset`] is.
    ///
    /// The offsets are those of [`Editor::raw_text`]. The parts of `range`
    /// outside the paragraph have no rectangle, and neither does an empty
    /// range.
    pub fn range_rects(&self, range: Range<usize>, mut visit: impl FnMut(Rect)) {
        let bytes = self.byte_range();
        let within = |at: usize| at.clamp(bytes.start, bytes.end) - bytes.start;
        let local = within(range.start)..within(range.end);
        if local.start < local.end {
            local_rects(&self.layout.layout, local, self.aligned, |area| {
                if area.width() > 0.0 {
                    visit(area.translated(self.offset()));
                }
            });
        }
    }

    /// Returns how far the baseline of the first line lies below the top of
    /// the paragraph, in logical pixels, to set other text beside it.
    pub fn baseline(&self) -> f32 {
        let first = self.layout.layout.lines().next();
        first.map_or(0.0, |line| line.metrics().baseline)
    }

    /// Returns the stamp the paragraph's layout was built under, which
    /// changes when the paragraph is laid out again.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Returns where the paragraph's top left corner sits, relative to the
    /// top left of the text, in logical pixels.
    pub fn offset(&self) -> Point {
        Point { x: 0.0, y: self.y }
    }

    /// Returns the width and height of the laid out paragraph in logical
    /// pixels.
    pub fn size(&self) -> Size {
        self.layout.size()
    }

    /// Converts the paragraph into glyph runs, in paint order, that count from
    /// its top left corner.
    pub fn paint_runs(&self) -> Vec<GlyphRun> {
        self.layout.paint_runs()
    }

    /// Converts this paragraph into glyph runs with the color that
    /// paragraph-local ranges give each, or `None` for the text around them.
    ///
    /// Later intersecting highlights win. A cluster or ligature crossing a
    /// boundary receives one color as a whole, without changing its layout.
    pub(crate) fn highlighted_paint_runs(
        &self,
        highlights: &[(Range<usize>, Color)],
    ) -> Vec<(Arc<GlyphRun>, Option<Color>)> {
        highlighted_glyph_runs(&self.layout.layout, highlights)
    }
}

/// The state one operation on an editor acts on.
///
/// The operation borrows the editor's text and paragraph table through the
/// editor, works on a copy of the selection, and lays out the paragraphs it
/// needs. The editor stores the selection back and counts the operation as
/// a change when the operation says it edited the text or the selection's
/// ends moved.
struct Session<'a> {
    /// The text while the editor masks it, which [`Session::replace`] edits
    /// alongside the mask in the buffer.
    secret: Option<&'a mut String>,
    /// The editor's text, including any composing preedit, or its mask.
    buffer: &'a mut Rope,
    /// The paragraphs the buffer is cut into, with their layout caches.
    table: &'a mut ParagraphTable,
    /// The font style the paragraphs lay out with.
    style: &'a TextStyle,
    /// The width paragraphs wrap at, in logical pixels.
    width: Option<f32>,
    direction: WritingDirection,
    alignment_width: Option<f32>,
    /// The editor's build count, which paragraph stamps are counted against.
    builds: &'a Cell<u64>,
    /// A copy of the selection the operation works on.
    selection: Selection,
    /// The replacement recorded by this session, if it edited committed text.
    delta: Option<Delta>,
    /// How many characters an edit can make the text long.
    max_length: usize,
}

impl Session<'_> {
    /// The byte range the selection covers, in text order.
    fn selection_range(&self) -> Range<usize> {
        let anchor = self.table.global(self.selection.anchor);
        let focus = self.table.global(self.selection.focus);
        anchor.min(focus)..anchor.max(focus)
    }

    /// The anchor a cursor at `byte` takes.
    ///
    /// A cursor the input method places takes the downstream side of its
    /// cluster, or the upstream side of the text's end, which no cluster
    /// follows. `upstream` flips that for the ends a deletion leaves, which
    /// parley builds from the upstream side.
    fn cursor_anchor(&self, byte: usize) -> Anchor {
        self.anchor_at(byte, false)
    }

    /// Selects `range` of the buffer, clamped to its character boundaries.
    fn select(&mut self, range: CaretRange, anchor_affinity: TextAffinity) {
        let anchor = rope_boundary(self.buffer, range.anchor);
        let caret = rope_boundary(self.buffer, range.caret);
        let focus = self.anchor_at(caret, range.affinity == TextAffinity::Upstream);
        self.selection = Selection {
            anchor: if anchor == caret {
                focus
            } else {
                self.anchor_at(anchor, anchor_affinity == TextAffinity::Upstream)
            },
            focus,
            base: Base::Cluster,
            h_pos: None,
        };
    }

    fn anchor_at(&self, byte: usize, upstream: bool) -> Anchor {
        let (paragraph, index) = self.table.locate(byte);
        let affinity = if byte == 0 {
            // No cluster ends at the start of the text.
            Affinity::Downstream
        } else if byte >= self.buffer.byte_len() || upstream {
            Affinity::Upstream
        } else {
            Affinity::Downstream
        };
        Anchor {
            paragraph,
            index,
            affinity,
        }
    }

    /// The caret byte and side an insert of `text` at `start` leaves, which
    /// sits after the text, on the side the text's ending names.
    fn caret_after_insert(start: usize, text: &str) -> (usize, bool) {
        (
            start + text.len(),
            !text.ends_with(['\n', '\r', '\u{2028}', '\u{2029}']),
        )
    }

    /// The anchor of the end of the text.
    fn document_end(&self) -> Anchor {
        let last = self.table.paragraphs.len() - 1;
        Anchor {
            paragraph: last,
            index: self.table.paragraphs[last].len,
            affinity: Affinity::Upstream,
        }
    }

    /// Builds the paragraph's layout when it is missing.
    fn ensure(&mut self, index: usize) {
        if self.table.paragraphs[index].layout.is_some() {
            return;
        }
        let start = self.table.start(index);
        let mut build = make_layout_builder(
            self.buffer,
            self.style,
            self.direction,
            self.width,
            self.alignment_width,
            self.builds,
            start,
        );
        self.table.paragraphs.0.update(index, &mut build);
    }

    /// Builds every missing layout without walking clean subtrees after an edit.
    fn refresh_all(&mut self) {
        let paragraphs = &mut self.table.paragraphs;
        let missing = paragraphs.total().missing;
        if missing == 0 {
            return;
        }
        if missing > paragraphs.len() / 2 && paragraphs.len() > 1 {
            let mut build = make_layout_builder(
                self.buffer,
                self.style,
                self.direction,
                self.width,
                self.alignment_width,
                self.builds,
                0,
            );
            paragraphs.0.update_all(&mut build);
        } else {
            while let Some(index) = self.table.paragraphs.first_missing() {
                self.ensure(index);
            }
        }
    }

    /// Builds the paragraph's layout when it is missing and runs `f` with it.
    fn with_layout<R>(&mut self, index: usize, f: impl FnOnce(&TextLayout) -> R) -> R {
        self.ensure(index);
        let layout = self.table.paragraphs[index]
            .layout
            .as_ref()
            .expect("ensure built the layout");
        f(layout)
    }

    /// The paragraph the point's `y` falls in, with the paragraph's offset
    /// from the top of the text.
    ///
    /// A point below the last paragraph names the last one.
    fn paragraph_at_y(&mut self, y: f32) -> (usize, f32) {
        self.refresh_all();
        let index = self.table.paragraphs.at_y(y);
        (index, self.table.paragraphs.prefix(index).height as f32)
    }

    /// The offset the paragraph sits at from the top of the text.
    fn offset_of(&mut self, index: usize) -> f32 {
        self.refresh_all();
        self.table.paragraphs.prefix(index).height as f32
    }

    /// The left edge of the caret's line for tracking RTL overflow.
    fn line_left(&mut self, paragraph: usize, y: f32) -> f32 {
        if self.alignment_width.is_none() || self.table.paragraphs[paragraph].len == 0 {
            return 0.0;
        }
        self.with_layout(paragraph, |text| {
            let layout = &text.layout;
            layout
                .get(line_at_y(layout, y))
                .map_or(0.0, |line| line.metrics().offset)
        })
    }

    /// The rectangle of a paragraph-local caret in its paragraph, with the
    /// paragraph's offset from the top of the text.
    fn caret_box(&mut self, anchor: Anchor, width: f32) -> (Rect, f32) {
        let y = self.offset_of(anchor.paragraph);
        let aligned = self.alignment_width.is_some();
        let empty_x = self
            .alignment_width
            .filter(|_| self.table.paragraphs[anchor.paragraph].len == 0);
        self.with_layout(anchor.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, anchor.index, anchor.affinity);
            let mut area = caret_rect(&layout.layout, cursor, width, aligned);
            if let Some(x) = empty_x {
                area.x0 = x;
                area.x1 = x + width;
            }
            (area, y)
        })
    }

    /// Hands `f` one rectangle per line piece the byte range covers that
    /// meets the vertical range `visible`, in the editor's coordinates.
    ///
    /// A line break inside the range shows as a narrow rectangle after the
    /// last line of its paragraph, so a selected empty line still shows.
    /// Paragraphs outside `visible` are passed over without walking their
    /// lines.
    fn range_rects(&mut self, range: Range<usize>, visible: (f32, f32), mut f: impl FnMut(Rect)) {
        self.refresh_all();
        let newline_width = NEWLINE_WIDTH * self.style.size;
        let count = self.table.paragraphs.len();
        let meets = |rect: &Rect| rect.y1 >= visible.0 && rect.y0 <= visible.1;
        let first = self
            .table
            .index_at(range.start)
            .max(self.table.paragraphs.at_y(visible.0).saturating_sub(1));
        for (index, paragraph) in (first..).zip(self.table.paragraphs.positioned_from(first)) {
            let y = paragraph.y;
            let start = paragraph.start;
            let end = start + paragraph.len;
            let layout = paragraph
                .layout
                .as_ref()
                .expect("refresh built every layout");
            let height = layout.size().height;
            if range.end < start || y > visible.1 {
                break;
            }
            if range.start > end || y + height < visible.0 {
                continue;
            }
            if range.start < end && range.end > start {
                let local_start = range.start.max(start) - start;
                let local_end = range.end.min(end) - start;
                if local_start < local_end {
                    let emit = |area: Rect| {
                        let area = Rect::new(area.x0, area.y0 + y, area.x1, area.y1 + y);
                        if area.width() > 0.0 && meets(&area) {
                            f(area);
                        }
                    };
                    let aligned = self.alignment_width.is_some();
                    local_rects(&layout.layout, local_start..local_end, aligned, emit);
                }
            }
            if index + 1 < count
                && range.start <= end
                && range.end > end
                && let Some(line) = layout.layout.get(layout.layout.len().saturating_sub(1))
            {
                let metrics = line.metrics();
                let top = metrics.block_min_coord.min(metrics.content_block_min_coord);
                let bottom = metrics.block_max_coord.max(metrics.content_block_max_coord);
                let x = match self.alignment_width {
                    Some(width) => rtl_paragraph_break_x(metrics, width, paragraph.len == 0),
                    None => {
                        Cursor::from_byte_index(&layout.layout, end - start, Affinity::Upstream)
                            .geometry(&layout.layout, 0.0)
                            .x0 as f32
                    }
                };
                let (x0, x1) = if layout.layout.is_rtl() {
                    (x - newline_width, x)
                } else {
                    (x, x + newline_width)
                };
                let area = Rect::new(x0, top + y, x1, bottom + y);
                if meets(&area) {
                    f(area);
                }
            }
        }
    }

    /// Hands `f` the rectangles of the byte range in visual order, one for
    /// each stretch of a line whose text runs in one direction.
    ///
    /// A line break in the range widens the end of its line a little, as the
    /// selection does, so an empty line still has a rectangle.
    fn directed_rects(&mut self, range: Range<usize>, mut f: impl FnMut(RangeRect)) {
        self.refresh_all();
        let break_width = NEWLINE_WIDTH * self.style.size;
        let paragraphs = &self.table.paragraphs;
        let last = paragraphs.len().saturating_sub(1);
        let first = self.table.index_at(range.start);
        for (index, paragraph) in (first..).zip(paragraphs.positioned_from(first)) {
            if paragraph.start >= range.end {
                break;
            }
            let layout = &paragraph
                .layout
                .as_ref()
                .expect("refresh built every layout")
                .layout;
            let lines = layout.len();
            for (row, line) in layout.lines().enumerate() {
                let metrics = line.metrics();
                let top = metrics.block_min_coord.min(metrics.content_block_min_coord);
                let bottom = metrics.block_max_coord.max(metrics.content_block_max_coord);
                let mut open: Option<RangeRect> = None;
                let mut add = |bytes: Range<usize>, x0: f32, x1: f32, rtl: bool| {
                    let direction = if rtl {
                        WritingDirection::RightToLeft
                    } else {
                        WritingDirection::LeftToRight
                    };
                    let covered = range.start < bytes.end && bytes.start < range.end;
                    if let Some(piece) =
                        open.take_if(|piece| !covered || piece.direction != direction)
                    {
                        f(piece);
                    }
                    if covered {
                        let rect = Rect::new(x0, top + paragraph.y, x1, bottom + paragraph.y);
                        let piece = open.get_or_insert(RangeRect::new(rect, direction));
                        piece.rect.x1 = x1;
                        piece.contains_start |= bytes.contains(&range.start);
                        piece.contains_end |= bytes.start < range.end && range.end <= bytes.end;
                    }
                };

                let end = paragraph.start + paragraph.len;
                let breaks = (index < last && row + 1 == lines).then_some(end..end + 1);
                let mut x = metrics.offset;
                if layout.is_rtl()
                    && let Some(bytes) = breaks.clone()
                {
                    let edge = self.alignment_width.map_or(x, |width| {
                        rtl_paragraph_break_x(metrics, width, paragraph.len == 0)
                    });
                    add(bytes, edge - break_width, edge, true);
                }
                let place = |bytes: Range<usize>| {
                    paragraph.start + bytes.start..paragraph.start + bytes.end
                };
                let separator = separator(&line);
                let aligned = self.alignment_width.is_some();
                if aligned && let Some((bytes, _)) = separator.clone() {
                    let cue = crate::layout::rtl_break_cue(&line, &line.text_range());
                    add(place(bytes), x - cue, x, true);
                }
                for run in line.runs() {
                    for cluster in run.visual_clusters() {
                        let left = x;
                        x += cluster.advance();
                        if !cluster.is_hard_line_break() {
                            add(place(cluster.text_range()), left, x, run.is_rtl());
                        }
                    }
                }
                if !aligned && let Some((bytes, cue)) = separator {
                    add(place(bytes), x, x + cue, layout.is_rtl());
                }
                if !layout.is_rtl()
                    && let Some(bytes) = breaks
                {
                    add(bytes, x, x + break_width, false);
                }
                if let Some(piece) = open {
                    f(piece);
                }
            }
        }
    }

    /// Collapses the selection at `focus`, or extends to it, and resets the
    /// granularity a shift click extends with.
    fn set_focus(&mut self, focus: Anchor, extend: bool) {
        if extend {
            self.selection.focus = focus;
        } else {
            self.selection.anchor = focus;
            self.selection.focus = focus;
        }
        self.selection.base = Base::Cluster;
        self.selection.h_pos = None;
    }

    /// Puts as much of `text` as the editor still takes in the place of
    /// `range`, with the caret behind it. Returns whether the text changed.
    fn put_in(&mut self, range: Range<usize>, text: &str) -> bool {
        let room = self.room([self.real_range(range.clone())], text.len());
        let fits = fitting(text, room);
        if fits.is_empty() && !text.is_empty() && range.is_empty() {
            return false;
        }
        let (byte, upstream) = Session::caret_after_insert(range.start, fits);
        self.replace(range, fits, byte, upstream)
    }

    /// Returns how many characters may take the place of these ranges of the
    /// text itself. Nothing is counted when all of the `new` bytes fit.
    fn room(&self, replaced: impl IntoIterator<Item = Range<usize>>, new: usize) -> usize {
        let len = match self.secret.as_deref() {
            Some(secret) => secret.len(),
            None => self.buffer.byte_len(),
        };
        if len.saturating_add(new) <= self.max_length {
            return usize::MAX;
        }
        let goes: usize = replaced
            .into_iter()
            .map(|range| match self.secret.as_deref() {
                Some(secret) => secret[range].chars().count(),
                None => characters(self.buffer.byte_slice(range)),
            })
            .sum();
        self.max_length.saturating_sub(self.characters() - goes)
    }

    /// Returns how many characters the text itself has.
    fn characters(&self) -> usize {
        match self.secret.as_deref() {
            Some(secret) => secret.chars().count(),
            None => characters(self.buffer.byte_slice(..)),
        }
    }

    /// Returns where a range of the buffer stands in the text itself.
    fn real_range(&self, range: Range<usize>) -> Range<usize> {
        let Some(secret) = self.secret.as_deref() else {
            return range;
        };
        let bullet = MASK.len_utf8();
        grapheme_offset(secret, range.start / bullet)..grapheme_offset(secret, range.end / bullet)
    }

    /// Replaces `range` with `text` and leaves the selection collapsed at
    /// `caret_byte`, on the side `upstream` names.
    ///
    /// The caret anchor is read after the table followed the edit, so an
    /// insert of text that holds line breaks names the paragraph the caret
    /// actually landed in. Returns whether the text changed: a replacement
    /// with the same text only moves the caret, and keeps the layouts.
    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        caret_byte: usize,
        upstream: bool,
    ) -> bool {
        let real = self.real_range(range.clone());
        let real_caret = self.secret.is_some().then(|| {
            real.start
                + if caret_byte > range.start {
                    text.len()
                } else {
                    0
                }
        });
        let delta = self.replace_text(real, text);
        let changed = delta.is_some();
        if changed {
            self.delta = delta;
        }
        let caret_byte = match (real_caret, self.secret.as_deref()) {
            (Some(caret), Some(secret)) => grapheme_index(secret, caret) * MASK.len_utf8(),
            _ => caret_byte,
        };
        let caret = self.anchor_at(caret_byte, upstream);
        self.set_focus(caret, false);
        changed
    }

    /// Replaces `range` of the text itself, which a mask hides, and returns
    /// the replacement, or `None` when the same text was there.
    fn replace_text(&mut self, range: Range<usize>, text: &str) -> Option<Delta> {
        let removed = match self.secret.as_deref() {
            Some(secret) => Cow::Borrowed(&secret[range.clone()]),
            None => slice_text(self.buffer.byte_slice(range.clone())),
        };
        if removed == text {
            return None;
        }
        let delta = Delta {
            start: range.start,
            removed: removed.into_owned(),
            inserted: text.to_owned(),
        };
        self.replay(&delta, true);
        Some(delta)
    }

    fn apply_replacement(&mut self, range: Range<usize>, text: &str) {
        self.buffer.replace(range.clone(), text);
        self.table.splice(range, text);
    }

    fn replay(&mut self, delta: &Delta, forward: bool) {
        let (removed, inserted) = if forward {
            (&delta.removed, &delta.inserted)
        } else {
            (&delta.inserted, &delta.removed)
        };
        let range = delta.start..delta.start + removed.len();
        if let Some(secret) = self.secret.as_deref_mut() {
            secret.replace_range(range, inserted);
            let shown = mask_of(secret);
            self.apply_replacement(0..self.buffer.byte_len(), &shown);
        } else {
            self.apply_replacement(range, inserted);
        }
    }

    fn convert_selection(&self, saved: HistorySelection) -> Selection {
        if saved.masked == self.secret.is_some() {
            return saved.selection;
        }
        let plain = self.secret.as_ref().map_or_else(
            || slice_text(self.buffer.byte_slice(..)),
            |text| Cow::Borrowed(text.as_str()),
        );
        let convert = |anchor: Anchor| {
            let index = if saved.masked {
                grapheme_offset(&plain, anchor.index / MASK.len_utf8())
            } else {
                grapheme_index(&plain, anchor.index) * MASK.len_utf8()
            };
            Anchor { index, ..anchor }
        };
        Selection {
            anchor: convert(saved.selection.anchor),
            focus: convert(saved.selection.focus),
            base: match saved.selection.base {
                Base::Word(ends) => Base::Word(ends.map(convert)),
                Base::Cluster => Base::Cluster,
            },
            ..saved.selection
        }
    }

    /// Moves the focus one cluster left or right, in visual order.
    fn move_horizontally(&mut self, forward: bool, extend: bool) {
        if !extend && !self.selection_range().is_empty() {
            // A plain move over a selection collapses to the end the
            // movement points at. Which end that is reads from the
            // geometry, because in a bidirectional paragraph the text order
            // does not decide what comes first.
            let (first, last) = self.visual_ends();
            self.set_focus(if forward { last } else { first }, false);
            return;
        }
        let focus = self.selection.focus;
        if !forward && self.at_visual_edge(focus, false) {
            // The previous cluster is the line break that ends the previous
            // paragraph, which no layout holds.
            if focus.paragraph > 0 {
                let previous = focus.paragraph - 1;
                let target = self.visual_edge(previous, true);
                self.set_focus(target, extend);
            }
            return;
        }
        if forward && self.at_visual_edge(focus, true) {
            if focus.paragraph + 1 < self.table.paragraphs.len() {
                let next = focus.paragraph + 1;
                let target = self.visual_edge(next, false);
                self.set_focus(target, extend);
            }
            return;
        }
        let rtl = self.alignment_width.is_some();
        let moved = self.with_layout(focus.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, focus.index, focus.affinity);
            let moved = if rtl {
                rtl_step(&layout.layout, cursor, forward)
            } else if forward {
                cursor.next_visual(&layout.layout)
            } else {
                cursor.previous_visual(&layout.layout)
            };
            Anchor {
                paragraph: focus.paragraph,
                index: moved.index(),
                affinity: moved.affinity(),
            }
        });
        self.set_focus(moved, extend);
    }

    /// Whether the paragraph's dominant direction is right-to-left.
    fn is_rtl(&mut self, paragraph: usize) -> bool {
        self.with_layout(paragraph, |layout| layout.layout.is_rtl())
    }

    /// Whether there is no cluster farther in the given physical direction.
    fn at_visual_edge(&mut self, anchor: Anchor, right: bool) -> bool {
        if self.direction == WritingDirection::RightToLeft {
            return self.with_layout(anchor.paragraph, |text| {
                let layout = &text.layout;
                let cursor = Cursor::from_byte_index(layout, anchor.index, anchor.affinity);
                rtl_step(layout, cursor, right) == cursor
            });
        }
        let len = self.table.paragraphs[anchor.paragraph].len;
        len == 0 || anchor.index == self.visual_edge(anchor.paragraph, right).index
    }

    /// Places the caret at the paragraph edge entered by a horizontal move.
    fn visual_edge(&mut self, paragraph: usize, right: bool) -> Anchor {
        if self.direction == WritingDirection::RightToLeft {
            return self.with_layout(paragraph, |text| {
                let layout = &text.layout;
                let row = if right {
                    layout.len().saturating_sub(1)
                } else {
                    0
                };
                let cursor = rtl_line_edge(layout, row, right).unwrap_or_default();
                Anchor {
                    paragraph,
                    index: cursor.index(),
                    affinity: cursor.affinity(),
                }
            });
        }
        let index = if right == self.is_rtl(paragraph) {
            0
        } else {
            self.table.paragraphs[paragraph].len
        };
        Anchor {
            paragraph,
            index,
            affinity: Affinity::Downstream,
        }
    }

    /// The selection's ends, in visual order: the first that comes first on
    /// the screen, the second that comes last.
    fn visual_ends(&mut self) -> (Anchor, Anchor) {
        let anchor = self.selection.anchor;
        let focus = self.selection.focus;
        if anchor.paragraph == focus.paragraph {
            let aligned = self.alignment_width.is_some();
            let (first, last) = self.with_layout(anchor.paragraph, |layout| {
                let layout = &layout.layout;
                let area = |at: Anchor| {
                    caret_rect(
                        layout,
                        Cursor::from_byte_index(layout, at.index, at.affinity),
                        0.0,
                        aligned,
                    )
                };
                let anchor_box = area(anchor);
                let focus_box = area(focus);
                if (anchor_box.y0, anchor_box.x0) > (focus_box.y0, focus_box.x0) {
                    (focus, anchor)
                } else {
                    (anchor, focus)
                }
            });
            (first, last)
        } else if anchor.paragraph < focus.paragraph {
            (anchor, focus)
        } else {
            (focus, anchor)
        }
    }

    /// Moves the focus one word left or right, in visual order.
    fn move_word(&mut self, forward: bool, extend: bool) {
        if self.secret.is_some() {
            // A masked text is one word, so a step tells nothing of where
            // its words break.
            let end = if forward != (self.direction == WritingDirection::RightToLeft) {
                self.document_end()
            } else {
                START
            };
            self.set_focus(end, extend);
            return;
        }
        let original = self.selection.focus;
        // The word step crosses the line break that ends or begins the
        // focus's paragraph, which no layout holds.
        let focus = if forward && self.at_visual_edge(original, true) {
            if original.paragraph + 1 >= self.table.paragraphs.len() {
                return;
            }
            let next = original.paragraph + 1;
            self.visual_edge(next, false)
        } else if !forward && self.at_visual_edge(original, false) {
            if original.paragraph == 0 {
                return;
            }
            let previous = original.paragraph - 1;
            self.visual_edge(previous, true)
        } else {
            original
        };
        let steps = self.table.paragraphs[focus.paragraph].len + 1;
        let rtl = self.alignment_width.is_some();
        let moved = self.with_layout(focus.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, focus.index, focus.affinity);
            let moved = if rtl
                && original.paragraph != focus.paragraph
                && visual_word_boundary(rtl_neighbors(&layout.layout, cursor), forward, true)
            {
                cursor
            } else {
                visual_word(cursor, &layout.layout, forward, steps, rtl)
            };
            Anchor {
                paragraph: focus.paragraph,
                index: moved.index(),
                affinity: moved.affinity(),
            }
        });
        self.set_focus(moved, extend);
    }

    /// The byte offset a backspace word deletes down to before the focus,
    /// or `None` when the focus opens the text.
    ///
    /// The offset is global, so the caller can delete it against the buffer
    /// directly.
    fn word_before(&mut self, focus: Anchor) -> Option<usize> {
        if self.secret.is_some() {
            return (self.table.global(focus) > 0).then_some(0);
        }
        let start = self.table.start(focus.paragraph);
        if focus.index == 0 {
            if focus.paragraph == 0 {
                return None;
            }
            let previous = focus.paragraph - 1;
            let len = self.table.paragraphs[previous].len;
            let previous_start = self.table.start(previous);
            return self.with_layout(previous, |layout| {
                let cursor = Cursor::from_byte_index(&layout.layout, len, Affinity::Downstream);
                Some(previous_start + cursor.previous_logical_word(&layout.layout).index())
            });
        }
        self.with_layout(focus.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, focus.index, focus.affinity);
            Some(start + cursor.previous_logical_word(&layout.layout).index())
        })
    }

    /// The byte offset a delete word deletes up to after the focus, or
    /// `None` when the focus closes the text.
    ///
    /// The offset is global, so the caller can delete it against the buffer
    /// directly.
    fn word_after(&mut self, focus: Anchor) -> Option<usize> {
        if self.secret.is_some() {
            let end = self.buffer.byte_len();
            return (self.table.global(focus) < end).then_some(end);
        }
        let start = self.table.start(focus.paragraph);
        if focus.index >= self.table.paragraphs[focus.paragraph].len {
            if focus.paragraph + 1 >= self.table.paragraphs.len() {
                return None;
            }
            let next = focus.paragraph + 1;
            let next_start = self.table.start(next);
            return self.with_layout(next, |layout| {
                let cursor = Cursor::from_byte_index(&layout.layout, 0, Affinity::Downstream);
                Some(next_start + cursor.next_logical_word(&layout.layout).index())
            });
        }
        self.with_layout(focus.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, focus.index, focus.affinity);
            Some(start + cursor.next_logical_word(&layout.layout).index())
        })
    }

    /// Moves the focus `delta` visual lines down, or up when negative,
    /// walking across paragraphs and keeping the horizontal position.
    fn move_lines(&mut self, delta: isize, extend: bool) {
        if delta == 0 {
            return;
        }
        let focus = self.selection.focus;
        let aligned = self.alignment_width.is_some();
        let empty_x = self
            .alignment_width
            .filter(|_| self.table.paragraphs[focus.paragraph].len == 0);
        let (x, mut line) = self.with_layout(focus.paragraph, |text| {
            let layout = &text.layout;
            let cursor = Cursor::from_byte_index(layout, focus.index, focus.affinity);
            let area = caret_rect(layout, cursor, 0.0, aligned);
            let row = if aligned {
                rtl_line_index(layout, cursor)
            } else {
                None
            };
            (
                area.x0,
                row.unwrap_or_else(|| line_at_y(layout, (area.y0 + area.y1) * 0.5)),
            )
        });
        let h_pos = self.selection.h_pos.or(empty_x).unwrap_or(x);
        let mut paragraph = focus.paragraph;
        let mut remaining = delta;
        let mut clamped = false;
        while remaining != 0 {
            if remaining < 0 {
                if line > 0 {
                    line -= 1;
                    remaining += 1;
                } else if paragraph > 0 {
                    paragraph -= 1;
                    line =
                        self.with_layout(paragraph, |layout| layout.layout.len().saturating_sub(1));
                    remaining += 1;
                } else {
                    clamped = true;
                    break;
                }
            } else {
                let count = self.with_layout(paragraph, |layout| layout.layout.len());
                if line + 1 < count {
                    line += 1;
                    remaining -= 1;
                } else if paragraph + 1 < self.table.paragraphs.len() {
                    paragraph += 1;
                    line = 0;
                    remaining -= 1;
                } else {
                    clamped = true;
                    break;
                }
            }
        }
        if clamped {
            // A move past the ends of the text lands at the start or end of
            // the line it stopped on, and the sticky horizontal position
            // goes with it.
            let target = if remaining < 0 {
                Anchor {
                    paragraph: 0,
                    index: 0,
                    affinity: Affinity::Downstream,
                }
            } else {
                self.document_end()
            };
            self.set_focus(target, extend);
            return;
        }
        let moved = self.with_layout(paragraph, |layout| {
            let line = layout
                .layout
                .get(line)
                .expect("the walk stopped within the paragraph");
            let metrics = line.metrics();
            let middle = (metrics.block_min_coord + metrics.block_max_coord) / 2.0;
            let moved = cursor_at_point(&layout.layout, h_pos, middle);
            Anchor {
                paragraph,
                index: moved.index(),
                affinity: moved.affinity(),
            }
        });
        if extend {
            self.selection.focus = moved;
            self.selection.base = Base::Cluster;
        } else {
            self.selection.anchor = moved;
            self.selection.focus = moved;
            self.selection.base = Base::Cluster;
        }
        self.selection.h_pos = Some(h_pos);
    }

    /// Moves the focus to the start or end of the text.
    fn move_to_edge(&mut self, end: bool, extend: bool) {
        let target = if end { self.document_end() } else { START };
        self.set_focus(target, extend);
    }

    /// Moves the focus to the start or end of the visual line it sits on.
    fn move_to_line_edge(&mut self, end: bool, extend: bool) {
        let focus = self.selection.focus;
        let aligned = self.alignment_width.is_some();
        let moved = self.with_layout(focus.paragraph, |layout| {
            let layout = &layout.layout;
            let cursor = Cursor::from_byte_index(layout, focus.index, focus.affinity);
            let moved = if aligned {
                rtl_logical_end(layout, cursor, end)
            } else {
                let here = ParagraphSelection::from(cursor);
                if end {
                    here.line_end(layout, false)
                } else {
                    here.line_start(layout, false)
                }
                .focus()
            };
            Anchor {
                paragraph: focus.paragraph,
                index: moved.index(),
                affinity: moved.affinity(),
            }
        });
        self.set_focus(moved, extend);
    }

    /// The anchor the point names.
    fn point_anchor(&mut self, x: f32, y: f32) -> Anchor {
        let (paragraph, offset) = self.paragraph_at_y(y);
        self.with_layout(paragraph, |layout| {
            let moved = cursor_at_point(&layout.layout, x, y - offset);
            Anchor {
                paragraph,
                index: moved.index(),
                affinity: moved.affinity(),
            }
        })
    }

    /// Moves the selection focus to the point, keeping the anchor, and
    /// extends at the granularity the selection was made at.
    fn extend_to_point(&mut self, x: f32, y: f32) {
        match self.selection.base {
            Base::Cluster => {
                let target = self.point_anchor(x, y);
                self.selection.focus = target;
                self.selection.h_pos = None;
            }
            Base::Word(base) => {
                // Extend over the word the click landed in, taking in every
                // byte between the word's far end and the double click's
                // anchor, whichever side the click came from. The focus
                // goes to the end the pointer is at, so the caret and the
                // scroll follow the drag.
                let (target_anchor, target_focus) = self.word_at_point(x, y);
                let leftward = self.table.global(target_anchor) < self.table.global(base[0]);
                let mut ends = [target_anchor, target_focus, base[0], base[1]];
                ends.sort_by_key(|anchor| self.table.global(*anchor));
                let (anchor, focus) = if leftward {
                    (ends[3], ends[0])
                } else {
                    (ends[0], ends[3])
                };
                self.selection.anchor = anchor;
                self.selection.focus = focus;
                self.selection.h_pos = None;
            }
        }
    }

    /// Selects the word under the point.
    fn select_word_at_point(&mut self, x: f32, y: f32) {
        let (anchor, focus) = self.word_at_point(x, y);
        self.selection = Selection {
            anchor,
            focus,
            base: Base::Word([anchor, focus]),
            h_pos: None,
        };
    }

    /// The two ends of the word under the point, collapsed to the point's
    /// paragraph end when the paragraph holds no words.
    fn word_at_point(&mut self, x: f32, y: f32) -> (Anchor, Anchor) {
        if self.secret.is_some() {
            return (START, self.document_end());
        }
        let (paragraph, offset) = self.paragraph_at_y(y);
        let word = self.with_layout(paragraph, |layout| {
            let layout = &layout.layout;
            let (mut cluster, _) = Cluster::from_point(layout, x, y - offset)?;
            if !cluster.is_word_boundary()
                && let Some(previous) = cluster.previous_logical_word()
            {
                cluster = previous;
            }
            let anchor = Cursor::from_byte_index(
                layout,
                cluster.text_range().start,
                affinity_for_dir(cluster.is_rtl(), true),
            );
            let focus = match cluster.next_logical_word() {
                Some(end) => Cursor::from_byte_index(
                    layout,
                    end.text_range().start,
                    affinity_for_dir(end.is_rtl(), true),
                ),
                None => Cursor::from_byte_index(layout, usize::MAX, Affinity::Downstream),
            };
            Some((
                Anchor {
                    paragraph,
                    index: anchor.index(),
                    affinity: anchor.affinity(),
                },
                Anchor {
                    paragraph,
                    index: focus.index(),
                    affinity: focus.affinity(),
                },
            ))
        });
        word.unwrap_or_else(|| {
            let end = Anchor {
                paragraph,
                index: self.table.paragraphs[paragraph].len,
                affinity: Affinity::Upstream,
            };
            (end, end)
        })
    }

    /// The byte range one backspace deletes before a collapsed focus, or
    /// `None` when there is nothing before it.
    fn backspace_range(&mut self, focus: Anchor) -> Option<Range<usize>> {
        if focus.paragraph == 0 && focus.index == 0 {
            return None;
        }
        let start = self.table.start(focus.paragraph);
        if focus.index == 0 {
            // The cluster before the caret is the line break that ends the
            // previous paragraph, which no layout holds.
            return Some(start - 1..start);
        }
        let paragraph_start = start;
        let mut range = None;
        let mut whole = false;
        self.with_layout(focus.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, focus.index, focus.affinity);
            if let Some(cluster) = cursor.upstream_cluster(&layout.layout) {
                range = Some(cluster.text_range());
                whole = cluster.is_hard_line_break() || cluster.is_emoji();
            }
        });
        let range = range?;
        let end = paragraph_start + range.end;
        let start = if whole {
            paragraph_start + range.start
        } else {
            // A combining mark comes off before the whole cluster does.
            rope_boundary(self.buffer, end.checked_sub(1)?)
        };
        Some(start..end)
    }

    /// The byte range one delete removes after a collapsed focus, or `None`
    /// when there is nothing after it.
    fn forward_delete_range(&mut self, focus: Anchor) -> Option<Range<usize>> {
        let paragraph = &self.table.paragraphs[focus.paragraph];
        let start = self.table.start(focus.paragraph);
        let len = paragraph.len;
        if focus.index >= len {
            if focus.paragraph + 1 >= self.table.paragraphs.len() {
                return None;
            }
            // The next cluster is the line break that ends the paragraph,
            // which no layout holds.
            return Some(start + len..start + len + 1);
        }
        let mut range = None;
        self.with_layout(focus.paragraph, |layout| {
            let cursor = Cursor::from_byte_index(&layout.layout, focus.index, focus.affinity);
            if let Some(cluster) = cursor.downstream_cluster(&layout.layout) {
                range = Some(cluster.text_range());
            }
        });
        range.map(|local| start + local.start..start + local.end)
    }
}

/// Returns `text` with every carriage return and line feed pair, and every
/// lone carriage return, turned into one line feed.
///
/// The buffer is cut into paragraphs at line feeds alone, and a carriage
/// return left at a paragraph's end would lay out as a second, empty line.
/// Text without a carriage return is borrowed as it is.
fn normalize_breaks(text: &str) -> Cow<'_, str> {
    if !text.contains('\r') {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Adds the requested bytes without joining the rope chunks first.
fn append_slice(text: &mut String, rope: &Rope, range: Range<usize>) {
    for chunk in rope.byte_slice(range).chunks() {
        text.push_str(chunk);
    }
}

/// Returns the text of `slice`, borrowed when it lies in one chunk.
fn slice_text(slice: RopeSlice<'_>) -> Cow<'_, str> {
    let mut chunks = slice.chunks();
    match (chunks.next(), chunks.next()) {
        (None, _) => Cow::Borrowed(""),
        (Some(only), None) => Cow::Borrowed(only),
        _ => Cow::Owned(slice.to_string()),
    }
}

/// Returns `byte` clamped to `rope` and snapped down to a character
/// boundary.
fn rope_boundary(rope: &Rope, byte: usize) -> usize {
    let mut byte = byte.min(rope.byte_len());
    while !rope.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

fn make_layout_builder<'a>(
    buffer: &'a Rope,
    style: &'a TextStyle,
    direction: WritingDirection,
    width: Option<f32>,
    alignment: Option<f32>,
    builds: &'a Cell<u64>,
    mut start: usize,
) -> impl FnMut(&mut Paragraph) -> Metrics + 'a {
    move |paragraph| {
        if paragraph.layout.is_none() {
            let text = slice_text(buffer.byte_slice(start..start + paragraph.len));
            let mut layout =
                TextSystem::with(|system| TextLayout::build(&text, style, direction, system));
            layout.rebreak_editor(width, alignment);
            builds.set(builds.get() + 1);
            paragraph.stamp = builds.get();
            paragraph.layout = Some(Rc::new(layout));
        }
        let metrics = paragraph.metrics();
        start += metrics.bytes;
        metrics
    }
}

/// Returns `byte` clamped to `text` and snapped down to a character
/// boundary, which an offset from a broken input method may need.
fn char_boundary(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// The edge where an RTL paragraph reports and highlights its trailing break.
fn rtl_paragraph_break_x(metrics: &parley::layout::LineMetrics, width: f32, empty: bool) -> f32 {
    if empty { width } else { metrics.offset }
}

/// The physical edge of a visual line, independent of the scripts it holds.
fn rtl_line_edge<B: parley::Brush>(
    layout: &parley::Layout<B>,
    row: usize,
    right: bool,
) -> Option<Cursor> {
    let line = layout.get(row)?;
    let mut clusters = line.runs().flat_map(|run| run.visual_clusters());
    let cluster = if right {
        clusters.last()
    } else {
        clusters.next()
    };
    Some(cluster.map_or_else(
        || Cursor::from_byte_index(layout, line.text_range().start, Affinity::Downstream),
        |cluster| rtl_cluster_edge(layout, cluster, right),
    ))
}

/// The visual neighbors on the caret's line, in physical order.
fn rtl_neighbors<'a, B: parley::Brush>(
    layout: &'a parley::Layout<B>,
    cursor: Cursor,
) -> [Option<Cluster<'a, B>>; 2] {
    let Some((cluster, right)) = rtl_caret_cluster(layout, cursor) else {
        return [None, None];
    };
    let row = cluster.path().line_index();
    let on_row = |neighbor: &Cluster<'_, B>| neighbor.path().line_index() == row;
    let previous = || cluster.previous_visual().filter(on_row);
    let next = || cluster.next_visual().filter(on_row);
    if cluster.is_hard_line_break() {
        [previous(), next()]
    } else if right {
        [Some(cluster), next()]
    } else {
        [previous(), Some(cluster)]
    }
}

/// Moves physically within a row. Beyond its right edge, continue at the
/// next row's left edge. Beyond its left edge, return to the previous row.
fn rtl_step<B: parley::Brush>(layout: &parley::Layout<B>, cursor: Cursor, forward: bool) -> Cursor {
    if let Some(cluster) = rtl_neighbors(layout, cursor)[usize::from(forward)] {
        let next = rtl_cluster_edge(layout, cluster, forward);
        if !cluster.is_hard_line_break()
            || next.index() != cursor.index()
            || (caret_rect(layout, next, 0.0, true).x0 - caret_rect(layout, cursor, 0.0, true).x0)
                .abs()
                > 0.001
        {
            return next;
        }
        if let Some(neighbor) = rtl_neighbors(layout, next)[usize::from(forward)] {
            return rtl_cluster_edge(layout, neighbor, forward);
        }
    }
    rtl_line_index(layout, cursor)
        .and_then(|row| {
            if forward {
                row.checked_add(1)
            } else {
                row.checked_sub(1)
            }
        })
        .and_then(|row| rtl_line_edge(layout, row, !forward))
        .unwrap_or(cursor)
}

/// Hands `emit` the rectangles of a range that is not empty, in the
/// coordinates of its paragraph.
fn local_rects(
    layout: &parley::Layout<()>,
    range: Range<usize>,
    aligned: bool,
    mut emit: impl FnMut(Rect),
) {
    if aligned {
        crate::layout::rtl_range_rects(layout, range, |area, _| emit(area));
    } else {
        let selection = ParagraphSelection::new(
            Cursor::from_byte_index(layout, range.start, Affinity::Downstream),
            Cursor::from_byte_index(layout, range.end, Affinity::Downstream),
        );
        selection.geometry_with(layout, |area, _| emit(rect(area)));
    }
}

/// Converts one of parley's boxes into a rectangle in logical pixels.
fn rect(area: parley::BoundingBox) -> Rect {
    Rect::new(
        area.x0 as f32,
        area.y0 as f32,
        area.x1 as f32,
        area.y1 as f32,
    )
}

/// The affinity a cursor takes when it arrives at a cluster from the given
/// side, which bidirectional text flips.
fn affinity_for_dir(is_rtl: bool, moving_right: bool) -> Affinity {
    match (is_rtl, moving_right) {
        (true, true) | (false, false) => Affinity::Downstream,
        _ => Affinity::Upstream,
    }
}

/// The index of the layout line whose vertical range holds `y`, in the
/// layout's own coordinates, or the last line when the point falls past
/// every line.
fn line_at_y(layout: &parley::Layout<()>, y: f32) -> usize {
    for (index, line) in layout.lines().enumerate() {
        if y < line.metrics().block_max_coord {
            return index;
        }
    }
    layout.len().saturating_sub(1)
}

/// Returns the cursor one word away from `cursor` in visual order, the
/// way parley's `next_visual_word` and `previous_visual_word` find it, but
/// after at most `steps` cluster steps.
///
/// Parley's visual step can cycle between two positions in mixed-direction
/// text that wraps, and its word walk loops until a step stops moving, so
/// it never returns there. A paragraph of `len` bytes holds at most `len`
/// clusters, so `len + 1` steps reach any boundary a walk without a cycle
/// reaches.
fn visual_word<B: parley::Brush>(
    cursor: Cursor,
    layout: &parley::Layout<B>,
    forward: bool,
    steps: usize,
    rtl: bool,
) -> Cursor {
    let mut current = cursor;
    let steps = if rtl {
        steps.saturating_add(layout.len())
    } else {
        steps
    };
    for _ in 0..steps {
        let next = if rtl {
            rtl_step(layout, current, forward)
        } else if forward {
            current.next_visual(layout)
        } else {
            current.previous_visual(layout)
        };
        if next == current {
            break;
        }
        current = next;
        let neighbors = if rtl {
            rtl_neighbors(layout, current)
        } else {
            current.visual_clusters(layout)
        };
        if visual_word_boundary(neighbors, forward, rtl) {
            break;
        }
    }
    current
}

/// Whether the neighbors form a word boundary in the direction of a step.
fn visual_word_boundary<B: parley::Brush>(
    neighbors: [Option<Cluster<'_, B>>; 2],
    forward: bool,
    rtl: bool,
) -> bool {
    let [Some(left), Some(right)] = neighbors else {
        if !rtl {
            return true;
        }
        let at_word_start = |cluster: Cluster<'_, B>, right_to_left| {
            cluster.is_rtl() == right_to_left
                && cluster.is_word_boundary()
                && !cluster.is_space_or_nbsp()
        };
        return neighbors[0].is_some_and(|left| at_word_start(left, true))
            || neighbors[1].is_some_and(|right| at_word_start(right, false));
    };
    match (forward, left.is_rtl()) {
        (true, true) => left.is_word_boundary() && !left.is_space_or_nbsp(),
        (true, false) => {
            right.is_word_boundary()
                && !left.is_space_or_nbsp()
                && (!rtl || !right.is_space_or_nbsp())
        }
        (false, true) => {
            left.is_word_boundary()
                && (left.is_space_or_nbsp()
                    || (right.is_word_boundary() && !right.is_space_or_nbsp()))
        }
        (false, false) => right.is_word_boundary() && !right.is_space_or_nbsp(),
    }
}

#[cfg(test)]
thread_local! {
    /// How many undo steps this thread opened and saved text for.
    pub(crate) static SNAPSHOTS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
