//! Selection across read-only text blocks.
//!
//! A [`selection_scope`] holds one selection over many labels and rich text
//! paragraphs, the blocks, in the order of a list of keys. The selection's
//! ends are a block's key and a byte offset into its text, so a selection
//! survives scrolling and virtualization: a block that mounts again finds
//! its part from the scope, and copy reads the text of blocks that are not
//! mounted through the scope's `text_of`.
//!
//! The scope takes the presses and holds the keyboard focus, which copy
//! needs. A block opts in with [`SelectableExt::selectable`] and listens with
//! [`Element::on_drag_over`], turning the point under a drag into an offset
//! with its own layout, so the hit test runs in the block's own coordinates
//! wherever a scroll view moved it. A drag held past the edge of a scroll
//! view inside the scope scrolls it, and the rows that pass the edge extend
//! the selection.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;
use std::rc::{Rc, Weak};

use icu_segmenter::GraphemeClusterSegmenter;
use parley::editing::Selection as ParagraphSelection;
use parley::layout::{Affinity, Cluster};
use parley::{Brush, Cursor};
use smudge_core::element::{Element, FocusTarget, GestureOrder, IntoElement, Value, show};
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::input::{ClipboardAction, Drag, Handled, Key, KeyEvent, event_time};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{
    Owner, RenderEffect, RwSignal, prelude::*, provide_context, use_context, write_back,
};
use smudge_core::semantics::{TextAffinity, TextOffset, TextSelection};
use smudge_core::style::{Part, TextAlign, WritingDirection, px};
use smudge_core::widget::{AvailableSpace, PaintCx, Panel, panel};
use web_time::Instant;

use crate::chrome::{DOUBLE_CLICK_DISTANCE, DOUBLE_CLICK_TIME};
use crate::input::Laid;
use crate::label::{Label, LabelLayout};
use crate::layout::{
    CutPlacement, LinePlacement, RichLayout, TextLayout, aligned_rtl, caret_rect, cursor_at_point,
    placed, rtl_cluster_edge, rtl_line_index, rtl_logical_end,
};
use crate::rich_text::{LayoutSink, RichText};

/// An append-sharing snapshot of the keys in a selection scope.
///
/// Cloning preserves the current length without copying keys. Extending the
/// latest snapshot shares its existing prefix. Extending an older snapshot
/// first copies only that snapshot's retained prefix to separate storage.
/// Use a new list when replacing or reordering keys.
///
/// ```
/// use smudge_text::SelectionKeys;
///
/// let mut keys = SelectionKeys::new(vec![0, 1]);
/// let before = keys.clone();
/// keys.extend([2, 3]);
/// assert_eq!(before.len(), 2);
/// assert_eq!(keys.len(), 4);
/// ```
pub struct SelectionKeys<K> {
    backing: Rc<RefCell<Vec<K>>>,
    len: usize,
    tail: Option<Rc<[K]>>,
}

impl<K> Clone for SelectionKeys<K> {
    fn clone(&self) -> Self {
        Self {
            backing: Rc::clone(&self.backing),
            len: self.len,
            tail: self.tail.clone(),
        }
    }
}

impl<K> SelectionKeys<K> {
    /// Creates a snapshot containing `keys` in their selection order.
    ///
    /// ```
    /// use smudge_text::SelectionKeys;
    ///
    /// let keys = SelectionKeys::new(vec!["first", "second"]);
    /// assert_eq!(keys.len(), 2);
    /// ```
    pub fn new(keys: Vec<K>) -> Self {
        Self {
            len: keys.len(),
            backing: Rc::new(RefCell::new(keys)),
            tail: None,
        }
    }

    /// Keeps `tail` after every other key, in place of any earlier tail.
    /// Keys appended later go before it, such as the lines of a growing
    /// document that ends with its footnotes.
    ///
    /// ```
    /// use smudge_text::SelectionKeys;
    ///
    /// let mut keys = SelectionKeys::new(vec!["line 1"]).with_tail(vec!["note"]);
    /// keys.extend(["line 2"]);
    /// assert_eq!(keys.to_vec(), ["line 1", "line 2", "note"]);
    /// ```
    pub fn with_tail(mut self, tail: Vec<K>) -> Self {
        self.tail = (!tail.is_empty()).then(|| Rc::from(tail));
        self
    }

    fn tail(&self) -> &[K] {
        self.tail.as_deref().unwrap_or_default()
    }

    /// Returns the number of keys retained by this snapshot.
    ///
    /// ```
    /// use smudge_text::SelectionKeys;
    ///
    /// let keys = SelectionKeys::new(vec![0, 1]);
    /// assert_eq!(keys.len(), 2);
    /// ```
    pub fn len(&self) -> usize {
        self.len + self.tail().len()
    }

    /// Returns whether this snapshot contains no keys.
    ///
    /// ```
    /// use smudge_text::SelectionKeys;
    ///
    /// let keys = SelectionKeys::<usize>::new(Vec::new());
    /// assert!(keys.is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<K: Clone> SelectionKeys<K> {
    /// Copies the keys retained by this snapshot in their selection order.
    ///
    /// ```
    /// use smudge_text::SelectionKeys;
    ///
    /// let mut keys = SelectionKeys::new(vec![0]);
    /// let first = keys.clone();
    /// keys.extend([1]);
    /// assert_eq!(first.to_vec(), vec![0]);
    /// assert_eq!(keys.to_vec(), vec![0, 1]);
    /// ```
    pub fn to_vec(&self) -> Vec<K> {
        [&self.backing.borrow()[..self.len], self.tail()].concat()
    }

    /// Appends keys without copying the existing prefix of the latest snapshot,
    /// before the tail [`SelectionKeys::with_tail`] set.
    ///
    /// An older snapshot detaches its retained prefix before appending, leaving
    /// all other snapshots unchanged.
    ///
    /// ```
    /// use smudge_text::SelectionKeys;
    ///
    /// let mut keys = SelectionKeys::new(vec![0]);
    /// let mut branch = keys.clone();
    /// keys.extend([1, 2]);
    /// branch.extend([3]);
    /// assert_eq!(keys.len(), 3);
    /// assert_eq!(branch.len(), 2);
    /// ```
    pub fn extend(&mut self, keys: impl IntoIterator<Item = K>) {
        let keys: Vec<K> = keys.into_iter().collect();
        if self.len < self.backing.borrow().len() {
            let prefix = self.backing.borrow()[..self.len].to_vec();
            self.backing = Rc::new(RefCell::new(prefix));
        }
        let mut backing = self.backing.borrow_mut();
        backing.extend(keys);
        self.len = backing.len();
    }
}

enum Keys<K> {
    Fixed(Rc<[K]>),
    Appending(SelectionKeys<K>),
}

impl<K> Keys<K> {
    /// Reads the keys that can grow and the tail that stays after them.
    fn with<R>(&self, f: impl FnOnce(&[K], &[K]) -> R) -> R {
        match self {
            Self::Fixed(keys) => f(keys, &[]),
            Self::Appending(keys) => f(&keys.backing.borrow()[..keys.len], keys.tail()),
        }
    }

    /// The position of the first tail key.
    fn tail_start(&self) -> usize {
        match self {
            Self::Fixed(keys) => keys.len(),
            Self::Appending(keys) => keys.len,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Fixed(a), Self::Fixed(b)) => Rc::ptr_eq(a, b),
            (Self::Appending(a), Self::Appending(b)) => {
                Rc::ptr_eq(&a.backing, &b.backing) && a.len == b.len && same_tail(a, b)
            }
            _ => false,
        }
    }

    fn extends(&self, old: &Self) -> bool {
        matches!((self, old), (Self::Appending(new), Self::Appending(old))
            if Rc::ptr_eq(&new.backing, &old.backing)
                && new.len > old.len
                && same_tail(new, old))
    }
}

fn same_tail<K>(a: &SelectionKeys<K>, b: &SelectionKeys<K>) -> bool {
    match (&a.tail, &b.tail) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

fn drag_hit<K: Clone>(sink: LayoutSink, key: K) -> impl Fn(Point) -> Option<Hit<K>> {
    move |at| {
        let shared = sink.borrow();
        let layout = shared.as_ref()?.borrow();
        Some(rich_hit(key.clone(), layout.as_ref()?, at))
    }
}

fn rich_hit<K: Clone>(key: K, layout: &RichLayout, at: Point) -> Hit<K> {
    box_hit(key.clone(), layout, at).unwrap_or_else(|| {
        let mut found = hit(key, &layout.layout, at);
        found.at.offset = layout.source_offset(found.at.offset);
        found.word = layout.source_offset(found.word.start)..layout.source_offset(found.word.end);
        found
    })
}

#[cfg(test)]
thread_local! {
    static KEYS_INDEXED: Cell<usize> = const { Cell::new(0) };
}

/// One end of a selection: a block and a byte offset into its text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Endpoint<K> {
    /// The key of the block.
    pub(crate) key: K,
    /// The byte offset into the block's text.
    pub(crate) offset: usize,
    /// The visual side of a boundary shared by two runs.
    pub(crate) affinity: TextAffinity,
}

/// What a drag found under the pointer: the block, the offset there, and the
/// word around it.
struct Hit<K> {
    /// The offset under the pointer.
    at: Endpoint<K>,
    /// The byte range of the word under the pointer.
    word: Range<usize>,
    /// Where the pointer is, relative to the block's content box.
    point: Point,
    /// The visual caret at the hit in aligned RTL text.
    cursor: Option<Cursor>,
}

/// The order of a scope's blocks and the position of each key, indexed when
/// replaced and extended when keys append, so a drag looks a key up instead
/// of scanning for it.
pub(crate) struct Order<K> {
    /// The keys in order.
    keys: Keys<K>,
    /// The position of each key in `keys` before the tail.
    positions: HashMap<K, usize>,
    /// The position of each tail key within the tail, which stays the same
    /// while the keys before it grow.
    tail: HashMap<K, usize>,
}

impl<K: Clone + Eq + Hash> Order<K> {
    /// Indexes `keys`. A key listed twice keeps its first position.
    fn new(keys: Keys<K>) -> Order<K> {
        let mut order = Order {
            positions: HashMap::with_capacity(keys.tail_start()),
            tail: HashMap::new(),
            keys,
        };
        order.index_from(0);
        order
            .keys
            .with(|_, tail| index_keys(&mut order.tail, tail, 0));
        order
    }

    fn index_from(&mut self, from: usize) {
        self.keys
            .with(|keys, _| index_keys(&mut self.positions, keys, from));
    }

    fn append(&mut self, keys: Keys<K>) {
        let from = self.keys.tail_start();
        self.keys = keys;
        self.index_from(from);
    }

    /// Returns the position of `key`, or `None` when it is not listed.
    fn position(&self, key: &K) -> Option<usize> {
        self.positions
            .get(key)
            .copied()
            .or_else(|| Some(self.keys.tail_start() + self.tail.get(key)?))
    }

