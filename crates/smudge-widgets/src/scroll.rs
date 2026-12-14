//! The scroll view: a clipped viewport whose content moves with the wheel.
//!
//! The view is a [`ScrollView`] panel that clips its content, handles wheel
//! events while it is hovered, and clamps its offset to what the content
//! needs. The offset is the view's scroll offset, which the core applies after
//! layout, so scrolling moves the content without a layout pass. The thumb
//! moves the same way, through the scroll offset of a track it hangs from.
//! Through [`ScrollExt::follow_end`] the view can also pin itself to the end
//! of its content while a signal reads `true`, and release itself when a
//! wheel step, a thumb drag or a page leaves the end. When the keyboard focus
//! moves to a node inside the view by any means but a pointer press, the view
//! scrolls to show that node, as [`Element::on_reveal`] describes.
//!
//! The view learns its own size and its content's size when the two paint,
//! and writes them to signals its bindings read. A size-driven change,
//! such as a thumb that follows a resize, therefore lands one frame after the
//! resize that caused it, which keeps layout out of the paint pass. The
//! follow pin is the one exception: the core applies it after each layout
//! pass with the extent that pass just measured, so a frame that grows the
//! content never shows the end out of view.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, IntoElement, Value};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{Drag, Handled};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, Semantics};
use smudge_core::style::{
    Align, Direction, EdgeValues, Edges, Justify, Length, Overflow, WritingDirection, pct, px,
};
use smudge_core::timer::{TimerHandle, every};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};

/// The width of the scrollbar thumb, in logical pixels.
const THUMB_WIDTH: f32 = 4.0;

/// The gap between the thumb and the edge of the viewport it runs along, in
/// logical pixels.
const THUMB_INSET: f32 = 2.0;

/// The thickness of a scrollbar's track, the thumb and its inset on both
/// sides, in logical pixels.
const BAR: f32 = THUMB_WIDTH + 2.0 * THUMB_INSET;

/// The width in logical pixels of the strip an overlay scrollbar takes
/// along the edge of a scroll view, over its content. Content that must
/// take presses at that edge, such as a link at the end of a row, keeps
/// this far clear of it.
pub const SCROLLBAR_WIDTH: f32 = BAR;

/// The shortest the thumb is ever drawn, in logical pixels, so a long content
/// keeps a thumb that can still be seen.
const MIN_THUMB_LENGTH: f32 = 24.0;

/// How often a drag held past the view's edge scrolls it.
const AUTO_SCROLL_PERIOD: Duration = Duration::from_millis(16);

/// How far one auto-scroll step goes for each logical pixel the pointer is
/// past the edge.
const AUTO_SCROLL_RATE: f32 = 0.2;

/// How far past the edge the pointer still speeds the auto-scroll up, in
/// logical pixels.
const AUTO_SCROLL_REACH: f32 = 100.0;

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

/// The reactive state one scroll view shares between its widgets, its wheel
/// handler and its bindings.
struct ScrollChrome {
    /// Which way the view scrolls, which [`ScrollExt::axis`] sets while the
    /// view is built.
    axis: Cell<ScrollAxis>,
    direction: RwSignal<WritingDirection>,
    /// Whether the view is a virtual list's, which scrolls up and down only,
    /// whatever axis it is given.
    list: bool,
    /// The signal whose value is the vertical scroll offset. It starts as one
    /// the view created itself, and [`ScrollExt::offset`] swaps in one of the
    /// user's while the view is built.
    offset: RefCell<RwSignal<f32>>,
    /// The signal whose value is the horizontal scroll offset, which
    /// [`ScrollExt::horizontal_offset`] swaps the same way.
    horizontal: RefCell<RwSignal<f32>>,
    /// The signal that reports and sets whether the view follows the end of
    /// its content, when [`ScrollExt::follow_end`] set one. It sits in a
    /// signal of its own, so a list that lays its content out differently
    /// while the view follows learns of a follow signal installed after it
    /// was built.
    following: RwSignal<Option<RwSignal<bool>>>,
    /// The height of the content, once the content has painted.
    content_height: RwSignal<Option<f32>>,
    /// The width of the content, measured in layout for strips that reveal
    /// tabs immediately and during paint for normal scroll views.
    content_width: RwSignal<Option<f32>>,
    /// A dock strip must clamp reveal writeback to the width of this layout,
    /// not the viewport it painted before a tab opened or the strip resized.
    layout_visible_width: Option<RwSignal<Option<f32>>>,
    /// The height the content takes in the coming layout, when the view's
    /// owner knows it before the content paints. It stands in for
    /// `content_height`, which lags it by a frame.
    content_extent: Option<RwSignal<f32>>,
    /// The sizes of the view, once the view has painted.
    viewport: RwSignal<Option<Viewport>>,
    /// A count whose change runs the offset binding again, after a reveal
    /// moved a view sideways that does not scroll that way.
    realign: RwSignal<u32>,
    /// The visible height of the view, once the view has painted, reported to
    /// a virtual list that computes its rows from it.
    visible_height: RwSignal<Option<f32>>,
}

