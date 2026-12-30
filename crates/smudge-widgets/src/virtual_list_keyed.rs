//! The keyed virtual list: a scroll view over keyed items of different
//! heights, with an anchor that keeps the view steady under edits. It also
//! backs the keyed virtual column, the same view without list semantics.
//!
//! The list mounts only the rows near the viewport, like the fixed-height
//! [`virtual_list`](crate::virtual_list) does, and it measures each mounted
//! row's real height, which the fixed list never needs to. The heights live
//! in a [`HeightIndex`] that starts from the estimate and replaces it with
//! the measurement of every row that has been shown. Rows are keyed by a
//! stable id, so an item keeps its measured height when the item list
//! reorders or shrinks.
//!
//! The anchor is the key of the first visible row plus the offset into it.
//! After an edit to the items or a measurement changes the heights above the
//! anchor, the list recomputes its scroll offset from the anchor, so the
//! content in view does not jump.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Deref;
use std::rc::Rc;

use smudge_core::element::{Element, IntoElement, Value, for_each};
use smudge_core::input::{Handled, Key, KeyEvent};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal, prelude::*, write_back};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::style::{Edges, Length, px};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;

use crate::height_index::HeightIndex;
use crate::scroll::{Row, Rows, ScrollExt, ScrollView, scroll_with_visible_height, with_rows};
use crate::virtual_list::valid_height;

/// The rows mounted above and below the viewport, so a small scroll shows
/// content in the frame before the mount follows it.
const OVERSCAN: usize = 4;

/// The fewest rows the window cap allows, before the overscan.
///
/// Rows that measure nothing would otherwise pull every row between two
/// visible ones into the window. The cap is this or one row per logical
/// pixel of the viewport, whichever is more, so rows at least a pixel tall
/// always fill the viewport.
const MIN_WINDOW_CAP: usize = 256;

/// The items the closure returned, compared by identity, so the memo that
/// holds them wakes the list only when the closure hands back a new `Rc`.
struct Snapshot<T>(Rc<[T]>);

impl<T> PartialEq for Snapshot<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The state one keyed list keeps across frames.
struct KeyedList<T: 'static, K: Eq + Hash + Clone> {
    /// The items of the last run of the items closure, which the row
    /// builders read when a row mounts.
    items: RefCell<Rc<[T]>>,
    /// The heights of the keys in item order, estimates where no measurement
    /// has landed yet.
    index: HeightIndex<K>,
    /// The measured height of each key that has been shown, kept across item
    /// edits so a re-sort keeps them.
    measured: HashMap<K, f32>,
    /// The first visible key and the offset into it, which the offset is
    /// recomputed from after an edit or a measurement.
    anchor: Option<(K, f32)>,
    /// The height the index gave the rows no measurement reached, which a
    /// remount after a hot patch can find changed in the state it carried.
    estimate: f32,
    /// The smallest positive height a row has measured. It never grows, so
    /// it stays a bound after the row that set it goes.
    smallest: f32,
    /// The row that came back after the system had ended the app.
    held: Option<HeldRow<K>>,
    /// Whether the focus entered at the last row, which then stays in view
    /// while the rows around it get their first measurements.
    entered_end: bool,
}

/// A row that the list brings to its top, for as long as the row is not there
/// or not measured and nobody else scrolls.
struct HeldRow<K> {
    row: Row,
    /// Its key, once an item has it.
    key: Option<K>,
    /// The offset that the list chose for it last.
    aimed: Option<f32>,
}

impl<K: Eq + Hash + Clone> HeldRow<K> {
    /// Returns the place of the row. An item that has its key is that row, and
    /// otherwise it is the item at the place that it had. `is_new` says that
    /// the items are others than before.
    fn position(&mut self, index: &HeightIndex<K>, is_new: bool) -> Option<usize> {
        if (is_new || self.aimed.is_none())
            && let Some(wanted) = self.row.key
        {
            let found = index.keys().iter().find(|key| hash_of(key) == wanted);
            self.key = found.cloned();
        }
        let at = self.key.as_ref().and_then(|key| index.position(key));
        at.or_else(|| usize::try_from(self.row.index).ok())
            .filter(|at| *at < index.len())
    }
}

/// Returns a hash of `key` that is the same in each process of the app.
///
/// An update of the app that is built with another release of Rust can hash
/// otherwise. The list then finds its row by the place that it had.
fn hash_of<K: Hash>(key: &K) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// Finds the place of a keyed list.
struct KeyedRows<T: 'static, K: Eq + Hash + Clone> {
    state: Rc<RefCell<KeyedList<T, K>>>,
    /// Wakes the list.
    reported: RwSignal<u64>,
    offset: RwSignal<f32>,
    visible: RwSignal<Option<f32>>,
}

impl<T, K: Eq + Hash + Clone> Rows for KeyedRows<T, K> {
    fn row(&self, offset: f32) -> Option<Row> {
        let state = self.state.borrow();
        let held = state.held.as_ref();
        let is_there = |aimed: f32| aimed == self.offset.get();
        if let Some(held) = held.filter(|held| held.aimed.is_none_or(is_there)) {
            return Some(held.row);
        }
        if state.index.is_empty() {
            return None;
        }
        let at = anchor_row(&state.index, offset, self.visible.get());
        Some(Row {
            index: at as u64,
            key: Some(hash_of(state.index.key(at))),
            above: offset - state.index.offset_of(at),
            height: state.index.height(at),
        })
    }

    fn show(&self, row: Option<Row>) -> Option<f32> {
        self.state.borrow_mut().held = row.map(|row| HeldRow {
            row,
            key: None,
            aimed: None,
        });
        self.reported.update(|count| *count += 1);
        None
    }

    fn enter(&self, at_end: bool) {
        self.state.borrow_mut().entered_end = at_end;
    }
}

/// Reactive scroll measurements and seek requests for one keyed virtual list.
///
/// Attach this handle with [`virtual_list_keyed_with_scroll`]. Clones share
/// the same state. Give a handle to only one list at a time. All distances
/// are vertical logical pixels. Reads track changes, so a rail should read
/// them inside reactive bindings. Measurements arrive one frame after paint.
/// The extent includes estimates for rows not yet measured and settles as
/// rows measure, so a fraction is a position in the current estimate.
///
/// ```
/// use smudge_widgets::ListScroll;
///
/// let scroll = ListScroll::new();
/// scroll.seek_fraction(0.5);
/// assert_eq!(scroll.offset(), 0.0);
/// ```
#[derive(Clone)]
pub struct ListScroll {
    offset: RwSignal<f32>,
    extent: RwSignal<f32>,
    viewport: RwSignal<Option<f32>>,
    request: RwSignal<Option<Seek>>,
    /// The viewport height that counts until the first layout, so the list
    /// has rows in its first frame.
    assumed: Option<f32>,
}

#[derive(Clone, Copy)]
enum Seek {
    Offset(f32),
    Fraction(f32),
}

impl ListScroll {
    /// Creates an unattached handle whose measurements start at zero.
    ///
    /// ```
    /// use smudge_widgets::ListScroll;
    ///
    /// let scroll = ListScroll::new();
    /// assert_eq!(scroll.extent(), 0.0);
    /// assert_eq!(scroll.viewport(), 0.0);
    /// ```
    pub fn new() -> Self {
        Self::with_signals(crate::signal(0.0), crate::signal(None))
    }

    /// Creates a handle whose list mounts the rows of a viewport of the
    /// `height` before its first layout.
    pub(crate) fn assuming(height: f32) -> Self {
        Self {
            assumed: Some(height),
            ..Self::new()
        }
    }

