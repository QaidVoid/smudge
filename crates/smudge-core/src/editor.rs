//! The contract between a text editor and a platform's input method.
//!
//! A phone's keyboard does more than type. It reads the text around the
//! caret, replaces words it has already written, moves the caret and marks
//! the word it is still working on. This module gives it one view of
//! whichever editor holds the focus, whether that editor is one of the
//! library's fields or a widget of your own.
//!
//! There are two sides to it. A widget that edits text implements
//! [`EditorState`] and makes its changes inside [`editor_change`]. A platform
//! adapter reads the focused editor through
//! [`App::focused_editor`](crate::app::App::focused_editor), hears about
//! changes through
//! [`App::set_editor_observer`](crate::app::App::set_editor_observer) and
//! edits with [`InputEvent::ImeEdit`].
//!
//! Every offset is a byte offset into the editor's whole text and lies on a
//! character boundary. The composing text of an edit is part of that text,
//! with a mark over it. A preedit that arrives as
//! [`InputEvent::ImePreedit`] is not.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fmt;
use std::ops::Range;
use std::rc::{Rc, Weak};

use crate::geometry::{Point, Rect};
use crate::input::InputEvent;
use crate::reactive::Owner;
use crate::semantics::{TextAffinity, TextOffset};
use crate::style::WritingDirection;
use crate::transform::Affine;
use crate::tree::{WidgetId, WidgetTree};
use crate::window::SurfaceId;

/// Text an input method can read and edit, implemented by a widget that
/// edits text and returned from
/// [`Widget::editor_state`](crate::widget::Widget::editor_state).
///
/// The text is the editor's value, without the preedit of a composition that
/// runs outside it. A widget reports its own text even when it is a secret.
/// The app asks [`EditorState::editor_sensitive`] and keeps the text of such
/// an editor from every reader.
pub trait EditorState {
    /// Returns the link the app ties the editor to while it has the focus.
    /// It has to be the same link for as long as the editor lives.
    fn editor_link(&self) -> &EditorLink;

    /// Returns the length of the text, the selection and the composing range.
    fn editor_span(&self) -> EditorSpan;

    /// Returns whether `byte` lies between two characters of the text or at
    /// one of its ends.
    fn editor_boundary(&self, byte: usize) -> bool;

    /// Hands the text of `range` to `visit`, in order and in as many pieces
    /// as suit the editor. The app asks only for ranges inside the text whose
    /// ends are character boundaries. When the pieces do not add up to the
    /// length of the range, the read fails with a warning.
    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str));

    /// Returns whether the text can have several lines, so that a keyboard's
    /// Enter key starts a new one instead of finishing the text. This is
    /// false unless the editor says otherwise.
    fn editor_multiline(&self) -> bool {
        false
    }

    /// Returns whether the editor keeps its text to itself, like a password
    /// field. No input method then reads the text through [`FocusedEditor`],
    /// whether or not it is shown. The app asks for every read, so an editor
    /// can become a secret while it has the focus.
    fn editor_sensitive(&self) -> bool {
        false
    }

    /// Returns how many characters a person can make the text long, or `None`
    /// for an editor that takes any length. The app can still give it more.
    /// It is there for a screen reader, and the editor itself shortens what
    /// an input method brings.
    fn editor_max_length(&self) -> Option<usize> {
        None
    }

    /// Returns which of its two places the caret takes when its byte has two,
    /// as at a line wrap. [`EditorSpan::selection`] gives the byte.
    fn caret_affinity(&self) -> TextAffinity {
        TextAffinity::default()
    }

    /// Returns where the caret stands at `at`, or `None` when the editor
    /// cannot say, as before its first layout.
    ///
    /// Like all of the geometry, this is in the coordinates of the widget's
    /// content box, whose top left corner is the origin, with the editor's
    /// own scrolling, alignment, line wrapping and text direction in it. An
    /// editor that leaves the geometry out still takes edits, but an input
    /// method cannot place anything beside its text.
    fn caret_rect(&self, _at: TextOffset) -> Option<Rect> {
        None
    }

    /// Adds the rectangles that cover the text of `range` to `out`, from top
    /// to bottom and from left to right in a line. A line has one for each
    /// stretch of text in one direction. The app asks only for ranges that
    /// [`EditorState::editor_text`] takes too.
    fn range_rects(&self, _range: Range<usize>, _out: &mut Vec<RangeRect>) {}

    /// Returns the place in the text nearest to `point`, or `None` when the
    /// editor cannot say.
    fn offset_at(&self, _point: Point) -> Option<TextOffset> {
        None
    }
}

impl<T: EditorState + ?Sized> EditorState for &T {
    fn editor_link(&self) -> &EditorLink {
        (**self).editor_link()
    }

    fn editor_span(&self) -> EditorSpan {
        (**self).editor_span()
    }

    fn editor_boundary(&self, byte: usize) -> bool {
        (**self).editor_boundary(byte)
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        (**self).editor_text(range, visit);
    }

    fn editor_multiline(&self) -> bool {
        (**self).editor_multiline()
    }

    fn editor_sensitive(&self) -> bool {
        (**self).editor_sensitive()
    }