impl ScrollChrome {
    fn rtl(&self) -> bool {
        self.direction.get() == WritingDirection::RightToLeft
    }

    fn horizontal_physical(&self, offset: f32) -> f32 {
        if self.rtl() { -offset } else { offset }
    }

    /// Returns the current vertical offset signal, whichever one
    /// [`ScrollExt::offset`] installed.
    fn signal(&self) -> RwSignal<f32> {
        self.offset.borrow().clone()
    }

    /// Returns the current horizontal offset signal, whichever one
    /// [`ScrollExt::horizontal_offset`] installed.
    fn horizontal_signal(&self) -> RwSignal<f32> {
        self.horizontal.borrow().clone()
    }

    /// Returns the furthest the view can scroll sideways, zero for a view
    /// that does not scroll sideways, or `None` before both the view and its
    /// content have painted. Reading it tracks both widths.
    fn max_offset_x(&self) -> Option<f32> {
        if !self.axis.get().horizontal() {
            return Some(0.0);
        }
        let content = self.content_width.get()?;
        let visible_width = match &self.layout_visible_width {
            Some(width) => width.get()?,
            None => self.viewport.get()?.visible_width,
        };
        Some((content - visible_width).max(0.0))
    }

    /// Returns the furthest the view can scroll, or `None` before both the
    /// view and its content have painted. Reading it tracks both heights.
    fn max_offset(&self) -> Option<f32> {
        if !self.axis.get().vertical() {
            return Some(0.0);
        }
        let content = self.content()?;
        let viewport = self.viewport.get()?;
        Some((content - viewport.visible).max(0.0))
    }

    /// Returns the height of the content: the extent the owner gave, or the
    /// painted height, which is `None` before the content has painted.
    /// Reading it tracks the signal it comes from.
    fn content(&self) -> Option<f32> {
        match &self.content_extent {
            Some(extent) => Some(finite(extent.get()).max(0.0)),
            None => self.content_height.get(),
        }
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
        if !rect.is_empty()
            && let Some(width) = &self.chrome.layout_visible_width
        {
            report(width, finite(content.width()));
        }
    }

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.chrome.direction.read(|current| *current != direction) {
            self.chrome.direction.set(direction);
        }
    }

    /// Reports the view as a scrollable region.
    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics::new(Role::ScrollView))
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
        report(&self.chrome.visible_height, visible);
        Panel.paint(cx, out);
    }
}

/// The wrapper around the user's content, whose paint reports the content
/// height.
///
/// It paints nothing: the content paints itself, one node below.
struct ScrollContent {
    /// The state shared with the wheel handler and the bindings.
    chrome: Rc<ScrollChrome>,
}

impl Widget for ScrollContent {
    fn laid_out(&mut self, rect: Rect, _content: Rect) {
        if !rect.is_empty() && self.chrome.layout_visible_width.is_some() {
            report(&self.chrome.content_width, finite(rect.width()));
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        report(&self.chrome.content_height, finite(cx.rect.height()));
        if self.chrome.layout_visible_width.is_none() {
            report(&self.chrome.content_width, finite(cx.rect.width()));
        }
    }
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
/// Dragging the thumb scrolls the view by the content's share of each pixel
/// it moves, held to the content's ends, and a press on the track beside the
/// thumb scrolls one page, the distance the view shows along that axis,
/// toward the press.
/// [`ScrollExt::axis`] makes the view scroll sideways or both ways instead,
/// with a second scrollbar along the bottom edge that drags and pages the
/// same way, and in a view that scrolls both ways each scrollbar stops short
/// of the corner where they would meet.
/// While the content overflows, a scrollbar takes the presses along its
/// edge, eight logical pixels wide, over the content there, and a press on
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
/// `:hover` and `:active`. Each track overlays [`SCROLLBAR_WIDTH`] of
/// the content with a four-pixel thumb inset by two logical pixels on
/// each side. Theme the colors and radii, not the geometry. The view
/// sets these dimensions inline. State rules and `!important` can
/// override inline styles and put hit testing out of sync.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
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
/// Once the view and its content have painted, it writes the clamped offset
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
        false,
        false,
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
        false,
        true,
    )
}

