//! The scroll view: a clipped viewport whose content moves with the wheel.
//!
//! The view is a [`ScrollView`] panel that clips its content, handles wheel
//! events while it is hovered, and clamps its offset to what the content
//! needs. The offset is the view's scroll offset, which the core applies after
//! layout, so scrolling moves the content without a layout pass. The thumb
//! moves the same way, through the scroll offset of a track it hangs from.
//! A finger drags the content itself, and the content coasts on when a moving
//! finger is lifted.
//! Through [`ScrollExt::follow_end`] the view can also pin itself to the end
//! of its content while a signal reads `true`, and release itself when a
//! wheel step, a thumb drag or a page leaves the end. When the keyboard focus
//! moves to a node inside the view by any means but a pointer press, the view
//! scrolls to show that node, as [`Element::on_reveal`] describes.
//!
//! Layout measures the range of the view's visible flowing children. The
//! view publishes that range when it paints, so ordinary writes during
//! growth still clamp to the last painted end. A reveal uses the range of
//! the layout that placed its target. The core also pins a following view
//! before paint.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, IntoElement, Value};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Drag, Handled, by_finger, finger_drag};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*, write_back};
use smudge_core::semantics::{Role, ScrollRoom, Semantics};
use smudge_core::style::{
    Align, Direction, EdgeValues, Edges, Justify, Length, Overflow, WritingDirection, pct, px,
};
use smudge_core::timer::{TimerHandle, after, every, now};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};

use crate::containers::measured;
use crate::virtual_list_keyed::view_effect;

mod restored;

use restored::Held;
pub(crate) use restored::{Row, Rows};

/// The width in logical pixels of the strip an overlay scrollbar takes
/// along the edge of a scroll view, over its content, while no stylesheet
/// sets `--scrollbar-width`. Content that must take presses at that edge,
/// such as a link at the end of a row, keeps this far clear of it. A rule
/// with `padding-right: var(--scrollbar-width)` also follows a theme that
/// changes the width.
pub const SCROLLBAR_WIDTH: f32 = 8.0;

/// The share of its track that a thumb can always be dragged along, however
/// long a stylesheet makes it.
const LEAST_TRAVEL: f32 = 0.125;

/// How long the scrollbars stay after a finger came or scrolled the view.
const SCROLLBAR_REST: Duration = Duration::from_millis(800);

/// How often a drag held past the view's edge scrolls it.
const AUTO_SCROLL_PERIOD: Duration = Duration::from_millis(16);

/// How far one auto-scroll step goes for each logical pixel the pointer is
/// past the edge.
const AUTO_SCROLL_RATE: f32 = 0.2;

/// How far past the edge the pointer still speeds the auto-scroll up, in
/// logical pixels.
const AUTO_SCROLL_REACH: f32 = 100.0;

/// How near to an edge a finger that extends a selection scrolls the view, in
/// logical pixels. Such a finger cannot leave the window as the
/// mouse can.
const FINGER_EDGE: f32 = 16.0;

/// How far such a finger moves towards an edge before that, in logical pixels.
const FINGER_SLOP: f32 = 8.0;

/// How far from the end of the content a wheel step down may land, in
/// logical pixels, and still engage following.
const FOLLOW_SLACK: f32 = 4.0;

/// Which way a scroll view scrolls.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxis {
    /// Up and down. The content is as wide as the view and as tall as it
    /// needs.
    #[default]
    Vertical,
    /// Sideways. The content is as tall as the view and as wide as it
    /// needs, and at least as wide as the view.
    Horizontal,
    /// Both ways. The content is as wide and as tall as it needs, and at
    /// least as wide as the view.
    Both,
}

impl ScrollAxis {
    /// Returns whether the view scrolls up and down.
    fn vertical(self) -> bool {
        matches!(self, ScrollAxis::Vertical | ScrollAxis::Both)
    }

    /// Returns whether the view scrolls sideways.
    fn horizontal(self) -> bool {
        matches!(self, ScrollAxis::Horizontal | ScrollAxis::Both)
    }
}

/// The sizes a scroll view measures when it paints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Viewport {
    /// The height of the view's content box, the part of the content that
    /// fits on screen at once.
    visible: f32,
    /// The height inside the view's border, which the thumb travels along.
    track: f32,
    /// The height of the view's whole rectangle, whose edges a drag
    /// auto-scrolls past.
    outer: f32,
    /// The width of the view's content box.
    visible_width: f32,
    /// The width inside the view's border.
    track_width: f32,
    /// The width of the view's whole rectangle.
    outer_width: f32,
}

/// Scroll limits from layout. A list that supplies its own extent combines
/// it with the measured viewport height and leaves the vertical end at zero.
/// Publishing that end as well caused 188 redundant notifications to the
/// paint and offset bindings and 376 allocations per view over 196 pushes.
#[derive(Clone, Copy, Default, PartialEq)]
struct ScrollRange {
    end: Point,
    visible_height: Option<f32>,
}

impl ScrollRange {
    fn limit(self, along: Along, extent: Option<f32>) -> Option<f32> {
        let height = self.visible_height?;
        Some(match along {
            Along::X => self.end.x,
            Along::Y => self.vertical_end(height, extent),
        })
    }

    fn vertical_end(self, height: f32, extent: Option<f32>) -> f32 {
        extent.map_or(self.end.y, |total| (total - height).max(0.0))
    }
}

/// What layout gave one scrollbar.
#[derive(Clone, Copy, Default, PartialEq)]
struct Bar {
    /// How much of the view the scrollbar covers across its axis.
    thickness: f32,
    /// How far the thumb's way starts from the edge of the scrollbar.
    start: f32,
    /// The length the thumb travels along.
    track: f32,
    /// The length of the thumb.
    thumb: f32,
}

#[derive(Clone, Copy)]
enum ScrollContentOwner {
    View,
    DockStrip,
    List { vertical_only: bool },
}

/// A caller's offset and the write accepted for the current frame.
struct BoundOffset {
    signal: RefCell<RwSignal<f32>>,
    bound: Cell<f32>,
    revision: Cell<Option<u32>>,
    /// A reveal can reach beyond the painted range until the next publication.
    revealed: Cell<bool>,
    /// What came back after the system had ended the app.
    held: Cell<Option<Held>>,
}

impl BoundOffset {
    fn new(signal: RwSignal<f32>) -> Self {
        Self {
            signal: RefCell::new(signal),
            bound: Cell::default(),
            revision: Cell::default(),
            revealed: Cell::default(),
            held: Cell::default(),
        }
    }

    fn reveal(&self, offset: f32) {
        let signal = self.signal.borrow();
        if signal.get() != offset {
            signal.set(offset);
        }
        self.bound.set(offset);
        self.revision.set(signal.write_revision());
        self.revealed.set(true);
    }

    fn confirm_clamp(&self, end: f32) {
        self.revealed.set(false);
        if self.bound.get() > end
            && let Some(consumed) = self.revision.get()
        {
            let signal = self.signal.borrow();
            if signal.write_revision() == Some(consumed) {
                signal.set(end);
                self.bound.set(end);
                self.revision.set(signal.write_revision());
                self.go_on_holding();
            }
        }
    }
}

/// The reactive state one scroll view shares between its widgets, its wheel
/// handler and its bindings.
struct ScrollChrome {
    /// Which way the view scrolls, which [`ScrollExt::axis`] sets while the
    /// view is built.
    axis: Cell<ScrollAxis>,
    direction: RwSignal<WritingDirection>,
    owner: ScrollContentOwner,
    /// The signal whose value is the vertical scroll offset. It starts as one
    /// the view created itself, and [`ScrollExt::offset`] swaps in one of the
    /// user's while the view is built.
    offset: BoundOffset,
    /// The signal whose value is the horizontal scroll offset, which
    /// [`ScrollExt::horizontal_offset`] swaps the same way.
    horizontal: BoundOffset,
    /// The signal that reports and sets whether the view follows the end of
    /// its content, when [`ScrollExt::follow_end`] set one. It sits in a
    /// signal of its own, so a list that lays its content out differently
    /// while the view follows learns of a follow signal installed after it
    /// was built.
    following: RwSignal<Option<RwSignal<bool>>>,
    /// The logical scroll limits published to the controls.
    range: RwSignal<ScrollRange>,
    /// The limits from the current layout. A change invalidates the view's
    /// paint even if the view kept its size and only a sibling moved.
    layout_range: RwSignal<ScrollRange>,
    /// A virtual list can publish a new extent before its rows paint.
    content_extent: Option<RwSignal<f32>>,
    viewport: RwSignal<Option<Viewport>>,
    /// The scrollbars, the vertical one first.
    bars: RwSignal<[Bar; 2]>,
    /// The logical offset the core applied last, which only [`Self::place`]
    /// writes.
    position: Cell<Point>,
    /// The vertical offset a layout pin chose, before a smaller range clamps
    /// it. It stands in for the offset signal until a write to that signal or
    /// a reveal moves the view. Paint lowers it to the clamped position.
    pinned: Cell<Option<f32>>,
    /// What a restore key keeps of the view.
    kept: restored::Kept,
    /// The list that the view shows, if its place is a row.
    rows: RefCell<Option<Rc<dyn Rows>>>,
    /// The visible height of the view, once a frame has laid it out, reported to
    /// a virtual list that computes its rows from it.
    visible_height: RwSignal<Option<f32>>,
    /// Whether the height waits for the end of the frame to be reported.
    measures: Cell<bool>,
    /// Whether the scrollbars are away, because a finger points and scrolled
    /// nothing for a while.
    idle: RwSignal<bool>,
    /// When a finger came or scrolled last, while the scrollbars wait to go.
    scrolled_at: Cell<Option<web_time::Instant>>,
    /// Whether a finger points, once the view knows.
    finger: Cell<Option<bool>>,
    /// Whether the held press began on a scrollbar. The drag stays with that
    /// scrollbar, also while it is hidden and hears no moves.
    bar_held: Cell<bool>,
}