    /// Returns the list's current vertical offset as a tracked read.
    pub fn offset(&self) -> f32 {
        self.offset.get()
    }

    /// Returns the indexed total height as a tracked read, including
    /// estimated heights for rows that have not been measured.
    pub fn extent(&self) -> f32 {
        self.extent.get()
    }

    /// Returns the measured viewport height as a tracked read, or zero
    /// before the first measurement arrives.
    pub fn viewport(&self) -> f32 {
        self.viewport.get().unwrap_or(0.0)
    }

    /// Requests an offset, clamped to the scrollable range when applied.
    ///
    /// The last seek before a flush wins. The request waits while the list
    /// is empty or unmeasured. Applying it mounts the destination rows in
    /// that frame and anchors there. Seeking before the end releases
    /// [`ScrollExt::follow_end`]; seeking to the end does not enable it.
    /// NaN counts as zero. Infinities clamp to the corresponding end.
    /// Reads keep reporting the applied position until the request runs.
    ///
    /// ```
    /// use smudge_widgets::ListScroll;
    ///
    /// let scroll = ListScroll::new();
    /// scroll.seek(1200.0);
    /// ```
    pub fn seek(&self, offset: f32) {
        self.request.set(Some(Seek::Offset(offset)));
    }

    /// Requests a fraction of the scrollable range, from zero at the top
    /// to one at the end, with the same pending and following behavior as
    /// [`Self::seek`]. The range is the current extent minus the viewport,
    /// never below zero, evaluated when the request applies. Fractions
    /// clamp to `0..=1`; NaN counts as zero.
    ///
    /// ```
    /// use smudge_widgets::ListScroll;
    ///
    /// let scroll = ListScroll::new();
    /// scroll.seek_fraction(0.75);
    /// ```
    pub fn seek_fraction(&self, fraction: f32) {
        self.request.set(Some(Seek::Fraction(fraction)));
    }

    /// Shares the offset and viewport signals with a containing widget.
    pub(crate) fn with_signals(offset: RwSignal<f32>, viewport: RwSignal<Option<f32>>) -> Self {
        Self {
            offset,
            extent: crate::signal(0.0),
            viewport,
            request: crate::signal(None),
            assumed: None,
        }
    }
}

impl Default for ListScroll {
    fn default() -> Self {
        Self::new()
    }
}

/// Creates a keyed virtual list with reactive scroll readings and seeks.
///
/// The `items` callback may read signals and memos but must not write
/// signals, flush, or clean up owners, even indirectly.
///
/// This behaves as [`virtual_list_keyed`], attaching `scroll` to its owned
/// offset and estimated extent instead of replacing its offset binding.
/// Do not call [`ScrollExt::offset`] on the returned view. An optional
/// `reveal` signal behaves as in [`virtual_list_keyed_revealing`]. When
/// both requests are pending, the seek applies first and the reveal then
/// brings its row into view from that position.
///
/// # Panics
///
/// In a debug build, panics when two items share a key.
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// ```
/// use std::rc::Rc;
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::{ListScroll, virtual_list_keyed_with_scroll};
///
/// let build = || {
///     let scroll = ListScroll::new();
///     let items: Rc<[u32]> = (0..100).collect();
///     let list = virtual_list_keyed_with_scroll(
///         move || Rc::clone(&items),
///         |item| *item,
///         24.0,
///         |item| label(format!("Item {item}")),
///         None,
///         &scroll,
///     ).height(px(240.0));
///     scroll.seek_fraction(0.5);
///     list
/// };
/// ```
#[track_caller]
pub fn virtual_list_keyed_with_scroll<
    T: 'static,
    K: Eq + Hash + Clone + 'static,
    E: IntoElement,
>(
    items: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T) -> E + 'static,
    reveal: Option<RwSignal<Option<K>>>,
    scroll: &ListScroll,
) -> Element<ScrollView> {
    keyed(
        items,
        key,
        estimate,
        row,
        true,
        Some(scroll.clone()),
        reveal,
    )
}

/// Creates a list of keyed rows of different heights inside a scroll view,
/// with only the rows near the viewport mounted.
///
/// The `items` callback may read signals and memos but must not write
/// signals, flush, or clean up owners, even indirectly.
///
/// The returned element is the scroll view; give it a height, either directly
/// or through a parent that sizes it. It scrolls with the wheel like any
/// scroll view, and it shows a thumb for the whole list, whose length
/// follows the total height the index gives the rows.
///
/// The scroll view holds a list for the accessibility tree, which reports
/// how many items there are as its size, and each mounted row is a list
/// item with its item's place, which follows edits before it. Only the
/// mounted rows have nodes. For content that is not a list, such as the
/// blocks of a document, use [`virtual_column_keyed`], which reports no list.
///
/// `items` runs inside a memo of its own, so an edit to the signals it reads
/// remeasures the list and a scroll never runs it. Every update calls `key`
/// once for each item, so prefer a cheap key such as an integer id: a key
/// that builds a `String` allocates on every call. An update whose old keys
/// all sit where they were only appends, and pushes each new key onto the
/// index in O(log n) without rebuilding it. Any other edit rebuilds the
/// index in O(n): it takes the items' keys in the new order, keeps each
/// surviving key's measured height and estimates the rest. Either way the list recomputes the scroll offset from the
/// anchor, which is the key of the first visible row plus the offset into
/// it. A row that grows above the anchor therefore pushes the view down
/// instead of moving the content on screen, and the anchored row itself grows
/// downward. When an edit removes the anchored row, the first later row the
/// edit kept takes the anchor at the place on screen it had, so a marker row
/// at the top that a page of earlier items replaces moves nothing. With no
/// such row, the offset stays where it was, clamped to the new end.
///
/// The list tells an edit from a no-op by comparing the `Rc` the closure
/// returns: keep the items in a signal of `Rc<[T]>` and hand back a clone of
/// it, so an unrelated wake of the closure skips the walk over the items.
///
/// The item keys must be unique, like the keys of [`for_each`] are: a
/// duplicate key trips a debug assertion in a debug build when the list
/// takes it in. A release build keeps one position for the key, the last
/// one, while the index counts both items: the anchor and the measurement
/// of that key follow the last item, so the view can jump to it, and rows
/// near the two items can sit out of place.
///
/// The rows are built by `row`, which receives the item. A row is built once,
/// the first time its key enters the window, and it stays mounted, with its
/// reactive state, until the key leaves the window. Content that changes
/// while a row stays mounted must come from the signals that row reads: the
/// list does not rebuild a mounted row when its item's data changes. The
/// mounted rows flow edge to edge, so an edit that shifts them moves them
/// without rebuilding them.
///
/// The list learns a row's height when the row is mounted: the laid-out
/// height lands in the index one frame after the row is laid out, following
/// the one-frame rule. The screen never waits for it: the anchored row is
/// pinned where the index puts it and the mounted rows stack from it with
/// their laid-out heights, so a row that grows pushes its neighbours away
/// in the frame it grows instead of covering them. An item that never
/// mounted keeps its estimate, so `estimate` should be close to the typical
/// row height.
///
/// `estimate` must be positive and finite. Anything else mounts no rows, and
/// a list built that way shows an empty view. However small the rows
/// measure, the window mounts at most 256 rows, or one row per logical pixel
/// of the viewport when that is more, plus the overscan, so rows that
/// measure nothing cannot pull the whole list in.
///
/// Build the list where an owner is current, which the app's build closure
/// is: the effect that reconciles the list is owned by that owner and dies
/// with it.
///
/// The list owns its scroll offset, so do not call
/// [`ScrollExt::offset`](crate::ScrollExt::offset) on the returned view,
/// because the anchor would fight the signal the call installs. Use
/// [`virtual_list_keyed_with_scroll`] and [`ListScroll`] to read or seek it.
/// [`ScrollExt::follow_end`](crate::ScrollExt::follow_end) works as it does
/// on a plain scroll view: while the view follows and the last item is
/// mounted, the rows flow from where the index puts the first mounted one,
/// and the view pins to the bottom of the last row as laid out, so a row
/// that mounts at the end taller than its estimate, or grows there, never
/// shows its end out of view. Rows that mount there shorter than any row
/// the list has measured can leave the top of the viewport empty for the
/// frame they mount in, until their measurements land.
///
/// The list scrolls up and down only, whatever
/// [`ScrollExt::axis`](crate::ScrollExt::axis) it is given.
///
/// Pick this list over [`virtual_list`](crate::virtual_list) when the rows
/// differ in height or the item list edits in the middle: insertions,
/// removals and re-sorts. Pick the fixed list when every row has one height
/// and the list only grows at the end, because it measures nothing and its
/// rows never move but by the scroll.
///
/// # Panics
///
/// In a debug build, panics when two items share a key.
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::virtual_list_keyed;
///
/// let items: RwSignal<Rc<[u32]>> = RwSignal::new(Rc::from([12, 40, 8, 24]));
/// let list = virtual_list_keyed(
///     move || items.get(),
///     |item| *item,
///     24.0,
///     |item| label(format!("Item {item}")),
/// )
/// .height(px(480.0));
/// ```
#[track_caller]
pub fn virtual_list_keyed<T: 'static, K: Eq + Hash + Clone + 'static, E: IntoElement>(
    items: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T) -> E + 'static,
) -> Element<ScrollView> {
    keyed(items, key, estimate, row, true, None, None)
}