/// Creates a view like [`scroll`] that reports the visible height of its
/// content box to `visible_height` once it has painted, and again whenever
/// that height changes.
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
/// follows its end. A view built for a virtual `list` scrolls up and down
/// only, whatever [`ScrollExt::axis`] it is given.
#[track_caller]
pub(crate) fn scroll_with_visible_height(
    content: impl IntoElement,
    visible_height: RwSignal<Option<f32>>,
    content_extent: Option<RwSignal<f32>>,
    following: RwSignal<Option<RwSignal<bool>>>,
    list: bool,
) -> Element<ScrollView> {
    build_scroll(
        content,
        visible_height,
        content_extent,
        following,
        list,
        false,
    )
}

#[track_caller]
fn build_scroll(
    content: impl IntoElement,
    visible_height: RwSignal<Option<f32>>,
    content_extent: Option<RwSignal<f32>>,
    following: RwSignal<Option<RwSignal<bool>>>,
    list: bool,
    measure_width_in_layout: bool,
) -> Element<ScrollView> {
    let content_height = crate::signal(None);
    let content_width = crate::signal(None);
    let viewport = crate::signal(None);
    // A remount after a hot patch can hand these the measurements of the
    // old build's layout, which say nothing of the new one, and would clamp
    // a carried offset before the new view measured itself.
    if content_height.read(Option::is_some) {
        content_height.set(None);
    }
    if content_width.read(Option::is_some) {
        content_width.set(None);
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
        list,
        realign: crate::signal(0),
        offset: RefCell::new(crate::signal(0.0)),
        horizontal: RefCell::new(crate::signal(0.0)),
        following,
        content_height,
        content_width,
        layout_visible_width: measure_width_in_layout.then(|| crate::signal(None)),
        content_extent,
        viewport,
        visible_height,
    });

    let wheel_chrome = Rc::clone(&chrome);
    let offset_chrome = Rc::clone(&chrome);
    let content_chrome = Rc::clone(&chrome);
    let track_chrome = Rc::clone(&chrome);
    let reveal_chrome = Rc::clone(&chrome);
    let drag_chrome = Rc::clone(&chrome);
    let sizing_chrome = Rc::clone(&chrome);
    let (direction_chrome, align_chrome) = (Rc::clone(&chrome), Rc::clone(&chrome));
    let auto = Rc::new(AutoScroll::default());

    Element::new(ScrollView {
        chrome: Rc::clone(&chrome),
    })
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
    .scroll_offset(move || {
        let _ = offset_chrome.realign.get();
        let axis = offset_chrome.axis.get();
        let x = if axis.horizontal() {
            let signal = offset_chrome.horizontal_signal();
            match offset_chrome.max_offset_x() {
                Some(max) => {
                    let desired = signal.get();
                    let clamped = clamp_offset(desired, max);
                    if clamped != desired {
                        signal.set(clamped);
                    }
                    clamped
                }
                None => finite(signal.get()).max(0.0),
            }
        } else {
            0.0
        };
        let signal = offset_chrome.signal();
        let following = offset_chrome.following().is_some_and(|signal| signal.get());
        let applied = match offset_chrome.max_offset() {
            // While the view follows, the end is the offset, whatever the
            // signal held: the core pins the node with the heights the last
            // layout pass wrote, which the painted ones the signal
            // round-trips through lag by a frame. The read is tracked, so a
            // write from the application is overwritten in the next flush.
            Some(max) if following => {
                if signal.get() != max {
                    signal.set(max);
                }
                max
            }
            Some(max) => {
                let desired = signal.get();
                let clamped = clamp_offset(desired, max);
                if clamped != desired {
                    signal.set(clamped);
                }
                clamped
            }
            None => finite(signal.get()).max(0.0),
        };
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
        Drag::Moved(at) => {
            let Some((height, width)) = drag_chrome
                .viewport
                .read(|viewport| viewport.map(|v| (v.outer, v.outer_width)))
            else {
                return Handled::No;
            };
            let beyond = |at: f32, size: f32| {
                if at < 0.0 {
                    at
                } else if at > size {
                    at - size
                } else {
                    0.0
                }
            };
            let axis = drag_chrome.axis.get();
            let reach = Point {
                x: beyond(at.x, width),
                y: beyond(at.y, height),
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
                    if past.y != 0.0 {
                        auto_scroll(&chrome, past.y * AUTO_SCROLL_RATE * ticks);
                    }
                    if past.x != 0.0 {
                        let step = chrome.horizontal_physical(past.x) * AUTO_SCROLL_RATE * ticks;
                        scroll_x_by(&chrome, step);
                    }
                });
                *auto.timer.borrow_mut() = Some(timer);
            }
            handled
        }
        _ => {
            auto.stop();
            Handled::No
        }
    })
    // The core already moved the view to show the focused node. The signal
    // takes the offset, so the binding above applies the same one, and a
    // view pinned to its end lets go of it, because the core only moves a
    // pinned view up from the end.
    .on_reveal(move |revealed| {
        let signal = reveal_chrome.signal();
        let previous_y = signal.read(|offset| *offset);
        if previous_y != revealed.y {
            signal.set(revealed.y);
        }
        let sideways = reveal_chrome.horizontal_signal();
        if reveal_chrome.axis.get().horizontal() {
            let logical = reveal_chrome.horizontal_physical(revealed.x);
            if sideways.read(|offset| *offset != logical) {
                sideways.set(logical);
            }
        } else if revealed.x != 0.0 {
            // Content wider than a view that does not scroll sideways, as
            // under an app's own alignment, can still lead the core to move
            // it sideways. The offset binding runs again and puts it back.
            reveal_chrome
                .realign
                .update(|count| *count = count.wrapping_add(1));
        }
        if revealed.y < previous_y
            && let Some(following) = reveal_chrome.following()
            && following.read(|active| *active)
        {
            following.set(false);
        }
    })
    .child(
        Element::new(ScrollContent {
            chrome: content_chrome,
        })
        .column()
        .shrink(0.0)
        // A view that scrolls sideways lays its content out in a row, at
        // the content's own width, and at least the view's, so narrow
        // content still fills it.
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
/// step down lands within `slack` of the end. Does nothing before the view
/// and its content have painted.
fn scroll_by(chrome: &ScrollChrome, step: f32, slack: f32) {
    let Some(max) = chrome.max_offset() else {
        return;
    };
    let follow_signal = chrome.following();
    // The signal, not the offset the binding last applied, is where a step
    // starts: several steps can arrive before the next flush, and each must
    // add to the one before it. While the view follows it sits at the end,
    // so the step starts there even when the signal has not caught up with
    // the pin yet.
    let following = follow_signal
        .as_ref()
        .is_some_and(|signal| signal.read(|active| *active));
    let signal = chrome.signal();
    let current = if following {
        max
    } else {
        clamp_offset(signal.read(|offset| *offset), max)
    };
    let next = clamp_offset(current + step, max);
    if next != current {
        signal.set(next);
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
    let Some(max) = chrome.max_offset() else {
        return;
    };
    if chrome
        .following()
        .is_some_and(|signal| signal.read(|on| *on))
    {
        return;
    }
    let signal = chrome.signal();
    let current = clamp_offset(signal.read(|offset| *offset), max);
    let next = clamp_offset(current + step, max);
    if next != current {
        signal.set(next);
    }
}

/// Scrolls the view sideways by `step` from where it is, held to its range.
/// Does nothing before the view and its content have painted.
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

/// Returns where the view is scrolled to, the end while it follows, or
/// `None` before the view and its content have painted.
fn current_offset(chrome: &ScrollChrome) -> Option<f32> {
    let max = chrome.max_offset()?;
    let pinned = chrome
        .following()
        .is_some_and(|signal| signal.read(|on| *on));
    Some(if pinned {
        max
    } else {
        clamp_offset(chrome.signal().read(|offset| *offset), max)
    })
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
    let Some(max) = chrome.max_offset() else {
        return;
    };
    let following = chrome.following();
    let pinned = following
        .as_ref()
        .is_some_and(|signal| signal.read(|on| *on));
    if pinned && by >= 0.0 {
        return;
    }
    let signal = chrome.signal();
    let current = if pinned {
        max
    } else {
        clamp_offset(signal.read(|offset| *offset), max)
    };
    let next = clamp_offset(current + by, max);
    if next != current {
        signal.set(next);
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
}

/// The key of a view's offset signal binding.
struct OffsetKey;

/// The key of a view's follow signal binding.
struct FollowKey;

/// The key of a view's axis binding.
struct AxisKey;

/// The key of a view's horizontal offset signal binding.
struct HorizontalKey;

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
            if !view.chrome.list {
                view.chrome.axis.set(axis);
            }
            Dirty::Clean
        })
    }

    fn horizontal_offset(self, signal: RwSignal<f32>) -> Self {
        self.bind(HorizontalKey, Value::Static(signal), |view, signal| {
            *view.chrome.horizontal.borrow_mut() = signal;
            Dirty::Clean
        })
    }
}