impl ScrollChrome {
    /// Lets the scrollbars wait before they go when a finger takes over from
    /// a mouse, and brings them back when a mouse does. A view that opens
    /// under a finger starts without them.
    fn follow_pointer(self: &Rc<Self>) {
        let finger = by_finger();
        match self.finger.replace(Some(finger)) {
            Some(before) if before == finger => {}
            Some(_) if finger => self.show_for_finger(),
            _ => self.idle.set(finger),
        }
    }

    /// Shows the scrollbars until a finger has rested for a while. A mouse
    /// keeps them anyway.
    fn show_for_finger(self: &Rc<Self>) {
        if by_finger() && self.scrolled_at.replace(Some(now())).is_none() {
            self.idle.set(false);
            self.hide_after(SCROLLBAR_REST);
        }
    }

    /// Hides the scrollbars after `rest`, or later when the view scrolled
    /// meanwhile, unless another pointer has come. The wait ends with the
    /// view.
    fn hide_after(self: &Rc<Self>, rest: Duration) {
        let chrome = Rc::clone(self);
        after(rest, move || {
            let rested = chrome
                .scrolled_at
                .get()
                .map_or(SCROLLBAR_REST, |last| now().saturating_duration_since(last));
            match SCROLLBAR_REST.checked_sub(rested) {
                Some(left) if !left.is_zero() => chrome.hide_after(left),
                _ => {
                    chrome.scrolled_at.set(None);
                    chrome.idle.set(by_finger());
                }
            }
        });
    }

    /// Runs `scroll`, and shows the scrollbars for a finger if it moved the
    /// view.
    fn scroll_by_finger(self: &Rc<Self>, scroll: impl FnOnce()) {
        let place = || [Along::X, Along::Y].map(|along| current_along(self, along));
        let before = place();
        scroll();
        if place() != before {
            self.show_for_finger();
        }
    }

    /// Reports the height of a list that this frame lays out and does not paint,
    /// because it is scrolled out of sight. Its rows are mounted then, so the
    /// keyboard and a screen reader reach them. A list that paints reports its
    /// height there, and a height in between two layouts of a frame counts
    /// nowhere.
    fn measure_out_of_sight(self: &Rc<Self>) {
        let laid_out = |chrome: &Self| {
            let height = chrome.layout_range.read(|range| range.visible_height);
            let height = height.map(finite);
            height.filter(|_| chrome.visible_height.read(|known| *known != height))
        };
        if laid_out(self).is_some() && !self.measures.replace(true) {
            let chrome = Rc::clone(self);
            after(Duration::ZERO, move || {
                chrome.measures.set(false);
                if let Some(height) = laid_out(&chrome) {
                    chrome.visible_height.set(Some(height));
                }
            });
        }
    }

    /// Records the offset the core applies and the pin it came from. The
    /// thumb and the offset binding read a direct pin's position, which no
    /// signal carries, so a change to it wakes them through the range.
    fn place(&self, position: Point, pinned: Option<f32>) {
        let before = self.direct_pin();
        self.position.set(position);
        self.pinned.set(pinned);
        if self.direct_pin() != before {
            self.range.update(|_| {});
        }
    }

    /// Returns the vertical position a pin without [`ScrollExt::follow_end`]
    /// holds, which the offset signal does not follow.
    fn direct_pin(&self) -> Option<f32> {
        self.pinned
            .get()
            .filter(|_| self.following.read(Option::is_none))
            .map(|_| self.position.get().y)
    }

    /// Changes what layout gave the scrollbar along `along`.
    fn lay_out_bar(&self, along: Along, change: impl FnOnce(&mut Bar)) {
        let mut bars = self.bars.get();
        change(&mut bars[along as usize]);
        if self.bars.read(|current| *current != bars) {
            self.bars.set(bars);
        }
    }

    fn rtl(&self) -> bool {
        self.direction.get() == WritingDirection::RightToLeft
    }

    fn horizontal_physical(&self, offset: f32) -> f32 {
        if self.rtl() { -offset } else { offset }
    }

    /// Returns the current vertical offset signal, whichever one
    /// [`ScrollExt::offset`] installed.
    fn signal(&self) -> RwSignal<f32> {
        self.offset.signal.borrow().clone()
    }

    /// Returns the current horizontal offset signal, whichever one
    /// [`ScrollExt::horizontal_offset`] installed.
    fn horizontal_signal(&self) -> RwSignal<f32> {
        self.horizontal.signal.borrow().clone()
    }

    fn max_offset_x(&self) -> Option<f32> {
        if !self.axis.get().horizontal() {
            return Some(0.0);
        }
        self.range.get().limit(Along::X, None)
    }

    fn max_offset(&self) -> Option<f32> {
        if !self.axis.get().vertical() {
            return Some(0.0);
        }
        let range = self.range.get();
        let height = range.visible_height?;
        Some(range.vertical_end(height, self.extent()))
    }

    fn extent(&self) -> Option<f32> {
        self.content_extent
            .as_ref()
            .map(|extent| finite(extent.get()))
    }

    fn publish_range(&self) -> Option<Point> {
        let range = self.layout_range.get();
        let height = range.visible_height?;
        let end = Point {
            x: range.end.x,
            y: range.vertical_end(height, self.extent()),
        };
        if self.range.read(|old| *old != range) {
            self.range.set(range);
        }
        Some(end)
    }

    /// Binds the caller's offset to its position in the current layout.
    fn bind_offset(&self, along: Along, following: bool) -> f32 {
        let state = match along {
            Along::X => &self.horizontal,
            Along::Y => &self.offset,
        };
        let signal = state.signal.borrow();
        let desired = signal.get();
        let revision = signal.write_revision();
        let written = state.revision.replace(revision) != revision;
        if following || written {
            state.revealed.set(false);
        }
        if along == Along::Y && !following && (written || self.following.read(Option::is_some)) {
            self.pinned.set(None);
        }
        if following {
            state.held.set(None);
        }
        let held = state.held();
        let requested = finite(held.unwrap_or(desired)).max(0.0);
        if along == Along::Y && !self.axis.get().vertical() {
            if desired != 0.0 {
                write_back(|| signal.set(0.0));
            }
            state.bound.set(0.0);
            return 0.0;
        }
        let painted = self.range.get();
        let layout = self.layout_range.read(|range| *range);
        if painted.visible_height.is_none() && layout.visible_height.is_none() {
            state.bound.set(requested);
            return requested;
        }
        let extent = match along {
            Along::Y => self.extent(),
            Along::X => None,
        };
        let bound = if let Some(end) = painted.limit(along, extent) {
            let offset = if following {
                end
            } else if state.revealed.get() {
                requested
            } else {
                requested.min(end)
            };
            if held.is_some_and(|held| held <= end) {
                state.held.set(None);
            }
            if offset != desired {
                write_back(|| signal.set(offset));
                state.revision.set(signal.write_revision());
                state.go_on_holding();
            }
            offset
        } else {
            requested
        };
        state.bound.set(bound);
        if along == Along::Y && self.pinned.get().is_some() {
            return self.position.get().y;
        }
        layout
            .limit(along, extent)
            .map_or(bound, |end| bound.min(end))
    }