    fn editor_max_length(&self) -> Option<usize> {
        (**self).editor_max_length()
    }

    fn caret_affinity(&self) -> TextAffinity {
        (**self).caret_affinity()
    }

    fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
        (**self).caret_rect(at)
    }

    fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
        (**self).range_rects(range, out);
    }

    fn offset_at(&self, point: Point) -> Option<TextOffset> {
        (**self).offset_at(point)
    }
}

/// One rectangle of the area a range of text covers, which is a stretch of
/// one line whose text runs in one direction.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RangeRect {
    /// The area, in the coordinates of the editor's content box.
    pub rect: Rect,
    /// The direction the text in it runs.
    pub direction: WritingDirection,
    /// Whether the range starts in it, at its left edge for text that runs
    /// to the right and at its right edge for text that runs to the left.
    pub contains_start: bool,
    /// Whether the range ends in it, at the edge across from the one a range
    /// starts at.
    pub contains_end: bool,
}

impl RangeRect {
    /// Returns a rectangle in the middle of a range, which holds neither of
    /// its ends.
    pub fn new(rect: Rect, direction: WritingDirection) -> RangeRect {
        RangeRect {
            rect,
            direction,
            contains_start: false,
            contains_end: false,
        }
    }
}

/// Ties an editor to the app while it has the focus, so that
/// [`editor_change`] reports its changes. An editor keeps one with
/// [`EditorLink::default`] and returns it from [`EditorState::editor_link`].
#[derive(Default)]
pub struct EditorLink {
    book: RefCell<Weak<EditorBook>>,
    focus: Cell<u64>,
}

impl EditorLink {
    pub(crate) fn attach(&self, book: &Rc<EditorBook>, focus: u64) {
        self.book.replace(Rc::downgrade(book));
        self.focus.set(focus);
    }

    /// Returns whether an input method reads the editor now. An editor can
    /// skip work whose only use is to tell it more, such as finding out what
    /// a change replaced.
    pub fn is_read(&self) -> bool {
        self.book().is_some()
    }

    /// Says that the running [`editor_change`] replaced `range` of the text
    /// with `len` new bytes, so an input method that keeps a copy has to read
    /// only those.
    ///
    /// A change that replaces several ranges says so for each of them, as it
    /// makes them, with `range` in the text of that moment. A change that
    /// says nothing counts as one of the whole text. Outside a change this
    /// does nothing.
    pub fn replaced(&self, range: Range<usize>, len: usize) {
        if let Some(book) = self.book()
            && book.phase.get() == Phase::Changing
        {
            let next = EditorReplacement { range, len };
            let before = book.replaced.take();
            book.replaced.replace(Some(
                before.map_or(next.clone(), |before| before.then(next)),
            ));
        }
    }

    fn book(&self) -> Option<Rc<EditorBook>> {
        let book = self.book.borrow().upgrade()?;
        let current = book
            .focused
            .borrow()
            .as_ref()
            .is_some_and(|focused| focused.focus == self.focus.get());
        current.then_some(book)
    }
}

impl fmt::Debug for EditorLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditorLink").finish_non_exhaustive()
    }
}

/// The length of an editor's text, with the selection and the composing range
/// in it. It holds positions and no text, so a sensitive editor gives it too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorSpan {
    len: usize,
    selection: (usize, usize),
    composing: Option<Range<usize>>,
}

impl EditorSpan {
    /// Returns the span of a text of `len` bytes. `selection` is the anchor
    /// and the cursor, which are equal for a caret. An empty `composing`
    /// range counts as none.
    ///
    /// # Errors
    ///
    /// Returns [`EditorTextError::OutOfBounds`] when a position lies past
    /// `len` or the composing range ends before it starts.
    pub fn new(
        len: usize,
        selection: (usize, usize),
        composing: Option<Range<usize>>,
    ) -> Result<EditorSpan, EditorTextError> {
        let outside = composing
            .as_ref()
            .is_some_and(|range| range.start > range.end || range.end > len);
        if selection.0.max(selection.1) > len || outside {
            return Err(EditorTextError::OutOfBounds);
        }
        Ok(EditorSpan {
            len,
            selection,
            composing: composing.filter(|range| !range.is_empty()),
        })
    }

    /// Returns the length of the text in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the anchor and the cursor of the selection. They are equal for
    /// a caret, and the cursor is the lower one when the selection was made
    /// backwards.
    pub fn selection(&self) -> (usize, usize) {
        self.selection
    }

    /// Returns the range the input method is still composing, if any.
    pub fn composing(&self) -> Option<Range<usize>> {
        self.composing.clone()
    }

    /// Returns an edit that changes nothing, as the start of one that does.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::editor::EditorSpan;
    ///
    /// let span = EditorSpan::new(5, (5, 5), Some(0..5))?;
    /// let mut edit = span.edit();
    /// edit.selection = (2, 2);
    /// assert_eq!(edit.composing, Some(0..5));
    /// # Ok::<(), smudge_core::editor::EditorTextError>(())
    /// ```
    pub fn edit(&self) -> EditorEdit {
        EditorEdit {
            replace: Vec::new(),
            selection: self.selection,
            composing: self.composing.clone(),
            continues: false,
            alone: false,
        }
    }
}