/// Creates a keyed virtual list that brings a requested item into view.
///
/// The `items` callback may read signals and memos but must not write
/// signals, flush, or clean up owners, even indirectly.
///
/// This behaves as [`virtual_list_keyed`] does, with an additional `reveal`
/// signal. Writing `Some(key)` scrolls the least distance needed to show
/// that row, mounting it even when it was outside the mounted window. A row
/// above the viewport is aligned to its top, and one below it to its
/// bottom, so a row taller than the viewport shows that edge.
/// A row that already covers the whole viewport is aligned to its top.
///
/// The list resets the signal to `None` after consuming the request. A key
/// absent from a nonempty list clears the request without scrolling. While
/// the list is empty or has not been measured yet, the request stays pending
/// until items arrive and the viewport height is known.
///
/// If the view follows its end through [`ScrollExt::follow_end`], a reveal
/// whose offset is before the end writes `false` to the follow signal, so
/// the row stays in view instead of jumping back to the end.
///
/// # Panics
///
/// In a debug build, panics when two items share a key.
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::virtual_list_keyed_revealing;
///
/// let items: RwSignal<Rc<[u32]>> = RwSignal::new(Rc::from([12, 40, 8, 24]));
/// let reveal = RwSignal::new(None);
/// let list = virtual_list_keyed_revealing(
///     move || items.get(),
///     |item| *item,
///     24.0,
///     |item| label(format!("Item {item}")),
///     reveal.clone(),
/// )
/// .height(px(48.0));
///
/// reveal.set(Some(8));
/// ```
#[track_caller]
pub fn virtual_list_keyed_revealing<T: 'static, K: Eq + Hash + Clone + 'static, E: IntoElement>(
    items: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T) -> E + 'static,
    reveal: RwSignal<Option<K>>,
) -> Element<ScrollView> {
    keyed(items, key, estimate, row, true, None, Some(reveal))
}

/// A scroll view that mounts only the rows near its viewport, as
/// [`virtual_list_keyed`] does, for content that is not a list.
///
/// The `items` callback may read signals and memos but must not write
/// signals, flush, or clean up owners, even indirectly.
///
/// It behaves as [`virtual_list_keyed`] does in every way but one: the
/// accessibility tree sees no list and no list items, only the rows' own
/// content, so a screen reader reads a document built from it as a document
/// rather than announcing how many items it holds.
///
/// # Panics
///
/// In a debug build, panics when two items share a key.
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::virtual_column_keyed;
///
/// let blocks: RwSignal<Rc<[u32]>> = RwSignal::new(Rc::from([1, 2, 3]));
/// let document = virtual_column_keyed(
///     move || blocks.get(),
///     |block| *block,
///     48.0,
///     |block| label(format!("Paragraph {block}")),
/// )
/// .height(px(480.0));
/// ```
#[track_caller]
pub fn virtual_column_keyed<T: 'static, K: Eq + Hash + Clone + 'static, E: IntoElement>(
    items: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T) -> E + 'static,
) -> Element<ScrollView> {
    keyed(items, key, estimate, row, false, None, None)
}

/// A [`virtual_column_keyed`] that brings the row whose key `reveal` holds
/// into view, as [`virtual_list_keyed_revealing`] does, mounting it first
/// when it is far from the viewport.
///
/// The `items` callback may read signals and memos but must not write
/// signals, flush, or clean up owners, even indirectly.
///
/// # Panics
///
/// In a debug build, panics when two items share a key.
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::virtual_column_keyed_revealing;
///
/// let blocks: RwSignal<Rc<[u32]>> = RwSignal::new((1..=40).collect());
/// let reveal = RwSignal::new(None);
/// let document = virtual_column_keyed_revealing(
///     move || blocks.get(),
///     |block| *block,
///     48.0,
///     |block| label(format!("Paragraph {block}")),
///     reveal.clone(),
/// )
/// .height(px(480.0));
///
/// reveal.set(Some(40));
/// ```
#[track_caller]
pub fn virtual_column_keyed_revealing<
    T: 'static,
    K: Eq + Hash + Clone + 'static,
    E: IntoElement,
>(
    items: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T) -> E + 'static,
    reveal: RwSignal<Option<K>>,
) -> Element<ScrollView> {
    keyed(items, key, estimate, row, false, None, Some(reveal))
}

/// A memo that lives as long as the view it belongs to.
///
/// The current owner takes the memo at once. Without one, the first read
/// creates it. The view makes that read while it mounts, so the memo belongs
/// to a mounted node and computes inside its app.
pub(crate) struct ViewMemo<T> {
    memo: OnceCell<Memo<T>>,
    compute: Rc<dyn Fn() -> T>,
}

impl<T: PartialEq + 'static> ViewMemo<T> {
    pub(crate) fn new(compute: impl Fn() -> T + 'static) -> Rc<Self> {
        let view = Rc::new(Self {
            memo: OnceCell::new(),
            compute: Rc::new(compute),
        });
        if Owner::current().is_some() {
            view.read(|_| ());
        }
        view
    }
}

impl<T: PartialEq + 'static> Deref for ViewMemo<T> {
    type Target = Memo<T>;

    fn deref(&self) -> &Memo<T> {
        self.memo.get_or_init(|| {
            let compute = Rc::clone(&self.compute);
            Memo::new(move || compute())
        })
    }
}

/// One request to move the keyboard focus to a row of a keyed view.
///
/// It is separate from the row a view remembers, so a row that mounts again
/// takes the focus only while a request names it, and takes it once.
pub(crate) struct RowFocus<K> {
    /// The key of the row that takes the focus as soon as it is mounted.
    request: RwSignal<Option<K>>,
    /// The key of the row the view brings into the viewport.
    pub(crate) reveal: RwSignal<Option<K>>,
}