    /// Returns the key at position `at`.
    fn key(&self, at: usize) -> Option<K> {
        self.keys
            .with(|keys, tail| keys.get(at).or_else(|| tail.get(at - keys.len())).cloned())
    }

    /// Returns whether `other` lists the same keys from `first` to `last`.
    fn same_between(&self, other: &Order<K>, first: &K, last: &K) -> bool {
        let range = |order: &Order<K>| Some(order.position(first)?..=order.position(last)?);
        let (Some(here), Some(there)) = (range(self), range(other)) else {
            return false;
        };
        self.keys.with(|keys, tail| {
            other.keys.with(|others, others_tail| {
                let keys = keys.iter().chain(tail);
                let others = others.iter().chain(others_tail);
                keys.take(here.end() + 1)
                    .skip(*here.start())
                    .eq(others.take(there.end() + 1).skip(*there.start()))
            })
        })
    }

    /// Returns the last key.
    fn last(&self) -> Option<K> {
        self.keys
            .with(|keys, tail| tail.last().or(keys.last()).cloned())
    }
}

/// Records the position of each of `keys` from `from` on, keeping the first
/// position of a key listed twice.
fn index_keys<K: Clone + Eq + Hash>(positions: &mut HashMap<K, usize>, keys: &[K], from: usize) {
    for (at, key) in keys.iter().enumerate().skip(from) {
        #[cfg(test)]
        KEYS_INDEXED.set(KEYS_INDEXED.get() + 1);
        positions.entry(key.clone()).or_insert(at);
    }
}

/// Returns `a` and `b` in block order, then offset order, or `None` when
/// either key is not in `order`.
pub(crate) fn ordered<K: Clone + Eq + Hash>(
    order: &Order<K>,
    a: &Endpoint<K>,
    b: &Endpoint<K>,
) -> Option<(Endpoint<K>, Endpoint<K>)> {
    let first = order.position(&a.key)?;
    let second = order.position(&b.key)?;
    if (first, a.offset) <= (second, b.offset) {
        Some((a.clone(), b.clone()))
    } else {
        Some((b.clone(), a.clone()))
    }
}

/// Returns the byte range the selection from `start` to `end`, in order,
/// covers in the block of `key`, with `usize::MAX` for a block selected to
/// its end, or `None` when it covers nothing of it.
pub(crate) fn block_range<K: Clone + Eq + Hash>(
    order: &Order<K>,
    start: &Endpoint<K>,
    end: &Endpoint<K>,
    key: &K,
) -> Option<Range<usize>> {
    let at = order.position(key)?;
    let first = order.position(&start.key)?;
    let last = order.position(&end.key)?;
    if at < first || at > last {
        return None;
    }
    let from = if at == first { start.offset } else { 0 };
    let to = if at == last { end.offset } else { usize::MAX };
    (from < to).then_some(from..to)
}

/// Joins the selected text of every block from `start` to `end`, in order,
/// with a newline between blocks, reading each block's text through
/// `text_of`.
pub(crate) fn join<K: Clone + Eq + Hash>(
    order: &Order<K>,
    start: &Endpoint<K>,
    end: &Endpoint<K>,
    text_of: impl Fn(&K) -> String,
) -> String {
    let (Some(first), Some(last)) = (order.position(&start.key), order.position(&end.key)) else {
        return String::new();
    };
    let mut joined = String::new();
    order.keys.with(|keys, tail| {
        let keys = keys.iter().chain(tail);
        for (at, key) in keys.enumerate().take(last + 1).skip(first) {
            let text = text_of(key);
            let from = if at == first { start.offset } else { 0 };
            let to = if at == last { end.offset } else { text.len() };
            let from = floor_boundary(&text, from);
            let to = floor_boundary(&text, to).max(from);
            if at > first {
                joined.push('\n');
            }
            joined.push_str(&text[from..to]);
        }
    });
    joined
}

/// Moves the ends of the selection from `start` to `end`, ordered in `old`,
/// onto the blocks that `new` still lists: an end whose block is gone moves
/// to the nearest surviving block inside the selection, the start to its
/// beginning and the end to its end. Returns `None` when no block between
/// them survives.
pub(crate) fn carried<K: Clone + Eq + Hash>(
    old: &Order<K>,
    new: &Order<K>,
    start: &Endpoint<K>,
    end: &Endpoint<K>,
) -> Option<(Endpoint<K>, Endpoint<K>)> {
    let first = old.position(&start.key)?;
    let last = old.position(&end.key)?;
    let survivor = |backward: bool| {
        old.keys.with(|keys, tail| {
            let survives = |at: &usize| {
                let key = keys.get(*at).or_else(|| tail.get(at - keys.len()));
                key.is_some_and(|key| new.position(key).is_some())
            };
            let mut between = first..=last;
            if backward {
                between.rfind(survives)
            } else {
                between.find(survives)
            }
        })
    };
    let start = if new.position(&start.key).is_some() {
        start.clone()
    } else {
        Endpoint {
            key: old.key(survivor(false)?)?,
            offset: 0,
            affinity: TextAffinity::Downstream,
        }
    };
    let end = if new.position(&end.key).is_some() {
        end.clone()
    } else {
        Endpoint {
            key: old.key(survivor(true)?)?,
            offset: usize::MAX,
            affinity: TextAffinity::Downstream,
        }
    };
    ordered(new, &start, &end)
}

/// Returns the start of the grapheme cluster of `text` that holds
/// `offset`, or the end of `text` from there on.
fn grapheme_start(text: &str, offset: usize) -> usize {
    GraphemeClusterSegmenter::new()
        .segment_str(text)
        .take_while(|&boundary| boundary <= offset)
        .last()
        .unwrap_or(0)
}

/// Returns `offset` clamped into `text` and moved back to a character
/// boundary.
fn floor_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// The signal of a mounted block's selected range.
type SelectionSignal = RwSignal<Option<TextSelection>>;

fn scope_affinity(cursor: Cursor) -> TextAffinity {
    match cursor.affinity() {
        Affinity::Upstream => TextAffinity::Upstream,
        Affinity::Downstream => TextAffinity::Downstream,
    }
}

/// The caret byte offset, its upstream affinity, and the gesture that moved it.
/// A newly mounted block keeps all three through its first measurement and paint.
type RevealAt = (usize, bool, GestureOrder);
type RevealSignal = RwSignal<Option<RevealAt>>;

type RevealKey<K> = Box<dyn Fn(&K) -> bool>;

/// A reveal may arrive before a newly mounted block has measured its text.
#[derive(Clone)]
pub(crate) struct BlockReveal {
    requested: RevealSignal,
    retry: Rc<RevealRetry>,
}

struct RevealRetry {
    /// Remeasurement can replace the lines without changing this content width.
    width: Cell<Option<f32>>,
    direction: Cell<WritingDirection>,
    align: Cell<TextAlign>,
    waiting: Cell<bool>,
    current: Cell<Option<RevealAt>>,
    /// Where the content box begins, relative to the block's rectangle.
    inset: Cell<Point>,
    /// The scope, whose handles hang under the text, and the id of the block.
    host: OnceCell<(Weak<dyn HandlesHost>, u64)>,
}

impl BlockReveal {
    pub(crate) fn new(requested: RevealSignal) -> Self {
        let initial = requested.read(|request| *request);
        Self {
            requested,
            retry: Rc::new(RevealRetry {
                width: Cell::new(None),
                direction: Cell::default(),
                align: Cell::default(),
                waiting: Cell::new(false),
                current: Cell::new(initial),
                inset: Cell::default(),
                host: OnceCell::new(),
            }),
        }
    }

    fn query(
        &self,
        nav: &Rc<dyn Nav>,
        explicit: Option<Rect>,
    ) -> Option<(Option<GestureOrder>, impl Fn() -> Option<Rect> + use<>)> {
        let request = self.requested.get();
        let order = if explicit.is_some() {
            self.clear();
            None
        } else {
            let (_, _, order) = request?;
            write_back(|| self.requested.set(None));
            Some(order)
        };
        let nav = nav.clone();
        let retry = self.retry.clone();
        Some((order, move || {
            explicit.or_else(|| {
                let (offset, upstream, gesture) = retry.current.get()?;
                if Some(gesture) != order {
                    return None;
                }
                let rect = retry.caret(&*nav, offset, upstream);
                retry.waiting.set(rect.is_none());
                rect
            })
        }))
    }

    fn clear(&self) {
        self.retry.current.set(None);
        self.retry.waiting.set(false);
        if self.requested.read(Option::is_some) {
            write_back(|| self.requested.set(None));
        }
    }

    fn request(&self, request: RevealAt) {
        self.retry.current.set(Some(request));
        self.requested.set(Some(request));
    }

    /// Tells which edge the lines start at.
    pub(crate) fn set_direction(&self, direction: WritingDirection) {
        self.retry.direction.set(direction);
    }

    /// Tells where the lines sit in the width they have to spare.
    pub(crate) fn set_align(&self, align: TextAlign) {
        self.retry.align.set(align);
    }

    /// Tells where the content box begins, relative to the block's rectangle.
    pub(crate) fn set_inset(&self, inset: Point) {
        self.retry.inset.set(inset);
    }

    /// Returns the end of a selection at `offset`, relative to the block's
    /// rectangle, on the line of the text before it when it is the `last` one.
    fn place(&self, nav: &Rc<dyn Nav>, offset: usize, last: bool) -> Option<Rect> {
        let caret = self.retry.caret(&**nav, offset, last)?;
        let caret = caret.translated(self.retry.inset.get());
        Some(Rect::new(caret.x0, caret.y0, caret.x0, caret.y1))
    }

    fn place_handles(&self) {
        if let Some((host, id)) = self.retry.host.get()
            && let Some(host) = host.upgrade()
        {
            host.block_placed(*id);
        }
    }

    /// Remembers settled geometry even while the block is clipped before paint.
    pub(crate) fn measured(&self, width: f32) {
        self.retry.width.set(Some(width));
        self.retry();
        self.place_handles();
    }

    /// Resubmits a caret whose query ran before the block had a usable layout.
    fn retry(&self) {
        if self.retry.waiting.replace(false) {
            self.requested.set(self.retry.current.get());
        }
    }

    /// Paint can provide the first usable layout of a newly mounted row.
    pub(crate) fn painted(&self, width: f32) {
        if self.retry.waiting.get() {
            self.measured(width);
        } else {
            self.place_handles();
        }
    }
}

impl RevealRetry {
    /// Returns the caret as paint will place it, or `None` before the block has
    /// a usable layout.
    fn caret(&self, nav: &dyn Nav, offset: usize, upstream: bool) -> Option<Rect> {
        let width = self.width.get();
        let placement = LinePlacement::new(
            width.unwrap_or_default(),
            self.align.get(),
            self.direction.get(),
        );
        if !placement.is_left() && width.is_none() {
            return None;
        }
        nav.caret(offset, upstream, placement)
    }
}