/// One change of an editor's text, selection and composing range, applied as
/// a whole or not at all.
///
/// It states the selection and the composing range that hold after it, so
/// what an edit does not mean to change has to be stated too.
/// [`EditorSpan::edit`] starts with everything as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditorEdit {
    /// The ranges to replace and their new texts, in order and without
    /// overlap. The offsets are those before the edit.
    pub replace: Vec<(Range<usize>, String)>,
    /// The anchor and the cursor after the edit.
    pub selection: (usize, usize),
    /// The composing range after the edit, or `None` to end the composition
    /// and keep its text.
    pub composing: Option<Range<usize>>,
    /// Whether undo takes this edit back together with the edit before it, as
    /// for the later edits of a batch, such as a correction that deletes a
    /// word and then writes another. It means nothing when something else
    /// changed the editor in between.
    pub continues: bool,
    /// Whether undo takes this edit back by itself, as for a word that the
    /// input method sent as a whole. Otherwise an editor may join it with its
    /// neighbors, as it joins letters that are typed one after the other.
    pub alone: bool,
}

/// The part of a text that a change replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditorReplacement {
    /// The part that is gone, in the text before the change.
    pub range: Range<usize>,
    /// How many bytes stand in its place, from the start of the range.
    pub len: usize,
}

impl EditorReplacement {
    fn is_nothing(&self) -> bool {
        self.range.is_empty() && self.len == 0
    }

    /// Returns the one replacement that covers this one and the `next`, whose
    /// range counts in the text this one left.
    fn then(self, next: EditorReplacement) -> EditorReplacement {
        if self.is_nothing() {
            return next;
        }
        if next.is_nothing() {
            return self;
        }
        let end = self.range.start.saturating_add(self.len);
        let reached = end.max(next.range.end);
        let start = self.range.start.min(next.range.start);
        EditorReplacement {
            range: start..self.range.end.saturating_add(reached - end),
            len: (reached - start)
                .saturating_sub(next.range.len())
                .saturating_add(next.len),
        }
    }
}

/// Why offsets do not describe a text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditorTextError {
    /// An offset lies past the end of the text, or a range ends before it
    /// starts.
    OutOfBounds,
    /// An offset lies inside a character.
    NotCharBoundary,
}

impl fmt::Display for EditorTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            EditorTextError::OutOfBounds => "an offset lies outside the text",
            EditorTextError::NotCharBoundary => "an offset lies inside a character",
        })
    }
}

impl Error for EditorTextError {}

/// A piece of an editor's text with the selection in it, small enough for a
/// platform that takes only so much.
///
/// The offsets always lie on character boundaries of the text, because
/// [`EditorText::new`] is the only way to make one.
///
/// ```compile_fail
/// use smudge_core::editor::EditorText;
///
/// let text = EditorText { text: "é".into(), start: 0, cursor: 1, anchor: 1 };
/// ```
///
/// ```compile_fail
/// use smudge_core::editor::EditorText;
///
/// let mut text = EditorText::new("é".into(), 0, 0).unwrap();
/// text.cursor = 1;
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorText {
    text: String,
    start: usize,
    cursor: usize,
    anchor: usize,
}

impl EditorText {
    /// Returns `text` with a selection from `anchor` to `cursor`, which are
    /// byte offsets into it.
    ///
    /// # Errors
    ///
    /// Returns [`EditorTextError::OutOfBounds`] when an offset lies past the
    /// end, and [`EditorTextError::NotCharBoundary`] when one lies inside a
    /// character.
    pub fn new(text: String, cursor: usize, anchor: usize) -> Result<EditorText, EditorTextError> {
        if cursor.max(anchor) > text.len() {
            return Err(EditorTextError::OutOfBounds);
        }
        if !text.is_char_boundary(cursor) || !text.is_char_boundary(anchor) {
            return Err(EditorTextError::NotCharBoundary);
        }
        Ok(EditorText {
            text,
            start: 0,
            cursor,
            anchor,
        })
    }

    /// Returns the same text, said to begin at byte `start` of the editor's
    /// whole text.
    pub fn with_start(self, start: usize) -> EditorText {
        EditorText { start, ..self }
    }

    /// Returns the text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns where the text begins in the editor's whole text.
    pub fn start(&self) -> usize {
        self.start
    }

    /// Returns the cursor as a byte offset into [`EditorText::text`].
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns the anchor as a byte offset into [`EditorText::text`].
    pub fn anchor(&self) -> usize {
        self.anchor
    }
}

/// What a platform counts text in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextUnit {
    /// UTF-16 code units, of which a character has one or two.
    Utf16,
    /// Unicode code points, of which a character is one.
    CodePoint,
}

impl TextUnit {
    fn of(self, char: char) -> usize {
        match self {
            TextUnit::Utf16 => char.len_utf16(),
            TextUnit::CodePoint => 1,
        }
    }
}

/// The state of one editor between two of its changes. The app assigns it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EditorRevision(u64);

/// One stay of the focus on a widget. The app assigns a new one whenever the
/// focus moves, and it never returns to an earlier one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FocusGeneration(u64);