    /// Returns the follow signal, when [`ScrollExt::follow_end`] set one.
    /// Reading it tracks the slot the signal sits in.
    fn following(&self) -> Option<RwSignal<bool>> {
        self.following.get()
    }
}

/// A panel that clips its content and scrolls it with the wheel.
///
/// It paints like a [`Panel`], so it takes a background and a border through
/// the style builders. Its paint also reports the view's sizes to its
/// bindings, which is how the offsets learn their ranges and the thumbs
/// their tracks.
pub struct ScrollView {
    /// The state shared with the wheel handler and the bindings.
    chrome: Rc<ScrollChrome>,
}

impl Widget for ScrollView {
    fn laid_out(&mut self, rect: Rect, content: Rect) {
        let chrome = &self.chrome;
        let range = chrome.layout_range.get();
        let visible_height = (!rect.is_empty()).then(|| content.height());
        if visible_height != range.visible_height {
            chrome.layout_range.set(ScrollRange {
                visible_height,
                ..range
            });
        }
        if matches!(chrome.owner, ScrollContentOwner::List { .. }) {
            chrome.measure_out_of_sight();
        }
        if matches!(self.chrome.owner, ScrollContentOwner::DockStrip) {
            self.chrome.publish_range();
        }
    }

    fn scroll_range_child_limit(&self) -> Option<usize> {
        Some(match self.chrome.owner {
            ScrollContentOwner::View => usize::MAX,
            ScrollContentOwner::List { .. } | ScrollContentOwner::DockStrip => 1,
        })
    }

    fn mounts_rows_in_view(&self, entered: Option<bool>) -> bool {
        let rows = self.chrome.rows.borrow();
        if let (Some(rows), Some(at_end)) = (&*rows, entered) {
            rows.enter(at_end);
        }
        rows.is_some()
    }

    fn scroll_axes(&self) -> (bool, bool) {
        let axis = self.chrome.axis.get();
        (axis.horizontal(), axis.vertical())
    }

    fn follow_pinned(&self, offset: f32) {
        let x = self.chrome.position.get().x;
        self.chrome.place(Point { x, y: offset }, Some(offset));
    }

    fn scroll_end_laid_out(&self, end: Point) -> Option<Point> {
        let chrome = &self.chrome;
        let position = chrome.position.get();
        let pinned = chrome.pinned.get();
        let y = pinned.unwrap_or(chrome.offset.bound.get());
        let applied = Point {
            x: chrome.horizontal.bound.get().min(end.x.abs()),
            y: y.min(end.y),
        };
        chrome.place(applied, pinned);
        let previous = chrome.layout_range.get();
        let measured = Point {
            x: end.x.abs(),
            y: if chrome.content_extent.is_none() {
                end.y
            } else {
                0.0
            },
        };
        if previous.end != measured {
            chrome.layout_range.set(ScrollRange {
                end: measured,
                ..previous
            });
        }
        (applied != position).then(|| Point {
            x: chrome.horizontal_physical(applied.x),
            y: applied.y,
        })
    }

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.chrome.direction.read(|current| *current != direction) {
            self.chrome.direction.set(direction);
        }
    }

    /// Reports the view as a scrollable region with the room it has left.
    fn semantics(&self) -> Option<Semantics> {
        let room = scroll_room(&self.chrome);
        Some(Semantics {
            scroll: Some(ScrollRoom {
                up: -room.y0,
                down: room.y1,
                left: -room.x0,
                right: room.x1,
            }),
            ..Semantics::new(Role::ScrollView)
        })
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let border = cx.border_widths();
        let visible = finite(cx.content.height());
        report(
            &self.chrome.viewport,
            Viewport {
                visible,
                track: finite(cx.rect.height() - border.top - border.bottom).max(0.0),
                outer: finite(cx.rect.height()),
                visible_width: finite(cx.content.width()),
                track_width: finite(cx.rect.width() - border.left - border.right).max(0.0),
                outer_width: finite(cx.rect.width()),
            },
        );
        if let Some(end) = self.chrome.publish_range() {
            self.chrome.horizontal.confirm_clamp(end.x);
            self.chrome.offset.confirm_clamp(end.y);
            let shown = self.chrome.position.get().y;
            self.chrome
                .pinned
                .set(self.chrome.pinned.get().and(Some(shown)));
        }
        report(&self.chrome.visible_height, visible);
        Panel.paint(cx, out);
    }
}

/// Groups the supplied content in a non-shrinking column.
struct ScrollContent;

impl Widget for ScrollContent {
    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

/// Returns `value`, or zero when it is not a number.
fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Writes a measured value into a geometry signal, when it changed.
///
/// An equal write would still wake every binding that reads the signal, so
/// the comparison is what keeps an idle scroll view from asking for frames.
fn report<T: PartialEq + 'static>(signal: &RwSignal<Option<T>>, value: T) {
    let value = Some(value);
    if signal.read(|current| current != &value) {
        signal.set(value);
    }
}

/// Clamps a desired offset to the range `0..=max`.
///
/// A desired offset that is not a number counts as zero, so a NaN written to
/// the offset signal lands at the top instead of moving every rectangle out of
/// the arithmetic.
fn clamp_offset(desired: f32, max: f32) -> f32 {
    finite(desired).clamp(0.0, max)
}

/// Creates a view that clips `content` and scrolls it with the wheel.
///
/// The view is a panel one viewport tall, so give it a height, either
/// directly or through a parent that sizes it. The content is laid out at its
/// full height, however tall that is. A wheel scroll moves the content up
/// while the pointer is over the view, clamped so the content's bottom edge
/// never rises above the bottom of the view's content box, and a thin thumb
/// at the reading end edge shows the position while the content overflows.
/// It sits on the left in right-to-left views. If the view cannot scroll
/// along the dominant axis of a wheel event, the event passes to the views
/// around it. This lets a page keep scrolling past an inner view that has
/// reached its end or scrolls along a different axis.
/// A finger scrolls the content by dragging it, along every axis the view
/// scrolls. The content keeps moving when the finger is lifted in motion,
/// slows to a stop and halts at the ends, and a finger that lands on it stops
/// it without pressing anything.
/// Dragging the thumb scrolls the view by the content's share of each pixel
/// it moves, held to the content's ends, and a press on the track beside the
/// thumb scrolls one page, the distance the view shows along that axis,
/// toward the press.
/// [`ScrollExt::axis`] makes the view scroll sideways or both ways instead,
/// with a second scrollbar along the bottom edge that drags and pages the
/// same way, and in a view that scrolls both ways each scrollbar stops short
/// of the corner where they would meet.
/// While the content overflows, a scrollbar takes the presses along its
/// edge over the content there, and a press on
/// it leaves the keyboard focus where it is.
///
/// When the keyboard focus moves to a node inside the view that is out of
/// view, the view scrolls to show it, for every move that
/// [`Element::on_reveal`] lists: the least it takes to bring the node to its
/// nearest edge. If the node is too tall or too wide, the view aligns its
/// top or horizontal reading start instead. Nested views each scroll. A
/// pointer press that focuses a node scrolls nothing.
///
/// The `scroll-view` has a `scrollbar.vertical` and a
/// `scrollbar.horizontal`, each with a `scrollbar-thumb` that matches
/// `:hover` and `:active`. The token `--scrollbar-width` sets how much of
/// the content a scrollbar covers, eight logical pixels by default. So does
/// the `width` of a vertical and the `height` of a horizontal scrollbar.
/// Neither covers more than half the view. The thumb fills the scrollbar
/// inside its `padding`, two pixels on each side by default. The
/// `min-height` of a vertical and the `min-width` of a horizontal thumb keep
/// a long content's thumb from getting too short to hold, 24 pixels by
/// default. The drag and the press on the track follow all of them. A
/// scrollbar without a width is gone, while the wheel, a finger and the
/// keyboard still scroll.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// The scrollbars stay while a mouse, a touchpad or a pen points. While a
/// finger does, they show for a while after it scrolled the view, and it
/// goes through them to the content.
///
/// # Examples
///
/// The offset can be controlled from outside through a signal, with
/// [`ScrollExt::offset`]:
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_widgets::{ScrollExt, column, scroll};
///
/// let offset = RwSignal::new(0.0);
/// let view = scroll(
///     column().child(panel().height(px(400.0)).background(Color::WHITE)),
/// )
/// .offset(offset.clone())
/// .height(px(120.0));
///
/// // Jump towards the bottom: the view clamps to what the content needs.
/// offset.set(f32::MAX);
/// ```
///
/// The scroll range includes the positions and sizes of every visible child
/// in the flow, including children appended with [`Element::child`].
/// Absolute and hidden children do not extend it.
///
/// Once the view has painted, it writes the clamped offset
/// back to the signal, so the signal always reads the position on screen.
/// Before that, it applies any offset that is not negative as it is, which
/// lets a view mount at a remembered position.
#[track_caller]
pub fn scroll(content: impl IntoElement) -> Element<ScrollView> {
    build_scroll(
        content,
        crate::signal(None),
        None,
        crate::signal(None),
        ScrollContentOwner::View,
    )
}