impl<K: Eq + Clone + 'static> RowFocus<K> {
    /// Creates a value that requests nothing.
    pub(crate) fn new() -> Self {
        Self {
            request: crate::signal(None),
            reveal: crate::signal(None),
        }
    }

    /// Requests the focus for the row `key`, in place of any older request,
    /// and brings the row into view, which mounts it.
    pub(crate) fn request(&self, key: K) {
        self.request.set(Some(key.clone()));
        self.reveal.set(Some(key));
    }

    /// Returns whether the row `key` is the requested one, as a tracked read.
    pub(crate) fn wants(&self, key: &K) -> bool {
        self.request.with(|request| request.as_ref() == Some(key))
    }

    /// Spends the request if it names the row `key`, and returns whether the
    /// row takes the focus, which it does unless the user moved it since.
    pub(crate) fn claim(&self, key: &K) -> bool {
        let stands = self.request.written_since_focus_move();
        let requested = self.request.read(|request| request.as_ref() == Some(key));
        if requested {
            self.request.set(None);
        }
        requested && stands
    }

    /// Returns the row a pending request or reveal names.
    pub(crate) fn pending(&self) -> Option<K> {
        self.reveal
            .read(Clone::clone)
            .or_else(|| self.request.read(Clone::clone))
    }

    /// Drops the pending request and reveal.
    pub(crate) fn cancel(&self) {
        for pending in [&self.request, &self.reveal] {
            if pending.read(Option::is_some) {
                pending.set(None);
            }
        }
    }

    /// Drops what is pending when the user moved the focus since, or when
    /// `contains` no longer finds its row, so a later row that reuses the key
    /// does not inherit it.
    pub(crate) fn retain(&self, contains: impl Fn(&K) -> bool) {
        let gone = |pending: &RwSignal<Option<K>>| {
            pending
                .read(Clone::clone)
                .is_some_and(|key| !pending.written_since_focus_move() || !contains(&key))
        };
        if gone(&self.request) || gone(&self.reveal) {
            self.cancel();
        }
    }
}