/// Names one state of one editor while it keeps the focus.
///
/// Two keys are equal only when nothing about the editor changed between
/// them. An adapter that asks only whether the same editor still has the
/// focus compares every field but [`EditorKey::revision`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct EditorKey {
    /// The surface the editor is on.
    pub surface: SurfaceId,
    /// The editor's widget.
    pub node: WidgetId,
    /// The stay of the focus on the editor.
    pub focus: FocusGeneration,
    /// The state of the editor, which every change advances.
    pub revision: EditorRevision,
}

/// What a change of an editor touches.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditorChangeKind {
    /// The text, and the selection with it.
    Text,
    /// The selection or the composing range, while the text stays.
    Selection,
}

/// Who changed an editor.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditorOrigin {
    /// The application, such as a bound value, a timer or the handler of
    /// another widget.
    App,
    /// The person using the editor, with a key, a pointer or the clipboard.
    User,
    /// The input method.
    InputMethod,
    /// An assistive technology.
    Accessibility,
}

impl EditorOrigin {
    pub(crate) fn of(event: &InputEvent) -> EditorOrigin {
        match event {
            InputEvent::ImeCommit { .. }
            | InputEvent::ImePreedit { .. }
            | InputEvent::ImeEdit { .. } => EditorOrigin::InputMethod,
            _ => EditorOrigin::User,
        }
    }
}

/// Which side of a change an [`EditorEvent`] shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EditorPhase {
    /// The editor is about to change and shows its old state.
    Will,
    /// The editor has changed and shows its new state.
    Did,
}

/// A change of the focused editor, as
/// [`App::set_editor_observer`](crate::app::App::set_editor_observer)
/// reports it.
#[non_exhaustive]
pub struct EditorEvent<'a> {
    /// Whether the editor is about to change or has changed.
    pub phase: EditorPhase,
    /// What changes.
    pub kind: EditorChangeKind,
    /// Who changes it.
    pub origin: EditorOrigin,
    /// Whether an input method's edit ended differently than it asked for,
    /// such as a line break that a single line turned into a space. The
    /// input method then has to be told the editor's state. An editor that
    /// changes more than it was asked for says so through
    /// [`EditorLink::replaced`]. It is always false before the change and for
    /// a change that no edit asked for.
    pub adjusted: bool,
    /// The part of the text a change replaced, after a change of the kind
    /// [`EditorChangeKind::Text`]. `None` means that any of it can have
    /// changed. A change that left the text as it was has an empty range and
    /// no new bytes.
    pub replaced: Option<EditorReplacement>,
    /// The editor at this moment.
    pub editor: FocusedEditor<'a>,
}

/// Where an editor lies on its surface.
///
/// It maps the editor's content box, whose top left corner is the origin, to
/// the surface, both in logical pixels. The transforms of the editor and of
/// everything around it are a part of it, so the box can lie rotated, scaled or
/// skewed there.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct EditorTransform {
    map: Affine,
}

impl EditorTransform {
    /// Returns where a point of the content box lies on the surface.
    pub fn map_point(&self, point: Point) -> Point {
        self.map.point(point)
    }

    /// Returns the smallest upright rectangle around where `rect` lies on the
    /// surface.
    pub fn map_rect(&self, rect: Rect) -> Rect {
        self.map.rect(rect)
    }

    /// Returns which point of the content box lies at `point` of the surface,
    /// or `None` when a transform flattens the box to a line or a point.
    pub fn inverse_point(&self, point: Point) -> Option<Point> {
        Some(self.map.inverse()?.point(point))
    }
}

/// The editor that has the focus, as an input method may see it.
///
/// It answers for one state of the editor, which [`FocusedEditor::key`]
/// names. A sensitive editor gives its positions and no text.
#[derive(Copy, Clone)]
pub struct FocusedEditor<'a> {
    book: &'a EditorBook,
    state: &'a dyn EditorState,
    key: EditorKey,
}