/// A dock strip scroll view whose horizontal limits are current before paint.
#[track_caller]
pub(crate) fn scroll_with_layout_width(content: impl IntoElement) -> Element<ScrollView> {
    build_scroll(
        content,
        crate::signal(None),
        None,
        crate::signal(None),
        ScrollContentOwner::DockStrip,
    )
}

/// Creates a view like [`scroll`] that reports the visible height of its
/// content box to `visible_height` once a frame has laid it out, and again
/// whenever that height changes.
///
/// A view that is scrolled out of sight reports it too, so the rows of a list
/// there are mounted and the keyboard and a screen reader reach them.
///
/// The height is a measurement only the view has, because it follows the
/// style and the layout around it, so the virtual list reads it from this
/// signal instead of asking for a fixed viewport.
///
/// A list that sizes its content itself passes that size as
/// `content_extent`, and the view clamps its offset with it instead of the
/// content height it painted last frame. Otherwise an offset the list moves
/// in the frame that grows the content would be clamped to the old end.
///
/// The view writes the signal [`ScrollExt::follow_end`] installs to
/// `following`, so a list that reads the slot learns whether the view
/// follows its end. Each list measures only its content wrapper. When
/// `vertical_only` is set, the view keeps scrolling up and down even if
/// [`ScrollExt::axis`] is called.
#[track_caller]
pub(crate) fn scroll_with_visible_height(
    content: impl IntoElement,
    visible_height: RwSignal<Option<f32>>,
    content_extent: Option<RwSignal<f32>>,
    following: RwSignal<Option<RwSignal<bool>>>,
    vertical_only: bool,
) -> Element<ScrollView> {
    build_scroll(
        content,
        visible_height,
        content_extent,
        following,
        ScrollContentOwner::List { vertical_only },
    )
}

#[track_caller]
fn build_scroll(
    content: impl IntoElement,
    visible_height: RwSignal<Option<f32>>,
    content_extent: Option<RwSignal<f32>>,
    following: RwSignal<Option<RwSignal<bool>>>,
    owner: ScrollContentOwner,
) -> Element<ScrollView> {
    let range = crate::signal(ScrollRange::default());
    let layout_range = crate::signal(ScrollRange::default());
    let viewport = crate::signal(None);
    if range.read(|value| *value != ScrollRange::default()) {
        range.set(ScrollRange::default());
    }
    if layout_range.read(|range| *range != ScrollRange::default()) {
        layout_range.set(ScrollRange::default());
    }
    if viewport.read(Option::is_some) {
        viewport.set(None);
    }
    if visible_height.read(Option::is_some) {
        visible_height.set(None);
    }
    // A remount after a hot patch can hand the slot the old build's follow
    // signal, which the new build may no longer give the view.
    if following.read(Option::is_some) {
        following.set(None);
    }
    let chrome = Rc::new(ScrollChrome {
        axis: Cell::new(ScrollAxis::Vertical),
        direction: crate::signal(WritingDirection::LeftToRight),
        owner,
        layout_range: layout_range.clone(),
        position: Cell::default(),
        pinned: Cell::default(),
        kept: restored::Kept::default(),
        rows: RefCell::default(),
        offset: BoundOffset::new(crate::signal(0.0)),
        horizontal: BoundOffset::new(crate::signal(0.0)),
        following,
        range,
        content_extent,
        viewport,
        bars: crate::signal([Bar::default(); 2]),
        visible_height,
        measures: Cell::default(),
        idle: crate::signal(false),
        scrolled_at: Cell::default(),
        finger: Cell::default(),
        bar_held: Cell::default(),
    });

    let idle_chrome = Rc::clone(&chrome);
    let watch_pointer = view_effect(move || idle_chrome.follow_pointer());
    let wheel_chrome = Rc::clone(&chrome);
    let offset_chrome = Rc::clone(&chrome);
    let track_chrome = Rc::clone(&chrome);
    let reveal_chrome = Rc::clone(&chrome);
    let drag_chrome = Rc::clone(&chrome);
    let (room_chrome, pan_chrome) = (Rc::clone(&chrome), Rc::clone(&chrome));
    let sizing_chrome = Rc::clone(&chrome);
    let (direction_chrome, align_chrome) = (Rc::clone(&chrome), Rc::clone(&chrome));
    let auto = Rc::new(AutoScroll::default());

    Element::new(ScrollView {
        chrome: Rc::clone(&chrome),
    })
    .bind(RangeKey, move || layout_range.get(), publish_layout_range)
    .style_name("scroll-view")
    .default_stylesheet(crate::default_stylesheet())
    // A view that scrolls sideways lays its content out in a row, at the
    // content's own width. One that scrolls both ways keeps the content's
    // own height too, rather than stretching it to the view's and spilling
    // the rest past it.
    .direction(move || {
        if direction_chrome.axis.get().horizontal() {
            Direction::Row
        } else {
            Direction::Column
        }
    })
    .align_items(move || {
        if align_chrome.axis.get() == ScrollAxis::Both {
            Align::Start
        } else {
            Align::Stretch
        }
    })
    .overflow(Overflow::Scroll)
    // The view takes a wheel event it can move by along the axis the event
    // mostly goes, the whole of it, and leaves one it cannot to the views
    // around it: a delta along an axis it does not scroll, or toward an end
    // it already reached.
    .on_wheel(move |delta| {
        let axis = wheel_chrome.axis.get();
        let (down, across) = (finite(delta.y), finite(delta.x));
        // A view takes only an event it can move by along the way the event
        // mostly goes, so the small sideways part of a touchpad's vertical
        // swipe never stalls a page over a strip or a canvas. Once it takes
        // one, it moves along every axis it can.
        let mostly_down = down.abs() >= across.abs();
        let moves_down = axis.vertical() && down != 0.0 && can_scroll(&wheel_chrome, down);
        let moves_across =
            axis.horizontal() && across != 0.0 && can_scroll_x(&wheel_chrome, across);
        // A step that mostly goes down at the end engages following, as a
        // step that lands there does, though the page around takes it.
        if axis.vertical()
            && down > 0.0
            && mostly_down
            && !moves_down
            && let Some(following) = wheel_chrome.following()
            && following.read(|on| !*on)
            && current_offset(&wheel_chrome)
                .zip(wheel_chrome.max_offset())
                .is_some_and(|(current, max)| current >= max - FOLLOW_SLACK)
        {
            following.set(true);
        }
        let takes = if down.abs() > across.abs() {
            moves_down
        } else if across.abs() > down.abs() {
            moves_across
        } else {
            moves_down || moves_across
        };
        if !takes {
            return Handled::No;
        }
        if moves_down {
            if mostly_down {
                scroll_by(&wheel_chrome, down, FOLLOW_SLACK);
            } else {
                scroll_aside(&wheel_chrome, down);
            }
        }
        if moves_across {
            scroll_x_by(&wheel_chrome, across);
        }
        Handled::Yes
    })
    .on_pan(
        move || scroll_room(&room_chrome),
        move |step| {
            pan_chrome.scroll_by_finger(|| {
                if step.y != 0.0 {
                    scroll_by(&pan_chrome, step.y, 0.0);
                }
                if step.x != 0.0 {
                    scroll_x_by(&pan_chrome, pan_chrome.horizontal_physical(step.x));
                }
            });
        },
    )
    .scroll_offset(move || {
        watch_pointer();
        let following = offset_chrome.following().is_some_and(|signal| signal.get());
        let x = if offset_chrome.axis.get().horizontal() {
            offset_chrome.bind_offset(Along::X, false)
        } else {
            0.0
        };
        let applied = offset_chrome.bind_offset(Along::Y, following);
        offset_chrome.place(Point { x, y: applied }, offset_chrome.pinned.get());
        Point {
            x: offset_chrome.horizontal_physical(x),
            y: applied,
        }
    })
    // A drag that began inside the view and is held past an edge it scrolls
    // toward scrolls it, faster the farther out the pointer is, until the
    // pointer comes back or the press ends. The content that scrolls under
    // the pointer hears the drag again, so a selection follows it. The view
    // takes the move only while it can still scroll that way, so a view
    // around it takes over once it reaches its end.
    .on_drag(move |step| match step {
        Drag::Moved(_) if drag_chrome.bar_held.get() => {
            auto.stop();
            Handled::Yes
        }
        Drag::Moved(at) => {
            let Some((height, width)) = drag_chrome
                .viewport
                .read(|viewport| viewport.map(|v| (v.outer, v.outer_width)))
            else {
                return Handled::No;
            };
            let finger = finger_drag();
            let (view, went) = finger.map_or_else(
                || (Rect::new(0.0, 0.0, width, height), Point::default()),
                |drag| (drag.shown, drag.went),
            );
            let beyond = |at: f32, went: f32, start: f32, end: f32| {
                let (zone, slop) = match finger {
                    Some(_) => (FINGER_EDGE.min((end - start) * 0.25), FINGER_SLOP),
                    None => (0.0, f32::NEG_INFINITY),
                };
                let before = (at - start - zone).max(went + slop);
                let after = (at - end + zone).min(went - slop);
                if before < 0.0 { before } else { after.max(0.0) }
            };
            let axis = drag_chrome.axis.get();
            let reach = Point {
                x: beyond(at.x, went.x, view.x0, view.x1),
                y: beyond(at.y, went.y, view.y0, view.y1),
            };
            let past = auto.unclaimed(Point {
                x: if axis.horizontal()
                    && reach.x != 0.0
                    && can_scroll_x(&drag_chrome, drag_chrome.horizontal_physical(reach.x))
                {
                    reach.x
                } else {
                    0.0
                },
                y: if axis.vertical() && reach.y != 0.0 && can_scroll(&drag_chrome, reach.y) {
                    reach.y
                } else {
                    0.0
                },
            });
            // Past an edge the view cannot scroll toward, because it does not
            // scroll that way or already reached that end, the views around
            // it hear the move as well, so a page scrolls down while a
            // sideways strip the drag began in scrolls across. The view
            // claims the axes it scrolls meanwhile, and they leave those to
            // it.
            let elsewhere = (reach.x != 0.0 && past.x == 0.0) || (reach.y != 0.0 && past.y == 0.0);
            if past == Point::default() {
                auto.stop();
                return Handled::No;
            }
            auto.claim(if elsewhere { past } else { Point::default() });
            let handled = if elsewhere { Handled::No } else { Handled::Yes };
            auto.past.set(Point {
                x: past.x.clamp(-AUTO_SCROLL_REACH, AUTO_SCROLL_REACH),
                y: past.y.clamp(-AUTO_SCROLL_REACH, AUTO_SCROLL_REACH),
            });
            if auto.timer.borrow().is_none() {
                auto.last.set(Some(smudge_core::timer::now()));
                let chrome = Rc::clone(&drag_chrome);
                // The timer holds the state weakly: the state holds the
                // timer, and a view unmounted mid-drag drops both.
                let state = Rc::downgrade(&auto);
                let timer = every(AUTO_SCROLL_PERIOD, move || {
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    let now = smudge_core::timer::now();
                    let elapsed = state
                        .last
                        .replace(Some(now))
                        .map_or(AUTO_SCROLL_PERIOD, |last| now.duration_since(last))
                        .min(AUTO_SCROLL_PERIOD * 6);
                    let ticks = elapsed.as_secs_f32() / AUTO_SCROLL_PERIOD.as_secs_f32();
                    let past = state.past.get();
                    chrome.scroll_by_finger(|| {
                        if past.y != 0.0 {
                            auto_scroll(&chrome, past.y * AUTO_SCROLL_RATE * ticks);
                        }
                        if past.x != 0.0 {
                            let across = chrome.horizontal_physical(past.x);
                            scroll_x_by(&chrome, across * AUTO_SCROLL_RATE * ticks);
                        }
                    });
                });
                *auto.timer.borrow_mut() = Some(timer);
            }
            handled
        }
        _ => {
            if step == Drag::Ended {
                drag_chrome.bar_held.set(false);
            }
            auto.stop();
            Handled::No
        }
    })
    .on_reveal(move |revealed| {
        let logical = Point {
            x: reveal_chrome.horizontal_physical(revealed.x),
            y: revealed.y,
        };
        let previous = reveal_chrome.position.get();
        let pinned = reveal_chrome.pinned.get();
        reveal_chrome.place(logical, pinned.filter(|_| logical.y == previous.y));
        let axis = reveal_chrome.axis.get();
        if axis.vertical()
            && logical.y < previous.y
            && let Some(follow) = reveal_chrome.following()
            && follow.get()
        {
            follow.set(false);
        }
        if axis.horizontal() && logical.x != previous.x {
            reveal_chrome.horizontal.reveal(logical.x);
        }
        if axis.vertical() && logical.y != previous.y {
            reveal_chrome.offset.reveal(logical.y);
        }
    })
    .child(
        // A view that scrolls sideways lays its content out in a row, at
        // the content's own width, and at least the view's, so narrow
        // content still fills it.
        Element::new(ScrollContent)
            .column()
            .shrink(0.0)
            .min_width(move || {
                if sizing_chrome.axis.get().horizontal() {
                    pct(100.0)
                } else {
                    Length::Auto
                }
            })
            .child(content),
    )
    .child(thumb(Rc::clone(&track_chrome), Along::Y))
    .child(thumb(track_chrome, Along::X))
}