/// One step the keyboard moves the selection's moving end by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// One grapheme back.
    Left,
    /// One grapheme on.
    Right,
    /// To the start of the word, or of the word before.
    WordLeft,
    /// To the end of the word, or of the word after.
    WordRight,
    /// One line up.
    Up,
    /// One line down.
    Down,
    /// To the start of the line.
    LineStart,
    /// To the end of the line.
    LineEnd,
}

impl Step {
    /// Whether the step goes toward the start of the text in a block whose
    /// text runs right to left when `rtl` is set. Left and right are visual,
    /// so they go the other way through such a block.
    fn backward(self, rtl: bool) -> bool {
        match self {
            Step::Left | Step::WordLeft => !rtl,
            Step::Right | Step::WordRight => rtl,
            Step::Up | Step::LineStart => true,
            Step::Down | Step::LineEnd => false,
        }
    }

    /// Whether the step crosses into the next block at an edge, which a
    /// move to a line's start or end never does.
    fn crosses(self) -> bool {
        !matches!(self, Step::LineStart | Step::LineEnd)
    }
}

/// The carried selection and the sticky x position for aligned RTL rows.
pub(crate) type NavPosition = (ParagraphSelection, Option<f32>);

/// What a keyboard step did inside a mounted block.
pub(crate) enum Stepped {
    /// The block has no layout yet, so its text has to answer.
    NoLayout,
    /// The step would leave the block.
    Edge,
    /// The step moved to this selection's focus.
    Moved(NavPosition, usize),
}

impl Stepped {
    /// Carries a cursor whose index is in the original text.
    fn moved(position: NavPosition) -> Self {
        let offset = position.0.focus().index();
        Self::Moved(position, offset)
    }
}

/// What a mounted block answers about its own text, from its layout.
pub(crate) trait Nav {
    /// Steps from `offset`, continuing `from` when it ends there, which keeps
    /// the line a caret at a soft wrap belongs to and the column a run of
    /// vertical steps holds.
    fn step(&self, from: Option<NavPosition>, offset: usize, step: Step) -> Stepped;

    /// Returns the caret at `offset`, at the end of the line before it when
    /// `upstream` is set, relative to the block's content box.
    fn caret(&self, offset: usize, upstream: bool, placement: LinePlacement) -> Option<Rect>;

    /// Returns whether the block's text runs right to left, or `None` before
    /// it has a layout.
    fn rtl(&self) -> Option<bool>;

    /// Returns the length of the block's text, or `None` before it has a
    /// layout.
    fn len(&self) -> Option<usize>;

    /// Returns the start of the cluster that holds `offset`, or `offset`
    /// when no cluster does, or `None` before the block has a layout.
    fn snap(&self, offset: usize) -> Option<usize>;

    /// Runs `f` with the block's text, once it has a layout.
    fn laid(&self, f: &mut dyn FnMut(&mut dyn Laid));
}

/// Steps from `offset` in `layout`, as [`Nav::step`] describes.
///
/// Left and right, by a character or a word, move through the text in its
/// logical order, toward its start or its end as the arrow points in the
/// paragraph's direction. Moving visually loses its way in a wrapped
/// paragraph whose runs go against its direction, while a selection that
/// grows in text order cannot. Lines, and their starts and ends, move
/// visually.
fn step_in<B: Brush>(
    layout: &parley::Layout<B>,
    carried: Option<NavPosition>,
    offset: usize,
    step: Step,
) -> Stepped {
    // The carried selection was made in an earlier layout, and the block's
    // text may have changed since, so it is refreshed into this one.
    let from = carried
        .filter(|(selection, _)| selection.focus().index() == offset)
        .map(|(selection, x)| (selection.refresh(layout), x))
        .unwrap_or_else(|| {
            (
                ParagraphSelection::from_byte_index(layout, offset, Affinity::Downstream),
                None,
            )
        });
    let (from, rtl_x) = from;
    let cursor = from.focus();
    let backward = step.backward(layout.is_rtl());
    let logical = |at: Option<usize>| match at.filter(|&at| at != cursor.index()) {
        Some(at) => Stepped::moved((
            ParagraphSelection::new(
                from.anchor(),
                Cursor::from_byte_index(layout, at, Affinity::Downstream),
            ),
            None,
        )),
        None => Stepped::Edge,
    };
    let moved = match step {
        Step::Left | Step::Right if backward => {
            return logical(
                cursor
                    .upstream_cluster(layout)
                    .map(|cluster| cluster.text_range().start),
            );
        }
        Step::Left | Step::Right => {
            return logical(
                cursor
                    .downstream_cluster(layout)
                    .map(|cluster| cluster.text_range().end),
            );
        }
        Step::WordLeft | Step::WordRight if backward => {
            // At the text's end, a word one character long that ends it is
            // a stop of its own, which the logical word move steps past.
            let last_word = cursor
                .downstream_cluster(layout)
                .is_none()
                .then(|| cursor.upstream_cluster(layout))
                .flatten()
                .filter(|cluster| cluster.is_word_boundary() && !cluster.is_space_or_nbsp())
                .map(|cluster| cluster.text_range().start);
            return logical(
                last_word.or_else(|| Some(cursor.previous_logical_word(layout).index())),
            );
        }
        Step::WordLeft | Step::WordRight => {
            return logical(Some(cursor.next_logical_word(layout).index()));
        }
        Step::Up | Step::Down if aligned_rtl(layout) => {
            let target = rtl_line_index(layout, cursor).and_then(|row| {
                let row = if matches!(step, Step::Up) {
                    row.checked_sub(1)
                } else {
                    row.checked_add(1)
                }?;
                layout.get(row)
            });
            let Some(line) = target else {
                return Stepped::Edge;
            };
            let metrics = line.metrics();
            let y = (metrics.block_min_coord + metrics.block_max_coord) * 0.5;
            let x = rtl_x.unwrap_or_else(|| caret_rect(layout, cursor, 0.0, true).x0);
            let focus = cursor_at_point(layout, x, y);
            return Stepped::moved((ParagraphSelection::new(from.anchor(), focus), Some(x)));
        }
        Step::LineStart | Step::LineEnd if aligned_rtl(layout) => ParagraphSelection::new(
            from.anchor(),
            rtl_logical_end(layout, cursor, matches!(step, Step::LineEnd)),
        ),
        Step::Up => from.previous_line(layout, true),
        Step::Down => from.next_line(layout, true),
        Step::LineStart => from.line_start(layout, true),
        Step::LineEnd => from.line_end(layout, true),
    };
    if moved.focus() == from.focus() {
        Stepped::Edge
    } else {
        Stepped::moved((moved, None))
    }
}

/// Returns the start of the cluster of `layout` that holds `offset`, or
/// `offset` when no cluster does.
fn snap_in<B: Brush>(layout: &parley::Layout<B>, offset: usize) -> usize {
    Cluster::from_byte_index(layout, offset).map_or(offset, |cluster| cluster.text_range().start)
}

/// Returns the length of the text of `layout`.
fn len_in<B: Brush>(layout: &parley::Layout<B>) -> usize {
    Cursor::from_byte_index(layout, usize::MAX, Affinity::Downstream).index()
}

/// Whether the lines of `layout` can still have to go to `placement`. Lines
/// that breaking left at the left edge are there already.
fn moves<B: Brush>(layout: &parley::Layout<B>, placement: LinePlacement) -> bool {
    placed(layout) || !placement.is_left()
}

/// Returns the caret at `offset` in `layout`, at the end of the line before
/// it when `upstream` is set. `shift` tells how far each line still has to go
/// when the lines are not where paint will put them.
fn caret_in<B: Brush>(
    layout: &parley::Layout<B>,
    offset: usize,
    upstream: bool,
    shift: Option<impl Fn(usize) -> f32>,
    cut: Option<(usize, CutPlacement)>,
) -> Rect {
    let affinity = if upstream {
        Affinity::Upstream
    } else {
        Affinity::Downstream
    };
    let cursor = Cursor::from_byte_index(layout, offset, affinity);
    let rtl = layout.is_rtl();
    let project = shift.is_some() || cut.is_some();
    let mut caret = caret_rect(layout, cursor, 1.0, rtl && (project || aligned_rtl(layout)));
    if !project {
        return caret;
    }
    let Some(row) = rtl_line_index(layout, cursor) else {
        return caret;
    };
    let visible = cut.map_or(row, |(last, _)| last.min(row));
    let Some(line) = layout.get(visible) else {
        return caret;
    };
    let metrics = line.metrics();
    let mut x = caret.x0;
    if let Some((last, cut)) = cut
        && row >= last
    {
        if row > last {
            x = cut.edge;
            caret.y0 = metrics.block_min_coord;
            caret.y1 = metrics.block_max_coord;
        } else {
            x = if rtl {
                x.max(cut.edge)
            } else {
                x.min(cut.edge)
            };
        }
        if shift.is_none() {
            x += cut.shift;
        }
    }
    if let Some(shift) = shift {
        x += shift(visible);
    }
    Rect::new(x, caret.y0, x + 1.0, caret.y1)
}

/// Returns the offset `step` reaches from `offset` in `text`, a block with
/// no layout because it is not mounted, by characters, by runs of
/// whitespace and the rest, and by hard lines, or `None` when the step would
/// leave the text.
pub(crate) fn step_text(text: &str, offset: usize, step: Step) -> Option<usize> {
    let offset = floor_boundary(text, offset);
    let before = &text[..offset];
    let after = &text[offset..];
    let moved = match step {
        Step::Left => before.char_indices().next_back().map(|(at, ..)| at),
        Step::Right => after.chars().next().map(|c| offset + c.len_utf8()),
        Step::WordLeft => {
            let trimmed = before.trim_end();
            (!before.is_empty()).then(|| {
                trimmed.rfind(char::is_whitespace).map_or(0, |at| {
                    at + trimmed[at..].chars().next().map_or(1, char::len_utf8)
                })
            })
        }
        Step::WordRight => {
            let skipped = after.len() - after.trim_start().len();
            (!after.is_empty()).then(|| {
                let rest = &after[skipped..];
                offset + skipped + rest.find(char::is_whitespace).unwrap_or(rest.len())
            })
        }
        Step::Up => before.rfind('\n'),
        Step::Down => after.find('\n').map(|at| offset + at + 1),
        Step::LineStart => Some(before.rfind('\n').map_or(0, |at| at + 1)),
        Step::LineEnd => Some(after.find('\n').map_or(text.len(), |at| offset + at)),
    };
    moved.filter(|&end| end != offset)
}

/// One mounted block of a scope.
struct Block {
    /// The id the block registered with.
    id: u64,
    /// The block's selected range.
    range: SelectionSignal,
    /// Where the keyboard moved the selection's end inside the block.
    reveal: BlockReveal,
    /// The block's own answers about its text.
    nav: Rc<dyn Nav>,
    handles: BlockHandles,
}

/// A caret awaiting its block. Releasing the flag withdraws the mount.
struct CaretMount<K> {
    at: Endpoint<K>,
    order: GestureOrder,
    retired: Rc<Cell<bool>>,
}