impl<'a> FocusedEditor<'a> {
    /// Returns the same editor under another name of its state.
    pub(crate) fn named(self, key: EditorKey) -> FocusedEditor<'a> {
        FocusedEditor { key, ..self }
    }

    /// Returns the name of the state this shows.
    pub fn key(&self) -> EditorKey {
        self.key
    }

    /// Returns whether the editor keeps its text to itself, like a password
    /// field, whether or not it shows it on screen.
    pub fn is_sensitive(&self) -> bool {
        self.state.editor_sensitive()
    }

    /// Returns how many characters a person can make the text long, or `None`
    /// when it can have any length.
    pub fn max_length(&self) -> Option<usize> {
        self.state.editor_max_length()
    }

    /// Returns whether the text can have several lines.
    pub fn is_multiline(&self) -> bool {
        self.state.editor_multiline()
    }

    /// Returns the length of the text, the selection and the composing range.
    pub fn span(&self) -> EditorSpan {
        self.state.editor_span()
    }

    /// Returns the text of `range`, or `None` for a sensitive editor and for
    /// a range that lies outside the text or cuts a character.
    pub fn text(&self, range: Range<usize>) -> Option<String> {
        if self.is_sensitive() {
            return None;
        }
        self.read(range)
    }

    /// Returns the selected text and as much text around it as fits in
    /// `max_bytes`, cut between characters. It is `None` for a sensitive
    /// editor, and when the selected text alone is longer.
    pub fn text_around(&self, max_bytes: usize) -> Option<EditorText> {
        if self.is_sensitive() {
            return None;
        }
        let span = self.span();
        let (anchor, cursor) = span.selection();
        let (low, high) = (anchor.min(cursor), anchor.max(cursor));
        let room = max_bytes.checked_sub(high - low)?;
        let end = high + (span.len() - high).min(room - low.min(room / 2));
        let start = low - low.min(room - (end - high));
        let start = self.boundary_after(start, low);
        let end = self.boundary_before(end, high);
        let left = max_bytes - (end - start);
        let end = self.boundary_before(span.len().min(end + left), end);
        let left = max_bytes - (end - start);
        let start = self.boundary_after(start.saturating_sub(left), start);
        let text = self.read(start..end)?;
        EditorText::new(text, cursor - start, anchor - start)
            .ok()
            .map(|text| text.with_start(start))
    }

    /// Returns how many `unit`s the text of `range` has. The parts of the
    /// range outside the text count as nothing, and a character the range
    /// cuts counts whole. An empty range and a reversed one have none.
    pub fn count(&self, range: Range<usize>, unit: TextUnit) -> usize {
        if range.is_empty() {
            return 0;
        }
        let len = self.span().len();
        let start = self.boundary_before(range.start.min(len), 0);
        let end = self.boundary_after(range.end.min(len), len);
        let mut units = 0;
        let whole = start < end
            && self.visit(start..end, |piece| {
                units += piece.chars().map(|char| unit.of(char)).sum::<usize>();
            });
        if whole { units } else { 0 }
    }

    /// Returns the offset `by` units after `from`, or before it when `by` is
    /// negative, stopping at the ends of the text.
    ///
    /// A distance that ends inside a character goes on to its far side, so a
    /// deletion measured this way never leaves half of one. A `from` past the
    /// end counts as the end, and one inside a character as its start.
    ///
    /// This works for a sensitive editor too, and tells nothing about its
    /// text but how long its characters are.
    pub fn step(&self, from: usize, by: isize, unit: TextUnit) -> usize {
        let len = self.span().len();
        let from = self.boundary_before(from.min(len), 0);
        let wanted = by.unsigned_abs();
        let reach = wanted.saturating_mul(4);
        let mut to = from;
        let whole = if by < 0 {
            let start = self.boundary_after(from.saturating_sub(reach), from);
            let mut left = self.count(start..from, unit);
            let mut at = start;
            to = start;
            self.visit(start..from, |piece| {
                for char in piece.chars() {
                    if left >= wanted {
                        to = at;
                    }
                    left = left.saturating_sub(unit.of(char));
                    at += char.len_utf8();
                }
            })
        } else {
            let end = self.boundary_before(from.saturating_add(reach).min(len), from);
            let mut left = wanted;
            self.visit(from..end, |piece| {
                for char in piece.chars() {
                    if left > 0 {
                        to += char.len_utf8();
                    }
                    left = left.saturating_sub(unit.of(char));
                }
            })
        };
        if whole { to } else { from }
    }

    /// Returns the place of the caret, which is the cursor of the selection
    /// and the side of it the caret is on. [`FocusedEditor::caret_rect`]
    /// gives its rectangle.
    pub fn caret(&self) -> TextOffset {
        TextOffset {
            byte: self.span().selection.1,
            affinity: self.state.caret_affinity(),
        }
    }

    /// Returns the part of the editor's content box that shows on the
    /// surface, in the coordinates of the content box. It is empty when none
    /// of it does.
    ///
    /// The containers around the editor and the surface itself cut it. What
    /// lies over the editor does not count. A caret shows when its rectangle
    /// meets this one, also where the editor has scrolled its own text.
    pub fn visible(&self) -> Rect {
        self.book.visible.get()
    }

    /// Returns where the caret stands at `at`, in the editor's content box,
    /// or `None` when `at` is no place in the text or the editor has not
    /// been laid out. [`FocusedEditor::to_surface`] gives its place on the
    /// surface.
    ///
    /// A sensitive editor answers this too. An editor that scrolls to its
    /// caret after a change does so at the next frame, so an adapter reads
    /// the geometry again after a frame.
    pub fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
        (self.book.laid_out.get() && self.holds(at.byte))
            .then(|| self.state.caret_rect(at))
            .flatten()
    }

    /// Replaces the content of `out` with the rectangles that cover the text
    /// of `range`, from top to bottom and from left to right in a line. A
    /// line has one for each stretch of text in one direction.
    ///
    /// There are none for an empty range, for one that
    /// [`FocusedEditor::text`] would not take and before the first layout.
    pub fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
        out.clear();
        if self.book.laid_out.get()
            && range.start < range.end
            && self.holds(range.start)
            && self.holds(range.end)
        {
            self.state.range_rects(range, out);
        }
    }

    /// Returns the place in the text nearest to `point` of the editor's
    /// content box, or `None` when the editor cannot say or has not been laid
    /// out.
    /// [`EditorTransform::inverse_point`] turns a point of the surface into
    /// one of the content box.
    pub fn offset_at(&self, point: Point) -> Option<TextOffset> {
        if !self.book.laid_out.get() || !point.x.is_finite() || !point.y.is_finite() {
            return None;
        }
        self.state.offset_at(point).filter(|at| self.holds(at.byte))
    }

    /// Returns where the editor lies on its surface. An editor in a menu beside its
    /// window lies in the coordinates of the window here, and not of the menu.
    pub fn to_surface(&self) -> EditorTransform {
        self.book.transform.get()
    }

    fn holds(&self, byte: usize) -> bool {
        byte <= self.span().len() && self.state.editor_boundary(byte)
    }

    fn boundary_before(&self, byte: usize, floor: usize) -> usize {
        (floor..byte)
            .rev()
            .take(4)
            .fold(byte, |at, below| match self.state.editor_boundary(at) {
                true => at,
                false => below,
            })
    }

    fn boundary_after(&self, byte: usize, ceiling: usize) -> usize {
        (byte..ceiling)
            .take(4)
            .fold(byte, |at, _| match self.state.editor_boundary(at) {
                true => at,
                false => at + 1,
            })
    }

    fn read(&self, range: Range<usize>) -> Option<String> {
        if range.start > range.end
            || range.end > self.span().len()
            || !self.state.editor_boundary(range.start)
            || !self.state.editor_boundary(range.end)
        {
            return None;
        }
        let mut text = String::new();
        self.visit(range, |piece| text.push_str(piece))
            .then_some(text)
    }

    /// Hands the text of `range` to `visit` in pieces, and returns whether
    /// they were as long as the range.
    fn visit(&self, range: Range<usize>, visit: impl FnMut(&str)) -> bool {
        let whole = visit_text(self.state, range, visit);
        if !whole {
            self.book.warn_once(
                &self.book.warned_text,
                "an editor gave text of another length than it was asked for, so the input \
                 method cannot read it. EditorState::editor_text has to match \
                 EditorState::editor_span.",
            );
        }
        whole
    }

    /// Returns the state `edit` asks for, or `None` when it does not fit the
    /// text.
    fn expect(&self, edit: &EditorEdit) -> Option<Expected> {
        let len = self.span().len();
        let (mut kept, mut result) = (0, 0usize);
        for (range, new) in &edit.replace {
            if range.start < kept
                || range.start > range.end
                || range.end > len
                || !self.state.editor_boundary(range.start)
                || !self.state.editor_boundary(range.end)
            {
                return None;
            }
            result = result.checked_add(range.start - kept)?;
            result = result.checked_add(new.len())?;
            kept = range.end;
        }
        let result = result.checked_add(len - kept)?;
        let span = EditorSpan::new(result, edit.selection, edit.composing.clone()).ok()?;
        let (anchor, cursor) = span.selection;
        let mark = edit.composing.clone().unwrap_or_default();
        if ![anchor, cursor, mark.start, mark.end]
            .iter()
            .all(|&byte| self.boundary_after_edit(edit, byte))
        {
            return None;
        }
        let (Some(first), Some(last)) = (edit.replace.first(), edit.replace.last()) else {
            return Some(Expected { span, part: None });
        };
        if !self.book.is_observed() {
            return Some(Expected { span, part: None });
        }
        let range = first.0.start..last.0.end;
        let mut text = String::new();
        let mut kept = range.start;
        for (gone, new) in &edit.replace {
            if !self.visit(kept..gone.start, |piece| text.push_str(piece)) {
                return None;
            }
            text.push_str(new);
            kept = gone.end;
        }
        Some(Expected {
            span,
            part: Some((range, text)),
        })
    }

    /// Returns whether `byte` of the text after `edit` lies between two
    /// characters.
    fn boundary_after_edit(&self, edit: &EditorEdit, byte: usize) -> bool {
        let (mut old, mut new) = (0, 0);
        for (range, text) in &edit.replace {
            let start = new + (range.start - old);
            if byte <= start {
                break;
            }
            if byte < start + text.len() {
                return text.is_char_boundary(byte - start);
            }
            (old, new) = (range.end, start + text.len());
        }
        self.state.editor_boundary(old + (byte - new))
    }
}