/// The auto-scroll of one scroll view while a drag is held past its edge.
#[derive(Default)]
struct AutoScroll {
    /// How far past the edges the pointer is on each axis, negative above
    /// the top and left of the left edge, each capped at the reach.
    past: Cell<Point>,
    /// When the last step scrolled, so a step covers the time since then
    /// whatever the frame rate.
    last: Cell<Option<web_time::Instant>>,
    /// The timer that scrolls, while the pointer is past an edge.
    timer: RefCell<Option<TimerHandle>>,
}

impl AutoScroll {
    /// Stops scrolling, and gives up the axes it scrolled.
    fn stop(&self) {
        self.timer.borrow_mut().take();
        self.past.set(Point::default());
        self.last.set(None);
        self.claim(Point::default());
    }

    /// Records the axes this view auto-scrolls, those `past` is not zero on,
    /// for the views around it to leave alone.
    fn claim(&self, past: Point) {
        let key = std::ptr::from_ref(self) as usize;
        CLAIMED.with(|claimed| {
            let mut claimed = claimed.borrow_mut();
            claimed.retain(|(owner, _, _)| *owner != key);
            if past.x != 0.0 || past.y != 0.0 {
                claimed.push((key, past.x != 0.0, past.y != 0.0));
            }
        });
    }

    /// Returns `past` without the axes another view auto-scrolls.
    fn unclaimed(&self, past: Point) -> Point {
        let key = std::ptr::from_ref(self) as usize;
        CLAIMED.with(|claimed| {
            claimed
                .borrow()
                .iter()
                .filter(|(owner, _, _)| *owner != key)
                .fold(past, |past, (_, x, y)| Point {
                    x: if *x { 0.0 } else { past.x },
                    y: if *y { 0.0 } else { past.y },
                })
        })
    }
}

impl Drop for AutoScroll {
    fn drop(&mut self) {
        self.claim(Point::default());
    }
}

thread_local! {
    /// The axes each view that hands a drag on to the views around it
    /// auto-scrolls meanwhile, by the address of its state, so those views
    /// move only the axes it leaves, and two nested views never scroll the
    /// same axis at once. A view claims only while it hands the drag on, so
    /// a drag no view hands on leaves nothing here.
    static CLAIMED: RefCell<Vec<(usize, bool, bool)>> = const { RefCell::new(Vec::new()) };
}

/// Scrolls the view by `step` from where it is, held to its range, as a
/// wheel step, a page or a thumb drag does, and engages following when a
/// step down lands within `slack` of the end. Does nothing until the range is known.
fn scroll_by(chrome: &ScrollChrome, step: f32, slack: f32) {
    let (Some(max), Some(current)) = (chrome.max_offset(), current_offset(chrome)) else {
        return;
    };
    let follow_signal = chrome.following();
    let following = follow_signal
        .as_ref()
        .is_some_and(|signal| signal.read(|active| *active));
    let next = clamp_offset(current + step, max);
    if next != current {
        chrome.signal().set(next);
    }
    // Any step that moves the view up releases the pin, so small steps add
    // up instead of each one snapping back. The slack applies only to a step
    // down, which engages the pin when it lands near the end.
    if let Some(signal) = &follow_signal {
        if following && next < current {
            signal.set(false);
        } else if !following && step > 0.0 && next >= max - slack {
            signal.set(true);
        }
    }
}