/// The selection a scope holds, shared with its blocks through reactive
/// context.
pub(crate) struct Scope<K> {
    /// The keys of every block in order, mounted or not.
    keys: Box<dyn Fn() -> Keys<K>>,
    /// The order the keys gave when they last changed.
    order: RefCell<Rc<Order<K>>>,
    /// The text of any block, for copy.
    text_of: Box<dyn Fn(&K) -> String>,
    /// Puts an unmounted block in the list's viewport before revealing its caret.
    mount: Option<(FocusTarget, RevealKey<K>)>,
    /// Keeps a live view from following the tail while the keyboard moves its selection.
    following: Option<RwSignal<bool>>,
    /// The latest keyboard reveal waiting for its block to mount.
    pending_reveal: RefCell<Option<CaretMount<K>>>,
    /// Withdraws a document jump when selection navigation takes over.
    cancel_jump: RefCell<Option<Weak<dyn Fn()>>>,
    /// The end the selection started from.
    anchor: RefCell<Option<Endpoint<K>>>,
    /// The end the pointer moves.
    focus: RefCell<Option<Endpoint<K>>>,
    /// What the drag found under the pointer last, cleared when the drag
    /// ends, whichever node took its press.
    over: RefCell<Option<Hit<K>>>,
    /// The endpoint under or nearest the press before any content moves.
    origin: RefCell<Option<Endpoint<K>>>,
    /// The mounted blocks, by key, then by the id each registered with, since
    /// one key can be mounted more than once.
    blocks: RefCell<HashMap<K, Vec<Block>>>,
    /// The last visual position a pointer or keyboard step set, which
    /// the next step continues while the moving end is still there.
    stepped: RefCell<Option<(K, NavPosition)>>,
    /// The id the next registration takes.
    next_block: Cell<u64>,
    /// Whether a press the scope took is held.
    pressing: Cell<bool>,
    /// When and where the last press began, for a double click.
    last_press: Cell<Option<(Instant, Point)>>,
    /// Whether a key changed the selection since the last key came up.
    selects: Cell<bool>,
    fingers: Fingers<K>,
}

