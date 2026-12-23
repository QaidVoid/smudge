//! The virtual list: a scroll view that keeps only the visible rows mounted.
//!
//! The list never gives the layout engine more than a window of rows, so a
//! list of any length costs the tree and the layout the same as its visible
//! part. The rows hang, absolutely positioned, from a spacer panel as tall as
//! the whole list, which is what keeps the scrollbar and the wheel geometry
//! honest while the mounted window moves.
//!
//! This list is the fixed-height one: every row is `row_height` tall and the
//! list measures nothing. When the rows differ in height or the item list
//! edits in the middle, use [`virtual_list_keyed`](crate::virtual_list_keyed),
//! which measures rows and anchors the view across edits.

use std::collections::BTreeMap;
use std::rc::Rc;

use smudge_core::element::{Element, IntoElement, Value, for_each};
use smudge_core::reactive::{Memo, RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Length, px};
use smudge_core::widget::panel;

use crate::scroll::{
    Row, Rows, ScrollAxis, ScrollExt, ScrollView, scroll_with_visible_height, with_rows,
};

/// The rows mounted above and below the viewport, so a small scroll shows
/// content in the frame before the mount follows it.
const OVERSCAN: usize = 4;

/// Creates a list of `count` rows of one height inside a scroll view, with
/// only the rows near the viewport mounted.
///
/// The returned element is the scroll view; give it a height, either directly
/// or through a parent that sizes it. It scrolls with the wheel like any
/// scroll view, and it shows a thumb for the whole list, because its content
/// is a spacer panel as tall as `count` rows, whatever the mounted window is.
///
/// The rows are built by `row`, which receives the row's index. A row is
/// built once, the first time its index enters the window, and it stays
/// mounted, with its reactive state, until the window moves past it. Content
/// that changes while a row stays mounted must come from the signals that row
/// reads: a new value for an index that never left the window reaches no
/// mounted row. The row should keep to `row_height`; a taller one overlaps
/// the row below it, and a shorter one leaves the spacer's background showing.
///
/// `count` runs inside a binding, so only the signals it reads remount the
/// window. A shrinking count clamps the offset, and the window follows on the
/// frame after the new height has been measured.
///
/// The scroll view holds a list for the accessibility tree, which reports
/// `count` as its size, and each mounted row is a list item with its index
/// as its place, so a screen reader can announce "item 40 of 3,000". Only
/// the mounted rows have nodes.
///
/// The list owns its scroll offset, so do not call
/// [`ScrollExt::offset`](crate::ScrollExt::offset) on the returned view,
/// because the window would follow the signal the list started with while the
/// view scrolls by the one the call installs.
///
/// The list scrolls up and down only, whatever
/// [`ScrollExt::axis`](crate::ScrollExt::axis) it is given.
///
/// `row_height` must be positive and finite. Anything else mounts no rows,
/// and a list built that way shows an empty view.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::virtual_list;
///
/// let count = RwSignal::new(100_000);
/// let list = virtual_list(
///     move || count.get(),
///     24.0,
///     |index| label(format!("Row {index}")),
/// )
/// .height(px(480.0));
/// ```
#[track_caller]
pub fn virtual_list<E: IntoElement>(
    count: impl Fn() -> usize + 'static,
    row_height: f32,
    row: impl Fn(usize) -> E + 'static,
) -> Element<ScrollView> {
    build_list(count, Value::Static(row_height.into()), None, row)
}

/// Creates a fixed-height [`virtual_list`] that also scrolls horizontally.
///
/// `content_width` is the width of the whole list, including rows that are
/// not currently mounted. Supply a fixed or reactive length in logical pixels.
/// A common width keeps the horizontal extent stable as the vertical window
/// moves. Give the returned view a bounded width and height.
///
/// Do not replace the axis or the vertical offset using [`ScrollExt`].
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// # Examples
///
/// ```
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::virtual_list_with_width;
///
/// let list = virtual_list_with_width(|| 100_000, 24.0, px(640.0), |index| {
///     label(format!("Row {index}"))
/// })
/// .width(px(320.0))
/// .height(px(480.0));
/// ```
#[track_caller]
pub fn virtual_list_with_width<E: IntoElement>(
    count: impl Fn() -> usize + 'static,
    row_height: f32,
    content_width: impl Into<Value<Length>>,
    row: impl Fn(usize) -> E + 'static,
) -> Element<ScrollView> {
    build_list(
        count,
        Value::Static(row_height.into()),
        Some(content_width.into()),
        row,
    )
}

/// The common stride and any known exceptions in a [`virtual_lines`] view.
///
/// Unwrapped lines normally all share a stride. To account for individual
/// lines with different fonts, pass their zero-based indices and actual
/// heights to [`Self::new`]. A plain `f32` is also accepted for uniform lines.
#[derive(Clone, PartialEq)]
pub struct LineHeights {
    stride: f32,
    exceptions: Rc<[(usize, f32)]>,
}