/// Runs `run` as an effect that lives as long as the view it belongs to.
///
/// The current owner takes the effect at once. Without one, the effect starts
/// on the first call of the returned closure. The view calls it from one of
/// its bindings, so the mounted node owns the effect and wakes its app.
pub(crate) fn view_effect(run: impl FnMut() + 'static) -> impl Fn() + 'static {
    let waiting = RefCell::new(Some(run));
    let start = move || {
        if let Some(run) = waiting.take() {
            RenderEffect::new(run);
        }
    };
    if Owner::current().is_some() {
        start();
    }
    start
}

/// Builds a keyed virtual column, reported as a list with its items when
/// `list` holds.
#[track_caller]
pub(crate) fn keyed<T: 'static, K: Eq + Hash + Clone + 'static, E: IntoElement>(
    items: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: impl Into<Value<f32>>,
    row: impl Fn(&T) -> E + 'static,
    list: bool,
    shared: Option<ListScroll>,
    // The key a caller asks the view to bring into the viewport, such as
    // the row a keyboard move just moved far away. The view aims the offset
    // at it before the window is computed, so the row mounts and keeps
    // whatever state, the focus included, it had, and the signal clears
    // once the request is spent.
    reveal: Option<RwSignal<Option<K>>>,
) -> Element<ScrollView> {
    let height = estimate.into();
    let items = smudge_core::hot::wrap(items);
    let current_items = ViewMemo::new(move || Snapshot(items()));
    let key = Rc::new(smudge_core::hot::wrap1_ref(key));
    let row = Rc::new(smudge_core::hot::wrap1_ref(row));

    // The state sits in a signal so the remount after a hot patch carries
    // it, measured heights and anchor included, and the view comes back on
    // the row it showed instead of re-aiming against estimates. The owner
    // keeps the signal until it cleans up, since a remount carries only the
    // signals that still live when it takes the old build's values.
    let carried = crate::signal(Rc::new(RefCell::new(KeyedList {
        items: RefCell::new(Rc::from([])),
        index: HeightIndex::new(),
        measured: HashMap::new(),
        anchor: None,
        estimate: 0.0,
        smallest: f32::INFINITY,
        held: None,
        entered_end: false,
    })));
    let state: Rc<RefCell<KeyedList<T, K>>> = carried.read(Rc::clone);
    Owner::on_cleanup(move || drop(carried));
    let scroll = shared.unwrap_or_default();
    let offset = scroll.offset.clone();
    let visible = scroll.viewport.clone();
    // A remount after a hot patch can hand this the measurement of the old
    // build's layout, which says nothing of the new one. Dropped before the
    // list's first run, it neither clamps a carried offset nor mounts rows
    // a later reset of the measurement would take down again.
    if visible.read(Option::is_some) {
        visible.set(None);
    }
    let total = scroll.extent.clone();
    let window: RwSignal<Vec<K>> = crate::signal(Vec::new());
    let pin: RwSignal<Option<(usize, f32)>> = crate::signal(None);
    // Where the first mounted row starts while the rows flow, which they do
    // while the view follows and the last row is mounted. The content then
    // ends at the laid-out bottom of the last row, which the follow pin
    // reaches in the frame the row grows, where the index's end would lag
    // until the measurement lands.
    let lead: RwSignal<Option<f32>> = crate::signal(None);
    let following: RwSignal<Option<RwSignal<bool>>> = crate::signal(None);
    let reported = crate::signal(0u64);
    let reported_rows = reported.clone();
    // Counts the edits that moved keys already in the list, which change the
    // places the mounted rows report. Appends, measurements and scrolls move
    // none.
    let order = crate::signal(0u64);
    let pending: Rc<RefCell<Vec<(K, f32)>>> = Rc::new(RefCell::new(Vec::new()));

    // One effect reconciles the list with its inputs: it takes the items,
    // applies the measurements the rows reported while painting, keeps the
    // anchor steady, and re-aims the window. A scroll reaches it through the
    // offset; an edit and a measurement reach it through the signals they
    // write.
    let reconcile = {
        let state = Rc::clone(&state);
        let current_items = current_items.clone();
        let key = Rc::clone(&key);
        let offset = offset.clone();
        let visible = visible.clone();
        let total = total.clone();
        let window = window.clone();
        let pin = pin.clone();
        let lead = lead.clone();
        let following = following.clone();
        let reported = reported.clone();
        let order = order.clone();
        let pending = Rc::clone(&pending);
        // The state a remount carried was built by the old code, whose key
        // and estimate this list's first run must check, even when the items
        // are the very ones the old list last saw.
        let first_run = std::cell::Cell::new(true);
        let resizing = std::cell::Cell::new(None::<(K, f32, f32)>);
        view_effect(move || {
            let estimate = match &height {
                Value::Static(value) => valid_height(*value),
                Value::Dynamic(read) => read(),
            };
            let snapshot = current_items.with(|snapshot| Rc::clone(&snapshot.0));
            // The counter is the tracked read that a report at paint wakes.
            // The batch moves out of the cell instead of the signal, because
            // writing the signal back from here would wake this effect
            // against itself.
            let mut batch = if reported.get() > 0 {
                std::mem::take(&mut *pending.borrow_mut())
            } else {
                Vec::new()
            };
            let laid_out = visible.get();
            let viewport = laid_out.or(scroll.assumed);
            let mut wanted: f32 = offset.get();
            let mut relative = resizing
                .take()
                .filter(|(_, _, expected)| *expected == wanted);
            let mut follows = following.get().is_some_and(|signal| signal.get());

            let mut geometry_changed = false;
            let mut reordered = false;
            {
                let mut state = state.borrow_mut();
                state.held = state
                    .held
                    .take()
                    .filter(|held| !follows && held.aimed.is_none_or(|aimed| aimed == wanted));
                // Flowing rows put the screen at the laid-out end, which an
                // index still waiting on measurements places too high or
                // too low. The distance from the bottom of the last row,
                // which the scroll binding and the wheel measure against the
                // index, is what the view keeps when it stops flowing, so
                // the measurements that land next move nothing on screen.
                // The row is found again by its key, so rows an edit appends
                // below it or removes above it move nothing either.
                let from_end = viewport
                    .filter(|_| lead.read(Option::is_some))
                    .zip(state.index.keys().last().cloned())
                    .map(|(viewport, last)| {
                        ((state.index.total() - viewport).max(0.0) - wanted, last)
                    });
                // The scroll of this frame joins the anchor before anything
                // re-aims it, so a measurement that lands in the same frame
                // compensates around where the view is now, not where it
                // was last frame.
                if !state.index.is_empty() {
                    let at = anchor_row(&state.index, wanted, viewport);
                    let within = wanted - state.index.offset_of(at);
                    state.anchor = Some((state.index.key(at).clone(), within));
                }
                let first = first_run.replace(false);
                if first && !state.index.is_empty() {
                    // The carried maps were hashed by the old code, whose
                    // hash of a key the patch may have changed, so they are
                    // hashed again by this code, heights kept.
                    let list = &mut *state;
                    list.measured = std::mem::take(&mut list.measured).into_iter().collect();
                    list.index.rehash();
                }
                let same_items =
                    !first && state.estimate > 0.0 && Rc::ptr_eq(&*state.items.borrow(), &snapshot);
                let reactive = matches!(&height, Value::Dynamic(_));
                if reactive
                    && relative.is_none()
                    && estimate > 0.0
                    && let Some((key, within)) = &state.anchor
                    && (state.estimate != estimate || batch.iter().any(|(row, _)| row == key))
                    && let Some(at) = state.index.position(key)
                    && state.index.height(at) > 0.0
                {
                    relative = Some((
                        key.clone(),
                        (*within / state.index.height(at)).clamp(0.0, 1.0),
                        wanted,
                    ));
                }
                if reactive && state.estimate != estimate {
                    window.read(|mounted| {
                        let live: HashSet<&K> = mounted.iter().collect();
                        state.measured.retain(|key, _| live.contains(key));
                        batch.retain(|(key, _)| live.contains(key));
                    });
                    state.smallest = state
                        .measured
                        .values()
                        .copied()
                        .filter(|height| *height > 0.0)
                        .fold(f32::INFINITY, f32::min);
                }
                *state.items.borrow_mut() = snapshot;
                if estimate == 0.0 {
                    state.estimate = 0.0;
                    state.index = HeightIndex::new();
                    state.anchor = None;
                } else {
                    if state.estimate != estimate {
                        let list = &mut *state;
                        let keys: Vec<K> = list.index.keys().to_vec();
                        let measured = &list.measured;
                        list.index = HeightIndex::from_heights(keys, |key| {
                            measured.get(key).copied().unwrap_or(estimate)
                        });
                        list.estimate = estimate;
                        geometry_changed = true;
                    }
                    if !same_items {
                        let list = &mut *state;
                        let items = Rc::clone(&*list.items.borrow());
                        let old_len = list.index.len();
                        // Every old key is compared in place against the one
                        // the index stores, so an edit anywhere in the old
                        // items rebuilds, and an append keys each item once
                        // without copying a stored key.
                        let appended = items.len() >= old_len
                            && items[..old_len]
                                .iter()
                                .zip(list.index.keys())
                                .all(|(item, old)| key(item) == *old);
                        if appended {
                            if old_len == 0 {
                                list.index.reserve_initial(items.len());
                            }
                            // Nothing above the old end moved, so the anchor
                            // needs no re-aiming.
                            for item in &items[old_len..] {
                                let item_key = key(item);
                                let height =
                                    list.measured.get(&item_key).copied().unwrap_or(estimate);
                                list.index.push(item_key, height);
                            }
                        } else {
                            let keys: Vec<K> = items.iter().map(|item| key(item)).collect();
                            let live: HashSet<&K> = keys.iter().collect();
                            if let Some((anchor_key, within)) = &list.anchor
                                && !live.contains(anchor_key)
                            {
                                list.anchor =
                                    surviving_anchor(&list.index, anchor_key, *within, &live);
                            }
                            list.measured.retain(|item_key, _| live.contains(item_key));
                            let measured = &list.measured;
                            list.index = HeightIndex::from_heights(keys, |missing| {
                                measured.get(missing).copied().unwrap_or(estimate)
                            });
                            geometry_changed = true;
                            reordered = true;
                        }
                    }
                    state.entered_end &= same_items
                        && viewport.is_some_and(|size| wanted >= state.index.total() - size);
                    let at_end = state.entered_end
                        && batch
                            .iter()
                            .any(|(key, _)| !state.measured.contains_key(key));
                    for (item_key, height) in batch {
                        if height > 0.0 && height < state.smallest {
                            state.smallest = height;
                        }
                        if state.measured.get(&item_key) != Some(&height) {
                            state.measured.insert(item_key.clone(), height);
                            if let Some(at) = state.index.position(&item_key) {
                                state.index.set_height(at, height);
                                geometry_changed = true;
                            }
                        }
                    }
                    // The anchor re-aims the offset after an edit or a
                    // measurement. A scroll needs no re-aiming: the absorb
                    // above already moved the anchor to where the view is.
                    if geometry_changed
                        && let Some((anchor_key, within)) = state.anchor.take()
                        && let Some(at) = state.index.position(&anchor_key)
                    {
                        wanted = state.index.offset_of(at) + within;
                    }
                    if let Some((key, fraction, _)) = relative.take()
                        && let Some(at) = state.index.position(&key)
                    {
                        let top = state.index.offset_of(at);
                        let bottom = state.index.offset_of(at + 1);
                        wanted = (top + fraction * state.index.height(at))
                            .min(bottom.next_down())
                            .max(top);
                        if !state.measured.contains_key(&key) {
                            relative = Some((key, fraction, wanted));
                        }
                    }
                    if let Some(((from_end, last), viewport)) = from_end.zip(viewport)
                        && let Some(at) = state.index.position(&last)
                    {
                        relative = None;
                        let flowed_end = state.index.offset_of(at + 1);
                        wanted = (flowed_end - viewport).max(0.0) - from_end;
                    } else if at_end {
                        relative = None;
                        wanted = state.index.total();
                    }
                }
                if let Some(mut held) = state.held.take() {
                    relative = None;
                    let is_measured = |at| state.measured.contains_key(state.index.key(at));
                    let place = held.position(&state.index, !same_items);
                    wanted = place.map_or(state.index.total(), |at| {
                        let above = held.row.above_at(state.index.height(at));
                        state.index.offset_of(at) + above
                    });
                    let fits = viewport
                        .is_some_and(|viewport| wanted <= state.index.total() - viewport + 0.5);
                    if !(fits && place.is_some_and(is_measured)) {
                        state.held = Some(held);
                    }
                }
                let request = scroll.request.get();
                if let (Some(request), Some(viewport)) =
                    (request.filter(|_| !state.index.is_empty()), viewport)
                {
                    let max = (state.index.total() - viewport).max(0.0);
                    relative = None;
                    wanted = match request {
                        Seek::Offset(value) => {
                            if value.is_nan() {
                                0.0
                            } else {
                                value.clamp(0.0, max)
                            }
                        }
                        Seek::Fraction(value) => {
                            if value.is_nan() {
                                0.0
                            } else {
                                value.clamp(0.0, 1.0) * max
                            }
                        }
                    };
                    write_back(|| scroll.request.set(None));
                    state.held = None;
                    if wanted < max
                        && follows
                        && let Some(signal) = following.read(Clone::clone)
                    {
                        write_back(|| signal.set(false));
                        follows = false;
                    }
                }
                if let Some(reveal) = &reveal {
                    let reveal_key = reveal.get();
                    if let (Some(reveal_key), Some(viewport)) =
                        (reveal_key.filter(|_| !state.index.is_empty()), viewport)
                    {
                        relative = None;
                        if laid_out.is_some() {
                            write_back(|| reveal.set(None));
                        }
                        if let Some(at) = state.index.position(&reveal_key) {
                            state.held = None;
                            let top = state.index.offset_of(at);
                            let bottom = state.index.offset_of(at + 1);
                            wanted = if top <= wanted {
                                top
                            } else if bottom > wanted + viewport {
                                bottom - viewport
                            } else {
                                wanted
                            };
                            let max = (state.index.total() - viewport).max(0.0);
                            if wanted < max
                                && follows
                                && let Some(signal) = following.read(Clone::clone)
                            {
                                write_back(|| signal.set(false));
                                follows = false;
                            }
                        }
                    }
                }
            }

            if let Some(viewport) = viewport {
                let max = (state.borrow().index.total() - viewport).max(0.0);
                wanted = wanted.clamp(0.0, max);
            }
            if let Some(held) = &mut state.borrow_mut().held {
                held.aimed = viewport.map(|_| wanted);
            }
            resizing.set(relative.map(|(key, fraction, _)| (key, fraction, wanted)));
            if wanted != offset.read(|value| *value) {
                write_back(|| offset.set(wanted));
            }

            let anchor_at = {
                let mut state = state.borrow_mut();
                let anchor_at = if state.index.is_empty() {
                    state.anchor = None;
                    None
                } else {
                    let at = anchor_row(&state.index, wanted, viewport);
                    let top = state.index.offset_of(at);
                    state.anchor = Some((state.index.key(at).clone(), wanted - top));
                    Some((at, top))
                };
                let end = state.index.total();
                if total.read(|value| *value) != end {
                    total.set(end);
                }
                anchor_at
            };

            let state = state.borrow();
            let range = match (viewport, anchor_at) {
                (Some(viewport), Some((at, _))) if estimate > 0.0 => {
                    Some(window_range(&state.index, viewport, wanted, at))
                }
                _ => None,
            };
            let flows = follows && range.is_some_and(|(_, end)| end + 1 == state.index.len());
            // Flowing rows stack up from the start of the window, so rows
            // that lay out shorter than the index says would leave the top of
            // the viewport empty. The window reaches back far enough to fill
            // it, counting each row no measurement reached at the smallest
            // height a row has shown.
            let range = match (range, viewport) {
                (Some((start, end)), Some(viewport)) if flows => {
                    let reach = flow_reach(&state, end, viewport, estimate);
                    Some((start.min(reach), end))
                }
                _ => range,
            };
            let next = range.map_or(&[][..], |(start, end)| &state.index.keys()[start..=end]);
            let next_lead = range
                .filter(|_| flows)
                .map(|(start, _)| state.index.offset_of(start));
            // The anchored row sits where the index puts it, and the rows
            // around it stack from it with their laid-out heights, so a row
            // that grows before its measurement reaches the index pushes its
            // neighbours away instead of covering them. Flowing rows start
            // at the lead instead, so the first one stays in place.
            let next_pin = match next_lead {
                Some(_) => Some((0, 0.0)),
                None => anchor_at
                    .zip(range)
                    .map(|((at, top), (start, _))| (at - start, top)),
            };
            // A scroll inside the mounted rows keeps the window, so the keys
            // are compared before anything is copied, and a new window
            // reuses the buffer of the old one.
            if window.read(|value| value.as_slice() != next) {
                window.update(|value| {
                    value.clear();
                    value.extend_from_slice(next);
                });
            }
            if pin.read(|value| *value != next_pin) {
                pin.set(next_pin);
            }
            if reordered {
                order.update(|count| *count += 1);
            }
            if lead.read(|value| *value != next_lead) {
                lead.set(next_lead);
            }
        })
    };

    // The rows are keyed by the item key, so a row survives an edit that
    // keeps it in the window. They flow edge to edge in window order, and
    // the pin places the anchored one, so an edit or a scroll moves the
    // mounted rows without rebuilding them.
    let rows = {
        let state = Rc::clone(&state);
        let window = window.clone();
        let row = Rc::clone(&row);
        for_each(
            move || {
                reconcile();
                window.get()
            },
            |item_key| item_key.clone(),
            move |item_key| {
                let content = {
                    let state = state.borrow();
                    let at = state.index.position(&item_key);
                    let snapshot = state.items.borrow();
                    match at.and_then(|at| snapshot.get(at)) {
                        Some(item) => row(item).into_any(),
                        None => panel().into_any(),
                    }
                };
                let report_state = Rc::clone(&state);
                let report_key = item_key.clone();
                let report_signal = reported.clone();
                let report_cell = Rc::clone(&pending);
                let report = move |height: Option<f32>| {
                    let Some(height) = height else {
                        let state = report_state.borrow();
                        let at = state.index.position(&report_key)?;
                        return Some(state.index.height(at));
                    };
                    let height = height.max(0.0);
                    if report_state.borrow().measured.get(&report_key) != Some(&height) {
                        report_cell.borrow_mut().push((report_key.clone(), height));
                        report_signal.update(|count| *count += 1);
                    }
                    None
                };
                // A column stretches the row's content to the list's width,
                // as any column does with its children.
                let measured = Element::new(MeasureRow {
                    report: Box::new(report),
                })
                .column()
                .shrink(0.0);
                if !list {
                    return measured.child(content);
                }
                // A row's place moves only when an edit moves the keys before
                // it, which the order counter reports.
                let position = {
                    let state = Rc::clone(&state);
                    let order = order.clone();
                    let item_key = item_key.clone();
                    move || {
                        order.with(|_| ());
                        state.borrow().index.position(&item_key).unwrap_or(0)
                    }
                };
                measured
                    .role(Role::ListItem)
                    .accessible_position(position)
                    .child(content)
            },
        )
        .column()
        .shrink(0.0)
        .pin_child(move || pin.get())
    };

    let content = panel().column();
    let content = if list {
        content
            .role(Role::List)
            .accessible_set_size(move || current_items.with(|snapshot| snapshot.0.len()))
    } else {
        content
    };
    let content = content
        .height({
            let total = total.clone();
            let lead = lead.clone();
            move || match lead.get() {
                Some(_) => Length::Auto,
                None => px(total.get()),
            }
        })
        .child(
            panel()
                .shrink(0.0)
                .height(move || px(lead.get().unwrap_or(0.0))),
        )
        .child(rows);

    // The view clamps the offset with the total the content panel takes in
    // this frame's layout. The painted content height lags a frame, and a
    // re-aim that grows the list at its end would be clamped back by it.
    let rows = KeyedRows {
        state,
        reported: reported_rows,
        offset: offset.clone(),
        visible: visible.clone(),
    };
    let view = scroll_with_visible_height(content, visible, Some(total), following, true);
    with_rows(view.offset(offset), Rc::new(rows))
}

/// Returns the most rows the window mounts for a viewport `viewport`
/// logical pixels tall, the overscan included.
///
/// Rows a pixel tall or more show at most one per pixel plus a partial one,
/// so a full viewport is never cut.
pub(crate) fn window_cap(viewport: f32) -> usize {
    MIN_WINDOW_CAP.max((viewport.ceil() as usize).saturating_add(1)) + 2 * OVERSCAN
}

/// Returns the first row a flowing window mounts so the rows up to `end`
/// fill a viewport `viewport` logical pixels tall, the overscan included and
/// within the window cap.
///
/// A measured row counts its height. A row no measurement reached counts
/// the smallest height any row has shown, or `estimate` when that is less,
/// since it may lay out that short.
fn flow_reach<T, K: Eq + Hash + Clone>(
    state: &KeyedList<T, K>,
    end: usize,
    viewport: f32,
    estimate: f32,
) -> usize {
    let unmeasured = state.smallest.min(estimate);
    let lowest = (end + 1).saturating_sub(window_cap(viewport) - 2 * OVERSCAN);
    let mut reach = end;
    let mut covered = 0.0;
    loop {
        let key = state.index.key(reach);
        covered += if state.measured.contains_key(key) {
            state.index.height(reach)
        } else {
            unmeasured
        };
        if covered >= viewport || reach <= lowest {
            break;
        }
        reach -= 1;
    }
    reach.saturating_sub(OVERSCAN)
}

/// The anchor that holds the view when an edit removes the anchored row
/// `key`, `within` pixels into it: the first later row in `index` that
/// `live` keeps, at the same place on screen, or `None` when the edit kept
/// no later row.
fn surviving_anchor<K: Eq + Hash + Clone>(
    index: &HeightIndex<K>,
    key: &K,
    within: f32,
    live: &HashSet<&K>,
) -> Option<(K, f32)> {
    let at = index.position(key)?;
    let top = index.offset_of(at);
    (at + 1..index.len())
        .find(|&next| live.contains(index.key(next)))
        .map(|next| {
            (
                index.key(next).clone(),
                within - (index.offset_of(next) - top),
            )
        })
}

/// Returns the row the list anchors on at `offset`: the row that holds the
/// pixel at `offset`, or, when `offset` is that row's top, the first of the
/// zero-height rows right before it, which share that top.
///
/// Rows that measure nothing at the top of the viewport therefore stay in
/// the window below the anchor, and one that grows again pushes the rows
/// after it down in view. Stacked above the anchor it would grow above the
/// viewport, where it never paints, so its new height would never land.
/// The walk back takes no more rows than the window cap leaves after the
/// visible ones.
///
/// # Panics
///
/// Panics when the index is empty.
fn anchor_row<K: Eq + Hash + Clone>(
    index: &HeightIndex<K>,
    offset: f32,
    viewport: Option<f32>,
) -> usize {
    let at = index.index_at(offset);
    if index.offset_of(at) != offset {
        return at;
    }
    let viewport = viewport.unwrap_or(0.0);
    let last = index.index_at(offset + viewport);
    let spare = window_cap(viewport).saturating_sub(2 * OVERSCAN + (last - at) + 1);
    let mut first = at;
    while first > 0 && at - first < spare && index.height(first - 1) == 0.0 {
        first -= 1;
    }
    first
}

/// Returns the first and the last position of the rows the window mounts:
/// from the anchored row `first` to the last row the viewport shows, plus
/// the overscan on both sides, and at most the window cap.
///
/// # Panics
///
/// Panics when the index is empty.
fn window_range<K: Eq + Hash + Clone>(
    index: &HeightIndex<K>,
    viewport: f32,
    offset: f32,
    first: usize,
) -> (usize, usize) {
    let last = index.index_at(offset + viewport);
    let start = first.saturating_sub(OVERSCAN);
    let end = (last + OVERSCAN)
        .min(index.len() - 1)
        .min(start.saturating_add(window_cap(viewport) - 1));
    (start, end)
}

/// A keyed virtual list whose rows the user reorders by dragging one onto
/// another, or by pressing Alt with an arrow key while a row holds the
/// focus.
///
/// It wraps [`virtual_list_keyed`] and keeps that list's every behaviour:
/// rows mount near the viewport, keep their measured heights across edits,
/// and survive a move unmounted-by-nothing, because the move writes the new
/// order to `items` once and the rows are keyed, so the moved row changes
/// place while every other row keeps its widget and its state.
///
/// The list is a `scroll-view` with the parts of [`scroll`](crate::scroll()).
/// While a row drags, a `drop-indicator` marks where it would land, between
/// the row the pointer is over and its neighbour. The line overlays the row
/// without changing its height. Releasing the press moves the dragged item
/// there. Releasing anywhere else or pressing Escape cancels the move.
///
/// With the focus on a row, Alt+Up and Alt+Down move it one place, and
/// Alt+Home and Alt+End move it to the start and the end. The view
/// follows so the moved row stays mounted and keeps the focus.
/// Every move announces where the row went, as "Moved to position 3 of
/// 12", through an announcer this list attaches to itself.
///
/// Each row is a drag source whose payload is the row's key tagged with an
/// identity of this list, and a drop target that accepts only payloads of
/// its own list, so the rows of two reorderable lists never move items
/// into each other, even when both hold the same keys.
///
/// The items live in a `RwSignal<Vec<T>>`, so a move can write the new
/// order back: every edit hands the list a fresh `Vec`, the way a plain
/// `RwSignal<Vec<T>>` read does anyway.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
/// In debug builds, indexing rows with duplicate keys also panics.
///
/// # Examples
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::reorderable_list;
///
/// let playlist: RwSignal<Vec<u32>> = RwSignal::new(vec![1, 2, 3]);
/// let list = reorderable_list(
///     playlist,
///     |track| *track,
///     48.0,
///     |track| label(format!("Track {track}")),
/// )
/// .height(px(480.0));
/// ```
#[track_caller]
pub fn reorderable_list<T: Clone + 'static, K: Eq + Hash + Clone + 'static, E: IntoElement>(
    items: RwSignal<Vec<T>>,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T) -> E + 'static,
) -> Element<ScrollView> {
    let key = Rc::new(smudge_core::hot::wrap1_ref(key));
    let row = Rc::new(smudge_core::hot::wrap1_ref(row));
    // Two lists whose key spaces overlap must still refuse each other's
    // drags, so every payload of this list carries an identity only this
    // list's rows build.
    let identity = Rc::new(());
    // Where a drag of this list would land: the key of the row the pointer
    // hovers and whether it would land after that row. `None` while no drag
    // hovers the list, which hides both line halves of every row.
    let slot: RwSignal<Option<(K, bool)>> = crate::signal(None);
    // The hover the row under the pointer reported last. A plain press
    // writes it too, before its drag grows a payload, so the row keeps it
    // out of the reactive `slot` until a target's `accepts` hears the
    // payload, which only a drag that left its source reaches.
    let hover: Rc<RefCell<Option<(K, bool)>>> = Rc::new(RefCell::new(None));
    // The row a keyboard move just sent out of the viewport, which the
    // list asks the view to bring back so the row stays mounted and keeps
    // the focus.
    let reveal: RwSignal<Option<K>> = crate::signal(None);
    // An edit to the items can remove the row a drag flies from, whose
    // drag end then runs nowhere and would leave the last line lit. The
    // watch clears whatever a drag left behind whenever the items change.
    let watch_items = items.clone();
    let watch_slot = slot.clone();
    let watch_hover = Rc::clone(&hover);
    RenderEffect::new(move || {
        watch_items.with(|_| ());
        if watch_slot.read(|current| current.is_some()) {
            watch_slot.set(None);
        }
        *watch_hover.borrow_mut() = None;
    });
    let announcer = Announcer::new();

    let list = {
        let view_items = items.clone();
        let view_key = Rc::clone(&key);
        let row_items = items.clone();
        let row_key = Rc::clone(&key);
        let row_row = Rc::clone(&row);
        let row_slot = slot.clone();
        let row_hover = Rc::clone(&hover);
        let row_reveal = reveal.clone();
        let row_announcer = announcer.clone();
        let row_identity = Rc::clone(&identity);
        keyed(
            move || Rc::from(view_items.get().as_slice()),
            move |item| view_key(item),
            estimate,
            move |item| {
                let items = row_items.clone();
                let slot = row_slot.clone();
                let hover = Rc::clone(&row_hover);
                let reveal = row_reveal.clone();
                let announcer = row_announcer.clone();
                let key = Rc::clone(&row_key);
                let row = Rc::clone(&row_row);
                let identity = Rc::clone(&row_identity);
                let my_key = key(item);
                let height = Rc::new(Cell::new(f32::INFINITY));
                let report_height = Rc::clone(&height);
                Element::new(MeasureRow {
                    report: Box::new(move |measured| {
                        if let Some(measured) = measured {
                            report_height.set(measured.max(0.0));
                        }
                        None
                    }),
                })
                .column()
                .shrink(0.0)
                .role(Role::Group)
                .child(row(item))
                .child(drop_line(&slot, &my_key, false))
                .child(drop_line(&slot, &my_key, true))
                .drag_source({
                    let identity = Rc::clone(&identity);
                    let my_key = my_key.clone();
                    move || (Rc::clone(&identity), my_key.clone())
                })
                .drop_target(
                    {
                        let items = items.clone();
                        let key = Rc::clone(&key);
                        let slot = slot.clone();
                        let hover = Rc::clone(&hover);
                        let identity = Rc::clone(&identity);
                        move |payload: &(Rc<()>, K)| {
                            // A drag from another list never lands here,
                            // whatever its keys say.
                            if !Rc::ptr_eq(&payload.0, &identity) {
                                return false;
                            }
                            let member =
                                items.read(|list| list.iter().any(|item| key(item) == payload.1));
                            if !member {
                                return false;
                            }
                            // The landing needs a hovered row that still
                            // exists, and hovering the dragged row itself
                            // marks a landing on itself, which moves
                            // nothing and would light a line for a move
                            // that never happens.
                            let landed = hover.borrow().clone();
                            let live = landed.as_ref().is_some_and(|(edge, _)| {
                                *edge != payload.1
                                    && items.read(|list| list.iter().any(|item| key(item) == *edge))
                            });
                            if live && slot.read(|current| *current != landed) {
                                slot.set(landed);
                            }
                            live
                        }
                    },
                    {
                        let items = items.clone();
                        let key = Rc::clone(&key);
                        let announcer = announcer.clone();
                        let my_key = my_key.clone();
                        let height = Rc::clone(&height);
                        move |payload: (Rc<()>, K), at| {
                            // The edge comes from the release position the
                            // core hands over, not from the last hover,
                            // which can trail a fast pointer.
                            let after = at.y * 2.0 > height.get();
                            let target = items.read(|list| {
                                let from = list.iter().position(|item| key(item) == payload.1)?;
                                let mut to = list.iter().position(|item| key(item) == my_key)?;
                                if after {
                                    to += 1;
                                }
                                // Removing the dragged item first shifts every
                                // position after it one place up.
                                if to > from {
                                    to -= 1;
                                }
                                Some((from, to))
                            });
                            let Some((from, to)) = target else {
                                return;
                            };
                            if from == to {
                                return;
                            }
                            items.update(|list| {
                                let item = list.remove(from);
                                list.insert(to, item);
                            });
                            let count = items.read(|list| list.len());
                            announcer.announce(moved(to + 1, count), Politeness::Polite);
                        }
                    },
                )
                .on_drag_over({
                    let hover = Rc::clone(&hover);
                    let my_key = my_key.clone();
                    move |at| {
                        let after = at.y * 2.0 > height.get();
                        *hover.borrow_mut() = Some((my_key.clone(), after));
                    }
                })
                .on_drag_end({
                    let slot = slot.clone();
                    let hover = Rc::clone(&hover);
                    move |_delivered| {
                        slot.set(None);
                        *hover.borrow_mut() = None;
                    }
                })
                .on_key({
                    let items = items.clone();
                    let key = Rc::clone(&key);
                    let my_key = my_key.clone();
                    let reveal = reveal.clone();
                    let announcer = announcer.clone();
                    move |event: &KeyEvent| {
                        if !event.pressed || !event.modifiers.alt {
                            return Handled::No;
                        }
                        let here = items.read(|list| {
                            list.iter()
                                .position(|item| key(item) == my_key)
                                .map(|from| (from, list.len()))
                        });
                        let Some((from, count)) = here else {
                            return Handled::No;
                        };
                        let last = count - 1;
                        let move_to = match event.key {
                            Key::ArrowUp if from > 0 => Some(from - 1),
                            Key::ArrowDown if from < last => Some(from + 1),
                            Key::Home if from > 0 => Some(0),
                            Key::End if from < last => Some(last),
                            // The row sits at the edge the key asks to cross.
                            // The list takes the key, so the scroll view does
                            // not also read it as a scroll.
                            Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End => None,
                            _ => return Handled::No,
                        };
                        let Some(to) = move_to else {
                            return Handled::Yes;
                        };
                        items.update(|list| {
                            let item = list.remove(from);
                            list.insert(to, item);
                        });
                        // The moved row can land far outside the viewport,
                        // where the view would unmount it and drop the
                        // focus. The view aims itself at the row again.
                        reveal.set(Some(my_key.clone()));
                        announcer.announce(moved(to + 1, count), Politeness::Polite);
                        Handled::Yes
                    }
                })
            },
            true,
            None,
            Some(reveal.clone()),
        )
    };
    list.on_drag_over({
        let slot = slot.clone();
        let hover = Rc::clone(&hover);
        move |_at| {
            // The rows' own handlers sit deeper in the hit chain, so this
            // runs only while no row is under the pointer, where no
            // landing is.
            *hover.borrow_mut() = None;
            if slot.read(|current| current.is_some()) {
                slot.set(None);
            }
        }
    })
    .announcer(&announcer)
}