impl<K: Clone + Eq + Hash + 'static> Scope<K> {
    /// Returns the selection's ends in order in `order`, or `None` when it is
    /// empty.
    fn ends_in(&self, order: &Order<K>) -> Option<(Endpoint<K>, Endpoint<K>)> {
        let anchor = self.anchor.borrow();
        let focus = self.focus.borrow();
        let (Some(anchor), Some(focus)) = (anchor.as_ref(), focus.as_ref()) else {
            return None;
        };
        if anchor.key == focus.key && anchor.offset == focus.offset {
            return None;
        }
        ordered(order, anchor, focus)
    }

    /// Reads the keys again when they changed, carries the selection's ends
    /// onto the blocks that remain, and updates the mounted blocks.
    fn refresh(&self) {
        let keys = (self.keys)();
        {
            let mut current = self.order.borrow_mut();
            if keys.extends(&current.keys)
                && let Some(order) = Rc::get_mut(&mut current)
            {
                order.append(keys);
                drop(current);
                self.update();
                return;
            }
        }
        let old = Rc::clone(&self.order.borrow());
        if !old.keys.same(&keys) {
            let new = Rc::new(Order::new(keys));
            // The ends are carried in order and handed back to the anchor and
            // the focus they came from, so a drag keeps moving its own end.
            let left = self.ends_in(&old);
            let anchor_first = left
                .as_ref()
                .is_none_or(|(start, _)| self.anchor.borrow().as_ref() == Some(start));
            let ends = left
                .as_ref()
                .and_then(|(start, end)| carried(&old, &new, start, end));
            let same = left.zip(ends.as_ref()).is_none_or(|(left, ends)| {
                left == *ends && old.same_between(&new, &ends.0.key, &ends.1.key)
            });
            // A caret, both ends in one place, selects nothing, and stays
            // while its block does, so the keyboard can still extend it.
            let caret_stays =
                self.anchor.borrow().as_ref().is_some_and(|anchor| {
                    self.focus.borrow().as_ref().is_some_and(|focus| {
                        focus.key == anchor.key && focus.offset == anchor.offset
                    }) && new.position(&anchor.key).is_some()
                });
            self.end_lost_drag(&new);
            self.fingers.rests.start();
            let (anchor, focus) = match ends {
                Some((start, end)) if anchor_first => (Some(start), Some(end)),
                Some((start, end)) => (Some(end), Some(start)),
                None if self.pressing.get() || caret_stays => {
                    (self.anchor.borrow().clone(), self.focus.borrow().clone())
                }
                None => (None, None),
            };
            let before = (self.anchor.replace(anchor), self.focus.replace(focus));
            if !same || before.0 != *self.anchor.borrow() || before.1 != *self.focus.borrow() {
                self.fingers.turn();
            }
            *self.order.borrow_mut() = new;
            self.reconcile_pending_reveal();
        }
        self.update();
    }

    /// Projects the selection onto one block, retaining real endpoint affinities.
    fn selection_in_block(
        &self,
        order: &Order<K>,
        start: &Endpoint<K>,
        end: &Endpoint<K>,
        key: &K,
    ) -> Option<TextSelection> {
        let range = block_range(order, start, end, key)?;
        let local = |byte, bound: &Endpoint<K>| TextOffset {
            byte,
            affinity: if &bound.key == key {
                bound.affinity
            } else {
                TextAffinity::Downstream
            },
        };
        let (start_offset, end_offset) = (local(range.start, start), local(range.end, end));
        let (anchor, focus) = if self.anchor.borrow().as_ref() == Some(end) {
            (end_offset, start_offset)
        } else {
            (start_offset, end_offset)
        };
        Some(TextSelection { anchor, focus })
    }

    /// Sets the range of every mounted block from the selection, waking only
    /// the blocks whose range changed.
    fn update(&self) {
        let order = Rc::clone(&self.order.borrow());
        let ends = self.ends_in(&order);
        if ends.is_none() {
            self.fingers.leave();
        }
        let mut changes: Vec<(SelectionSignal, Option<TextSelection>)> = Vec::new();
        for (key, blocks) in self.blocks.borrow().iter() {
            let range = ends
                .as_ref()
                .and_then(|(start, end)| self.selection_in_block(&order, start, end, key));
            for block in blocks {
                if block.range.read(|current| *current != range) {
                    changes.push((block.range.clone(), range));
                }
            }
        }
        for (signal, range) in changes {
            signal.set(range);
        }
        self.place_handles();
    }

    /// Registers a mounted block of `key`, and returns its id and the signal
    /// of its selected range, starting from the selection as it is.
    fn register(
        self: &Rc<Self>,
        key: &K,
        nav: Rc<dyn Nav>,
    ) -> (u64, SelectionSignal, BlockReveal, BlockHandles) {
        let order = Rc::clone(&self.order.borrow());
        let range = self
            .ends_in(&order)
            .and_then(|(start, end)| self.selection_in_block(&order, &start, &end, key));
        let range = RwSignal::new(range);
        let request = self
            .pending_reveal
            .borrow_mut()
            .take_if(|pending| &pending.at.key == key)
            .filter(|pending| !pending.retired.get())
            .map(|pending| {
                (
                    pending.at.offset,
                    pending.at.affinity == TextAffinity::Upstream,
                    pending.order,
                )
            });
        let host: Weak<dyn HandlesHost> = Rc::<Self>::downgrade(self);
        let reveal = BlockReveal::new(RwSignal::new(request));
        let handles = BlockHandles::new();
        let id = self.next_block.get();
        self.next_block.set(id + 1);
        let _ = reveal.retry.host.set((host, id));
        self.blocks
            .borrow_mut()
            .entry(key.clone())
            .or_default()
            .push(Block {
                id,
                range: range.clone(),
                reveal: reveal.clone(),
                nav,
                handles: handles.clone(),
            });
        self.place_handles();
        (id, range, reveal, handles)
    }

    /// Forgets the block of `key` that registered as `id`, leaving any other
    /// block of the same key in place.
    fn unregister(&self, key: &K, id: u64) {
        let mut blocks = self.blocks.borrow_mut();
        if let Some(list) = blocks.get_mut(key) {
            list.retain(|block| block.id != id);
            if list.is_empty() {
                blocks.remove(key);
            }
        }
    }

    /// Starts a selection where the press found a block, selecting the word
    /// there on a double click, or clears it when the press found none.
    fn press(&self, at: Point) {
        if self.over.borrow().is_some() || self.ends_in(&self.order.borrow()).is_some() {
            self.selection_changed();
        } else {
            self.clear_caret_reveal();
        }
        self.pressing.set(true);
        let now = event_time();
        let double = self.last_press.get().is_some_and(|(then, there)| {
            now.duration_since(then) <= DOUBLE_CLICK_TIME
                && (at.x - there.x).powi(2) + (at.y - there.y).powi(2)
                    <= DOUBLE_CLICK_DISTANCE * DOUBLE_CLICK_DISTANCE
        });
        self.last_press
            .set(if double { None } else { Some((now, at)) });
        let (anchor, focus) = match self.over.borrow().as_ref() {
            Some(hit) if double => (
                Some(Endpoint {
                    key: hit.at.key.clone(),
                    offset: hit.word.start,
                    affinity: TextAffinity::Downstream,
                }),
                Some(Endpoint {
                    key: hit.at.key.clone(),
                    offset: hit.word.end,
                    affinity: TextAffinity::Downstream,
                }),
            ),
            Some(hit) => (Some(hit.at.clone()), Some(hit.at.clone())),
            None => (None, None),
        };
        *self.anchor.borrow_mut() = anchor;
        *self.focus.borrow_mut() = focus;
        *self.stepped.borrow_mut() = if double {
            None
        } else {
            self.over.borrow().as_ref().and_then(|hit| {
                hit.cursor
                    .map(|cursor| (hit.at.key.clone(), (ParagraphSelection::from(cursor), None)))
            })
        };
        self.update();
    }

    fn claim_drag(&self) -> Handled {
        if !self.pressing.get() || self.anchor.borrow().is_none() {
            let Some(anchor) = self.origin.borrow_mut().take() else {
                return Handled::No;
            };
            if self.order.borrow().position(&anchor.key).is_none() {
                return Handled::No;
            }
            self.selection_changed();
            *self.anchor.borrow_mut() = Some(anchor.clone());
            *self.focus.borrow_mut() = Some(anchor);
            *self.stepped.borrow_mut() = None;
            self.pressing.set(true);
            let hit = self.over.borrow_mut().take();
            if let Some(hit) = hit {
                self.drag_over(hit);
            }
            self.update();
        }
        self.last_press.set(None);
        Handled::Yes
    }

    /// Records what a drag found under the pointer, and moves the
    /// selection's moving end there while the scope's press is held. A block
    /// calls it each time a drag reaches it, by a pointer move or by content
    /// that scrolled under the pointer.
    fn drag_over(&self, hit: Hit<K>) {
        let at = hit.at.clone();
        let cursor = hit.cursor;
        *self.over.borrow_mut() = Some(hit);
        if !self.pressing.get() || self.anchor.borrow().is_none() {
            return;
        }
        let moved = self.focus.borrow().as_ref() != Some(&at);
        if moved || cursor.is_some() {
            *self.stepped.borrow_mut() =
                cursor.map(|cursor| (at.key.clone(), (ParagraphSelection::from(cursor), None)));
        }
        if moved {
            self.selection_changed();
            *self.focus.borrow_mut() = Some(at);
            self.update();
        }
    }

    /// Handles a key as [`key`](Self::key) does, and hands the selection to the
    /// system once the key that changed it comes up.
    fn follow_key(self: &Rc<Self>, event: &KeyEvent) -> Handled {
        let ends = || (self.anchor.borrow().clone(), self.focus.borrow().clone());
        let before = ends();
        let handled = self.key(event);
        if event.pressed {
            self.selects.set(ends() != before || self.selects.get());
        } else if self.selects.take() {
            crate::chrome::offer(|| self.selected_text());
        }
        handled
    }

    /// Handles a key event the scope's focus received: select all,
    /// clear, and the moves of the selection's moving end. Answers whether
    /// it took the event.
    fn key(self: &Rc<Self>, event: &KeyEvent) -> Handled {
        if !event.pressed {
            return Handled::No;
        }
        if self.clamp_ends() {
            self.update();
        }
        let modifiers = event.modifiers;
        if modifiers.command() && is_letter(&event.key, "a") {
            self.select_all();
            return Handled::Yes;
        }
        if event.key == Key::Escape {
            return if self.clear() {
                Handled::Yes
            } else {
                Handled::No
            };
        }
        let whole = modifiers.control || modifiers.meta;
        if self.mount.is_some()
            && whole
            && !modifiers.shift
            && !modifiers.alt
            && matches!(event.key, Key::Home | Key::End)
        {
            return self.move_focus_to_edge(event.key == Key::End, true);
        }
        if !modifiers.shift || self.anchor.borrow().is_none() {
            return Handled::No;
        }
        // The modifiers mean what they mean in the text inputs: Ctrl or Alt
        // moves by word, and Ctrl or Cmd with Home or End goes to the start
        // or the end of the whole text, here the whole scope.
        let word = modifiers.control || modifiers.alt;
        let step = match &event.key {
            Key::ArrowLeft if word => Step::WordLeft,
            Key::ArrowRight if word => Step::WordRight,
            Key::ArrowLeft => Step::Left,
            Key::ArrowRight => Step::Right,
            Key::ArrowUp => Step::Up,
            Key::ArrowDown => Step::Down,
            Key::Home if whole => return self.move_focus_to_edge(false, false),
            Key::End if whole => return self.move_focus_to_edge(true, false),
            Key::Home => Step::LineStart,
            Key::End => Step::LineEnd,
            _ => return Handled::No,
        };
        self.move_focus(step);
        Handled::Yes
    }

    /// Clears the selection, and returns whether there was one.
    fn clear(&self) -> bool {
        let selected = self.ends_in(&self.order.borrow()).is_some();
        if selected {
            self.selection_changed();
        }
        *self.anchor.borrow_mut() = None;
        *self.focus.borrow_mut() = None;
        *self.stepped.borrow_mut() = None;
        self.update();
        selected
    }

    /// Selects every block of the scope.
    fn select_all(&self) {
        let order = Rc::clone(&self.order.borrow());
        let Some((first, last)) = order.key(0).zip(order.last()) else {
            return;
        };
        let end = self.text_len(&last);
        if first != last
            || end != 0
            || self
                .focus
                .borrow()
                .as_ref()
                .is_some_and(|at| at.key != last || at.offset != end)
        {
            self.selection_changed();
        }
        self.pause_follow();
        *self.anchor.borrow_mut() = Some(Endpoint {
            key: first,
            offset: 0,
            affinity: TextAffinity::Downstream,
        });
        *self.focus.borrow_mut() = Some(Endpoint {
            key: last,
            offset: end,
            affinity: TextAffinity::Downstream,
        });
        *self.stepped.borrow_mut() = None;
        self.update();
    }

    /// Returns the length of the text of the block of `key`, from its layout
    /// when it is mounted and from `text_of` when it is not.
    fn text_len(&self, key: &K) -> usize {
        self.nav_of(key)
            .and_then(|nav| nav.len())
            .unwrap_or_else(|| (self.text_of)(key).len())
    }

    /// Returns the navigator of a mounted block of `key`.
    fn nav_of(&self, key: &K) -> Option<Rc<dyn Nav>> {
        self.blocks
            .borrow()
            .get(key)
            .and_then(|list| list.first().map(|block| Rc::clone(&block.nav)))
    }

    /// Moves the selection's moving end to the start or the end of the whole
    /// scope.
    fn move_focus_to_edge(self: &Rc<Self>, end: bool, collapse: bool) -> Handled {
        let order = Rc::clone(&self.order.borrow());
        let Some(key) = (if end { order.last() } else { order.key(0) }) else {
            return Handled::No;
        };
        let at = Endpoint {
            key: key.clone(),
            offset: if end { self.text_len(&key) } else { 0 },
            affinity: TextAffinity::Downstream,
        };
        *self.stepped.borrow_mut() = None;
        if collapse {
            *self.anchor.borrow_mut() = Some(at.clone());
        }
        self.set_focus(at, false);
        Handled::Yes
    }

    /// Moves each end of the selection that lies past its block's text back
    /// to the text's end, and one inside a cluster to the cluster's start,
    /// as the highlight shows it, since a block's text can change while it
    /// is selected. A mounted block's clusters come from its layout, and an
    /// unmounted block's from its text's grapheme clusters. Answers whether
    /// an end moved. An end carried to the end of a block whatever its
    /// length stays so.
    fn clamp_ends(&self) -> bool {
        let mut moved = false;
        for end in [&self.anchor, &self.focus] {
            let Some(key) = end
                .borrow()
                .as_ref()
                .filter(|end| end.offset != usize::MAX)
                .map(|end| end.key.clone())
            else {
                continue;
            };
            let len = self.text_len(&key);
            let nav = self.nav_of(&key);
            let offset = end.borrow().as_ref().map_or(0, |end| end.offset);
            let clamped = offset.min(len);
            let snapped = nav
                .as_ref()
                .and_then(|nav| nav.snap(clamped))
                .unwrap_or_else(|| grapheme_start(&(self.text_of)(&key), clamped));
            if let Some(end) = end.borrow_mut().as_mut()
                && snapped != end.offset
            {
                end.offset = snapped;
                end.affinity = TextAffinity::Downstream;
                moved = true;
            }
        }
        if moved {
            self.reconcile_pending_reveal();
        }
        moved
    }

    /// Tracks changes to the moving end. After an unhandled Escape the
    /// keyboard anchor is clear, but its last reveal can still mount.
    fn reconcile_pending_reveal(&self) {
        let mut pending = self.pending_reveal.borrow_mut();
        if let Some(request) = pending.as_mut() {
            let target = &mut request.at;
            if let Some(focus) = self.focus.borrow().as_ref()
                && focus.key == target.key
            {
                target.clone_from(focus);
            } else if self.focus.borrow().is_some()
                || self.order.borrow().position(&target.key).is_none()
            {
                pending.take();
            }
        }
    }

    /// Moves the selection's moving end by `step`, inside its block through
    /// the block's own layout when it is mounted and through its text when it
    /// is not, and into the next block in that direction at an edge.
    fn move_focus(self: &Rc<Self>, step: Step) {
        let Some(focus) = self.focus.borrow().clone() else {
            return;
        };
        let order = Rc::clone(&self.order.borrow());
        let nav = self.nav_of(&focus.key);
        let carried = self
            .stepped
            .borrow()
            .as_ref()
            .filter(|(key, _)| *key == focus.key)
            .map(|(_, selection)| *selection);
        let text_step = || step_text(&(self.text_of)(&focus.key), focus.offset, step);
        // The move inside the block, as the layout's selection when the block
        // has one and as an offset into its text when it has none.
        let inside = match nav
            .as_ref()
            .map(|nav| nav.step(carried, focus.offset, step))
        {
            Some(Stepped::Moved(selection, offset)) => Some(Ok((selection, offset))),
            Some(Stepped::Edge) => None,
            Some(Stepped::NoLayout) | None => text_step().map(Err),
        };
        let (at, upstream) = match inside {
            Some(Ok((selection, offset))) => {
                let cursor = selection.0.focus();
                *self.stepped.borrow_mut() = Some((focus.key.clone(), selection));
                (
                    Endpoint {
                        key: focus.key.clone(),
                        offset,
                        affinity: scope_affinity(cursor),
                    },
                    cursor.affinity() == Affinity::Upstream,
                )
            }
            Some(Err(offset)) => {
                *self.stepped.borrow_mut() = None;
                (
                    Endpoint {
                        key: focus.key.clone(),
                        offset,
                        affinity: TextAffinity::Downstream,
                    },
                    false,
                )
            }
            None if step.crosses() => {
                let rtl = nav.as_ref().and_then(|nav| nav.rtl()).unwrap_or(false);
                let backward = step.backward(rtl);
                let Some(position) = order.position(&focus.key) else {
                    return;
                };
                let neighbour = if backward {
                    position.checked_sub(1)
                } else {
                    Some(position + 1)
                };
                let Some(neighbour) = neighbour.and_then(|at| order.key(at)) else {
                    return;
                };
                *self.stepped.borrow_mut() = None;
                let offset = if backward {
                    self.text_len(&neighbour)
                } else {
                    0
                };
                (
                    Endpoint {
                        key: neighbour.clone(),
                        offset,
                        affinity: TextAffinity::Downstream,
                    },
                    false,
                )
            }
            None => return,
        };
        self.set_focus(at, upstream);
    }

    /// Puts the selection's moving end at `at`, and has the block that holds
    /// it show it, at the end of the line before it when `upstream` is set.
    fn set_focus(self: &Rc<Self>, at: Endpoint<K>, upstream: bool) {
        let order = self.selection_changed();
        self.pause_follow();
        *self.focus.borrow_mut() = Some(at.clone());
        let mounted = self.blocks.borrow().get(&at.key).map(|blocks| {
            blocks
                .iter()
                .map(|block| block.reveal.clone())
                .collect::<Vec<_>>()
        });
        if let Some(reveals) = mounted {
            for reveal in reveals {
                reveal.request((at.offset, upstream, order));
            }
        } else if let Some((view, _)) = &self.mount {
            let weak = Rc::downgrade(self);
            let retired = order.prepare_caret(view, move || {
                let Some(scope) = weak.upgrade() else {
                    return false;
                };
                let key = scope
                    .pending_reveal
                    .borrow()
                    .as_ref()
                    .filter(|pending| pending.order == order)
                    .map(|pending| pending.at.key.clone());
                key.is_some_and(|key| scope.mount.as_ref().is_some_and(|(_, mount)| mount(&key)))
            });
            *self.pending_reveal.borrow_mut() = Some(CaretMount { at, order, retired });
        }
        self.update();
    }

    fn pause_follow(&self) {
        if let Some(following) = &self.following
            && following.read(|following| *following)
        {
            following.set(false);
        }
    }

    fn selection_changed(&self) -> GestureOrder {
        self.fingers.leave();
        self.moved()
    }

    /// Notes that the selection is about to change.
    fn moved(&self) -> GestureOrder {
        self.fingers.turn();
        let order = GestureOrder::selection_changed();
        self.clear_reveal();
        order
    }

    /// Withdraws the local document and caret reveals.
    fn clear_reveal(&self) {
        let cancel = self.cancel_jump.take();
        if let Some(cancel) = cancel.and_then(|cancel| cancel.upgrade()) {
            cancel();
        }
        self.clear_caret_reveal();
    }

    fn clear_caret_reveal(&self) {
        self.pending_reveal.borrow_mut().take();
        let previous = self.focus.borrow().as_ref().map(|at| at.key.clone());
        if let Some(key) = previous
            && let Some(blocks) = self.blocks.borrow().get(&key)
        {
            for block in blocks {
                block.reveal.clear();
            }
        }
    }

    /// Ends the drag, whichever node took its press.
    fn release(&self) {
        if self.pressing.replace(false) {
            crate::chrome::offer(|| self.selected_text());
        }
        *self.origin.borrow_mut() = None;
        *self.over.borrow_mut() = None;
    }

    /// Returns the selected text of every block in order, with a newline
    /// between blocks, or `None` when nothing is selected. Ends that differ
    /// but name one place, as the end of a block given by its length and by
    /// the end carried there, select nothing.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let order = Rc::clone(&self.order.borrow());
        let (start, end) = self.ends_in(&order)?;
        Some(join(&order, &start, &end, &*self.text_of)).filter(|text| !text.is_empty())
    }

    /// Writes the selected text to the clipboard.
    fn clipboard(&self, action: ClipboardAction) -> Handled {
        if action != ClipboardAction::Copy {
            return Handled::No;
        }
        if self.clamp_ends() {
            self.update();
        }
        if let Some(text) = self.selected_text() {
            if smudge_core::clipboard::with(|clipboard| clipboard.try_set(text)) == Some(true) {
                crate::handles::copied(true);
            }
            Handled::Yes
        } else {
            Handled::No
        }
    }
}