/// Scrolls the view up or down by `step`, the small vertical part of an
/// event that mostly goes sideways, without changing whether it follows its
/// end: a view that follows stays there, and one that does not is not
/// pinned by landing near the end.
fn scroll_aside(chrome: &ScrollChrome, step: f32) {
    let (Some(max), Some(current)) = (chrome.max_offset(), current_offset(chrome)) else {
        return;
    };
    if chrome
        .following()
        .is_some_and(|signal| signal.read(|on| *on))
    {
        return;
    }
    let next = clamp_offset(current + step, max);
    if next != current {
        chrome.signal().set(next);
    }
}

/// Scrolls the view sideways by `step` from where it is, held to its range.
/// Does nothing until the range is known.
fn scroll_x_by(chrome: &ScrollChrome, step: f32) {
    let Some(max) = chrome.max_offset_x() else {
        return;
    };
    let signal = chrome.horizontal_signal();
    let current = clamp_offset(signal.read(|offset| *offset), max);
    let next = clamp_offset(current + step, max);
    if next != current {
        signal.set(next);
    }
}

/// Returns where a control starts from, or `None` before the range is known:
/// the end while the view follows it, and the position on screen while a
/// direct pin holds it. Otherwise it is the offset signal, whose latest write
/// may still wait for a flush, so steps that arrive before one add up.
fn current_offset(chrome: &ScrollChrome) -> Option<f32> {
    let max = chrome.max_offset()?;
    let signal = chrome.signal();
    let offset = signal.get();
    let following = chrome.following.read(|slot| {
        slot.as_ref()
            .is_some_and(|following| following.read(|on| *on))
    });
    let written = signal.write_revision() != chrome.offset.revision.get();
    let current = if following {
        max
    } else {
        chrome.direct_pin().filter(|_| !written).unwrap_or(offset)
    };
    Some(clamp_offset(current, max))
}

/// Returns whether the view of `chrome` can scroll toward `past`: up while
/// it is below its top, and down while it is above its end and not pinned
/// to it.
fn can_scroll(chrome: &ScrollChrome, past: f32) -> bool {
    let (Some(max), Some(current)) = (chrome.max_offset(), current_offset(chrome)) else {
        return false;
    };
    if past < 0.0 {
        current > 0.0
    } else {
        current < max
    }
}

/// Returns whether the view of `chrome` can scroll sideways toward `past`:
/// backwards while it is past its reading start, and forwards while it
/// has not reached its reading end.
fn can_scroll_x(chrome: &ScrollChrome, past: f32) -> bool {
    let (Some(max), Some(current)) = (chrome.max_offset_x(), current_along(chrome, Along::X))
    else {
        return false;
    };
    if past < 0.0 {
        current > 0.0
    } else {
        current < max
    }
}

/// Scrolls the view of `chrome` by `by` logical pixels, clamped to its
/// content, and lets go of the end when the scroll goes up from it. A drag
/// that reaches the end does not pin the view to it again, unlike a wheel
/// step, so a selection that stops there stays where the user left it.
fn auto_scroll(chrome: &ScrollChrome, by: f32) {
    let (Some(max), Some(current)) = (chrome.max_offset(), current_offset(chrome)) else {
        return;
    };
    let following = chrome.following();
    let pinned = following
        .as_ref()
        .is_some_and(|signal| signal.read(|on| *on));
    if pinned && by >= 0.0 {
        return;
    }
    let next = clamp_offset(current + by, max);
    if next != current {
        chrome.signal().set(next);
    }
    if pinned && let Some(following) = following {
        following.set(false);
    }
}

/// Controls the offset of a scroll view through a signal.
///
/// Import the trait to use it:
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::widget::panel;
/// use smudge_widgets::{ScrollExt, column, scroll};
///
/// let offset = RwSignal::new(0.0);
/// let view = scroll(column().child(panel())).offset(offset);
/// ```
pub trait ScrollExt: Sized {
    /// Scrolls with `signal`: the view reads the signal for its offset, so a
    /// write from anywhere moves the content, clamped to the content's size.
    ///
    /// The wheel, a thumb drag and a press on the track write the same
    /// signal, and so does a focus move that scrolls the view to show the
    /// focused node. The view writes the clamped offset back to it, so the
    /// view, the thumb and the signal stay in step. A focus move scrolls the
    /// content in the frame it happens and moves the thumb in the frame after
    /// it.
    fn offset(self, signal: RwSignal<f32>) -> Self;

    /// Keeps the view at the end of its content while `signal` reads `true`.
    ///
    /// While it follows, every frame that grows the content leaves the view
    /// pinned to the end in the same frame, so a line appended to a log is
    /// already in view. The core applies that pin after each layout pass,
    /// where the painted heights the offset signal round-trips through are
    /// one frame old. The view writes the painted end back to the offset
    /// signal, so a signal set with [`ScrollExt::offset`] tracks the position
    /// on screen and catches up one frame after a frame that grew the
    /// content.
    ///
    /// The signal is also where the view reports where the user is: any
    /// wheel step, thumb drag or page that moves the view up from the end
    /// writes `false`, and so does a focus move that scrolls the view up to
    /// show the focused node, while a wheel step down that lands within four
    /// logical pixels of the end, or a drag or a page that reaches it,
    /// writes `true`, as does a wheel step down while the view sits at the
    /// end, which the views around it then scroll by. Writing `true` from
    /// the application jumps to the end.
    /// A view that starts following with content shorter than itself stays
    /// at offset zero until the content grows past it.
    ///
    /// A reveal request from a keyed list, such as
    /// [`crate::virtual_list_keyed_revealing`] or a keyboard move in
    /// [`crate::reorderable_list`], and a seek through a
    /// [`crate::ListScroll`], also write `false` when the requested offset
    /// is before the end, keeping the requested position in view.
    ///
    /// Give the signal to one view. Two views that share it pin and release
    /// together, and a wheel step over either one decides for both.
    ///
    /// While it follows, the offset signal is the view's to write: a write
    /// from the application is overwritten, and the way to move the view is
    /// to write `false` first.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    /// use smudge_widgets::{ScrollExt, column, scroll};
    ///
    /// let following = RwSignal::new(true);
    /// let view = scroll(
    ///     column().child(panel().height(px(400.0)).background(Color::WHITE)),
    /// )
    /// .follow_end(following.clone())
    /// .height(px(120.0));
    ///
    /// // The view shows the end of the content from the first frame on,
    /// // and stays there while the content grows.
    /// following.set(false);
    /// ```
    fn follow_end(self, signal: RwSignal<bool>) -> Self;

    /// Sets which way the view scrolls: up and down, the default, sideways,
    /// or both.
    ///
    /// A view that scrolls sideways lays its content out at the content's
    /// own width, at least as wide as the view, and clips the rest, as a
    /// vertical view does with the height. A view that scrolls only one way
    /// keeps the other offset at zero. Following the end, with
    /// [`ScrollExt::follow_end`], stays on the vertical axis. A virtual list
    /// scrolls up and down only, whatever axis it is given.
    ///
    /// ```
    /// use smudge_core::style::px;
    /// use smudge_text::label;
    /// use smudge_widgets::{ScrollAxis, ScrollExt, scroll};
    ///
    /// let line = scroll(label("A line far wider than the view it sits in"))
    ///     .axis(ScrollAxis::Horizontal)
    ///     .width(px(120.0))
    ///     .height(px(24.0));
    /// ```
    fn axis(self, axis: ScrollAxis) -> Self;

    /// Scrolls sideways with `signal`, as [`ScrollExt::offset`] does up and
    /// down: the view reads the signal for its horizontal offset, clamped to
    /// the content's width, and writes the clamped offset back to it.
    /// Zero is the reading start, on the right in a right-to-left view.
    /// Positive sideways wheel or Shift-wheel input advances the offset
    /// towards the reading end. Changing direction preserves the offset.
    ///
    /// It has an effect on a view whose [`ScrollExt::axis`] scrolls
    /// sideways, and none on a virtual list, which scrolls up and down only.
    fn horizontal_offset(self, signal: RwSignal<f32>) -> Self;