/// Builds the line one row draws at its top or bottom edge while a drag of
/// the list would land there.
///
/// The line hangs out of flow over the row's edge, so showing it never moves
/// the rows, and it hides again as soon as the drag would land elsewhere.
fn drop_line<K: Eq + Clone + 'static>(
    slot: &RwSignal<Option<(K, bool)>>,
    key: &K,
    after: bool,
) -> Element<Panel> {
    let slot = slot.clone();
    let key = key.clone();
    panel()
        .style_name("drop-indicator")
        .absolute()
        .inset(Edges {
            top: if after { Length::Auto } else { Length::px(0.0) },
            bottom: if after { Length::px(0.0) } else { Length::Auto },
            left: Length::px(0.0),
            right: Length::px(0.0),
        })
        .hidden(move || {
            !slot
                .get()
                .is_some_and(|(hovered, landed_after)| landed_after == after && hovered == key)
        })
}

/// A row wrapper that reports its laid-out height when it paints, the way the
/// scroll view reports its viewport.
struct MeasureRow {
    /// Reports a measurement, or reads the indexed height when called without one.
    report: Box<dyn Fn(Option<f32>) -> Option<f32>>,
}

impl Widget for MeasureRow {
    fn indexed_row_height(&self) -> Option<f32> {
        (self.report)(None)
    }

    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        (self.report)(Some(cx.rect.height()));
    }
}

/// Says that a row was moved to `place` among `count`.
fn moved(place: usize, count: usize) -> String {
    let (place, count) = (place.to_string(), count.to_string());
    WidgetText::MOVED.with(&[("place", &place), ("count", &count)])
}

#[cfg(test)]
#[path = "virtual_list_keyed_tests.rs"]
mod tests;