/// The color a selection highlights with, the one the text inputs use.
pub(crate) fn selection_color(cx: &PaintCx<'_>) -> Color {
    cx.part(Part::Selection)
        .paint
        .background
        .map_or(Color::TRANSPARENT, |value| value.resolve(cx.theme))
}

/// Paints the rectangles of `range` in `layout`, placed at the node's
/// content box, in the selection color the text inputs use.
///
/// A truncated text keeps its hidden lines in the layout, so the rectangles
/// are cut below `shown`, the height of the lines it shows. A `cut` ends the
/// highlight of its last line at the ellipsis.
pub(crate) fn paint_selected<B: Brush>(
    layout: &parley::Layout<B>,
    range: Range<usize>,
    shown: Option<f32>,
    direction: WritingDirection,
    cut: Option<(usize, CutPlacement)>,
    cx: &PaintCx<'_>,
    out: &mut Vec<PaintOp>,
) {
    let color = selection_color(cx);
    let origin = cx.content.origin();
    let explicit_rtl =
        direction == WritingDirection::RightToLeft || (layout.is_rtl() && cut.is_some());
    shown_rects(layout, range, shown, explicit_rtl, cut, |area| {
        let rect = area.translated(origin);
        if rect.width() > 0.0 && rect.height() > 0.0 {
            out.push(PaintOp::FillRect {
                rect,
                radius: Corners::ZERO,
                brush: color.into(),
            });
        }
    });
}

/// Visits the rectangles of `range` in the lines that show, which end at
/// `shown` and at a `cut`, as [`paint_selected`] describes.
fn shown_rects<B: Brush>(
    layout: &parley::Layout<B>,
    range: Range<usize>,
    shown: Option<f32>,
    explicit_rtl: bool,
    cut: Option<(usize, CutPlacement)>,
    mut emit: impl FnMut(Rect),
) {
    let bottom = shown.unwrap_or(f32::INFINITY);
    let rtl = layout.is_rtl();
    selection_rects(layout, range, explicit_rtl, |mut area, index| {
        if let Some((line, cut)) = cut {
            if index > line {
                return;
            }
            if index == line {
                if rtl {
                    area.x0 = area.x0.max(cut.edge) + cut.shift;
                    area.x1 += cut.shift;
                } else {
                    area.x1 = area.x1.min(cut.edge);
                }
            }
        }
        area.y1 = area.y1.min(bottom);
        if area.x0 <= area.x1 && area.y0 <= area.y1 {
            emit(area);
        }
    });
}

/// Returns where the byte `ranges` of `text` lie in a label of the `width`
/// that shows it on one line in `style`, up to the ellipsis of a longer text,
/// from the top left of the label.
///
/// # Panics
///
/// Panics under the conditions of [`TextSystem::with`](crate::TextSystem::with).
#[doc(hidden)]
pub fn line_ranges(
    text: &str,
    style: &crate::TextStyle,
    width: f32,
    align: smudge_core::style::TextAlign,
    direction: WritingDirection,
    ranges: &[Range<usize>],
) -> Vec<Rect> {
    let wrap = crate::label::wrap_width(AvailableSpace::Definite(width));
    let mut line = TextLayout::new_directed(text, style, wrap, direction);
    line.truncate(text, Some(1), wrap, style);
    line.place_lines(wrap, LinePlacement::new(width, align, direction));
    let (height, cut) = (line.size().height, line.last_cut());
    let rtl = direction == WritingDirection::RightToLeft || (line.layout.is_rtl() && cut.is_some());
    let mut rects = Vec::with_capacity(ranges.len());
    for range in ranges {
        let mut keep = |rect: Rect| rects.extend((rect.width() > 0.0).then_some(rect));
        shown_rects(
            &line.layout,
            range.clone(),
            Some(height),
            rtl,
            cut,
            &mut keep,
        );
    }
    rects
}

/// Paints a rich selection once per line, with image boxes kept out of its text tint.
pub(crate) fn paint_rich_selected(
    rich: &RichLayout,
    source: Range<usize>,
    direction: WritingDirection,
    cx: &PaintCx<'_>,
    out: &mut Vec<PaintOp>,
) {
    let layout = &rich.layout;
    let origin = cx.content.origin();
    let color = selection_color(cx);
    let mut line = None;
    let mut images = Vec::<(f32, f32)>::new();
    selection_rects(
        layout,
        rich.shaped_offset(source.start)..rich.shaped_offset(source.end),
        direction == WritingDirection::RightToLeft,
        |rect, index| {
            if line != Some(index) {
                line = Some(index);
                images.clear();
                if let Some(current) = layout.get(index) {
                    images.extend(current.items().filter_map(|item| match item {
                        parley::PositionedLayoutItem::InlineBox(image) => {
                            Some((image.x, image.x + image.width))
                        }
                        _ => None,
                    }));
                    images.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                }
            }
            let mut tint = |left: f32, right: f32| {
                if right - left > 2.0 * f32::EPSILON * left.abs().max(right.abs())
                    && rect.y0 < rect.y1
                {
                    out.push(PaintOp::FillRect {
                        rect: Rect::new(
                            origin.x + left,
                            origin.y + rect.y0,
                            origin.x + right,
                            origin.y + rect.y1,
                        ),
                        radius: Corners::ZERO,
                        brush: color.into(),
                    });
                }
            };
            let at = images.partition_point(|(_, right)| *right <= rect.x0);
            let mut left = rect.x0;
            for &(image_left, image_right) in &images[at..] {
                if image_left >= rect.x1 {
                    break;
                }
                tint(left, image_left);
                left = left.max(image_right);
            }
            tint(left, rect.x1);
        },
    );
}

/// Visits the layout's visual selection rectangles and their line indices.
fn selection_rects<B: Brush>(
    layout: &parley::Layout<B>,
    range: Range<usize>,
    explicit_rtl: bool,
    mut emit: impl FnMut(Rect, usize),
) {
    if explicit_rtl {
        crate::layout::rtl_range_rects(layout, range, emit);
    } else {
        let selection = ParagraphSelection::new(
            Cursor::from_byte_index(layout, range.start, Affinity::Downstream),
            Cursor::from_byte_index(layout, range.end, Affinity::Downstream),
        );
        selection.geometry_with(layout, |area, index| {
            emit(
                Rect::new(
                    area.x0 as f32,
                    area.y0 as f32,
                    area.x1 as f32,
                    area.y1 as f32,
                ),
                index,
            );
        });
    }
}

/// Returns what lies under `at`, relative to the top left of the block's
/// content box, in `layout`, for the block of `key`.
fn hit<K, B: Brush>(key: K, layout: &parley::Layout<B>, at: Point) -> Hit<K> {
    let cursor = cursor_at_point(layout, at.x, at.y);
    let offset = cursor.index();
    let word = ParagraphSelection::word_from_point(layout, at.x, at.y).text_range();
    Hit {
        at: Endpoint {
            key,
            offset,
            affinity: scope_affinity(cursor),
        },
        word,
        point: at,
        cursor: aligned_rtl(layout).then_some(cursor),
    }
}

/// Returns what lies under `at` when it is inside an inline box of `layout`:
/// the start of the span the box stands in for on the side where the text
/// begins, its end on the other, and the whole span as the word, so the
/// span selects as one unit.
fn box_hit<K>(key: K, layout: &RichLayout, at: Point) -> Option<Hit<K>> {
    let (rect, span) = layout.inline_box_at(at.x, at.y)?;
    let range = layout.boxed_range(span)?;
    let before = (at.x < (rect.x0 + rect.x1) / 2.0) != layout.layout.is_rtl();
    let offset = if before { range.start } else { range.end };
    Some(Hit {
        at: Endpoint {
            key,
            offset,
            affinity: TextAffinity::Downstream,
        },
        word: range,
        point: at,
        cursor: None,
    })
}