impl fmt::Debug for FocusedEditor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FocusedEditor")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// Runs `mutate`, which changes the editor `state` shows, and reports the
/// change to whoever reads the focused editor.
///
/// Every change of an editor's text, selection or composing range has to run
/// inside one of these, wherever it comes from. The observer sees the editor
/// before and after it. An editor without the focus reports nothing. A change
/// inside another one belongs to it and is not reported by itself.
///
/// The observer can change the editor before `mutate` runs, so `mutate` works
/// out from the state it gets what it replaces. The offsets of an input
/// method's edit no longer fit then. For such an edit `mutate` does not run,
/// and this returns `None`. It returns what `mutate` returns otherwise.
///
/// An editor that knows which part of the text it replaces says so with
/// [`EditorLink::replaced`] in `mutate`.
///
/// # Examples
///
/// ```
/// use std::ops::Range;
///
/// use smudge_core::editor::{
///     EditorChangeKind, EditorLink, EditorSpan, EditorState, editor_change,
/// };
///
/// #[derive(Default)]
/// struct Note {
///     text: String,
///     link: EditorLink,
/// }
///
/// impl EditorState for Note {
///     fn editor_link(&self) -> &EditorLink {
///         &self.link
///     }
///
///     fn editor_span(&self) -> EditorSpan {
///         let end = self.text.len();
///         EditorSpan::new(end, (end, end), None).unwrap_or_default()
///     }
///
///     fn editor_boundary(&self, byte: usize) -> bool {
///         self.text.is_char_boundary(byte)
///     }
///
///     fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
///         visit(&self.text[range]);
///     }
/// }
///
/// let mut note = Note::default();
/// editor_change(&mut note, EditorChangeKind::Text, |note| note.text.push('é'));
/// assert_eq!(note.text, "é");
/// ```
pub fn editor_change<S: EditorState, R>(
    state: &mut S,
    kind: EditorChangeKind,
    mutate: impl FnOnce(&mut S) -> R,
) -> Option<R> {
    let Some(change) = Change::begin(state, kind) else {
        return Some(mutate(state));
    };
    let result = (!change.overtaken).then(|| mutate(state));
    change.finish(state);
    result
}

