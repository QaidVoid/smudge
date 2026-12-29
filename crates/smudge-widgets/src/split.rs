//! The split: two panes side by side or one above the other, and a divider
//! between them that a drag or the keyboard moves.
//!
//! The first pane's flex basis is a share of the split's length on its
//! axis, the ratio, and the second pane grows into the rest. The minimum
//! sizes hold in layout, so they also hold when the window shrinks, and a
//! drag or a key never asks for less. An app binds the ratio to a signal of
//! its own to keep the layout.
//!
//! Either pane can collapse: it and the divider leave the layout while its
//! content stays mounted, and the other pane fills the split. Opening it
//! again restores the ratio and the content's state, such as a scroll
//! position, because nothing was built anew.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, FocusTarget, IntoElement, Value};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{Drag, Handled, Key, KeyEvent};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, RwSignal, prelude::*};
use smudge_core::semantics::{Role, ValueRange};
use smudge_core::style::{Direction, Edges, Length, Overflow, WritingDirection, pct, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::Cursor;
use web_time::Instant;

use crate::containers::measured;

/// The thinnest divider that a pointer grabs by itself, in logical pixels. A
/// thinner one lies in the middle of a grab area.
const GRAB: f32 = 6.0;

/// The thickness of that area for a finger, in logical pixels.
const FINGER_GRAB: f32 = 24.0;

/// How far one arrow key moves the divider, in logical pixels.
const KEY_STEP: f32 = 16.0;

/// The longest gap between two presses on the divider that counts as a
/// double click. It is the text inputs' value, `DOUBLE_CLICK_TIME` in
/// `smudge-text`'s `chrome.rs`.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);

/// The farthest apart two presses on the divider can land and still count as
/// a double click, in logical pixels. It is the text inputs' value,
/// `DOUBLE_CLICK_DISTANCE` in `smudge-text`'s `chrome.rs`.
const DOUBLE_CLICK_DISTANCE: f32 = 4.0;

/// The ratio a split starts from when no signal is bound.
const DEFAULT_RATIO: f32 = 0.5;

/// What one split shares between its widget, its divider and its bindings.
struct SplitState {
    /// The axis the panes sit along.
    direction: Direction,
    /// Whether the first pane is at the physical right edge.
    first_on_right: Cell<bool>,
    /// The signal that holds the first pane's share of the split's length,
    /// held in a signal of its own so the pane follows a signal bound after
    /// the split was built.
    ratio: RwSignal<RwSignal<f32>>,
    /// The ratio a double click on the divider goes back to: the one the
    /// split was built with.
    initial: Cell<f32>,
    /// The first pane's minimum length on the axis, in logical pixels.
    min_first: RwSignal<f32>,
    /// The second pane's minimum length on the axis, in logical pixels.
    min_second: RwSignal<f32>,
    /// Whether the first pane is collapsed out of the layout.
    collapsed_first: RwSignal<bool>,
    /// Whether the second pane is collapsed out of the layout.
    collapsed_second: RwSignal<bool>,
    /// The split's length on its axis, inside its border and padding, once
    /// it has painted.
    length: Cell<Option<f32>>,
    /// How far the split's content box starts from its rectangle on its
    /// axis, its border and padding, once it has painted. A drag measures
    /// from the rectangle, and the panes from the content box.
    inset: Cell<f32>,
    /// Where layout put the divider.
    divider: RwSignal<Rect>,
    /// Where layout put the corner that the grab area is placed from.
    corner: RwSignal<Point>,
    /// Whether the pointer is on the divider or its grab area.
    hovered: RwSignal<bool>,
    /// Where on the divider the held press began, along the axis, while the
    /// divider is dragged.
    grab: Cell<Option<f32>>,
    /// When and where the last press on the divider began, for a double
    /// click.
    last_press: Cell<Option<(Instant, Point)>>,
}

impl SplitState {
    /// Returns the first pane's length the split shows: the ratio's share of
    /// `length`, held to the minimums as layout holds it.
    fn first(&self, length: f32) -> f32 {
        self.clamped(
            self.ratio.read(|ratio| ratio.read(|value| *value)) * length,
            length,
        )
    }

    /// Returns `first` held to the minimums within `length`.
    fn clamped(&self, first: f32, length: f32) -> f32 {
        let low = self.min_first.read(|min| *min);
        let high = (length - self.thickness() - self.min_second.read(|min| *min)).max(low);
        first.clamp(low, high)
    }

    /// Moves the divider so the first pane is `first` long, held to the
    /// minimums, and writes the ratio only when it changed, answering
    /// whether it did.
    fn set_first(&self, first: f32) -> bool {
        let Some(length) = self.length.get().filter(|length| *length > 0.0) else {
            return false;
        };
        let ratio = self.clamped(first, length) / length;
        let signal = self.ratio.read(Clone::clone);
        let changed = signal.read(|current| *current != ratio);
        if changed {
            signal.set(ratio);
        }
        changed
    }

    /// Measures the dragged divider from the first pane's outer edge.
    fn dragged_first(&self, point: Point, grab: f32) -> f32 {
        let from_left_or_top = self.along(point) - self.inset.get() - grab;
        if self.first_on_right.get() {
            self.length.get().unwrap_or(0.0) - from_left_or_top - self.thickness()
        } else {
            from_left_or_top
        }
    }

    /// Returns the length the divider takes on the split's axis.
    fn thickness(&self) -> f32 {
        self.divider.read(|divider| self.across(*divider))
    }

    /// Returns the length of `rect` along the split's axis.
    fn across(&self, rect: Rect) -> f32 {
        match self.direction {
            Direction::Row => rect.width(),
            Direction::Column => rect.height(),
        }
    }

    /// Returns the area `size` thick around a divider too thin to grab, or
    /// `None` while the divider is thick enough or collapsed.
    fn grab_area(&self, size: f32) -> Option<Rect> {
        let divider = self.divider.get();
        if self.collapsed_first.get() || self.collapsed_second.get() || self.across(divider) >= GRAB
        {
            return None;
        }
        let half = size / 2.0;
        let mut area = divider;
        match self.direction {
            Direction::Row => {
                let middle = (divider.x0 + divider.x1) / 2.0;
                (area.x0, area.x1) = (middle - half, middle + half);
            }
            Direction::Column => {
                let middle = (divider.y0 + divider.y1) / 2.0;
                (area.y0, area.y1) = (middle - half, middle + half);
            }
        }
        Some(area)
    }

    /// Starts a drag of the divider at `at`, measured from its corner, or
    /// goes back to the initial ratio on a second press.
    fn press(&self, at: Point) {
        let now = smudge_core::timer::now();
        let double = self.last_press.get().is_some_and(|(then, there)| {
            now.duration_since(then) <= DOUBLE_CLICK_TIME
                && (at.x - there.x).powi(2) + (at.y - there.y).powi(2)
                    <= DOUBLE_CLICK_DISTANCE * DOUBLE_CLICK_DISTANCE
        });
        if double {
            self.last_press.set(None);
            self.grab.set(None);
            match self.length.get() {
                Some(length) => {
                    self.set_first(self.initial.get() * length);
                }
                None => self.ratio.read(Clone::clone).set(self.initial.get()),
            }
        } else {
            self.last_press.set(Some((now, at)));
            self.grab.set(Some(self.along(at)));
        }
    }

    /// Returns the position of `point` along the split's axis.
    fn along(&self, point: Point) -> f32 {
        match self.direction {
            Direction::Row => point.x,
            Direction::Column => point.y,
        }
    }
}

/// A container that lays out two panes and a divider, and reports its own
/// length on its axis when it paints, which the divider's drag and keys
/// measure against.
///
/// It paints like a [`Panel`], so it takes a background and a border through
/// the style builders.
pub struct Split {
    /// What the split shares with its divider and bindings.
    state: Rc<SplitState>,
}

impl Widget for Split {
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        let first_on_right =
            self.state.direction == Direction::Row && direction == WritingDirection::RightToLeft;
        if self.state.first_on_right.replace(first_on_right) != first_on_right {
            self.state.grab.set(None);
            self.state.last_press.set(None);
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let (length, inset) = match self.state.direction {
            Direction::Row => (cx.content.width(), cx.content.x0 - cx.rect.x0),
            Direction::Column => (cx.content.height(), cx.content.y0 - cx.rect.y0),
        };
        self.state.length.set(Some(length));
        self.state.inset.set(inset);
        Panel.paint(cx, out);
    }
}

/// Creates a split that shows `first` and `second` along `direction`, side
/// by side for a row and one above the other for a column, with a divider
/// between them. In a horizontal split the first pane sits at the start
/// of the writing direction.
///
/// Dragging the divider moves it, and so does the keyboard while it has the
/// focus: the arrow keys of its axis by 16 logical pixels, and Home and End
/// to the minimums. A double click on it goes back to the ratio the split was
/// built with. The pointer shows the column or row resize cursor over it,
/// and a screen reader announces it as a splitter named "Resize", with the
/// share of the split its ratio asks the first pane to take as a value from
/// 0 to 100, whole. The minimums can hold the divider away from that share.
/// Give the split a size, or put it where a parent sizes it, and set its
/// ratio and minimums with [`SplitExt`]. The split clips its panes.
///
/// The `split` contains a `split-divider` that matches `:focus-visible`
/// on keyboard focus. It has the class `row` or `column` for the direction
/// of the split, and `hover` while the pointer can grab it or drags it. The
/// `width` in a row and the `height` in a column set its thickness, six
/// logical pixels by default with a one-pixel border inside each long edge,
/// and the drag, the keys and the minimum sizes follow it. A `flex-basis`
/// sets both. The panes always touch the divider.
///
/// A divider thinner than six pixels keeps a grab area of six pixels around
/// it, and of 24 for a finger. The area lies over the edges of the panes and
/// takes the presses there, and `:hover` matches only on the divider's own
/// pixels, so a rule for a thin divider selects `.hover`.
///
/// Each pane stretches its content to fill it, overriding the height and the
/// growth the content sets directly, so a split nested in a pane fills it.
/// Wrap content that keeps its own size, such as a toolbar, in a
/// [`column`](crate::column). Content taller than its pane ends at the
/// pane's edge, so a scroll view below a toolbar in a column scrolls instead
/// of running past the pane. Splits nest: either pane can be a split of its
/// own.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::style::Direction;
/// use smudge_core::widget::panel;
/// use smudge_widgets::{SplitExt, split};
///
/// let ratio = RwSignal::new(0.3);
/// let editor = split(Direction::Row, panel(), panel())
///     .ratio(ratio)
///     .min_first(160.0)
///     .min_second(240.0);
/// ```
#[track_caller]
pub fn split(
    direction: Direction,
    first: impl IntoElement,
    second: impl IntoElement,
) -> Element<Split> {
    let state = Rc::new(SplitState {
        direction,
        first_on_right: Cell::new(false),
        ratio: crate::signal(crate::signal(DEFAULT_RATIO)),
        initial: Cell::new(DEFAULT_RATIO),
        min_first: crate::signal(0.0),
        min_second: crate::signal(0.0),
        collapsed_first: crate::signal(false),
        collapsed_second: crate::signal(false),
        length: Cell::new(None),
        inset: Cell::new(0.0),
        divider: crate::signal(Rect::default()),
        corner: crate::signal(Point::default()),
        hovered: crate::signal(false),
        grab: Cell::new(None),
        last_press: Cell::new(None),
    });

    let first_pane = {
        let ratio = state.ratio.clone();
        let min = state.min_first.clone();
        let alone = state.collapsed_second.clone();
        let collapsed = state.collapsed_first.clone();
        let pane = pane()
            .basis(move || {
                if alone.get() {
                    pct(100.0)
                } else {
                    pct(ratio.get().get() * 100.0)
                }
            })
            .hidden(move || collapsed.get())
            .child(first);
        along(direction, pane, move || px(min.get()))
    };
    let second_pane = {
        let min = state.min_second.clone();
        let collapsed = state.collapsed_second.clone();
        let pane = pane()
            .basis(px(0.0))
            .grow(1.0)
            .hidden(move || collapsed.get())
            .child(second);
        along(direction, pane, move || px(min.get()))
    };

    let down = Rc::clone(&state);
    let up = Rc::clone(&state);
    let keys = Rc::clone(&state);
    let placed = Rc::clone(&state);
    let hovered = state.hovered.clone();
    let (enter, shown) = (hovered.clone(), hovered);
    let focus = FocusTarget::default();
    let divider_hidden = {
        let first = state.collapsed_first.clone();
        let second = state.collapsed_second.clone();
        move || first.get() || second.get()
    };
    let (axis, cursor) = match direction {
        Direction::Row => ("row", Cursor::ColumnResize),
        Direction::Column => ("column", Cursor::RowResize),
    };
    let divider = measured(move |rect, _| placed.divider.set(rect))
        .style_name("split-divider")
        .class(axis)
        .class_if("hover", move || shown.get())
        .inset(Edges::all(Length::Auto))
        .margin(px(0.0))
        .shrink(0.0)
        .hidden(divider_hidden)
        .cursor(cursor)
        .focus_target(&focus)
        .on_hover(move |over| enter.set(over))
        .role(Role::Splitter)
        .accessible_label(|| WidgetText::RESIZE.get())
        .accessible_range({
            let state = Rc::clone(&state);
            move || ValueRange {
                value: (f64::from(state.ratio.get().get()) * 100.0).round(),
                min: 0.0,
                max: 100.0,
            }
        })
        .on_pointer_down(move |at| down.press(at))
        .on_pointer_up(move |_| up.grab.set(None))
        .on_key(move |event: &KeyEvent| divider_key(&keys, event));

    let grab = grab_areas(&state, cursor, &focus);
    let drag = Rc::clone(&state);
    // The split clips its panes, so minimums longer than the split never
    // paint past it.
    let element = Element::new(Split {
        state: Rc::clone(&state),
    })
    .style_name("split")
    .default_stylesheet(crate::default_stylesheet())
    .gap(Size::default())
    .overflow(Overflow::Clip)
    // A drag that began on the divider moves it, measured from the split's
    // own rectangle, which stays put while the divider moves. The split
    // takes the move, so a scroll view around it does not scroll.
    .on_drag(move |step| match (step, drag.grab.get()) {
        (Drag::Moved(at), Some(grab)) => {
            // A press after a drag that moved the divider starts anew rather
            // than counting as the second press of a double click.
            if drag.set_first(drag.dragged_first(at, grab)) {
                drag.last_press.set(None);
            }
            Handled::Yes
        }
        (Drag::Moved(_), None) => Handled::No,
        _ => {
            drag.grab.set(None);
            Handled::No
        }
    })
    .child(first_pane)
    .child(divider)
    .child(second_pane)
    .child(grab);
    match direction {
        Direction::Row => element.row(),
        Direction::Column => element.column(),
    }
}

/// Creates the areas that take the presses for a divider too thin to grab,
/// one for every pointer and a thicker one that only fingers meet. They lie
/// over the panes in a box without a size, which tells where they start from.
fn grab_areas(state: &Rc<SplitState>, cursor: Cursor, focus: &FocusTarget) -> Element<impl Widget> {
    let (corner, thin) = (state.corner.clone(), Rc::clone(state));
    measured(move |rect, _| corner.set(rect.origin()))
        .absolute()
        .inset(Edges {
            left: px(0.0),
            top: px(0.0),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .size(Size::default())
        .hidden(move || thin.grab_area(GRAB).is_none())
        .child(grab_area(state, FINGER_GRAB, cursor, focus).only_fingers())
        .child(grab_area(state, GRAB, cursor, focus))
}

/// Creates one area `size` thick, which gives the divider the focus as a
/// press on it does.
fn grab_area(
    state: &Rc<SplitState>,
    size: f32,
    cursor: Cursor,
    focus: &FocusTarget,
) -> Element<impl Widget> {
    let area = {
        let state = Rc::clone(state);
        Memo::new(move || state.grab_area(size))
    };
    let sized = area.clone();
    let from = Rc::new(Cell::new(Point::default()));
    let start = Rc::clone(&from);
    let corner = state.corner.clone();
    let (down, up) = (Rc::clone(state), Rc::clone(state));
    let hovered = state.hovered.clone();
    measured(move |rect, _| start.set(rect.origin()))
        .absolute()
        .inset(move || {
            let (area, corner) = (area.get().unwrap_or_default(), corner.get());
            Edges {
                left: px(area.x0 - corner.x),
                top: px(area.y0 - corner.y),
                right: Length::Auto,
                bottom: Length::Auto,
            }
        })
        .size(move || sized.get().unwrap_or_default().size())
        .cursor(cursor)
        .focus_on_press(focus)
        .on_hover(move |over| hovered.set(over))
        .on_pointer_down(move |at| {
            let (from, divider) = (from.get(), down.divider.get());
            down.press(Point {
                x: at.x + from.x - divider.x0,
                y: at.y + from.y - divider.y0,
            });
        })
        .on_pointer_up(move |_| up.grab.set(None))
}

/// Creates an empty pane, which clips its content and makes it fill the pane:
/// a column stretches its content across, and the content grows down it.
///
/// Content with no minimum height of its own gets a zero one, so it takes
/// the pane's height rather than its content's: a column that holds a
/// scroll view ends at the pane's bottom, and the scroll view scrolls.
fn pane() -> Element<Panel> {
    panel()
        .column()
        .overflow(Overflow::Clip)
        .style_children(|style, patch| {
            let patch = patch.grow(1.0);
            if style.layout.min_height == Length::Auto {
                patch.min_height(Length::Px(0.0))
            } else {
                patch
            }
        })
}

/// Gives `pane` its minimum length on the split's axis.
fn along(
    direction: Direction,
    pane: Element<Panel>,
    min: impl Fn() -> Length + 'static,
) -> Element<Panel> {
    match direction {
        Direction::Row => pane.min_width(min),
        Direction::Column => pane.min_height(min),
    }
}

/// Moves the divider with the arrow keys of its axis, by one step, and with
/// Home and End to the minimums.
fn divider_key(state: &SplitState, event: &KeyEvent) -> Handled {
    // A key with Ctrl, Alt or Cmd is an app's shortcut, not a divider move.
    let modifiers = event.modifiers;
    if !event.pressed || modifiers.control || modifiers.alt || modifiers.meta {
        return Handled::No;
    }
    let Some(length) = state.length.get() else {
        return Handled::No;
    };
    let first = state.first(length);
    let (back, on) = match state.direction {
        Direction::Row if state.first_on_right.get() => (Key::ArrowRight, Key::ArrowLeft),
        Direction::Row => (Key::ArrowLeft, Key::ArrowRight),
        Direction::Column => (Key::ArrowUp, Key::ArrowDown),
    };
    let target = if event.key == back {
        first - KEY_STEP
    } else if event.key == on {
        first + KEY_STEP
    } else if event.key == Key::Home {
        0.0
    } else if event.key == Key::End {
        length
    } else {
        return Handled::No;
    };
    state.set_first(target);
    Handled::Yes
}

/// Sets the ratio and the minimums of a [`split`].
///
/// Import the trait to use them:
///
/// ```
/// use smudge_core::style::Direction;
/// use smudge_core::widget::panel;
/// use smudge_widgets::{SplitExt, split};
///
/// let sidebar = split(Direction::Row, panel(), panel()).min_first(120.0);
/// ```
pub trait SplitExt: Sized {
    /// Binds the first pane's share of the split's length to `ratio`, a
    /// number from 0 to 1.
    ///
    /// The divider writes the signal as it moves, so an app can keep the
    /// layout by keeping the signal, and writing the signal moves the
    /// divider. A double click on the divider goes back to the value the
    /// signal holds when this is called.
    fn ratio(self, ratio: RwSignal<f32>) -> Self;

    /// Keeps the first pane at least `length` logical pixels long on the
    /// split's axis.
    fn min_first(self, length: f32) -> Self;

    /// Keeps the second pane at least `length` logical pixels long on the
    /// split's axis.
    fn min_second(self, length: f32) -> Self;

    /// Collapses the first pane while `collapsed` reads `true`.
    ///
    /// The pane and the divider leave the layout and the second pane fills
    /// the split. The first pane's content stays mounted, so it keeps its
    /// state, and showing the pane again puts the divider back at the ratio.
    /// Collapsing both panes shows neither.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::Direction;
    /// use smudge_core::widget::panel;
    /// use smudge_widgets::{SplitExt, split};
    ///
    /// let sidebar_open = RwSignal::new(true);
    /// let shown = sidebar_open.clone();
    /// let view = split(Direction::Row, panel(), panel())
    ///     .collapse_first(move || !shown.get());
    /// ```
    fn collapse_first(self, collapsed: impl Into<Value<bool>>) -> Self;

    /// Collapses the second pane while `collapsed` reads `true`, as
    /// [`SplitExt::collapse_first`] collapses the first, so the first pane
    /// fills the split.
    fn collapse_second(self, collapsed: impl Into<Value<bool>>) -> Self;
}

/// The key of a split's ratio binding.
struct RatioKey;

/// The key of a split's first minimum binding.
struct MinFirstKey;

/// The key of a split's second minimum binding.
struct MinSecondKey;

/// The key of a split's first collapse binding.
struct CollapseFirstKey;

/// The key of a split's second collapse binding.
struct CollapseSecondKey;

impl SplitExt for Element<Split> {
    fn ratio(self, ratio: RwSignal<f32>) -> Self {
        self.bind(RatioKey, Value::Static(ratio), use_ratio)
    }

    fn min_first(self, length: f32) -> Self {
        self.bind(MinFirstKey, Value::Static(length), set_min_first)
    }

    fn min_second(self, length: f32) -> Self {
        self.bind(MinSecondKey, Value::Static(length), set_min_second)
    }

    fn collapse_first(self, collapsed: impl Into<Value<bool>>) -> Self {
        self.bind(CollapseFirstKey, collapsed.into(), set_collapsed_first)
    }

    fn collapse_second(self, collapsed: impl Into<Value<bool>>) -> Self {
        self.bind(CollapseSecondKey, collapsed.into(), set_collapsed_second)
    }
}

/// Makes the split read and write `ratio`, and go back to its present value
/// on a double click.
fn use_ratio(split: &mut Split, ratio: RwSignal<f32>) -> Dirty {
    split.state.initial.set(ratio.read(|value| *value));
    split.state.ratio.set(ratio);
    Dirty::Clean
}

/// Sets the first pane's minimum length.
fn set_min_first(split: &mut Split, length: f32) -> Dirty {
    split.state.min_first.set(length.max(0.0));
    Dirty::Clean
}

/// Sets the second pane's minimum length.
fn set_min_second(split: &mut Split, length: f32) -> Dirty {
    split.state.min_second.set(length.max(0.0));
    Dirty::Clean
}

/// Collapses or shows the first pane.
fn set_collapsed_first(split: &mut Split, collapsed: bool) -> Dirty {
    split.state.grab.set(None);
    split.state.collapsed_first.set(collapsed);
    Dirty::Clean
}

/// Collapses or shows the second pane.
fn set_collapsed_second(split: &mut Split, collapsed: bool) -> Dirty {
    split.state.grab.set(None);
    split.state.collapsed_second.set(collapsed);
    Dirty::Clean
}