impl From<f32> for LineHeights {
    fn from(stride: f32) -> Self {
        Self::new(stride, BTreeMap::new())
    }
}

impl LineHeights {
    /// Heights are logical pixels. A nonpositive or nonfinite stride shows
    /// no lines; an invalid exception falls back to the stride.
    #[must_use]
    pub fn new(stride: f32, exceptions: BTreeMap<usize, f32>) -> Self {
        Self {
            stride: valid_height(stride),
            exceptions: exceptions
                .into_iter()
                .filter(|&(_, h)| h != stride && valid_height(h) > 0.0)
                .collect(),
        }
    }

    fn top(&self, index: usize) -> f32 {
        let mut top = index as f32 * self.stride;
        for &(row, height) in self.exceptions.iter() {
            if row >= index {
                break;
            }
            top += height - self.stride;
        }
        top
    }

    fn position(&self, offset: f32) -> f32 {
        let mut adjusted = offset;
        for &(row, height) in self.exceptions.iter() {
            let start = row as f32 * self.stride;
            if adjusted < start {
                break;
            }
            if adjusted < start + height {
                return row as f32 + (adjusted - start) / height;
            }
            adjusted -= height - self.stride;
        }
        adjusted / self.stride
    }

    fn offset(&self, position: f32) -> f32 {
        if self.exceptions.is_empty() {
            return position * self.stride;
        }
        let row = position.floor() as usize;
        let top = self.top(row);
        top + position.fract() * (self.top(row.saturating_add(1)) - top)
    }
}

/// Shows text lines whose height follows the font.
///
/// The `line_height` callback and, when `content_width` is `None`, the
/// `count` callback may read signals and memos but must not write signals,
/// flush, or clean up owners, even indirectly.
///
/// `line_height` reads the current height of one line in logical pixels.
/// With a content width, pass a stride or [`LineHeights`] and the view
/// scrolls on both axes, as in [`virtual_list_with_width`]. Without one,
/// rows can wrap. The view measures them as in
/// [`virtual_list_keyed`](crate::virtual_list_keyed), using one line as
/// the initial height of rows that have not mounted and ignoring any
/// exceptions. A change of stride or measured line height keeps the first
/// visible line and its fractional offset anchored where the bounds allow.
/// When subpixel heights would mount more lines than the window permits,
/// unwrapped views sample the range between its first and last lines
/// without changing their positions or the total scroll extent.
/// Nonpositive and nonfinite heights show no rows.
///
/// Build the list under a reactive owner. It owns its scroll axes and
/// vertical offset. Each `row` gets its zero-based index and stays mounted
/// until it leaves the window, so make changing row content reactive.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::{lh, px};
/// use smudge_text::label;
/// use smudge_widgets::virtual_lines;
///
/// let build = || {
///     let size = RwSignal::new(16.0);
///     let read = size.clone();
///     virtual_lines(|| 500, move || read.get() * 1.5, None, |i| {
///         label(format!("Line {i}")).min_height(lh(1.0))
///     })
///     .font_size(move || size.get())
///     .line_height(1.5)
///     .height(px(240.0))
/// };
/// ```
#[track_caller]
pub fn virtual_lines<E: IntoElement, H: Into<LineHeights> + 'static>(
    count: impl Fn() -> usize + 'static,
    line_height: impl Fn() -> H + 'static,
    content_width: Option<Value<Length>>,
    row: impl Fn(usize) -> E + 'static,
) -> Element<ScrollView> {
    let height = Memo::new(move || line_height().into());
    if content_width.is_some() {
        build_list(count, Value::from(move || height.get()), content_width, row)
    } else {
        let count = Memo::new(count);
        let lines = Memo::new(move || (0..count.get()).collect::<Rc<[usize]>>());
        crate::virtual_list_keyed::keyed(
            move || lines.get(),
            |&i| i,
            Value::from(move || height.with(|h| h.stride)),
            move |&i| row(i),
            true,
            None,
            None,
        )
    }
}

/// Finds the place of a list whose rows all have known heights.
struct Lines(Value<LineHeights>);

impl Lines {
    fn heights(&self) -> LineHeights {
        match &self.0 {
            Value::Static(heights) => heights.clone(),
            Value::Dynamic(read) => read(),
        }
    }
}

impl Rows for Lines {
    fn row(&self, offset: f32) -> Option<Row> {
        let heights = self.heights();
        if heights.stride <= 0.0 {
            return None;
        }
        let index = heights.position(offset).floor() as usize;
        let top = heights.top(index);
        Some(Row {
            index: index as u64,
            key: None,
            above: offset - top,
            height: heights.top(index + 1) - top,
        })
    }