/// Maps pointer hits in a cut line back to the uncut text. The marker has no
/// source bytes, so it resolves to the nearby visible cluster edge.
fn label_hit<K>(key: K, layout: &TextLayout, point: Point) -> Hit<K> {
    let mut at = point;
    let source = &layout.layout;
    let rtl = source.is_rtl();
    if let Some((index, cut)) = layout.last_cut()
        && let Some(line) = source.get(index)
        && at.y >= line.metrics().block_min_coord
    {
        at.y = at.y.min(line.metrics().block_max_coord - 0.01);
        at.x -= cut.shift;
        let hidden = if rtl {
            at.x <= cut.edge
        } else {
            at.x >= cut.edge
        };
        if hidden {
            let mut x = line.metrics().offset;
            let mut kept = line
                .runs()
                .flat_map(|run| run.visual_clusters())
                .filter(|cluster| {
                    let start = x;
                    x += cluster.advance();
                    let kept = if rtl {
                        start >= cut.edge - 0.01
                    } else {
                        x <= cut.edge + 0.01
                    };
                    kept && x > start && !cluster.is_hard_line_break()
                });
            let visible = if rtl { kept.next() } else { kept.last() };
            let cursor = visible.map_or_else(
                || Cursor::from_byte_index(source, line.text_range().start, Affinity::Downstream),
                |cluster| rtl_cluster_edge(source, cluster, !rtl),
            );
            let offset = cursor.index();
            return Hit {
                at: Endpoint {
                    key,
                    offset,
                    affinity: scope_affinity(cursor),
                },
                word: offset..offset,
                point,
                cursor: aligned_rtl(source).then_some(cursor),
            };
        }
    }
    Hit {
        point,
        ..hit(key, source, at)
    }
}

/// Creates a scope whose labels and rich text paragraphs share one
/// selection across blocks.
///
/// `keys` returns the key of every block in order, including blocks a
/// virtual list has not mounted, and `text_of` returns any block's plain
/// text, which copy reads. A block takes part with
/// [`SelectableExt::selectable`] and the key it has in `keys`. `content`
/// builds what the scope shows, inside the scope, so its blocks find it. No
/// two blocks of a scope have the same key at a time.
///
/// A press on a block starts a selection there, and a drag extends it,
/// across blocks and through a scroll view that scrolls while the drag is
/// held past its edge. A double click selects a word. The scope takes the
/// keyboard focus, and Ctrl+C, or Cmd+C on macOS, copies the selected text
/// of every block in order, with a newline between blocks. A press that
/// finds no block clears the selection.
///
/// With the focus, Shift and the arrow keys extend the selection by a
/// character or a line, and with Ctrl or Alt by a word, crossing into the
/// next block at a block's edge. Shift and Home or End extend it to the start
/// or the end of the line, and with Ctrl or Cmd to the start or the end of
/// the whole scope. The scroll views around the block that holds the moving
/// end follow it. Ctrl+A, or Cmd+A, selects every block, and Escape clears
/// the selection. With nothing selected, the arrow keys pass to the nodes
/// around the scope. When `keys` changes, an end whose
/// block left moves to the nearest block of the selection that remains, so
/// trimming the oldest lines of a log keeps the rest of the selection, and a
/// selection none of whose blocks remains is cleared. A block that mounts
/// again shows its part of the selection.
///
/// `keys` runs inside an effect, and the scope reads the order again only
/// when it returns another `Rc`, so it must read the signals its list
/// changes with and hand back the same `Rc` until the list changes.
///
/// `text_of` must return the text the block shows, because the selection's
/// offsets are byte offsets into it: a label's text, or the text of a rich
/// text paragraph's spans joined with nothing between them.
///
/// A hover-only row does not take presses. A click on a pressable row,
/// button or link activates it without changing the selection. A drag
/// from one of those controls selects instead once it moves four logical
/// pixels. If the press started between blocks, it anchors at the nearest
/// visible block. Nested scopes select independently. A drag starting in an
/// empty inner scope does not select text in the outer scope.
/// A drag source or an editable field keeps its own drag.
/// Scroll views inside the scope can still scroll while the drag is held
/// past their edges.
///
/// Copy also works with focus on a descendant. A focused editor with its
/// own selection copies that text first. A press on a nonfocusable link
/// or row gives focus to the scope.
///
/// A finger selects a word with a long press or a double tap and drags on by
/// words. Handles then move the ends, and a tap ends the selection. Without a
/// long press its drag scrolls and selects nothing.
///
/// The pointer shows the text cursor over the scope, since a drag anywhere
/// in it selects. A descendant that sets a cursor of its own, such as a
/// link or a button, shows its own instead.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::widget::panel;
/// use smudge_text::{SelectableExt, label, selection_scope};
///
/// let lines: Rc<[String]> = Rc::from([String::from("first"), String::from("second")]);
/// let texts = Rc::clone(&lines);
/// let scope = selection_scope(
///     || Rc::from([0usize, 1]),
///     move |at: &usize| texts[*at].clone(),
///     move || {
///         panel()
///             .column()
///             .child(label(lines[0].clone()).selectable(0usize))
///             .child(label(lines[1].clone()).selectable(1usize))
///     },
/// );
/// ```
#[track_caller]
pub fn selection_scope<K: Clone + Eq + Hash + 'static, E: IntoElement>(
    keys: impl Fn() -> Rc<[K]> + 'static,
    text_of: impl Fn(&K) -> String + 'static,
    content: impl Fn() -> E + 'static,
) -> Element<Panel> {
    let keys = smudge_core::hot::wrap(keys);
    selection_scope_with(move || Keys::Fixed(keys()), text_of, None, None, content)
}

/// Creates a selection scope whose key order can grow by an appended suffix.
///
/// This behaves like [`selection_scope`], but shares appended keys through
/// [`SelectionKeys`]. `keys` must read the signals changed when the list grows
/// and return a snapshot of the latest list. Appending indexes only the added
/// keys, even when several appends arrive before the effect runs. Keys set
/// with [`SelectionKeys::with_tail`] stay last without being indexed again.
/// Replacing the list with [`SelectionKeys::new`] rebuilds the order and carries the
/// selection onto the surviving blocks.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::widget::panel;
/// use smudge_text::{SelectionKeys, selection_scope_appending};
///
/// let keys = RwSignal::new(SelectionKeys::new(vec![0usize]));
/// let read = keys.clone();
/// let scope = selection_scope_appending(
///     move || read.get(),
///     |key| format!("line {key}"),
///     panel,
/// );
/// keys.update(|keys| keys.extend([1, 2]));
/// ```
#[track_caller]
pub fn selection_scope_appending<K: Clone + Eq + Hash + 'static, E: IntoElement>(
    keys: impl Fn() -> SelectionKeys<K> + 'static,
    text_of: impl Fn(&K) -> String + 'static,
    content: impl Fn() -> E + 'static,
) -> Element<Panel> {
    let keys = smudge_core::hot::wrap(keys);
    selection_scope_with(
        move || Keys::Appending(keys()),
        text_of,
        None,
        None,
        content,
    )
}

/// Creates a selection scope whose moving end can reveal an unmounted block.
///
/// This is [`selection_scope`] with a callback that brings a block's key into
/// the mounted range. The callback receives the latest request after
/// input events settle, unless the request was cancelled. Return `true` to
/// accept the request; when the block mounts it reveals the measured caret.
/// Return `false` when the key cannot be mounted or another navigation takes
/// priority. Pass the list's follow-end signal to stop following when the
/// keyboard moves the selection's end or selects all. Ctrl or Command with Home or End moves to the scope's ends.
/// Hold Shift to extend the selection instead of collapsing it.
///
/// Construct this inside a current reactive owner, normally an app build or
/// content closure. Otherwise key changes after construction are not
/// tracked, and the reveal callback is not called.
#[track_caller]
pub fn selection_scope_revealing<K: Clone + Eq + Hash + 'static, E: IntoElement>(
    keys: impl Fn() -> Rc<[K]> + 'static,
    text_of: impl Fn(&K) -> String + 'static,
    reveal_key: impl Fn(&K) -> bool + 'static,
    following: Option<RwSignal<bool>>,
    content: impl Fn() -> E + 'static,
) -> Element<Panel> {
    let keys = smudge_core::hot::wrap(keys);
    selection_scope_with(
        move || Keys::Fixed(keys()),
        text_of,
        Some(Box::new(smudge_core::hot::wrap1_ref(reveal_key))),
        following,
        content,
    )
}

/// A [`selection_scope_revealing`] over an appended key sequence.
///
/// Reads a [`SelectionKeys`] snapshot and indexes only its newly appended
/// keys, like [`selection_scope_appending`]. Pass the list's follow-end
/// signal to stop following when the keyboard moves the selection's end
/// or selects all. As with [`selection_scope_revealing`], construct this under
/// a current reactive owner to track key changes and deliver reveal requests.
#[track_caller]
pub fn selection_scope_appending_revealing<K: Clone + Eq + Hash + 'static, E: IntoElement>(
    keys: impl Fn() -> SelectionKeys<K> + 'static,
    text_of: impl Fn(&K) -> String + 'static,
    reveal_key: impl Fn(&K) -> bool + 'static,
    following: Option<RwSignal<bool>>,
    content: impl Fn() -> E + 'static,
) -> Element<Panel> {
    let keys = smudge_core::hot::wrap(keys);
    selection_scope_with(
        move || Keys::Appending(keys()),
        text_of,
        Some(Box::new(smudge_core::hot::wrap1_ref(reveal_key))),
        following,
        content,
    )
}

#[track_caller]
fn selection_scope_with<K: Clone + Eq + Hash + 'static, E: IntoElement>(
    keys: impl Fn() -> Keys<K> + 'static,
    text_of: impl Fn(&K) -> String + 'static,
    reveal_key: Option<RevealKey<K>>,
    following: Option<RwSignal<bool>>,
    content: impl Fn() -> E + 'static,
) -> Element<Panel> {
    let first = Rc::new(Order::new(keys()));
    let scope = Rc::new(Scope {
        keys: Box::new(keys),
        order: RefCell::new(first),
        text_of: Box::new(smudge_core::hot::wrap1_ref(text_of)),
        mount: reveal_key.map(|mount| (FocusTarget::default(), mount)),
        following,
        pending_reveal: RefCell::new(None),
        cancel_jump: RefCell::new(None),
        anchor: RefCell::new(None),
        focus: RefCell::new(None),
        over: RefCell::new(None),
        origin: RefCell::new(None),
        blocks: RefCell::new(HashMap::new()),
        next_block: Cell::new(0),
        stepped: RefCell::new(None),
        pressing: Cell::new(false),
        last_press: Cell::new(None),
        selects: Cell::new(false),
        fingers: Fingers::new(),
    });
    {
        let scope = Rc::clone(&scope);
        RenderEffect::new(move || scope.refresh());
    }
    let content = smudge_core::hot::wrap(content);
    let body = Rc::clone(&scope);
    let down = Rc::clone(&scope);
    let claim = Rc::clone(&scope);
    let ended = Rc::clone(&scope);
    let keys = Rc::clone(&scope);
    let clipboard = Rc::clone(&scope);
    let panel = panel();
    let panel = match &scope.mount {
        Some((view, _)) if Owner::current().is_some() => panel.focus_target(view),
        _ => panel,
    };
    panel
        .column()
        .cursor(smudge_core::window::Cursor::Text)
        .touch_selection(Rc::new(ByTouch(Rc::clone(&scope))))
        .on_pointer_down(move |at| down.press(at))
        .focus_on_descendant_press()
        .on_drag_claim(move || claim.claim_drag())
        .on_drag(move |step| {
            if matches!(step, Drag::Ended) {
                ended.release();
            }
            Handled::No
        })
        .on_key(move |event: &KeyEvent| keys.follow_key(event))
        .on_clipboard(move |action| clipboard.clipboard(action))
        // The content mounts under an owner of its own, which carries the
        // scope, so blocks built inside it later, such as a virtual list's
        // rows, find the scope and siblings outside it do not.
        .child(
            show(
                || true,
                move || {
                    provide_context(Rc::clone(&body));
                    content()
                },
            )
            // The slot lays the content out as the scope's own column would,
            // stretched across and growing into the scope's height. With no
            // minimum height of its own, it would grow to its content's, and
            // a scroll view inside it would never scroll.
            .column()
            .grow(1.0)
            .min_height(px(0.0)),
        )
}