    /// Keeps the place of the view under `key` when the system ends the app
    /// in the background, as Android does to apps that nobody sees. The view
    /// is there again when the person comes back, and so is the value of
    /// [`ScrollExt::follow_end`].
    ///
    /// A key names what the view shows, so use a different one for each page
    /// or list. Of two elements in a window with the same key, only the first
    /// is kept.
    ///
    /// Content can come later than the view. The view then holds its place and
    /// goes there once the content is long enough, unless the person or the
    /// app scrolls before that. A virtual list finds the row again that was at
    /// its top, by its key where the list has keys, also when its rows have
    /// other heights than before.
    ///
    /// Elsewhere than on Android this does nothing.
    ///
    /// ```
    /// use smudge_core::widget::panel;
    /// use smudge_widgets::{ScrollExt, column, scroll};
    ///
    /// let view = scroll(column().child(panel())).restore_key("notes");
    /// ```
    fn restore_key(self, key: impl Into<String>) -> Self;
}

/// Invalidates viewport paint when layout changes the scroll range.
struct RangeKey;

/// Dock strips use their width during layout. Other controls learn the range at paint.
fn publish_layout_range(view: &mut ScrollView, range: ScrollRange) -> Dirty {
    let chrome = &view.chrome;
    if range.visible_height.is_none() {
        return Dirty::Clean;
    }
    if matches!(chrome.owner, ScrollContentOwner::DockStrip) {
        chrome.publish_range();
        return Dirty::Clean;
    }
    Dirty::Paint
}

/// The key of a view's offset signal binding.
struct OffsetKey;

/// The key of a view's follow signal binding.
struct FollowKey;

/// The key of a view's axis binding.
struct AxisKey;

/// The key of a view's horizontal offset signal binding.
struct HorizontalKey;

/// The key under which a view is kept.
struct RestoreKey;

/// The key of the rows of a list.
struct RowsKey;

/// Lets `view` find its place by the `rows` that it shows.
pub(crate) fn with_rows(view: Element<ScrollView>, rows: Rc<dyn Rows>) -> Element<ScrollView> {
    view.bind(RowsKey, Value::Static(rows), |view, rows| {
        view.chrome.rows.replace(Some(rows));
        Dirty::Clean
    })
}

impl ScrollExt for Element<ScrollView> {
    fn offset(self, signal: RwSignal<f32>) -> Self {
        self.bind(OffsetKey, Value::Static(signal), use_offset_signal)
    }

    fn follow_end(self, signal: RwSignal<bool>) -> Self {
        // `follow` is the core builder, named apart from this trait method so
        // a call to `follow_end` on a view element reaches this one, which
        // pairs the node's pin with the chrome's wheel handling.
        self.follow(signal.clone())
            .bind(FollowKey, Value::Static(signal), use_follow_signal)
    }

    fn axis(self, axis: ScrollAxis) -> Self {
        self.bind(AxisKey, Value::Static(axis), |view, axis| {
            if !matches!(
                view.chrome.owner,
                ScrollContentOwner::List {
                    vertical_only: true
                }
            ) {
                view.chrome.axis.set(axis);
            }
            Dirty::Clean
        })
    }

    fn horizontal_offset(self, signal: RwSignal<f32>) -> Self {
        self.bind(HorizontalKey, Value::Static(signal), |view, signal| {
            view.chrome.horizontal.attach(signal);
            Dirty::Clean
        })
    }

    fn restore_key(self, key: impl Into<String>) -> Self {
        self.bind(RestoreKey, Value::Static(key.into()), |view, key| {
            restored::keep(&view.chrome, key);
            Dirty::Clean
        })
    }
}

/// Makes a scroll view read and write `signal` for its offset.
///
/// This runs while the view is built, before any of its bindings has read the
/// signal it replaces.
fn use_offset_signal(view: &mut ScrollView, signal: RwSignal<f32>) -> Dirty {
    view.chrome.offset.attach(signal);
    Dirty::Clean
}

/// Makes a scroll view turn `signal` with its wheel and pin its offset while
/// it reads `true`.
///
/// This runs while the view is built, before any wheel event can arrive.
fn use_follow_signal(view: &mut ScrollView, signal: RwSignal<bool>) -> Dirty {
    view.chrome.following.set(Some(signal));
    restored::give_following(&view.chrome);
    Dirty::Clean
}

/// Which offset a scrollbar shows, and so which edge it runs along.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Along {
    /// The vertical offset, along the horizontal reading end edge.
    Y,
    /// The horizontal offset, along the bottom edge.
    X,
}

impl Along {
    /// Returns the coordinate of `point` along this axis.
    fn of(self, point: Point) -> f32 {
        match self {
            Along::Y => point.y,
            Along::X => point.x,
        }
    }

    fn reversed(self, chrome: &ScrollChrome) -> bool {
        self == Self::X && chrome.rtl()
    }

    /// Returns the point `distance` along this axis, and at zero across it.
    fn point(self, distance: f32) -> Point {
        match self {
            Along::Y => Point {
                x: 0.0,
                y: distance,
            },
            Along::X => Point {
                x: distance,
                y: 0.0,
            },
        }
    }
}

/// Returns the furthest the view can scroll along `along`, or `None` until
/// the range is known.
fn max_offset_along(chrome: &ScrollChrome, along: Along) -> Option<f32> {
    match along {
        Along::Y => chrome.max_offset(),
        Along::X => chrome.max_offset_x(),
    }
}

/// Returns how much further the view scrolls each way from where it is, with
/// the room to the left and above as negative distances.
fn scroll_room(chrome: &ScrollChrome) -> Rect {
    let along = |along: Along| {
        let max = max_offset_along(chrome, along).unwrap_or_default();
        let at = current_along(chrome, along).unwrap_or_default();
        if along.reversed(chrome) {
            (at - max, at)
        } else {
            (-at, max - at)
        }
    };
    let ((left, right), (up, down)) = (along(Along::X), along(Along::Y));
    Rect::new(left, up, right, down)
}

/// Returns where the view is scrolled to along `along`, as
/// [`current_offset`] does up and down.
fn current_along(chrome: &ScrollChrome, along: Along) -> Option<f32> {
    match along {
        Along::Y => current_offset(chrome),
        Along::X => {
            let max = chrome.max_offset_x()?;
            Some(clamp_offset(chrome.horizontal_signal().get(), max))
        }
    }
}

/// Scrolls the view along `along` by `step`, as a thumb drag or a page
/// does.
fn scroll_along(chrome: &ScrollChrome, along: Along, step: f32) {
    match along {
        Along::Y => scroll_by(chrome, step, 0.0),
        Along::X => scroll_x_by(chrome, step),
    }
}