    fn show(&self, row: Option<Row>) -> Option<f32> {
        let row = row?;
        let heights = self.heights();
        let index = usize::try_from(row.index).ok()?;
        let top = heights.top(index);
        Some(top + row.above_at(heights.top(index.saturating_add(1)) - top))
    }
}

/// Invalid strides show an empty list instead of overflowing its window.
pub(crate) fn valid_height(height: f32) -> f32 {
    if height.is_finite() && height > 0.0 {
        height
    } else {
        0.0
    }
}

/// Many subpixel lines can fall within a single viewport. Retain the
/// leading overscan, the anchor and the far edge, distributing remaining
/// samples across the visible range at their true positions.
fn sampled_window(first: usize, end: usize, viewport: f32) -> Vec<usize> {
    let start = first.saturating_sub(OVERSCAN);
    let cap = crate::virtual_list_keyed::window_cap(viewport);
    if end.saturating_sub(start) <= cap {
        return (start..end).collect();
    }
    let steps = cap - (first - start) - 1;
    let span = end - first - 1;
    (start..first)
        .chain((0..=steps).map(|i| first + ((i as u128 * span as u128) / steps as u128) as usize))
        .collect()
}

#[track_caller]
fn build_list<E: IntoElement>(
    count: impl Fn() -> usize + 'static,
    row_height: Value<LineHeights>,
    content_width: Option<Value<Length>>,
    row: impl Fn(usize) -> E + 'static,
) -> Element<ScrollView> {
    let count = Rc::new(smudge_core::hot::wrap(count));
    let row = Rc::new(smudge_core::hot::wrap1(row));
    let visible: RwSignal<Option<f32>> = crate::signal(None);
    let offset = crate::signal(0.0);
    let (extent, content_height, row_height) = match &row_height {
        Value::Static(height) => {
            let count = Rc::clone(&count);
            let height = height.stride;
            (
                None,
                Value::from(move || px(count() as f32 * height)),
                row_height,
            )
        }
        Value::Dynamic(read) => {
            let read = Rc::clone(read);
            let applied = RwSignal::new(LineHeights::from(0.0));
            let previous = applied.clone();
            let count = Rc::clone(&count);
            let offset = offset.clone();
            let total = crate::signal(0.0);
            let extent = total.clone();
            RenderEffect::new(move || {
                let height = read();
                let old = previous.read(Clone::clone);
                let end = height.top(count()).round();
                if total.read(|value| *value != end) {
                    total.set(end);
                }
                if old != height {
                    if old.stride > 0.0 {
                        offset.update(|value| *value = height.offset(old.position(*value)));
                    }
                    previous.set(height);
                }
            });
            (
                Some(extent.clone()),
                Value::from(move || px(extent.get())),
                Value::from(move || applied.get()),
            )
        }
    };

    let place_height = row_height.clone();
    let range_height = row_height.clone();
    let range_count = Rc::clone(&count);
    let range_offset = offset.clone();
    let range_visible = visible.clone();
    let rows = for_each(
        move || {
            let count = range_count();
            let Some(viewport) = range_visible.get() else {
                return Vec::new();
            };
            let row_height = match &range_height {
                Value::Static(height) => height,
                Value::Dynamic(read) => &read(),
            };
            if row_height.stride == 0.0 {
                return Vec::new();
            }
            let offset = range_offset.get();
            let first = row_height.position(offset).floor() as usize;
            let last = row_height.position(offset + viewport).ceil() as usize;
            let end = last.saturating_add(OVERSCAN).min(count);
            if matches!(&range_height, Value::Dynamic(_)) {
                let at_end = offset >= row_height.top(count).round() - viewport;
                return sampled_window(first, if at_end { count } else { end }, viewport);
            }
            let start = first.saturating_sub(OVERSCAN);
            (start..end).collect()
        },
        |&index| index,
        move |index| {
            let inset = move |top| Edges {
                top: px(top),
                right: px(0.0),
                bottom: Length::Auto,
                left: px(0.0),
            };
            let item = panel().column().absolute();
            let item = match &row_height {
                Value::Static(height) => item.inset(inset(height.top(index))),
                Value::Dynamic(read) => {
                    let read = Rc::clone(read);
                    item.inset(move || inset(read().top(index)))
                }
            };
            item.role(Role::ListItem)
                .accessible_position(index)
                .child(row(index))
        },
    );

    let content = panel()
        .column()
        .height(content_height)
        .role(Role::List)
        .accessible_set_size(move || count())
        .child(rows);

    let vertical_only = content_width.is_none();
    let content = match content_width {
        Some(width) => content.width(width),
        None => content,
    };
    let view =
        scroll_with_visible_height(content, visible, extent, crate::signal(None), vertical_only)
            .offset(offset);
    let view = with_rows(view, Rc::new(Lines(place_height)));
    if vertical_only {
        view
    } else {
        view.axis(ScrollAxis::Both)
    }
}