fn visit_text(state: &dyn EditorState, range: Range<usize>, mut visit: impl FnMut(&str)) -> bool {
    let len = range.len();
    if len == 0 {
        return true;
    }
    let mut given = 0usize;
    state.editor_text(range, &mut |piece| {
        given = given.saturating_add(piece.len());
        if given <= len {
            visit(piece);
        }
    });
    given == len
}

/// What an input method's edit should leave behind.
struct Expected {
    span: EditorSpan,
    /// The part of the old text that the edit replaces, and what should stand
    /// in its place. `None` when the edit replaces nothing or nobody asks.
    part: Option<(Range<usize>, String)>,
}

impl Expected {
    /// Returns whether the editor did what it was asked for. `replaced` is
    /// what it says it replaced.
    fn matches(&self, state: &dyn EditorState, replaced: Option<&EditorReplacement>) -> bool {
        let within = |gone: &EditorReplacement| {
            gone.is_nothing()
                || self.part.as_ref().is_some_and(|(range, _)| {
                    range.start <= gone.range.start && gone.range.end <= range.end
                })
        };
        state.editor_span() == self.span
            && replaced.is_none_or(within)
            && self.part.as_ref().is_none_or(|(range, text)| {
                let mut rest = Some(text.as_str());
                visit_text(state, range.start..range.start + text.len(), |piece| {
                    rest = rest.and_then(|rest| rest.strip_prefix(piece));
                }) && rest == Some("")
            })
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Phase {
    Idle,
    Changing,
    Observing,
}

struct Focused {
    node: WidgetId,
    focus: u64,
    owner: Owner,
}

type Observer = Box<dyn FnMut(&EditorEvent<'_>)>;

/// The state one tree keeps about its focused editor, made when something
/// first reads editors.
pub(crate) struct EditorBook {
    surface: SurfaceId,
    /// The parts of the tree that only an app with a book runs. They are
    /// reached through here so an app without one does not link them.
    pub(crate) hooks: &'static EditorHooks,
    focused: RefCell<Option<Focused>>,
    revision: Cell<u64>,
    transform: Cell<EditorTransform>,
    visible: Cell<Rect>,
    laid_out: Cell<bool>,
    phase: Cell<Phase>,
    origin: Cell<EditorOrigin>,
    expected: RefCell<Option<Expected>>,
    replaced: RefCell<Option<EditorReplacement>>,
    observer: RefCell<Option<Observer>>,
    warned_text: Cell<bool>,
    warned_nested: Cell<bool>,
}

pub(crate) struct EditorHooks {
    pub(crate) attach: fn(&WidgetTree, &Rc<EditorBook>),
    pub(crate) apply: fn(&mut WidgetTree, EditorKey, EditorEdit) -> bool,
}

impl EditorBook {
    pub(crate) fn new(surface: SurfaceId, hooks: &'static EditorHooks) -> EditorBook {
        EditorBook {
            surface,
            hooks,
            focused: RefCell::default(),
            revision: Cell::new(0),
            transform: Cell::default(),
            visible: Cell::default(),
            laid_out: Cell::default(),
            phase: Cell::new(Phase::Idle),
            origin: Cell::new(EditorOrigin::App),
            expected: RefCell::default(),
            replaced: RefCell::default(),
            observer: RefCell::default(),
            warned_text: Cell::new(false),
            warned_nested: Cell::new(false),
        }
    }

    pub(crate) fn observe(&self, observer: impl FnMut(&EditorEvent<'_>) + 'static) {
        self.observer.replace(Some(Box::new(observer)));
    }

    fn is_observed(&self) -> bool {
        self.observer.borrow().is_some()
    }

    pub(crate) fn blur(&self) {
        self.focused.replace(None);
    }

    pub(crate) fn focus(&self, node: WidgetId, focus: u64, owner: Owner) {
        self.focused.replace(Some(Focused { node, focus, owner }));
        self.advance();
    }

    /// Records the content box and what cuts it, both in the same coordinates,
    /// the map from the box to the surface, and whether a layout has placed it at
    /// all.
    pub(crate) fn place(&self, content: Rect, clip: Rect, map: Affine, laid_out: bool) {
        self.laid_out.set(laid_out);
        let offset = content.origin();
        self.transform.set(EditorTransform { map });
        let back = Point {
            x: -offset.x,
            y: -offset.y,
        };
        let visible = content.intersect(clip);
        self.visible.set(if visible.is_empty() {
            visible
        } else {
            visible.translated(back)
        });
    }

    pub(crate) fn key(&self) -> Option<EditorKey> {
        self.focused.borrow().as_ref().map(|focused| EditorKey {
            surface: self.surface,
            node: focused.node,
            focus: FocusGeneration(focused.focus),
            revision: EditorRevision(self.revision.get()),
        })
    }

    pub(crate) fn view<'a>(&'a self, state: &'a dyn EditorState) -> Option<FocusedEditor<'a>> {
        Some(FocusedEditor {
            book: self,
            state,
            key: self.key()?,
        })
    }

    /// Checks `edit` against `state` and keeps what it should lead to, for
    /// the change that applies it.
    pub(crate) fn expect(&self, state: &dyn EditorState, edit: &EditorEdit) -> bool {
        let expected = self.view(state).and_then(|editor| editor.expect(edit));
        let fits = expected.is_some();
        self.expected.replace(expected);
        fits
    }

    pub(crate) fn applied(&self) {
        self.expected.replace(None);
    }

    pub(crate) fn advance(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    fn origin(&self) -> EditorOrigin {
        let origin = self.origin.get();
        let own = || {
            let focused = self.focused.borrow();
            Owner::current()
                .zip(focused.as_ref())
                .is_some_and(|(current, focused)| current.is(&focused.owner))
        };
        if origin == EditorOrigin::User && !own() {
            return EditorOrigin::App;
        }
        origin
    }

    fn warn_once(&self, warned: &Cell<bool>, message: &str) {
        if !warned.replace(true) {
            crate::diagnostics::warn(message);
        }
    }
}

/// Attributes the changes made while it lives, and gives the attribution back
/// to what it was when dropped.
pub(crate) struct OriginScope {
    book: Rc<EditorBook>,
    before: EditorOrigin,
}

impl OriginScope {
    pub(crate) fn enter(book: &Rc<EditorBook>, origin: EditorOrigin) -> OriginScope {
        OriginScope {
            book: Rc::clone(book),
            before: book.origin.replace(origin),
        }
    }
}

impl Drop for OriginScope {
    fn drop(&mut self) {
        self.book.origin.set(self.before);
    }
}

/// A change that is being reported. Dropping it ends the change, also when
/// the editor or the observer panicked.
struct Change {
    book: Rc<EditorBook>,
    kind: EditorChangeKind,
    origin: EditorOrigin,
    /// Whether the observer changed the editor before an input method's edit
    /// reached it.
    overtaken: bool,
    finished: bool,
}

impl Change {
    fn begin(state: &dyn EditorState, kind: EditorChangeKind) -> Option<Change> {
        let book = state.editor_link().book()?;
        match book.phase.get() {
            Phase::Idle => {}
            Phase::Changing => return None,
            Phase::Observing => {
                book.advance();
                book.warn_once(
                    &book.warned_nested,
                    "an editor observer changed the editor it was told about. The change is \
                     applied and not reported.",
                );
                return None;
            }
        }
        book.replaced.replace(None);
        let revision = book.revision.get();
        let mut change = Change {
            kind,
            origin: book.origin(),
            book,
            overtaken: false,
            finished: false,
        };
        change.report(state, EditorPhase::Will);
        change.overtaken =
            change.book.expected.borrow().is_some() && change.book.revision.get() != revision;
        Some(change)
    }

    fn finish(mut self, state: &dyn EditorState) {
        self.finished = true;
        self.book.advance();
        self.report(state, EditorPhase::Did);
    }

    fn report(&self, state: &dyn EditorState, phase: EditorPhase) {
        self.book.phase.set(Phase::Observing);
        if let Some(observer) = self.book.observer.borrow_mut().as_mut()
            && let Some(editor) = self.book.view(state)
        {
            let replaced = match self.kind {
                EditorChangeKind::Text => self.book.replaced.borrow().clone(),
                EditorChangeKind::Selection => None,
            };
            let adjusted = phase == EditorPhase::Did
                && self
                    .book
                    .expected
                    .borrow()
                    .as_ref()
                    .is_some_and(|expected| !expected.matches(state, replaced.as_ref()));
            observer(&EditorEvent {
                phase,
                kind: self.kind,
                origin: self.origin,
                adjusted,
                replaced,
                editor,
            });
        }
        self.book.phase.set(Phase::Changing);
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        if !self.finished {
            self.book.advance();
        }
        self.book.phase.set(Phase::Idle);
    }
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