/// Makes a scroll view read and write `signal` for its offset.
///
/// This runs while the view is built, before any of its bindings has read the
/// signal it replaces.
fn use_offset_signal(view: &mut ScrollView, signal: RwSignal<f32>) -> Dirty {
    *view.chrome.offset.borrow_mut() = signal;
    Dirty::Clean
}

/// Makes a scroll view turn `signal` with its wheel and pin its offset while
/// it reads `true`.
///
/// This runs while the view is built, before any wheel event can arrive.
fn use_follow_signal(view: &mut ScrollView, signal: RwSignal<bool>) -> Dirty {
    view.chrome.following.set(Some(signal));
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

/// Returns the furthest the view can scroll along `along`, or `None` before
/// the view and its content have painted.
fn max_offset_along(chrome: &ScrollChrome, along: Along) -> Option<f32> {
    match along {
        Along::Y => chrome.max_offset(),
        Along::X => chrome.max_offset_x(),
    }
}

/// Returns where the view is scrolled to along `along`, as
/// [`current_offset`] does up and down.
fn current_along(chrome: &ScrollChrome, along: Along) -> Option<f32> {
    match along {
        Along::Y => current_offset(chrome),
        Along::X => {
            let max = chrome.max_offset_x()?;
            Some(clamp_offset(
                chrome.horizontal_signal().read(|offset| *offset),
                max,
            ))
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
/// border, as thick as the thumb and its inset on both sides, and the thumb
/// is its child in the flow. The track's scroll offset moves the thumb to
/// its position, so the thumb follows a scroll without a layout pass. The
/// thumb's length is the visible share of the content, at least
/// [`MIN_THUMB_LENGTH`], and the scrollbar hides while the content fits that
/// way. In a view that scrolls both ways, each track stops short of the
/// corner while the other scrollbar shows.
///
/// Dragging the thumb scrolls the view by the content's share of each pixel
/// the thumb moves, and a press on the track beside the thumb scrolls one
/// page toward the press. Either way the view moves as a wheel step moves
/// it, so the end of the content engages following again.
fn thumb(chrome: Rc<ScrollChrome>, along: Along) -> Element<Panel> {
    // Where a drag of the thumb began, along the track, and where the
    // thumb's start was then, before rounding. Each move puts the start as
    // far from there as the pointer has come and maps it through the
    // geometry of the moment, so the pointer keeps its place on the thumb
    // even while the content grows under the drag.
    let grab = Rc::new(Cell::new(None));
    let hidden_chrome = Rc::clone(&chrome);
    let length_chrome = Rc::clone(&chrome);
    let top_chrome = Rc::clone(&chrome);
    let press_chrome = Rc::clone(&chrome);
    let grab_chrome = Rc::clone(&chrome);
    let corner_chrome = Rc::clone(&chrome);
    let drag_chrome = chrome;
    let press_grab = Rc::clone(&grab);
    let thumb_grab = Rc::clone(&grab);
    let part = |name, thickness| {
        let (width, height) = match along {
            Along::Y => (px(thickness), Length::Auto),
            Along::X => (Length::Auto, px(thickness)),
        };
        panel()
            .style_name(name)
            .width(width)
            .min_width(width)
            .max_width(width)
            .height(height)
            .min_height(height)
            .max_height(height)
            .margin(px(0.0))
            .border(0.0)
    };
    let track = part("scrollbar", BAR);
    let track = track.absolute().inset(move || {
        let corner = if corner(&corner_chrome, along) {
            BAR
        } else {
            0.0
        };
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
            .padding_xy(Size {
                width: THUMB_INSET,
                height: 0.0,
            })
            .column(),
        Along::X => track
            .class("horizontal")
            .writing_direction(WritingDirection::LeftToRight)
            .padding_xy(Size {
                width: 0.0,
                height: THUMB_INSET,
            })
            .row(),
    };
    let bar = part("scrollbar-thumb", THUMB_WIDTH)
        .padding(px(0.0))
        .inset(Edges::all(Length::Auto))
        .basis(Length::Auto)
        .grow(0.0)
        .shrink(0.0)
        .keeps_focus()
        .on_pointer_down(move |at| {
            if let Some(exact) = exact_top(&grab_chrome, along) {
                let start = along.of(at) + exact.round();
                thumb_grab.set(Some((start, exact, along.reversed(&grab_chrome))));
            }
        });
    let length = move || Length::px(thumb_length(&length_chrome, along));
    let bar = match along {
        Along::Y => bar.height(length),
        Along::X => bar.width(length),
    };
    track
        .justify_content(Justify::Start)
        .keeps_focus()
        .hidden(move || thumb_track(&hidden_chrome, along).is_none())
        .scroll_offset(move || along.point(-thumb_top(&top_chrome, along)))
        // A press on the thumb is the thumb's own. A press the track hears
        // beside the thumb, in its padding, grabs the thumb too, and one
        // before or after it pages.
        .on_pointer_down(move |at| {
            let (Some(track), Some(exact)) = (
                thumb_track(&press_chrome, along),
                exact_top(&press_chrome, along),
            ) else {
                return;
            };
            let top = exact.round();
            let at = along.of(at);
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
                let travel = track.track - track.length;
                if travel > 0.0 {
                    let physical = (exact + along.of(at) - start) / travel;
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

/// Returns whether the track along `along` stops short of the corner,
/// because the view scrolls both ways and the other scrollbar shows, so the
/// two never meet.
fn corner(chrome: &ScrollChrome, along: Along) -> bool {
    if chrome.axis.get() != ScrollAxis::Both {
        return false;
    }
    let other = match along {
        Along::Y => Along::X,
        Along::X => Along::Y,
    };
    max_offset_along(chrome, other).is_some_and(|max| max > 0.0)
}

/// The geometry the thumb is drawn with.
struct Track {
    /// The length of the thumb.
    length: f32,
    /// The length the thumb travels along.
    track: f32,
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
    let (content, visible, track) = match along {
        Along::Y => (chrome.content()?, viewport.visible, viewport.track),
        Along::X => (
            chrome.content_width.get()?,
            viewport.visible_width,
            viewport.track_width,
        ),
    };
    let track = if corner(chrome, along) {
        (track - BAR).max(0.0)
    } else {
        track
    };
    if max_offset <= 0.0 || track <= 0.0 {
        return None;
    }
    // The layout rounds the length to whole pixels, so the start is computed
    // from the length the thumb is actually drawn with.
    let length = (track * visible / content)
        .clamp(MIN_THUMB_LENGTH.min(track), track)
        .round();
    Some(Track {
        length,
        track,
        max_offset,
    })
}

/// Returns the thumb's distance from the start of its track for where the
/// view is scrolled to, before the rounding it is drawn with, or `None`
/// while the thumb is hidden.
fn exact_top(chrome: &ScrollChrome, along: Along) -> Option<f32> {
    let track = thumb_track(chrome, along)?;
    let signal = match along {
        Along::Y => chrome.signal(),
        Along::X => chrome.horizontal_signal(),
    };
    let offset = clamp_offset(signal.get(), track.max_offset);
    let share = offset / track.max_offset;
    let physical = if along.reversed(chrome) {
        1.0 - share
    } else {
        share
    };
    Some(physical * (track.track - track.length))
}

/// Returns the length the thumb is drawn with, or zero while it is hidden.
fn thumb_length(chrome: &ScrollChrome, along: Along) -> f32 {
    thumb_track(chrome, along).map_or(0.0, |track| track.length)
}

/// Returns the thumb's distance from the start of its track, which maps the
/// offset onto the part of the track the thumb does not cover, or zero while
/// it is hidden. It is rounded to whole pixels, like every laid out edge, so
/// the thumb's edges stay sharp.
fn thumb_top(chrome: &ScrollChrome, along: Along) -> f32 {
    exact_top(chrome, along).unwrap_or(0.0).round()
}