/// Returns whether `key` is the letter `letter`, in either case.
fn is_letter(key: &Key, letter: &str) -> bool {
    matches!(key, Key::Character(text) if text.eq_ignore_ascii_case(letter))
}

/// Makes a label or a rich text paragraph a block of the selection scope
/// around it.
///
/// Import the trait to use it.
pub trait SelectableExt: Sized {
    /// Makes the element the block of `key` in the [`selection_scope`]
    /// around it, so a drag over it selects its text and it paints its part
    /// of the selection.
    ///
    /// `key` must be the key the scope's `keys` lists for this block, of the
    /// same type. Outside a scope with keys of that type it does nothing,
    /// and the element behaves and costs as it would without it.
    fn selectable<K: Clone + Eq + Hash + 'static>(self, key: K) -> Self;
}

/// The key of a selectable block's layout sharing binding.
struct ShareKey;

/// The key of a selectable block's selected range binding.
struct SelectedKey;

/// Registers the block of `key` with `scope` for the current owner's
/// lifetime, and returns the signal of its selected range.
fn join_scope<K: Clone + Eq + Hash + 'static>(
    scope: &Rc<Scope<K>>,
    key: &K,
    nav: Rc<dyn Nav>,
) -> (SelectionSignal, BlockReveal, BlockHandles) {
    let (id, range, reveal, handles) = scope.register(key, nav);
    let scope = Rc::clone(scope);
    let key = key.clone();
    Owner::on_cleanup(move || scope.unregister(&key, id));
    (range, reveal, handles)
}

/// The keyboard's view of a selectable label, through the layout it shares.
struct LabelNav(Rc<RefCell<LabelLayout>>);

impl Nav for LabelNav {
    fn step(&self, from: Option<NavPosition>, offset: usize, step: Step) -> Stepped {
        match self.0.borrow().as_ref() {
            Some(layout) => step_in(&layout.layout, from, offset, step),
            None => Stepped::NoLayout,
        }
    }

    fn caret(&self, offset: usize, upstream: bool, placement: LinePlacement) -> Option<Rect> {
        let slot = self.0.borrow();
        let layout = slot.as_ref()?;
        Some(caret_in(
            &layout.layout,
            offset,
            upstream,
            moves(&layout.layout, placement).then_some(|row| layout.line_shift(row, placement)),
            layout.last_cut(),
        ))
    }

    fn rtl(&self) -> Option<bool> {
        Some(self.0.borrow().as_ref()?.layout.is_rtl())
    }

    fn len(&self) -> Option<usize> {
        Some(len_in(&self.0.borrow().as_ref()?.layout))
    }

    fn snap(&self, offset: usize) -> Option<usize> {
        Some(snap_in(&self.0.borrow().as_ref()?.layout, offset))
    }

    fn laid(&self, f: &mut dyn FnMut(&mut dyn Laid)) {
        if let Some(layout) = self.0.borrow().as_ref() {
            f(&mut &*layout);
        }
    }
}

/// The keyboard's view of a selectable paragraph, through the layout it
/// hands over.
struct RichNav(LayoutSink);

impl RichNav {
    /// Runs `f` with the paragraph's layout, when it has one.
    fn with<R>(&self, f: impl FnOnce(&RichLayout) -> R) -> Option<R> {
        let shared = self.0.borrow();
        let layout = shared.as_ref()?.borrow();
        Some(f(layout.as_ref()?))
    }
}

impl Nav for RichNav {
    fn step(&self, from: Option<NavPosition>, offset: usize, step: Step) -> Stepped {
        self.with(|layout| {
            let mut from = from;
            let mut shaped = from
                .filter(|position| layout.source_offset(position.0.focus().index()) == offset)
                .map_or_else(
                    || layout.shaped_offset(offset),
                    |position| position.0.focus().index(),
                );
            loop {
                let Stepped::Moved(position, next) = step_in(&layout.layout, from, shaped, step)
                else {
                    return Stepped::Edge;
                };
                let source = layout.source_offset(next);
                if source != offset || next == shaped || !matches!(step, Step::Left | Step::Right) {
                    return Stepped::Moved(position, source);
                }
                from = Some(position);
                shaped = next;
            }
        })
        .unwrap_or(Stepped::NoLayout)
    }

    fn caret(&self, offset: usize, upstream: bool, placement: LinePlacement) -> Option<Rect> {
        self.with(|layout| {
            caret_in(
                &layout.layout,
                layout.shaped_offset(offset),
                upstream,
                moves(&layout.layout, placement).then_some(|row| layout.line_shift(row, placement)),
                None,
            )
        })
    }

    fn rtl(&self) -> Option<bool> {
        self.with(|layout| layout.layout.is_rtl())
    }

    fn len(&self) -> Option<usize> {
        self.with(|layout| layout.source_offset(layout.layout.text_len()))
    }

    fn snap(&self, offset: usize) -> Option<usize> {
        self.with(|layout| {
            layout.source_offset(snap_in(&layout.layout, layout.shaped_offset(offset)))
        })
    }

    fn laid(&self, f: &mut dyn FnMut(&mut dyn Laid)) {
        self.with(|mut layout| f(&mut layout));
    }
}

impl SelectableExt for Element<Label> {
    fn selectable<K: Clone + Eq + Hash + 'static>(self, key: K) -> Self {
        let Some(scope) = use_context::<Rc<Scope<K>>>() else {
            return self;
        };
        let shared = Rc::new(RefCell::default());
        let nav: Rc<dyn Nav> = Rc::new(LabelNav(Rc::clone(&shared)));
        let (range, reveal, handles) = join_scope(&scope, &key, Rc::clone(&nav));
        let text = hang(self, &scope, handles);
        let layout = Rc::clone(&shared);
        let origin_layout = Rc::clone(&shared);
        let origin_scope = Rc::clone(&scope);
        let origin_key = key.clone();
        text.bind(
            ShareKey,
            Value::Static((shared, reveal.clone())),
            crate::label::share_layout,
        )
        .bind(SelectedKey, move || range.get(), crate::label::set_selected)
        .reveal_ordered(move || reveal.query(&nav, None))
        .on_drag_origin(move |at| {
            if let Some(layout) = origin_layout.borrow().as_ref() {
                *origin_scope.origin.borrow_mut() =
                    Some(label_hit(origin_key.clone(), layout, at).at);
            }
        })
        .on_drag_over(move |at| {
            if scope.follow_finger(&key, at) {
                return;
            }
            if let Some(layout) = layout.borrow().as_ref() {
                scope.drag_over(label_hit(key.clone(), layout, at));
            }
        })
    }
}

impl SelectableExt for Element<RichText> {
    fn selectable<K: Clone + Eq + Hash + 'static>(self, key: K) -> Self {
        selectable_paragraph(self, key, None)
    }
}

/// Starts an explicit document reveal from within a selection scope keyed by
/// `K`. Withdraws its previous reveal without moving the selection, and calls
/// `cancel` once when another scope reveal or selection gesture supersedes it.
/// The scope borrows the callback weakly. Keep it in the document to allow
/// cancellation after the initiating row unmounts. Once its owner drops
/// the callback, later gestures skip it. Outside a matching scope this
/// has no effect.
///
/// # Panics
///
/// Propagates a panic from the previous request's cancellation callback.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::widget::panel;
/// use smudge_text::begin_selection_scope_reveal;
///
/// let row = RwSignal::new(None::<usize>);
/// let pending = row.clone();
/// let cancel: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || pending.set(None));
/// let link = panel().on_press(move || {
///     begin_selection_scope_reveal::<usize>(&cancel);
///     row.set(Some(12));
/// });
/// ```
pub fn begin_selection_scope_reveal<K: Clone + Eq + Hash + 'static>(cancel: &Rc<dyn Fn()>) {
    if let Some(scope) = use_context::<Rc<Scope<K>>>() {
        scope.clear_reveal();
        *scope.cancel_jump.borrow_mut() = Some(Rc::downgrade(cancel));
    }
}

/// Makes a paragraph selectable while preserving another source of reveal
/// requests, such as a document's footnote jump. If both request a rectangle
/// together, the explicit reveal takes priority over the selection caret.
/// Outside a matching selection scope, only the explicit reveal is installed.
pub fn selectable_rich_text_with_reveal<K: Clone + Eq + Hash + 'static>(
    text: Element<RichText>,
    key: K,
    reveal: impl Fn() -> Option<Rect> + 'static,
) -> Element<RichText> {
    selectable_paragraph(text, key, Some(Box::new(reveal)))
}

fn selectable_paragraph<K: Clone + Eq + Hash + 'static>(
    text: Element<RichText>,
    key: K,
    other_reveal: Option<Box<dyn Fn() -> Option<Rect>>>,
) -> Element<RichText> {
    let Some(scope) = use_context::<Rc<Scope<K>>>() else {
        return match other_reveal {
            Some(reveal) => text.reveal(reveal),
            None => text,
        };
    };
    let sink: LayoutSink = Rc::new(RefCell::new(None));
    let nav: Rc<dyn Nav> = Rc::new(RichNav(Rc::clone(&sink)));
    let (range, reveal, handles) = join_scope(&scope, &key, Rc::clone(&nav));
    let text = hang(text, &scope, handles);
    let origin = drag_hit(Rc::clone(&sink), key.clone());
    let drag = drag_hit(Rc::clone(&sink), key.clone());
    let origin_scope = Rc::clone(&scope);
    text.bind(
        ShareKey,
        Value::Static((sink, reveal.clone())),
        crate::rich_text::share_layout,
    )
    .bind(
        SelectedKey,
        move || range.get(),
        crate::rich_text::set_selected,
    )
    .reveal_ordered(move || reveal.query(&nav, other_reveal.as_ref().and_then(|other| other())))
    .on_drag_origin(move |at| {
        *origin_scope.origin.borrow_mut() = origin(at).map(|hit| hit.at);
    })
    .on_drag_over(move |at| {
        if scope.follow_finger(&key, at) {
            return;
        }
        if let Some(hit) = drag(at) {
            scope.drag_over(hit);
        }
    })
}

#[path = "selection_touch.rs"]
mod touch;

use touch::{BlockHandles, ByTouch, Fingers, HandlesHost, hang};

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