/// Builds one scrollbar with a track and a thumb. The vertical track runs
/// along the reading end edge, on the left in a right-to-left view. The
/// horizontal track runs along the bottom edge.
///
/// The track is absolutely positioned along its edge, inside the view's
/// border, as thick as the stylesheet says, and the thumb is its child in the
/// flow. The edge decides how long the track is, so a rule for both scrollbars
/// sets their thickness alone. The track's scroll offset moves the thumb to
/// its position, so the thumb follows a scroll without a layout pass. The
/// thumb's length is the visible share of the content, at least the minimum
/// of the stylesheet, and the scrollbar hides while the content fits that
/// way. In a view that scrolls both ways, each track stops short of the
/// corner while the other scrollbar shows.
///
/// While a finger points, the scrollbar shows only for a while after one
/// came or scrolled the view, and every finger goes through it to the
/// content.
///
/// Dragging the thumb scrolls the view by the content's share of each pixel
/// the thumb moves, and a press on the track beside the thumb scrolls one
/// page toward the press. Either way the view moves as a wheel step moves
/// it, so the end of the content engages following again.
fn thumb(chrome: Rc<ScrollChrome>, along: Along) -> Element<impl Widget> {
    // Where a drag of the thumb began, along the track, and where the
    // thumb's start was then, before rounding. Each move puts the start as
    // far from there as the pointer has come and maps it through the
    // geometry of the moment, so the pointer keeps its place on the thumb
    // even while the content grows under the drag.
    let grab = Rc::new(Cell::new(None));
    let hidden_chrome = Rc::clone(&chrome);
    let (idle, faded) = (chrome.idle.clone(), chrome.idle.clone());
    let length_chrome = Rc::clone(&chrome);
    let top_chrome = Rc::clone(&chrome);
    let press_chrome = Rc::clone(&chrome);
    let grab_chrome = Rc::clone(&chrome);
    let corner_chrome = Rc::clone(&chrome);
    let (track_chrome, bar_chrome) = (Rc::clone(&chrome), Rc::clone(&chrome));
    let drag_chrome = chrome;
    let press_grab = Rc::clone(&grab);
    let thumb_grab = Rc::clone(&grab);
    let track = measured(move |rect, content| {
        let (thickness, start, track) = match along {
            Along::Y => (rect.width(), content.y0 - rect.y0, content.height()),
            Along::X => (rect.height(), content.x0 - rect.x0, content.width()),
        };
        if !(rect.width() == 0.0 && rect.height() == 0.0) {
            track_chrome.lay_out_bar(along, |bar| {
                (bar.thickness, bar.start, bar.track) = (thickness, start, track);
            });
        }
    })
    .style_name("scrollbar")
    .margin(px(0.0));
    let track = track.absolute().inset(move || {
        let corner = corner(&corner_chrome, along);
        let (start, end) = match along {
            Along::Y => (Length::Auto, px(0.0)),
            Along::X => (px(0.0), px(corner)),
        };
        EdgeValues::Logical {
            start,
            end,
            top: if along == Along::Y {
                px(0.0)
            } else {
                Length::Auto
            },
            bottom: if along == Along::Y {
                px(corner)
            } else {
                px(0.0)
            },
        }
        .resolve(corner_chrome.direction.get())
    });
    let track = match along {
        Along::Y => track
            .class("vertical")
            .height(Length::Auto)
            .min_height(px(0.0))
            .max_height(Length::Auto)
            .column(),
        Along::X => track
            .class("horizontal")
            .writing_direction(WritingDirection::LeftToRight)
            .width(Length::Auto)
            .min_width(px(0.0))
            .max_width(Length::Auto)
            .row(),
    };
    let bar = panel()
        .on_layout(move |rect| {
            let length = match along {
                Along::Y => rect.height(),
                Along::X => rect.width(),
            };
            if !(rect.width() == 0.0 && rect.height() == 0.0) {
                bar_chrome.lay_out_bar(along, |bar| bar.thumb = length);
            }
        })
        .style_name("scrollbar-thumb")
        .margin(px(0.0))
        .padding(px(0.0))
        .inset(Edges::all(Length::Auto))
        .basis(Length::Auto)
        .grow(0.0)
        .shrink(0.0)
        .keeps_focus()
        .keep_pointer_drag()
        .on_pointer_down(move |at| {
            grab_chrome.bar_held.set(true);
            if let Some(exact) = exact_top(&grab_chrome, along) {
                let start = along.of(at) + exact.round();
                thumb_grab.set(Some((start, exact, along.reversed(&grab_chrome))));
            }
        });
    let asked = Cell::new(0.0);
    let length = move || {
        asked.set(thumb_length(&length_chrome, along, asked.get()));
        px(asked.get())
    };
    let bar = match along {
        Along::Y => bar.height(length),
        Along::X => bar.width(length),
    };
    track
        .justify_content(Justify::Start)
        .class_if("idle", move || idle.get())
        .opacity_while(move || faded.get().then_some(0.0))
        .passes_fingers()
        .keeps_focus()
        .hidden(move || thumb_track(&hidden_chrome, along).is_none())
        .scroll_offset(move || along.point(-thumb_top(&top_chrome, along)))
        // A press on the thumb is the thumb's own. A press the track hears
        // beside the thumb, in its padding, grabs the thumb too, and one
        // before or after it pages.
        .on_pointer_down(move |at| {
            press_chrome.bar_held.set(true);
            let (Some(track), Some(exact)) = (
                thumb_track(&press_chrome, along),
                exact_top(&press_chrome, along),
            ) else {
                return;
            };
            let top = exact.round();
            let at = along.of(at) - track.start;
            let reversed = along.reversed(&press_chrome);
            if at >= top && at < top + track.length {
                press_grab.set(Some((at, exact, reversed)));
                return;
            }
            let Some(page) = press_chrome.viewport.read(|viewport| {
                viewport.map(|v| match along {
                    Along::Y => v.visible,
                    Along::X => v.visible_width,
                })
            }) else {
                return;
            };
            let step = if (at < top) != reversed { -page } else { page };
            scroll_along(&press_chrome, along, step);
        })
        // A drag that began on the thumb moves it, measured from the track,
        // which stays put while the thumb moves. Every drag the track hears
        // began on it, so it takes each move, and the view does not scroll
        // the drag past its edge.
        .on_drag(move |step| match (step, grab.get()) {
            (Drag::Moved(at), Some((start, exact, reversed))) => {
                if reversed != along.reversed(&drag_chrome) {
                    grab.set(None);
                    return Handled::Yes;
                }
                let (Some(track), Some(current)) = (
                    thumb_track(&drag_chrome, along),
                    current_along(&drag_chrome, along),
                ) else {
                    return Handled::Yes;
                };
                if track.travel > 0.0 {
                    let physical = (exact + along.of(at) - track.start - start) / track.travel;
                    let share = if reversed { 1.0 - physical } else { physical };
                    scroll_along(&drag_chrome, along, share * track.max_offset - current);
                }
                Handled::Yes
            }
            (Drag::Moved(_), None) => Handled::Yes,
            _ => {
                grab.set(None);
                Handled::No
            }
        })
        .child(bar)
}

/// Returns how far the track along `along` stops short of the corner, which
/// is as far as the other scrollbar reaches into the view while it shows, so
/// the two never meet.
fn corner(chrome: &ScrollChrome, along: Along) -> f32 {
    if chrome.axis.get() != ScrollAxis::Both {
        return 0.0;
    }
    let other = match along {
        Along::Y => Along::X,
        Along::X => Along::Y,
    };
    if max_offset_along(chrome, other).is_some_and(|max| max > 0.0) {
        chrome.bars.get()[other as usize].thickness
    } else {
        0.0
    }
}

/// The geometry the thumb is drawn with.
struct Track {
    /// How far the thumb's way starts from the edge of the scrollbar.
    start: f32,
    /// The visible share of the way, which the thumb takes unless its minimum
    /// is longer.
    share: f32,
    /// The length of the thumb.
    length: f32,
    /// How far the start of the thumb moves from one end to the other. A
    /// thumb nearly as long as its track leaves the track at its end, so it
    /// always has a way to go.
    travel: f32,
    /// The furthest the view can scroll.
    max_offset: f32,
}

/// Returns the geometry of the thumb along `along`, or `None` while the
/// content fits that way or before the view has painted, when the thumb is
/// hidden.
fn thumb_track(chrome: &ScrollChrome, along: Along) -> Option<Track> {
    let axis = chrome.axis.get();
    let scrolls = match along {
        Along::Y => axis.vertical(),
        Along::X => axis.horizontal(),
    };
    if !scrolls {
        return None;
    }
    let max_offset = max_offset_along(chrome, along)?;
    let viewport = chrome.viewport.get()?;
    let (visible, track) = match along {
        Along::Y => (viewport.visible, viewport.track),
        Along::X => (viewport.visible_width, viewport.track_width),
    };
    let track = track - corner(chrome, along);
    if max_offset <= 0.0 || track <= 0.0 {
        return None;
    }
    let bar = chrome.bars.get()[along as usize];
    let track = if bar.track > 0.0 { bar.track } else { track };
    let share = (track * visible / (visible + max_offset))
        .clamp(0.0, track)
        .round();
    let length = if bar.thumb > 0.0 { bar.thumb } else { share };
    let least = (track - share).min(track * LEAST_TRAVEL);
    Some(Track {
        start: bar.start,
        share,
        length,
        travel: (track - length).max(least),
        max_offset,
    })
}

/// Returns the thumb's distance from the start of its track for where the
/// view is scrolled to, before the rounding it is drawn with, or `None`
/// while the thumb is hidden.
fn exact_top(chrome: &ScrollChrome, along: Along) -> Option<f32> {
    let track = thumb_track(chrome, along)?;
    let share = current_along(chrome, along)? / track.max_offset;
    let physical = if along.reversed(chrome) {
        1.0 - share
    } else {
        share
    };
    Some(physical * track.travel)
}

/// Returns the length the thumb asks layout for, or zero while it is hidden.
///
/// `asked` is what it asked for last. While the minimum of the stylesheet is
/// longer than that and than the new share, asking for the share would lay
/// the view out for nothing, and a layout moves a pinned view to its end.
fn thumb_length(chrome: &ScrollChrome, along: Along, asked: f32) -> f32 {
    thumb_track(chrome, along).map_or(0.0, |track| {
        if asked > 0.0 && track.length > asked + 1.0 && track.length >= track.share {
            asked
        } else {
            track.share
        }
    })
}

/// Returns the thumb's distance from the start of its track, which maps the
/// offset onto the part of the track the thumb does not cover, or zero while
/// it is hidden. It is rounded to whole pixels, like every laid out edge, so
/// the thumb's edges stay sharp.
fn thumb_top(chrome: &ScrollChrome, along: Along) -> f32 {
    exact_top(chrome, along).unwrap_or(0.0).round()
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod tests;
