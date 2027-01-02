//! The retained widget tree.
//!
//! The tree stores one node per widget, keyed by a generational
//! [`WidgetId`] that stays valid for the node's lifetime. It keeps its own
//! parent and child links in step with the layout engine's tree, gives every
//! node a reactive owner, and records how much of each node is out of date.
//!
//! The tree is the only owner of widget state. Effects never hold a reference
//! to it: a binding pushes an update onto a queue and the frame drains that
//! queue, so every mutation of the tree happens in one place and in one order.

use crate::sort::sort_by_key;
use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::rc::{Rc, Weak};

use slotmap::{Key, SlotMap, new_key_type};
use web_time::Instant;

use crate::animation::{ClipCorners, ClipSource, Presence, Spring, Transition};
use crate::damage::DamageAccumulator;
use crate::editor::EditorBook;
use crate::element::{FocusTarget, GestureOrder, PreparationFlag};
use crate::geometry::{Color, Corners, Point, Rect, Size};
use crate::moves::Scroll;
use crate::paint::{ExternalTable, PaintOp, Shift};
use crate::reactive::runtime::OwnerData;
use crate::reactive::{Owner, RwSignal};
use crate::semantics::{
    A11yChanges, Announcement, Checked, Role, Semantics, SemanticsNode, SortDirection, ValueRange,
};
use crate::style::Length;
use crate::style::{
    ComputedText, Direction, Display, Edges, FontSize, LayoutProps, Moved, PaintProps, Position,
    PropSet, Style, StyleField, WritingDirection,
};
use crate::text::TextScale;
use crate::theme::{ColorScheme, Theme};
use crate::tree::display_list_pass::Pieces;
use crate::variants::{Variants, resolve};
use crate::widget::{AvailableSpace, MeasureInput, Widget};

#[cfg(not(target_arch = "wasm32"))]
#[path = "beside.rs"]
pub(crate) mod beside;
#[cfg(not(target_arch = "wasm32"))]
#[path = "carried.rs"]
mod carried;
#[path = "tree_cascade.rs"]
mod cascade;
#[path = "container.rs"]
pub(crate) mod container;
#[path = "display_list_pass.rs"]
mod display_list_pass;
#[path = "tree_editor.rs"]
mod editor;
#[path = "ends.rs"]
mod ends;
#[path = "focus.rs"]
pub(crate) mod focus;
#[cfg(not(target_arch = "wasm32"))]
#[path = "framing.rs"]
mod framing;
#[path = "interaction.rs"]
pub(crate) mod interaction;
#[path = "layout.rs"]
mod layout;
#[path = "overlay.rs"]
pub(crate) mod overlay;
#[path = "paint_pass.rs"]
pub(crate) mod paint_pass;
#[path = "picture.rs"]
pub(crate) mod picture;
#[path = "retained.rs"]
mod retained;
#[path = "sheet.rs"]
mod sheet;
#[path = "sticky.rs"]
pub(crate) mod sticky;
#[path = "touch.rs"]
pub(crate) mod touch;
#[cfg(feature = "devtools")]
#[path = "tree_inspect.rs"]
mod tree_inspect;
#[path = "turned.rs"]
mod turned;

use self::interaction::{Handlers, HoverRegionSample, Interaction, PendingPressHover};

new_key_type! {
    /// Identifies one node in the widget tree.
    ///
    /// The id stays valid for as long as the node lives and is never reused for
    /// a different node, so an id whose node was removed refers to nothing.
    /// Every operation that takes one reports that rather than acting on
    /// another node.
    pub struct WidgetId;
}

impl WidgetId {
    /// Returns the raw representation of the id.
    ///
    /// An accessibility backend identifies its nodes by `u64`, so the
    /// projection maps ids through this conversion. The raw value of two
    /// live ids is always different, and a value this tree never handed out
    /// restores to an id that names no node.
    pub fn as_u64(self) -> u64 {
        self.data().as_ffi()
    }

    /// Restores the id that [`WidgetId::as_u64`] encoded.
    ///
    /// An id whose node was removed already, or one that names no node at
    /// all, is a no-op everywhere the tree takes it.
    pub fn from_u64(raw: u64) -> WidgetId {
        WidgetId(slotmap::KeyData::from_ffi(raw))
    }
}

/// How much of a node is out of date.
///
/// The variants are ordered, and [`Dirty::Layout`] implies [`Dirty::Paint`]. A
/// node's flag only ever rises within a frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dirty {
    /// Nothing about the node changed since the last frame.
    Clean,
    /// The node's paint output must be regenerated. Its layout is current.
    Paint,
    /// The node must be laid out again, which repaints it as well.
    Layout,
}

/// The bounds a node painted in the last frame, and the clip it painted under.
///
/// The bounds are the union of the node's paint operation bounds before
/// clipping, in the paint coordinates the node painted at, which are its
/// window coordinates translated by `shift`. The clip is kept beside them,
/// because damage converts the two to physical pixels separately: a pixel
/// that a clip edge only partly covers is still drawn, and clipping the
/// bounds in logical space first would miss it. The operations a node draws
/// inside its border keep a union of their own, with the rectangle inside the
/// border they are clipped to, both in the same paint coordinates.
#[derive(Copy, Clone, Debug, PartialEq)]
struct PaintedBounds {
    /// The union of the node's paint operation bounds, before clipping.
    bounds: Rect,
    /// The union of the bounds of the operations the node draws inside its
    /// border, before clipping.
    inner: Rect,
    /// The node's rectangle inside its border, which `inner` is clipped to
    /// within `clip`, in paint coordinates like `bounds` and `inner`, while
    /// `clip` is in window coordinates.
    inside: Rect,
    /// The rectangle the node's subtree was clipped to, in window coordinates.
    clip: Rect,
    /// The paint shift the bounds are relative to, so damage can turn them
    /// back into window coordinates.
    shift: Shift,
    /// What the node painted on.
    canvas: picture::Canvas,
    /// The plane of a transform that the clip lies on and that the shift leads
    /// to, or 0 for the window.
    plane: u16,
}

impl PaintedBounds {
    /// Adds every pixel these bounds may have drawn to `damage`, moved by `by`.
    fn damage(&self, damage: &mut DamageAccumulator, by: Point) {
        let shown = |rect| self.shift.rect(rect).translated(by);
        let clip = self.clip.translated(by);
        damage.add_clipped(shown(self.bounds), clip);
        damage.add_clipped_inside(shown(self.inner), clip, shown(self.inside));
    }

    /// Returns whether any of these bounds reaches the clip, or comes within
    /// `room` of it. Two pixels of room hold every pixel that they damage.
    fn near_clip(&self, room: f32) -> bool {
        let (clip, by) = (self.clip, self.shift.point(Point::default()));
        let far = (by.x.abs() + by.y.abs()) * f32::EPSILON;
        let room = room + 2.0 * far;
        let near = |rect: Rect| {
            rect.x0 + by.x <= clip.x1 + room
                && rect.x1 + by.x >= clip.x0 - room
                && rect.y0 + by.y <= clip.y1 + room
                && rect.y1 + by.y >= clip.y0 - room
        };
        near(self.bounds) || (!self.inner.is_empty() && near(self.inner))
    }

    /// Returns whether any of these bounds shows inside the clip.
    fn shows(&self) -> bool {
        let shown = |rect, clip| !self.shift.rect(rect).intersect(clip).is_empty();
        let inside = self.shift.rect(self.inside).intersect(self.clip);
        shown(self.bounds, self.clip) || shown(self.inner, inside)
    }
}

/// How many measure answers a node keeps between layout marks, which covers
/// the distinct inputs a leaf inside several nested flex containers is
/// offered in one pass.
const MEASURES_KEPT: usize = 16;

/// The width that `input` offers a widget, or `None` when it has no limit.
fn offered_width(input: MeasureInput) -> Option<f32> {
    input.known_width.or(match input.available_width {
        AvailableSpace::Definite(offered) => Some(offered),
        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
    })
}

/// Whether `input` asks only how narrow a widget can be, which leaves its
/// lines as they are.
fn asks_for_smallest(input: MeasureInput) -> bool {
    input.known_width.is_none() && input.available_width == AvailableSpace::MinContent
}

/// How far a widget's last measured width may sit from the width it was
/// laid out at before [`Node::settle_measure`] asks it again, which is what
/// adding and subtracting the widths around it can take away.
const SETTLE_SLACK: f32 = 0.01;

/// An external clip change that may need a stationary pointer retest on settlement.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipRetest {
    Idle,
    Direction,
    DirectionChanged,
    Eligibility,
    EligibilityChanged,
}

impl ClipRetest {
    fn is_eligibility(self) -> bool {
        matches!(self, Self::Eligibility | Self::EligibilityChanged)
    }

    fn changed(self) -> Self {
        match self {
            Self::Idle => Self::Idle,
            Self::Direction | Self::DirectionChanged => Self::DirectionChanged,
            Self::Eligibility | Self::EligibilityChanged => Self::EligibilityChanged,
        }
    }
}

/// Accessibility work since this widget was first marked.
struct PendingA11y {
    /// Membership resolved for delivery in the current batch.
    resolved: Option<bool>,
    /// An unprojected widget can change its projected parent's bounds or children.
    affects_parent: bool,
}

/// Clears a batch and keeps its storage. Removing sparse entries by ID
/// avoids clearing a large table for a single mark after a full batch.
fn clear_a11y_batch<V>(entries: &mut HashMap<WidgetId, V>, ids: &mut Vec<WidgetId>) {
    if ids.len() < entries.capacity() / 4 {
        for id in ids.drain(..) {
            entries.remove(&id);
        }
    } else {
        entries.clear();
        ids.clear();
    }
}

/// One widget and everything the frame needs to know about it.
struct Node {
    /// The widget this node owns.
    widget: Box<dyn Widget>,
    /// The node this one is a child of, or `None` for the root.
    parent: Option<WidgetId>,
    /// The node's children, in paint order.
    children: Vec<WidgetId>,
    /// The node's base style, written by the element's builders and their
    /// bindings.
    base: Style,
    /// Which base style fields are actually set inline.
    inline_fields: PropSet,
    /// The style layout and paint read, with the patches of the active
    /// interaction states applied over the base style.
    resolved: Style,
    /// The inherited text used by measurement and this frame's paint.
    text: ComputedText,
    /// The font size the style names, before the person's text scale, which
    /// descendants inherit.
    font_size: f32,
    /// Whether the padding grows by what the system covers of the window.
    clears_covered: bool,
    /// Whether paint consulted [`crate::widget::PaintCx::text`].
    uses_text: bool,
    /// Whether the winning token is unresolved in its defining scope.
    missing_text: bool,
    /// The direction explicitly set on this node, if any.
    writing_direction: Option<WritingDirection>,
    /// The direction after inheriting from the parent or application.
    resolved_direction: WritingDirection,
    /// The style patches per interaction state, when the element declared
    /// any. Without patches the resolved style tracks the base style.
    variants: Option<Rc<Variants>>,
    /// Whether the widget's last paint resolved a value from the theme, so a
    /// theme switch repaints the node.
    uses_tokens: bool,
    theme: Theme,
    /// The node's id in the layout engine's tree.
    taffy: taffy::NodeId,
    /// The box the last layout pass gave the node, on whole pixels and with
    /// every length finite.
    layout: taffy::Layout,
    /// Where the last layout pass put the top of a flowing child of a pinning
    /// column before rounding. It is not a number for other nodes.
    top: f64,
    /// The sizes the widget answered measure calls with since the node was
    /// last marked for layout, keyed on the whole [`MeasureInput`].
    ///
    /// The layout engine keeps a cache of its own, but it keys a leaf's
    /// final layout on its parent's size and holds fewer entries than
    /// nested containers ask for in one pass, so without these answers
    /// every leaf of a growing column would measure again on every pass.
    /// A widget measures the same size for the same input until it is
    /// marked, so an answer stays valid until then. At most
    /// [`MEASURES_KEPT`] are kept, the oldest replaced first, and nothing is
    /// allocated until the engine first measures the node.
    measures: Vec<(MeasureInput, Option<Size>)>,
    /// Whether the widget was asked for another width, or gave another size,
    /// than before since the last layout pass ended, so the lines it holds may
    /// not be those it painted.
    broke_again: bool,
    /// Whether an answer was dropped from [`Node::measures`] since the last
    /// layout mark, so the layout engine may rest on one that is gone.
    forgot_measure: bool,
    /// Whether the node waits in [`WidgetTree::unmeasured`].
    unmeasured: bool,
    /// The reactive owner that every binding of this node runs under.
    ///
    /// Cleaning the owner up stops the node's bindings, so removal cleans it
    /// up and nothing else has to track binding handles.
    owner: Owner,
    /// How much of the node is out of date.
    dirty: Dirty,
    /// The node's absolute rectangle, set by the walk that computes absolute
    /// rectangles, which the layout pass and a scroll offset change run.
    rect: Rect,
    /// The node's content box: its rectangle inside the border and the
    /// padding, set by the same walk.
    content: Rect,
    /// The translation between the node's window coordinates and its paint
    /// coordinates, which is the sum of the scroll offsets that move it and
    /// the place of the pinned row it is in.
    ///
    /// The walk that computes absolute rectangles maintains it: a flowing
    /// child adds the scroll offset of its parent to the parent's shift, and
    /// its own top too when the parent pins a child, and an absolutely
    /// positioned child inherits the parent's shift. The paint
    /// pass stores operations and painted bounds in paint coordinates, which
    /// lets a scroll move content by changing offsets alone: the display list
    /// wraps the moved children in an offset scope instead of repainting
    /// them, and damage translates the bounds back with the shift.
    paint_shift: Shift,
    /// What the node shows in, set by the same walk.
    canvas: picture::Canvas,
    /// The plane that the rectangles of the node lie on, set by the same walk, or
    /// 0 for the window. A node with a transform has the one that it opens.
    plane: u16,
    /// The node's rectangle in paint coordinates, `rect` translated by
    /// `paint_shift`.
    ///
    /// The walk computes it from the layout without the scroll offsets, so a
    /// scroll leaves it exactly as it was and the walk can tell a node that
    /// only scrolled from one that has to paint again.
    paint_rect: Rect,
    /// The node's content box in paint coordinates, `content` translated by
    /// `paint_shift`.
    paint_content: Rect,
    /// The rectangle the node's subtree is clipped to, set by the same walk.
    clip: Rect,
    /// The translation applied to the node's flowing children after layout,
    /// outside the layout engine. It is how a scroll view moves its content:
    /// the walk that computes absolute rectangles adds it to the paint shift
    /// of every child that stays in the flow, which moves the child's window
    /// rectangle by minus the offset, and [`WidgetTree::set_scroll_offset`]
    /// re-runs that walk for the subtree alone. An absolutely positioned
    /// child is left where its insets place it.
    scroll_offset: Point,
    /// The signal that pins the node's scroll offset to the end of its
    /// flowing content while it reads `true`, set by the element's builders.
    /// While it does, [`WidgetTree::layout_round`] pins the offset after each pass;
    /// see the resolution in the layout pass module.
    follow: Option<RwSignal<bool>>,
    /// The flowing child the node keeps in place, by index, and how far
    /// below the top of its content box, set by the element's builders.
    /// [`WidgetTree::layout_round`] applies it after each pass.
    pin: Option<(usize, f32)>,
    /// Whether a child of the node can stick to an edge of a scroll view, and so
    /// paints above the others.
    lifts: bool,
    /// The node's interaction state: hovered, pressed, disabled and focus.
    interaction: Interaction,
    /// The cursor the node's element set for the pointer over it, or `None`
    /// when the node leaves the choice to an ancestor or the platform.
    cursor: Option<crate::window::Cursor>,
    /// The input handlers the node owns, set by its element's builders.
    handlers: Handlers,
    /// The role the element's builders set for the accessibility projection,
    /// which overrides the role the widget reports.
    a11y_role: Option<Role>,
    /// Membership in the last acknowledged accessibility update.
    projected: Option<bool>,
    /// The accessible label the element's builders set, which overrides the
    /// label the widget reports.
    a11y_label: Option<String>,
    /// The checked state the element's builders set, which overrides the
    /// state the widget reports.
    a11y_checked: Option<Checked>,
    /// The description, value and picked state the element set, which
    /// override the widget's, boxed since few nodes set any.
    a11y_extra: Option<Box<A11yExtra>>,
    /// The value and range the element's builders set, which override the
    /// range the widget reports. Boxed, since few nodes have one.
    a11y_range: Option<Box<ValueRange>>,
    /// The place in a set the element's builders set, which overrides the
    /// place the widget reports.
    a11y_position: Option<usize>,
    /// The size of the set the element's builders set, which overrides the
    /// size the widget reports.
    a11y_set_size: Option<usize>,
    /// The heading level the element's builders set, which overrides the
    /// level the widget reports.
    a11y_level: Option<usize>,
    /// Where the node's element was created, for the devtools.
    #[cfg(feature = "devtools")]
    created_at: Option<&'static std::panic::Location<'static>>,
    /// The node's cached paint output, filled by the paint pass.
    ops: Vec<PaintOp>,
    /// The node's cached paint output that draws inside its border, clipped
    /// to it, filled by the paint pass from [`Widget::paint_inside`].
    inner_ops: Vec<PaintOp>,
    /// The radii of the rounded clip the node puts around its children,
    /// inside its border, or zero when it clips them to a rectangle or does
    /// not clip them. The paint pass resolves them.
    clip_radii: Corners,
    /// Reconcile stationary pointer state once an external clip change settles.
    clip_retest: Cell<ClipRetest>,
    eligibility_clip_corners: Cell<ClipCorners>,
    /// The bounds the node painted last frame and the clip it painted under.
    painted: Option<PaintedBounds>,
    /// What [`WidgetTree::extent`] returned last. It starts at a number that is
    /// not one while something the answer depends on has changed since.
    extent: Cell<Rect>,
    /// Whether the widget reported motion at its last paint while nothing
    /// it painted showed, so it asked for no frames, and a move that shows
    /// it again repaints it.
    stalled: bool,
    /// The springs that move the node's paint props, when its element asked
    /// for a transition.
    transition: Option<Box<Transition>>,
    /// The opacity the node's subtree was last drawn at, which the paint
    /// pass keeps and the display list reads.
    opacity: f32,
    /// How the node fades in and out, when its element asked for it.
    presence: Option<Box<Presence>>,
    /// What the node needs back if its exit is cancelled, and the owner its
    /// removal cleans up, while it fades out of a parent that removed it.
    exit: Option<Box<Exit>>,
}

impl Node {
    /// Returns whether the node takes a place in the flow of its parent.
    fn flows(&self) -> bool {
        let layout = &self.resolved.layout;
        layout.position != Position::Absolute && !layout.hidden
    }

    /// Queries a mounted widget with its owner supplying app services.
    fn with_widget<R>(&self, query: impl FnOnce(&dyn Widget) -> R) -> R {
        self.owner.with(|| query(self.widget.as_ref()))
    }

    fn arm_direction_clip_retest(&self) {
        let phase = match self.clip_retest.get() {
            ClipRetest::DirectionChanged | ClipRetest::EligibilityChanged => {
                ClipRetest::DirectionChanged
            }
            _ => ClipRetest::Direction,
        };
        self.clip_retest.set(phase);
        self.eligibility_clip_corners.set(ClipCorners::default());
    }

    fn keep_eligibility_clip_corners(&self, corners: ClipCorners) {
        self.eligibility_clip_corners.set(corners);
        if corners.is_empty() {
            if self.clip_retest.get().is_eligibility() {
                self.clip_retest.set(ClipRetest::Idle);
            }
        } else if self.clip_retest.get() == ClipRetest::Idle {
            self.clip_retest.set(ClipRetest::Eligibility);
        }
    }

    fn can_watch_clip(&self) -> bool {
        !self.clip.is_empty() && self.clips_children()
    }

    fn clips_children(&self) -> bool {
        !self.withdrawn() && !self.children.is_empty() && self.resolved.layout.overflow.clips()
    }

    /// Returns the widget's size for `input`, asking the widget only when it
    /// gave no answer for an equal input since the node's last layout mark. An
    /// answer from before counts as one of the `hits`.
    fn measure(&mut self, input: MeasureInput, hits: &mut u32) -> Option<Size> {
        if let Some((_, size)) = self.measures.iter().find(|(kept, _)| *kept == input) {
            *hits += 1;
            return *size;
        }
        self.measure_fresh(input)
    }

    /// Asks the widget for `input` and keeps its answer, replacing the
    /// oldest when [`MEASURES_KEPT`] are kept.
    fn measure_fresh(&mut self, input: MeasureInput) -> Option<Size> {
        let size = self.owner.with(|| self.widget.measure(input));
        if !asks_for_smallest(input) {
            let before = self
                .measures
                .iter()
                .rfind(|(kept, _)| !asks_for_smallest(*kept));
            self.broke_again |= before.is_some_and(|&(kept, before)| {
                size != before || (size.is_some() && offered_width(kept) != offered_width(input))
            });
        }
        self.measures.retain(|(kept, _)| *kept != input);
        if self.measures.len() == MEASURES_KEPT {
            self.measures.remove(0);
            self.forgot_measure = true;
        }
        self.measures.push((input, size));
        size
    }

    /// Whether every answer the layout engine rests on can be asked for again.
    fn can_compare_measures(&self) -> bool {
        !self.forgot_measure
            && !self.measures.is_empty()
            && self.with_widget(|widget| widget.layout_mark_keeps_size_if_measure_does())
    }

    /// Asks the widget again for every kept input, in the order they were
    /// kept, and returns whether each answer is the one it gave before.
    fn measures_the_same(&mut self) -> bool {
        let bits = |size: Option<Size>| size.map(|at| (at.width.to_bits(), at.height.to_bits()));
        let Node {
            owner,
            widget,
            measures,
            ..
        } = self;
        owner.with(|| {
            measures
                .iter()
                .all(|&(input, before)| bits(widget.measure(input)) == bits(before))
        })
    }

    /// Sets aside the answers of the widget, and what they left in it where a
    /// window has `shown` that.
    fn set_measures_aside(&mut self, shown: bool) -> MeasuresAside {
        MeasuresAside {
            answers: std::mem::take(&mut self.measures),
            widget: shown
                .then(|| self.owner.with(|| self.widget.set_measured_aside()))
                .flatten(),
        }
    }

    /// Goes back to what [`Node::set_measures_aside`] returned. A widget that
    /// kept nothing itself is asked the same once more.
    fn restore_measures(&mut self, aside: MeasuresAside) {
        if let Some(kept) = aside.widget {
            self.owner.with(|| self.widget.restore_measured(kept));
        } else if !self.measures.is_empty() {
            for (input, _) in &aside.answers {
                self.owner.with(|| self.widget.measure(*input));
            }
        }
        self.measures = aside.answers;
        self.broke_again = false;
    }

    /// Measures the widget again at the width its content box was laid
    /// out at, when its last measure no longer fits that width.
    ///
    /// A widget such as a label paints the lines of its last measure. The
    /// layout engine's caches, and [`Node::measures`], can settle a pass
    /// without asking the widget for its final width, so a probe at
    /// another width would otherwise decide what it paints. The last
    /// answer is stale when it is wider than the content box, or when it
    /// was offered less width than the box has, by more than
    /// [`SETTLE_SLACK`]. An answer to [`AvailableSpace::MinContent`] tells
    /// nothing about the lines, because a label keeps those of the answer
    /// before it.
    ///
    /// `exact` is the width of the content box before rounding, which the
    /// widget is offered, because the rounded one can be too narrow for a
    /// line that fits.
    ///
    /// Returns whether the widget repaints: it was asked again here, or the
    /// pass asked it for other lines although nothing marked it.
    fn settle_measure(&mut self, exact: f32) -> bool {
        let asked = self.measure_final_width(exact);
        let broke_again = std::mem::take(&mut self.broke_again);
        asked || (broke_again && self.dirty == Dirty::Clean)
    }

    /// Asks the widget for `exact` when its last answer does not fit there,
    /// and returns whether it did.
    fn measure_final_width(&mut self, exact: f32) -> bool {
        let Some(&(last, size)) = self.measures.last() else {
            return false;
        };
        if self.content.width() <= 0.0 {
            return false;
        }
        let offered = offered_width(last);
        let too_wide = size.is_some_and(|size| size.width > exact + SETTLE_SLACK);
        let too_narrow = offered.is_some_and(|offered| offered < exact - SETTLE_SLACK);
        if !too_wide && !too_narrow && !asks_for_smallest(last) {
            return false;
        }
        self.measure_fresh(MeasureInput {
            known_width: None,
            known_height: None,
            available_width: AvailableSpace::Definite(exact),
            available_height: last.available_height,
            scale: last.scale,
        });
        true
    }

    /// Whether the node and its subtree are out of the interface: hidden,
    /// or fading out of a parent that removed it. Such a subtree takes no
    /// input, holds no focus, and is left out of the accessibility
    /// projection.
    fn withdrawn(&self) -> bool {
        #[cfg(test)]
        tests::PRESENCE_CHECKS.set(tests::PRESENCE_CHECKS.get() + 1);
        self.resolved.layout.hidden || self.exit.is_some()
    }

    /// Whether the node's rectangle or what it painted last shows inside
    /// its clip. Only a node that shows asks for the frames its motion
    /// needs, and the rectangle keeps a node in view asking while its
    /// drawing passes out of the clip and back.
    fn shows(&self) -> bool {
        !self.rect.intersect(self.clip).is_empty()
            || self.painted.as_ref().is_some_and(PaintedBounds::shows)
    }
}

/// The accessibility state an element sets that few nodes have.
#[derive(Default)]
struct A11yExtra {
    /// An accessible name for a widget that does not report one.
    default_label: Option<String>,
    /// The description set by the element.
    description: Option<String>,
    /// Whether the description yields to one the widget reports.
    description_is_default: bool,
    /// The value, which overrides the widget's.
    value: Option<String>,
    /// Whether the node is the picked choice of its set.
    selected: Option<bool>,
    /// Whether what the node opens is open.
    expanded: Option<bool>,
    /// The row's place from zero in the table it belongs to, for a row or
    /// a cell of one.
    row_index: Option<usize>,
    /// The cell's column from zero in the table it belongs to.
    column_index: Option<usize>,
    /// How many rows the table the node holds has, the ones not mounted
    /// included.
    row_count: Option<usize>,
    /// How many columns the table the node holds has.
    column_count: Option<usize>,
    /// The way the column the node names sorts its column, where an inner
    /// `None` clears the one the widget reports.
    sort_direction: Option<Option<SortDirection>>,
}

/// A node fading out of a parent that removed it.
struct Exit {
    /// The owner of what the node's build created, cleaned up when the node
    /// is finally removed.
    owner: Owner,
    /// Whether a stylesheet alone asked for the fade, so a node that comes
    /// back is built again as it is without the fade.
    rebuilds: bool,
}

/// Returns whether two child lists that hold the same nodes in a different
/// relative order restack any pair of them.
///
/// Children one list gained or lost are skipped: a mount and a removal move
/// nothing that stayed, so their damage comes from the nodes themselves. Two
/// survivors that traded places can overlap, and no rectangle or dirty flag
/// announces the pixels they now share in the other order.
fn children_differ_in_order(before: &[WidgetId], after: &[WidgetId]) -> bool {
    let kept_after: HashSet<WidgetId> = after.iter().copied().collect();
    let kept_before: HashSet<WidgetId> = before.iter().copied().collect();
    let survivors_of_before: Vec<WidgetId> = before
        .iter()
        .filter(|id| kept_after.contains(id))
        .copied()
        .collect();
    let survivors_of_after: Vec<WidgetId> = after
        .iter()
        .filter(|id| kept_before.contains(id))
        .copied()
        .collect();
    survivors_of_before != survivors_of_after
}

/// Returns the part of `rect` that shows inside `clip`, or `None` when that is
/// nothing but the error of adding a place to a scroll.
fn visible_part(rect: Rect, clip: Rect) -> Option<Rect> {
    if rect.is_empty() {
        return clip.contains(rect.origin()).then_some(rect);
    }
    let part = rect.intersect(clip);
    let least = |whole: f32| whole.min(0.01);
    let shows = part.width() >= least(rect.width()) && part.height() >= least(rect.height());
    (shows && !part.is_empty()).then_some(part)
}

/// How many pending accessibility changes the tree queues before the next
/// projection rebuilds from scratch instead.
const A11Y_DIRTY_CAP: usize = 4096;

/// An ordinary focusable node or one indexed stop of a widget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FocusPoint {
    pub(crate) id: WidgetId,
    pub(crate) stop: Option<usize>,
}

impl FocusPoint {
    fn node(id: WidgetId) -> Self {
        Self { id, stop: None }
    }

    fn indexed(id: WidgetId, stop: usize) -> Self {
        Self {
            id,
            stop: Some(stop),
        }
    }
}

/// A mounted focus trap, and the focus to restore when it ends.
#[derive(Clone, Copy)]
struct FocusTrap {
    /// The node whose subtree keeps the keyboard.
    node: WidgetId,
    /// The node that held the focus when the trap last became able to hold
    /// it, by mounting visible or by showing again.
    restore: Option<FocusPoint>,
    /// Whether the trap could hold the focus when it was last looked at, so
    /// a change between showing and hiding is seen once.
    active: bool,
}

#[derive(Default)]
struct HoverClipRoots {
    first: Option<WidgetId>,
    more: HashSet<WidgetId>,
}

impl HoverClipRoots {
    fn insert(&mut self, id: WidgetId) {
        if let Some(first) = self.first {
            if first != id {
                self.more.insert(id);
            }
        } else {
            self.first = Some(id);
        }
    }

    fn remove(&mut self, id: WidgetId) {
        if self.first == Some(id) {
            self.first = self.more.iter().next().copied();
            if let Some(first) = self.first {
                self.more.remove(&first);
            }
        } else {
            self.more.remove(&id);
        }
    }

    fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    fn clear(&mut self) {
        self.first = None;
        self.more.clear();
    }

    fn contains(&self, id: WidgetId) -> bool {
        self.first == Some(id) || self.more.contains(&id)
    }

    fn ids(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.first.into_iter().chain(self.more.iter().copied())
    }
}

#[derive(Default)]
struct HoverResponseChanges {
    raw: HoverClipRoots,
    raised: HoverClipRoots,
    responders: HoverClipRoots,
    recheck_cached: bool,
}

impl HoverResponseChanges {
    fn is_empty(&self) -> bool {
        !self.has_physical_changes() && !self.has_semantic_changes()
    }

    fn has_physical_changes(&self) -> bool {
        !self.raw.is_empty() || !self.raised.is_empty()
    }

    fn has_semantic_changes(&self) -> bool {
        self.recheck_cached || !self.responders.is_empty()
    }

    fn insert_disabled(&mut self, id: WidgetId) {
        self.raw.insert(id);
        self.responders.insert(id);
    }

    fn remove(&mut self, id: WidgetId) {
        self.raw.remove(id);
        self.raised.remove(id);
        self.responders.remove(id);
    }

    fn clear(&mut self) {
        self.raw.clear();
        self.raised.clear();
        self.responders.clear();
        self.recheck_cached = false;
    }
}

#[derive(Default)]
struct ClipCauses(HashMap<WidgetId, ClipCorners>);

impl ClipCauses {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn clear(&mut self) {
        self.0.clear();
    }

    fn get(&self, id: WidgetId) -> ClipCorners {
        self.0.get(&id).copied().unwrap_or_default()
    }

    fn insert(&mut self, id: WidgetId, corners: ClipCorners) {
        if !corners.is_empty() {
            let entry = self.0.entry(id).or_default();
            *entry = entry.union(corners);
        }
    }

    fn remove(&mut self, id: WidgetId) -> ClipCorners {
        self.0.remove(&id).unwrap_or_default()
    }

    fn forget(&mut self, id: WidgetId, corners: ClipCorners) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.0.entry(id) {
            let remaining = entry.get().without(corners);
            if remaining.is_empty() {
                entry.remove();
            } else {
                entry.insert(remaining);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct UnacknowledgedClip {
    corners: ClipCorners,
    radii: Corners,
}

impl UnacknowledgedClip {
    fn record(
        samples: &mut HashMap<WidgetId, Self>,
        id: WidgetId,
        corners: ClipCorners,
        radii: Corners,
    ) {
        if !corners.is_empty() {
            let previous = samples.entry(id).or_insert(Self {
                corners: ClipCorners::default(),
                radii,
            });
            previous.radii = previous.corners.select(previous.radii, radii);
            previous.corners = previous.corners.union(corners);
        }
    }

    fn forget(samples: &mut HashMap<WidgetId, Self>, id: WidgetId, corners: ClipCorners) {
        if let std::collections::hash_map::Entry::Occupied(mut previous) = samples.entry(id) {
            previous.get_mut().corners = previous.get().corners.without(corners);
            if previous.get().corners.is_empty() {
                previous.remove();
            }
        }
    }
}

struct PendingClipSources {
    before: Corners,
    seen: ClipCorners,
    ordinary: ClipCorners,
    resting: ClipCorners,
}

impl PendingClipSources {
    fn record(&mut self, changed: ClipCorners, before: Corners, source: ClipSource) {
        self.before = self.seen.select(self.before, before);
        self.seen = self.seen.union(changed);
        self.ordinary = if source == ClipSource::External {
            self.ordinary.without(changed)
        } else {
            self.ordinary.union(changed)
        };
        self.resting = if source == ClipSource::HoverResting {
            self.resting.union(changed)
        } else {
            self.resting.without(changed)
        };
    }
}

fn retain_inset_clip_outer(
    samples: &mut HashMap<WidgetId, Corners>,
    id: WidgetId,
    outer: Corners,
    inner: Corners,
) {
    if outer != inner {
        samples.insert(id, outer);
    } else if !samples.is_empty() {
        samples.remove(&id);
    }
}

#[derive(Clone, Copy)]
struct ClipFootprint {
    inside: Rect,
    radii: Corners,
}

struct HoverClipSample {
    id: WidgetId,
    footprint: ClipFootprint,
    arm: ClipCorners,
}

impl ClipFootprint {
    fn contains(self, point: Point) -> bool {
        self.inside.contains(point) && interaction::inside_rounded(self.inside, self.radii, point)
    }

    fn crossed(self, next: Self, point: Point, corners: ClipCorners) -> bool {
        let before = Self {
            radii: corners.select(self.radii, next.radii),
            ..self
        };
        before.contains(point) != next.contains(point)
    }
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
enum HoverRetarget {
    #[default]
    None,
    Layout,
    Removed,
    Pointer,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum EarlyRelease {
    #[default]
    None,
    Claimed,
    Cancelled,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum PointerPresence {
    #[default]
    Unreported,
    Inside,
    Outside,
}

pub(crate) enum RevealCandidate {
    Fixed(Rect),
    Measured {
        caret: bool,
        query: Box<RevealQuery>,
        origin: Option<RevealOrigin>,
    },
}

pub(crate) struct RevealOrigin {
    owner: Weak<OwnerData>,
    view: Option<WidgetId>,
}

type RevealPreparation = (
    GestureOrder,
    PreparationFlag,
    RevealOrigin,
    Box<dyn FnOnce() -> bool>,
);
type RevealQuery = dyn Fn(&dyn Widget, f32) -> Option<Rect>;

#[derive(Clone, Copy, Default, PartialEq)]
struct RevealDistance {
    /// Scroll distance still needed through the containing views on each axis.
    clipped: Point,
    /// The part of that distance beyond those views' current scroll limits.
    beyond: Point,
}

#[derive(Default)]
enum MeasuredBounds {
    #[default]
    Pending,
    Applied {
        rect: Rect,
        /// An enclosing offset changed after delivery, possibly moving a viewport.
        moved: bool,
        /// Some requested movement exceeded a limit or a binding rejected it.
        partial: bool,
    },
    /// A layout after delivery invalidated the bounds used for it.
    Reflowed,
}

struct ViewScroll {
    view: WidgetId,
    /// Limit at the paint preceding this attempt, retained across bound writes.
    painted_limit: Option<Point>,
    /// Expected local offset after accounting for clamps and reveals.
    offset: Point,
    /// Expected translation through this view and its flowing descendants.
    shift: Point,
    /// Combined positions of the pinned rows inside this view.
    rows: f32,
}

#[derive(Default)]
pub(crate) struct MeasuredReveal {
    /// Origin carried from preparation until the last delivery attempt.
    origin: Option<RevealOrigin>,
    /// Height of the containing pinned row or widget at the previous paint.
    previous_height: f32,
    /// Bounds used for this frame's delivery, in widget coordinates.
    bounds: MeasuredBounds,
    /// Last settled scroll translation and shortest observed distances.
    last: Option<(Point, RevealDistance)>,
    /// Scroll translations before a bound offset change or a retry across paint.
    views: Vec<ViewScroll>,
    /// Whether the offsets still describe the current attempt.
    tracking_offsets: bool,
    /// Destination at the previous attempt, before scroll translations.
    position: Point,
}

impl MeasuredReveal {
    fn tracked_view(&mut self, id: WidgetId) -> Option<&mut ViewScroll> {
        if !self.tracking_offsets {
            return None;
        }
        self.views.iter_mut().find(|view| view.view == id)
    }

    fn reaches_new_height(&self, bottom: f32, bounds: Rect) -> bool {
        bounds.height() > self.previous_height && bottom > bounds.y0 + self.previous_height
    }
}

/// The padding of `style`, unless a side is a share of the box around it.
fn fixed_padding(style: &taffy::Style) -> Option<taffy::Rect<f32>> {
    let padding =
        |width: f32| taffy::ResolveOrZero::resolve_or_zero(style.padding, Some(width), |_, _| 0.0);
    let fixed: taffy::Rect<f32> = padding(0.0);
    (fixed == padding(1.0)).then_some(fixed)
}

/// What the layout of a window left in one node, while its widget is measured
/// for something else.
struct MeasuresAside {
    /// The answers the widget gave.
    answers: Vec<(MeasureInput, Option<Size>)>,
    /// What [`Widget::set_measured_aside`] returned.
    widget: Option<Box<dyn Any>>,
}

/// Spends a focus request and returns whether it still stands.
type FocusClaim = Rc<dyn Fn() -> bool>;

/// What a node shows of the picture behind it, in its paint coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Backdrop {
    filter: crate::filter::Filter,
    rect: Rect,
    radii: Corners,
}

/// The retained tree of widgets.
///
/// A tree has at most one root. Removing the root leaves the tree empty.
pub(crate) struct WidgetTree {
    /// The nodes, keyed by the id the tree handed out.
    nodes: SlotMap<WidgetId, Node>,
    /// The layout engine's tree, holding one node per widget node.
    taffy: taffy::TaffyTree<WidgetId>,
    /// The root node, when the tree has one.
    root: Option<WidgetId>,
    part_styles: HashMap<WidgetId, crate::widget::PartStyles>,
    style_nodes: Option<Box<dyn crate::stylesheet::cascade::StyleMetadata>>,
    /// The size of the window that the rules of the stylesheets ask for.
    style_window: crate::stylesheet::cascade::Contained,
    containers: Option<Box<container::Containers>>,
    /// The first and last children, while rules ask for them.
    ends: Option<Box<ends::Ends>>,
    sheets: Option<Box<sheet::Sheets>>,
    #[cfg(feature = "devtools")]
    pub(crate) style_revision: u64,
    style_hooks: Option<&'static cascade::StyleHooks>,
    sheet_hover_dirty: bool,
    sheet_hover_pins: Vec<WidgetId>,
    cascade: Option<Box<dyn crate::stylesheet::cascade::StyleEngine>>,
    /// How large the person wants text to be.
    text_scale: TextScale,
    /// What the system covers at each edge of the window.
    covered: Edges<f32>,
    /// The nodes whose padding grows by that.
    clearing: Vec<WidgetId>,
    /// The application default for nodes without an overriding ancestor.
    writing_direction: WritingDirection,
    /// Keyed panels whose mount outlives a placement.
    retained: retained::Retained,
    /// The overlays, in the order they draw, bottom first, as
    /// [`overlay::Layer`] orders them.
    overlays: Vec<overlay::Overlay>,
    /// The overlays that show in surfaces of their own, each after the one that
    /// it goes beside.
    pub(crate) pictures: picture::Pictures,
    /// Whether another surface is to open or to close.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) pictures_changed: bool,
    /// The number of the picture that opened last.
    #[cfg(not(target_arch = "wasm32"))]
    canvases: std::num::NonZeroU16,
    /// What there is beside the window, where overlays can show there.
    #[cfg(not(target_arch = "wasm32"))]
    beside: Option<beside::Beside>,
    /// What the walk over the geometry is on.
    walked: picture::Canvas,
    /// The plane that the walk that writes the rectangles is on.
    walked_plane: u16,
    /// The planes that nodes with a transform opened.
    planes: turned::Planes,
    /// The nodes that the paint pass found at another transform or blur, kept for its
    /// storage.
    turning: Vec<(WidgetId, turned::Laid)>,
    /// What changes the picture of each node that has a filter now.
    filters: slotmap::SecondaryMap<WidgetId, crate::filter::Filter>,
    /// What each node that filters what is behind it shows of that.
    backdrops: slotmap::SecondaryMap<WidgetId, Backdrop>,
    /// Whether a node ever had a transform or a filter.
    transforms_mounted: bool,
    /// The nodes that move while they or what they lie in fade.
    arriving: Vec<turned::Arriving>,
    /// What the pointer is on, or `None` while a press reaches everything.
    pub(crate) pointer_on: Option<picture::Canvas>,
    /// How many overlays opened so far, which orders them within a layer.
    overlay_count: u64,
    /// Nodes that need painting, in the order they were first marked.
    paint_queue: Vec<WidgetId>,
    /// What a node drew before it painted again, kept for their capacity.
    replaced_ops: (Vec<PaintOp>, Vec<PaintOp>),
    /// External content registered by cached node paints.
    externals: ExternalTable,
    /// Whether any node needs a new layout pass.
    layout_dirty: bool,
    /// The boxes of a fixed size around the nodes marked for layout since the
    /// last pass, which lays out these alone unless `layout_dirty` is set.
    dirty_boxes: Vec<WidgetId>,
    /// Where each box that was laid out alone since the last whole pass starts
    /// before rounding, and where its parent does. The engine only has the
    /// place of a layout root for it.
    box_places: slotmap::SecondaryMap<WidgetId, (layout::Place, layout::Place)>,
    /// The nodes whose widget asked for a layout that it may not need, which
    /// [`WidgetTree::compare_measures`] finds out before the next one.
    unmeasured: Vec<WidgetId>,
    /// The room that the size of the content was last asked for, and the
    /// answer while nothing changed it.
    wanted: Option<(Size, Option<Size>)>,
    /// The width and height that the root resolves to by itself, which those
    /// of the viewport replace in its resolved style.
    root_size: (Length, Length),
    /// Where the app's own view starts while a frame is around it.
    #[cfg(not(target_arch = "wasm32"))]
    framed: Option<WidgetId>,
    /// The round corners and the shadow of the window that the frame has.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) shape: Rc<RefCell<Option<Rc<crate::window::WindowShape>>>>,
    /// What is behind the content of a window with round corners.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) backing: crate::geometry::Color,
    /// The painted bounds the next frame must repaint: the nodes removed
    /// since the last frame, and the subtrees a child reorder restacked.
    pending_damage: Vec<(PaintedBounds, u8)>,
    /// The nodes that scrolled since the last frame, up to a few.
    pub(crate) scrolls: Vec<Scroll>,
    /// The number of the one that the walk moves the content of, from 1, or 0.
    scrolling: u8,
    /// What finds the part of a scroll view beside its sticky children, once
    /// the tree has had one.
    beside_sticky: Option<sticky::Beside>,
    /// Whether the walk is in a child whose way to stick to it changed.
    sticks: bool,
    /// What the lists know about pieces, once they hold some.
    pieces: Option<Pieces>,
    /// Nodes whose rectangle or content box a layout changed, or whose row
    /// it moved while they have a layout handler, with the geometry and the
    /// place of the row before each change. Layout handlers use the first
    /// unreported change for each node as the round's baseline.
    laid_out: Vec<(WidgetId, Rect, Rect, Point)>,
    /// Reused map of geometry before the current layout round.
    layout_previous: HashMap<WidgetId, (Rect, Rect, Point)>,
    /// Offsets widgets chose for the ranges of the last layout pass, until
    /// the round applies them. Kept for its storage.
    range_offsets: Vec<(WidgetId, Point)>,
    /// The viewport the last layout pass ran for, or `None` before the first.
    viewport: Option<Size>,
    /// The scale the next layout pass measures at. A widget that sizes itself
    /// from pixel data measures against it.
    scale: f32,
    /// How many times the layout engine has run for this tree.
    layout_runs: u64,
    /// How many sizes the layout engine asked widgets for since the app
    /// last took the count.
    measure_queries: u32,
    /// How many of these queries a size from before answered.
    measure_hits: u32,
    /// The deepest node the pointer is over, or `None` when it is over no
    /// node that can respond.
    hovered: Option<WidgetId>,
    hover_hit: Option<WidgetId>,
    hover_regions: Vec<HoverRegionSample>,
    hover_response_changes: HoverResponseChanges,
    hover_enabled_enters: HoverClipRoots,
    hover_layout_pinned: bool,
    /// A disabled transition or target removal that must settle when hover can move.
    hover_membership_dirty: bool,
    /// Whether style resolution is applying a change in disabled eligibility.
    recheck_eligibility_clip: bool,
    resolving_hover_clip: ClipSource,
    hover_clip_roots: ClipCauses,
    eligibility_clip_observations: HoverClipRoots,
    pair_eligibility_clips: bool,
    unacknowledged_clips: HashMap<WidgetId, UnacknowledgedClip>,
    pending_clip_sources: HashMap<WidgetId, PendingClipSources>,
    inset_clip_outer_radii: HashMap<WidgetId, Corners>,
    armed_clip_footprints: RefCell<HashMap<WidgetId, ClipFootprint>>,
    hover_clip_samples: RefCell<Vec<HoverClipSample>>,
    projected_eligibility_clips: RefCell<HashMap<WidgetId, Option<Corners>>>,
    settled_eligibility_clips: HoverClipRoots,
    /// The hover update that waits for final geometry.
    hover_retarget: HoverRetarget,
    pending_press_hover: Option<PendingPressHover>,
    /// The pointer position the last pointer event reported, in logical
    /// pixels, so the hovered chain can be recomputed when the tree moves
    /// under a pointer that stays still.
    pointer: Point,
    /// Whether the pointer is inside the window, so a layout pass only
    /// recomputes hover from [`WidgetTree::pointer`] while it is.
    pointer_presence: PointerPresence,
    /// The node a primary press captured, while the button is held.
    pressed: Option<WidgetId>,
    /// The nodes whose button handlers took a press, each with the button,
    /// while the button is held.
    button_holders: Vec<interaction::ButtonHolder>,
    /// The keyboard modifiers the last key or modifiers event reported,
    /// which the button handlers hear.
    pub(crate) modifiers: crate::input::Modifiers,
    /// The nodes that asked for the pointer lock, in mount order, each with
    /// the signal that says whether it wants it now. Removed nodes are
    /// dropped lazily.
    pointer_locks: Vec<(WidgetId, RwSignal<bool>)>,
    /// The drag the held press makes, while it is held.
    drag: Option<interaction::DragState>,
    /// The in-app drag of a held press on a drag source, armed at the press
    /// and in the air once the pointer has moved past it.
    dnd: Option<interaction::ActiveDrag>,
    /// Whether that drag left its source since the app last looked.
    #[cfg(not(target_arch = "wasm32"))]
    dnd_began: bool,
    /// The source of the drag that the window system runs, until the next press.
    #[cfg(not(target_arch = "wasm32"))]
    lifted: Option<WidgetId>,
    /// The node that hears the hover of files from outside the window, until
    /// the files leave it or the hover is cancelled.
    file_hover: Option<WidgetId>,
    /// The zone that a dragged text or link from outside is over.
    text_hover: Option<WidgetId>,
    /// Whether a press was released without its release, so a primary
    /// release that arrives with no press held belongs to that press and
    /// reaches no handler. The next primary press clears it.
    early_release: EarlyRelease,
    /// The fingers on the screen, what they scroll and what still coasts.
    touch: touch::Touch,
    /// The node that holds the keyboard focus, when one does.
    focused: Option<FocusPoint>,
    /// Distinguishes separate visits to the same keyboard focus point.
    pub(crate) focus_revision: u64,
    /// What the readers of the focused editor share with it, once there are
    /// any.
    editors: OnceCell<Rc<EditorBook>>,
    /// The number of input method edits no editor took.
    pub(crate) refused_editor_edits: u64,
    /// The node the focus fell off of because it became disabled or hidden.
    ///
    /// The next key event still bubbles from that node, so a shortcut above a
    /// disabled control keeps working. Any focus change consumes the anchor,
    /// and so does any press that is not outside an active focus trap.
    stale_focus: Option<WidgetId>,
    /// Whether the focus last moved by keyboard navigation, so a focus ring
    /// can draw for keyboard users alone. A Tab or an arrow key turns this on
    /// and a pointer press turns it off.
    keyboard_nav: bool,
    /// The autofocus requests that mounted nodes queued and no layout pass
    /// has resolved yet.
    pending_autofocus: Vec<WidgetId>,
    /// The nodes waiting to give the focus to the first focusable node
    /// inside them.
    pending_focus_first: Vec<WidgetId>,
    /// Every live node that asked to give the focus to the first focusable
    /// node inside it, so an overlay that shows again asks again.
    focus_first: Vec<WidgetId>,
    /// The last focused descendant of each mounted focus destination.
    focus_targets: HashMap<WidgetId, Option<FocusPoint>>,
    /// The latest programmatic focus request waiting for layout.
    pub(crate) pending_focus_target: Option<(FocusTarget, Option<FocusTarget>, GestureOrder)>,
    /// The nodes that ask for the focus, with what decides whether they
    /// still want it, waiting for the frame's mounts.
    pub(crate) pending_focus_requests: Vec<(WidgetId, FocusClaim, GestureOrder)>,
    /// Every live node that asked for the focus when it mounted, so an
    /// overlay that shows again asks again.
    autofocused: Vec<WidgetId>,
    /// Whether a focus move asked the next frame to scroll the focused node
    /// into view. The layout of that frame resolves it and clears it.
    reveal_focus: bool,
    /// A Tab that stayed on the same stop scrolls only if no destination wins.
    wrapped_focus: bool,
    /// The list that a Tab entered and scrolled to an end, whose rows there
    /// are not mounted yet, with the offset to go back to, whether it entered
    /// backwards, and its order.
    pub(crate) entered_window: Option<(WidgetId, Option<Point>, bool, GestureOrder)>,
    /// A Tab that brought the focused row of a list back into view and moves on
    /// once the rows around it are mounted, with whether it goes backwards.
    pub(crate) left_window: Option<(bool, GestureOrder)>,
    /// Newest activation competing with a measured request in this tree.
    reveal_order: Option<GestureOrder>,
    /// A live query supplied bounds for the current activation.
    reveal_accepted: bool,
    /// A rejected candidate can yield to a one-shot query reserved before it.
    pub(crate) draining_before: Option<GestureOrder>,
    /// The remaining candidates still have their settled order.
    pub(crate) reveals_ordered: bool,
    /// Fixed candidates examined while settling competing destinations.
    #[cfg(test)]
    pub(crate) fixed_candidate_checks: usize,
    /// Navigation or removal may have retired candidates in the sorted queues.
    recheck_reveals: bool,
    /// Scratch for stable gesture ordering across both queues.
    reveal_sort: Vec<(bool, GestureOrder, usize)>,
    /// Rectangles and measured queries awaiting a choice after updates settle.
    staged_reveals: Vec<(WidgetId, GestureOrder, RevealCandidate)>,
    /// Latest fixed rectangle or caret per binding when the batch includes carets.
    caret_submissions: HashMap<WidgetId, usize>,
    /// Preparations awaiting owner and navigation checks in this update batch.
    reveal_preparations: Vec<RevealPreparation>,
    /// Accepted preparation awaiting a destination. Submission takes its origin.
    prepared_reveal: Option<(PreparationFlag, RevealOrigin)>,
    /// A reveal has not yet been applied in this round of the frame.
    reveal_pending: bool,
    /// A rectangle a node asked to show, relative to the node's rectangle,
    /// until the frame's passes have applied it. Layout activates the order
    /// when present. A rectangle chosen at settlement has already won.
    fixed_reveal: Option<(WidgetId, Rect, Option<GestureOrder>)>,
    /// The accepted query and its delivery state through a paint retry.
    measured_reveal: Option<(WidgetId, Box<RevealQuery>, MeasuredReveal)>,
    /// Independent reveal requests limited to their nearest scroll view.
    nearest_reveals: Vec<(WidgetId, Rect, GestureOrder)>,
    /// The mounted focus traps, oldest first.
    ///
    /// The last mounted trap wins, and removing a node ends every trap it
    /// holds, which restores the one mounted before it and the focus held
    /// when the oldest removed trap mounted.
    focus_traps: Vec<FocusTrap>,
    /// The nodes that carry a follow signal, so the follow resolution after
    /// a layout pass visits them alone instead of every node. A removed node
    /// leaves a stale id here until the next resolution drops it.
    following: Vec<WidgetId>,
    /// The nodes that pin a child, so the pin resolution after a layout
    /// pass visits them alone. A removed node leaves a stale id here until
    /// the next resolution drops it.
    pinned: Vec<WidgetId>,
    /// The theme that paint-time token resolution reads.
    theme: Theme,
    scheme: ColorScheme,
    inherited_walk: Vec<WidgetId>,
    /// The app’s preferred scheme, or `None` to follow the system.
    pub(crate) scheme_override: Option<ColorScheme>,
    /// The latest system scheme, or `None` when the platform has no preference.
    pub(crate) scheme_system: Option<ColorScheme>,
    accent_system: Option<Color>,
    more_contrast: bool,
    /// Whether style sheets see that translucent things shall be opaque.
    reduced_transparency: bool,
    /// The nodes whose projected accessibility state may have changed, in the
    /// order the changes arrived. Membership changes also invalidate the
    /// projected parent in the tree the reader receives.
    ///
    /// Each widget enters once. More than [`A11Y_DIRTY_CAP`] distinct marks
    /// request a full rebuild. The queue stays bounded until delivery.
    a11y_dirty: Vec<WidgetId>,
    /// One pending mark per queued widget, independent of its rendering work.
    a11y_pending: HashMap<WidgetId, PendingA11y>,
    /// Reused visibility results for ancestors visited in one batch of marks.
    a11y_reachable: HashMap<WidgetId, bool>,
    /// Whether the next projection must be rebuilt from scratch.
    a11y_reset: bool,
    /// The top nodes a screen reader reached when the accessibility changes
    /// were last taken, as [`WidgetTree::a11y_tops`] gives them, so an
    /// overlay that opened, closed, or showed or hid with its host counts as
    /// a change of the roots.
    a11y_tops: Vec<WidgetId>,
    /// The node that last became the one the keys act on without the focus.
    a11y_active: Option<WidgetId>,
    /// The announcements waiting for the next projection, oldest first.
    announcements: Vec<crate::semantics::PendingAnnouncement>,
    /// The time the paint pass moves springs to, the frame's time on the
    /// app's clock.
    now: Instant,
    /// The app clock's time the tree came up at, the zero its animation
    /// time counts from.
    started: Instant,
    /// Whether springs jump to their targets instead of moving.
    reduced_motion: bool,
    /// Whether a node has ever mounted with a transition.
    transitions_mounted: bool,
    /// The nodes whose motion was still moving at their last paint, a
    /// spring or a widget that animates, which the next frame paints
    /// again.
    animating: Vec<WidgetId>,
    /// The list the next frame's animating nodes are taken into, kept so
    /// its capacity is reused.
    animating_taken: Vec<WidgetId>,
    /// The nodes the paint pass found drawn at a new opacity or clipping
    /// their children to new corners, kept so its capacity is reused.
    subtree_changed: Vec<WidgetId>,
    /// The stack a walk of a subtree uses, kept so its capacity is reused.
    walk: Vec<WidgetId>,
    /// The nodes whose exit finished at their last paint, which the next
    /// frame removes.
    exited: Vec<WidgetId>,
}

impl WidgetTree {
    pub(crate) fn apply_hover_binding(
        &mut self,
        trigger: crate::reactive::runtime::Trigger,
        update: impl FnOnce(&mut Self),
    ) {
        use crate::reactive::runtime::Trigger;
        let old_hover = self.resolving_hover_clip;
        let old_eligibility = self.recheck_eligibility_clip;
        match trigger {
            Trigger::HoverFeedback => self.resolving_hover_clip = ClipSource::HoverFeedback,
            Trigger::HoverResting => self.resolving_hover_clip = ClipSource::HoverResting,
            Trigger::HoverEligibility => self.recheck_eligibility_clip = true,
            Trigger::External => {}
        }
        update(self);
        self.resolving_hover_clip = old_hover;
        self.recheck_eligibility_clip = old_eligibility;
    }

    /// Creates an empty tree that looks like this one: the stylesheets, the
    /// color scheme, the system's colors, the writing direction, the motion
    /// setting, the text scale and the time of a long press. The two share the rules the
    /// stylesheets were indexed to.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn beside(&self) -> WidgetTree {
        WidgetTree {
            style_hooks: self.style_hooks,
            cascade: self.cascade.as_ref().map(|cascade| cascade.beside()),
            text_scale: self.text_scale,
            writing_direction: self.writing_direction,
            theme: self.theme.clone(),
            scheme: self.scheme,
            scheme_override: self.scheme_override,
            scheme_system: self.scheme_system,
            accent_system: self.accent_system,
            more_contrast: self.more_contrast,
            reduced_transparency: self.reduced_transparency,
            style_window: self.style_window,
            now: self.now,
            started: self.started,
            reduced_motion: self.reduced_motion,
            touch: self.touch.beside(),
            ..WidgetTree::new()
        }
    }

    /// Creates an empty tree.
    pub(crate) fn new() -> WidgetTree {
        let mut taffy = taffy::TaffyTree::new();
        taffy.disable_rounding();
        let mut tree = WidgetTree {
            nodes: SlotMap::with_key(),
            taffy,
            root: None,
            part_styles: HashMap::new(),
            style_nodes: None,
            style_window: Default::default(),
            containers: None,
            ends: None,
            sheets: None,
            #[cfg(feature = "devtools")]
            style_revision: 0,
            style_hooks: None,
            sheet_hover_dirty: false,
            sheet_hover_pins: Vec::new(),
            cascade: None,
            text_scale: TextScale::default(),
            covered: Edges::all(0.0),
            writing_direction: WritingDirection::default(),
            retained: retained::Retained::default(),
            overlays: Vec::new(),
            pictures: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pictures_changed: false,
            #[cfg(not(target_arch = "wasm32"))]
            canvases: std::num::NonZeroU16::MIN,
            #[cfg(not(target_arch = "wasm32"))]
            beside: None,
            walked: picture::Canvas::WINDOW,
            walked_plane: 0,
            planes: turned::Planes::default(),
            turning: Vec::new(),
            filters: slotmap::SecondaryMap::new(),
            backdrops: slotmap::SecondaryMap::new(),
            transforms_mounted: false,
            arriving: Vec::new(),
            pointer_on: Some(picture::Canvas::WINDOW),
            overlay_count: 0,
            paint_queue: Vec::new(),
            replaced_ops: Default::default(),
            externals: ExternalTable::default(),
            layout_dirty: false,
            dirty_boxes: Vec::new(),
            box_places: slotmap::SecondaryMap::new(),
            unmeasured: Vec::new(),
            wanted: None,
            root_size: (Length::Auto, Length::Auto),
            #[cfg(not(target_arch = "wasm32"))]
            framed: None,
            #[cfg(not(target_arch = "wasm32"))]
            shape: Rc::default(),
            #[cfg(not(target_arch = "wasm32"))]
            backing: crate::geometry::Color::TRANSPARENT,
            pending_damage: Vec::new(),
            scrolls: Vec::new(),
            scrolling: 0,
            beside_sticky: None,
            sticks: false,
            pieces: None,
            laid_out: Vec::new(),
            layout_previous: HashMap::new(),
            range_offsets: Vec::new(),
            viewport: None,
            scale: 1.0,
            layout_runs: 0,
            measure_queries: 0,
            measure_hits: 0,
            hovered: None,
            hover_hit: None,
            hover_regions: Vec::new(),
            hover_response_changes: HoverResponseChanges::default(),
            hover_enabled_enters: HoverClipRoots::default(),
            hover_layout_pinned: false,
            hover_membership_dirty: false,
            recheck_eligibility_clip: false,
            resolving_hover_clip: ClipSource::External,
            hover_clip_roots: ClipCauses::default(),
            eligibility_clip_observations: HoverClipRoots::default(),
            pair_eligibility_clips: false,
            unacknowledged_clips: HashMap::new(),
            pending_clip_sources: HashMap::new(),
            inset_clip_outer_radii: HashMap::new(),
            armed_clip_footprints: RefCell::default(),
            hover_clip_samples: RefCell::new(Vec::new()),
            projected_eligibility_clips: RefCell::default(),
            settled_eligibility_clips: HoverClipRoots::default(),
            hover_retarget: HoverRetarget::None,
            pending_press_hover: None,
            pointer: Point::default(),
            pointer_presence: PointerPresence::Unreported,
            pressed: None,
            button_holders: Vec::new(),
            modifiers: crate::input::Modifiers::default(),
            pointer_locks: Vec::new(),
            drag: None,
            dnd: None,
            #[cfg(not(target_arch = "wasm32"))]
            dnd_began: false,
            #[cfg(not(target_arch = "wasm32"))]
            lifted: None,
            file_hover: None,
            text_hover: None,
            early_release: EarlyRelease::None,
            touch: touch::Touch::default(),
            focused: None,
            focus_revision: 0,
            editors: OnceCell::new(),
            refused_editor_edits: 0,
            stale_focus: None,
            keyboard_nav: false,
            pending_autofocus: Vec::new(),
            pending_focus_first: Vec::new(),
            focus_first: Vec::new(),
            focus_targets: HashMap::new(),
            pending_focus_target: None,
            pending_focus_requests: Vec::new(),
            autofocused: Vec::new(),
            reveal_focus: false,
            wrapped_focus: false,
            entered_window: None,
            left_window: None,
            reveal_order: None,
            reveal_accepted: false,
            draining_before: None,
            reveals_ordered: false,
            #[cfg(test)]
            fixed_candidate_checks: 0,
            recheck_reveals: false,
            reveal_sort: Vec::new(),
            staged_reveals: Vec::new(),
            caret_submissions: HashMap::new(),
            reveal_preparations: Vec::new(),
            prepared_reveal: None,
            reveal_pending: false,
            fixed_reveal: None,
            measured_reveal: None,
            nearest_reveals: Vec::new(),
            focus_traps: Vec::new(),
            following: Vec::new(),
            clearing: Vec::new(),
            pinned: Vec::new(),
            theme: Theme::light(),
            scheme: ColorScheme::Light,
            inherited_walk: Vec::new(),
            scheme_override: None,
            scheme_system: None,
            accent_system: None,
            more_contrast: false,
            reduced_transparency: false,
            a11y_dirty: Vec::new(),
            a11y_pending: HashMap::new(),
            a11y_reachable: HashMap::new(),
            a11y_reset: false,
            a11y_tops: Vec::new(),
            a11y_active: None,
            announcements: Vec::new(),
            now: Instant::now(),
            started: Instant::now(),
            reduced_motion: false,
            transitions_mounted: false,
            animating: Vec::new(),
            animating_taken: Vec::new(),
            subtree_changed: Vec::new(),
            walk: Vec::new(),
            exited: Vec::new(),
        };
        tree.register_default_stylesheet(crate::stylesheet::default_sheet());
        tree
    }

    /// Returns the content associated with external operations in the list.
    pub(crate) fn externals(&self) -> &ExternalTable {
        &self.externals
    }

    /// Adds a node as [`WidgetTree::insert_owned`] does, with its owner under
    /// the parent node's owner. Only tests build trees this way.
    #[cfg(test)]
    pub(crate) fn insert(
        &mut self,
        parent: Option<WidgetId>,
        widget: Box<dyn Widget>,
        style: Style,
    ) -> WidgetId {
        self.insert_owned(parent, None, widget, style)
    }

    /// Adds a node for `widget` under `parent`, or as the root when `parent` is
    /// `None`, and returns the new node's id.
    ///
    /// The node's owner is created under `owner` when one is given, and under
    /// the parent node's owner otherwise. A slot mounts the child its build
    /// returned with the build's owner, so the child's subtree hangs under
    /// it, and what that build provided as context reaches everything the
    /// subtree builds later.
    ///
    /// The node starts [`Dirty::Layout`], because it has never been laid out.
    ///
    /// # Panics
    ///
    /// Panics when `parent` is not a live id, or when `parent` is `None` and
    /// the tree already has a root. Both are internal invariants: callers pass
    /// ids that this tree handed out.
    pub(crate) fn insert_owned(
        &mut self,
        parent: Option<WidgetId>,
        owner: Option<&Owner>,
        widget: Box<dyn Widget>,
        style: Style,
    ) -> WidgetId {
        match parent {
            Some(parent) => assert!(
                self.nodes.contains_key(parent),
                "the parent id is a live node"
            ),
            None => assert!(
                self.root.is_none(),
                "a tree has one root, and this one already has a root node"
            ),
        }

        let id = self.new_node(parent, owner, widget, style);
        let taffy = self.nodes[id].taffy;
        match parent {
            Some(parent) => {
                let parent_node = self.nodes.get_mut(parent).expect("the parent id is live");
                if parent_node.children.is_empty()
                    && parent_node.painted.is_none()
                    && parent_node.resolved.layout.overflow.clips()
                {
                    let before = parent_node.clip_radii;
                    let radii = crate::animation::provisional_corners(
                        &parent_node.resolved,
                        &parent_node.theme,
                        parent_node.resolved_direction,
                    );
                    let seen = ClipCorners::between(before, radii);
                    if !seen.is_empty() {
                        self.pending_clip_sources
                            .entry(parent)
                            .or_insert(PendingClipSources {
                                before,
                                seen,
                                ordinary: ClipCorners::default(),
                                resting: ClipCorners::default(),
                            });
                        self.pair_eligibility_clips |=
                            !self.eligibility_clip_observations.is_empty();
                    }
                }
                parent_node.children.push(id);
                let parent_taffy = parent_node.taffy;
                self.taffy
                    .add_child(parent_taffy, taffy)
                    .expect("both layout nodes are live");
                self.children_changed(parent);
            }
            None => {
                self.root = Some(id);
                let layout = &self.nodes[id].resolved.layout;
                self.root_size = (layout.width, layout.height);
            }
        }

        self.mark(id, Dirty::Layout);
        if let Some(parent) = parent {
            self.push_a11y(parent);
        }
        id
    }

    /// Creates the node of `widget` with `style` and its layout node, with
    /// `parent` as its parent and its owner under `owner`, or under the
    /// parent's owner without one, and links it to neither parent.
    fn new_node(
        &mut self,
        parent: Option<WidgetId>,
        owner: Option<&Owner>,
        mut widget: Box<dyn Widget>,
        style: Style,
    ) -> WidgetId {
        let direction = self.inherited_direction(parent);
        let theme = parent
            .and_then(|id| self.nodes.get(id))
            .map_or(&self.theme, |node| &node.theme)
            .clone();
        let font = self.font_below(parent);
        let text = match parent {
            Some(id) => style.compute_text(&self.nodes[id].text, font, &theme),
            None => style.compute_text(&ComputedText::initial(&theme), font, &theme),
        };
        let missing_text = style.text.color.map_or_else(
            || parent.is_some_and(|id| self.nodes[id].missing_text),
            |value| value.unresolved(text.color, &theme),
        );
        let mut resolved = style.clone();
        resolved.layout.compute_lengths(&text);
        let taffy = self
            .taffy
            .new_leaf(self.taffy_style(&resolved.layout, direction, parent, &theme))
            .expect("the layout engine accepts a new leaf node");
        let owner = match (owner, parent) {
            (Some(owner), _) => owner.child(),
            (None, Some(parent)) => self
                .nodes
                .get(parent)
                .expect("the parent id is a live node")
                .owner
                .child(),
            (None, None) => Owner::new(),
        };
        owner.with(|| widget.writing_direction_changed(direction));
        owner.with(|| widget.text_changed(&text));
        let transition = style
            .paint
            .transition
            .map(|spring| Box::new(Transition::new(spring)));
        self.transitions_mounted |= transition.is_some();
        self.transforms_mounted |= turned::opens(&resolved);
        let node = Node {
            widget,
            parent,
            children: Vec::new(),
            font_size: font.authored(&style),
            resolved,
            text,
            uses_text: false,
            missing_text,
            writing_direction: None,
            resolved_direction: direction,
            base: style,
            inline_fields: PropSet::default(),
            variants: None,
            uses_tokens: false,
            clears_covered: false,
            theme,
            taffy,
            layout: taffy::Layout::default(),
            top: f64::NAN,
            measures: Vec::new(),
            broke_again: false,
            forgot_measure: false,
            unmeasured: false,
            owner,
            dirty: Dirty::Clean,
            rect: Rect::default(),
            content: Rect::default(),
            paint_shift: Shift::default(),
            canvas: picture::Canvas::WINDOW,
            plane: 0,
            paint_rect: Rect::default(),
            paint_content: Rect::default(),
            clip: Rect::default(),
            scroll_offset: Point::default(),
            follow: None,
            pin: None,
            interaction: Interaction::default(),
            cursor: None,
            lifts: false,
            handlers: Handlers::default(),
            a11y_role: None,
            projected: None,
            a11y_label: None,
            a11y_checked: None,
            a11y_extra: None,
            a11y_range: None,
            a11y_position: None,
            a11y_set_size: None,
            a11y_level: None,
            #[cfg(feature = "devtools")]
            created_at: None,
            ops: Vec::new(),
            inner_ops: Vec::new(),
            clip_radii: Corners::ZERO,
            clip_retest: Cell::new(ClipRetest::Idle),
            eligibility_clip_corners: Cell::default(),
            painted: None,
            extent: Cell::new(display_list_pass::UNKNOWN),
            stalled: false,
            transition,
            opacity: 1.0,
            presence: None,
            exit: None,
        };
        let id = self.nodes.insert(node);
        if let Some(parent) = parent {
            self.forget_extent(parent);
        }
        self.taffy
            .set_node_context(taffy, Some(id))
            .expect("the new layout node is live");
        id
    }

    /// Inserts the top node of an overlay that `host` opened as `opening`
    /// says, and returns its id.
    ///
    /// The node has `host` as its parent, so keys bubble to the host and
    /// its owner hangs under `owner`, or the host's, but the host does not
    /// list it among its children: it is laid out, painted and hit tested
    /// on its own, over the main tree.
    ///
    /// # Panics
    ///
    /// Panics when `host` is not a live node.
    pub(crate) fn insert_overlay(
        &mut self,
        host: WidgetId,
        owner: Option<&Owner>,
        widget: Box<dyn Widget>,
        style: Style,
        opening: overlay::Opening,
    ) -> WidgetId {
        assert!(self.nodes.contains_key(host), "the host id is a live node");
        let id = self.new_node(Some(host), owner, widget, style);
        let order = self.overlay_order(host, opening.layer, opening.marks);
        let at = self
            .overlays
            .partition_point(|overlay| overlay.order <= order);
        self.overlays.insert(
            at,
            overlay::Overlay {
                root: id,
                placement: opening.placement,
                open: opening.open,
                origin: Point::default(),
                room: None,
                #[cfg(not(target_arch = "wasm32"))]
                leaving: Default::default(),
                passes_pointer: opening.passes_pointer,
                marks: opening.marks,
                layer: opening.layer,
                order,
                opened: crate::reactive::runtime::next_gesture(),
                entered_from: None,
            },
        );
        self.mark(id, Dirty::Layout);
        self.push_a11y(host);
        id
    }

    /// Removes the node `id` and every node below it.
    ///
    /// Each removed node cleans its reactive owner up, which stops its
    /// bindings, and contributes its last painted bounds to the removed
    /// damage. The node is detached from its parent, which is marked for
    /// layout. A removed node loses the focus and the press capture. A focus
    /// removed from inside an overlay goes back to the node that held it
    /// before it entered the overlay, when that node can still take it. A
    /// stale id does nothing.
    pub(crate) fn remove(&mut self, id: WidgetId) {
        self.remove_subtree(id, true);
    }

    /// Returns the node's children in paint order, or `None` when the id is
    /// stale.
    pub(crate) fn children(&self, id: WidgetId) -> Option<&[WidgetId]> {
        self.nodes.get(id).map(|node| node.children.as_slice())
    }

    fn remove_subtree(&mut self, id: WidgetId, park_kept: bool) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let parent = node.parent;
        // An overlay's top node is no child of its host, so the host's
        // layout stays as it is, while what lay under the overlay may now
        // be under the pointer.
        let overlay = self.is_overlay_root(id);
        if self.root == Some(id) {
            self.root = None;
        }
        if let Some(parent) = parent
            && let Some(parent_node) = self.nodes.get_mut(parent)
        {
            parent_node.children.retain(|child| *child != id);
            self.children_changed(parent);
        }

        let mut order = Vec::new();
        let mut stack = vec![id];
        loop {
            while let Some(current) = stack.pop() {
                if park_kept && current != id && self.kept_root(current) {
                    self.park_kept_child(current);
                    continue;
                }
                order.push(current);
                if let Some(node) = self.nodes.get(current) {
                    stack.extend(node.children.iter().copied());
                }
            }
            // The overlays the removed nodes opened go with them, after
            // their hosts, so they are removed first.
            stack.extend(
                self.overlays
                    .iter()
                    .map(|overlay| overlay.root)
                    .filter(|root| {
                        !order.contains(root)
                            && self
                                .nodes
                                .get(*root)
                                .and_then(|node| node.parent)
                                .is_some_and(|host| order.contains(&host))
                    }),
            );
            if stack.is_empty() {
                break;
            }
        }
        // Where the focus goes back to is read while the removed overlays
        // still name their hosts.
        let back = self.focus_back_from(|id| order.contains(&id));
        if self.hover_hit.is_some_and(|hit| order.contains(&hit)) {
            self.hover_hit = None;
            self.hover_retarget = self.hover_retarget.max(HoverRetarget::Layout);
        }
        if self.hovered.is_some_and(|hovered| order.contains(&hovered)) {
            self.hover_layout_pinned = false;
            self.hovered =
                if std::iter::successors(self.hovered, |&current| self.pointer_parent(current))
                    .any(|current| current == id)
                {
                    self.pointer_parent(id)
                } else {
                    None
                };
            self.hover_membership_dirty |= self.hovered.is_some();
            self.hover_retarget = self.hover_retarget.max(HoverRetarget::Removed);
        }
        self.overlays
            .retain(|overlay| !order.contains(&overlay.root));
        #[cfg(not(target_arch = "wasm32"))]
        self.drop_pictures(&order);
        let pending_hover_was_held = self.pending_press_hover.is_some() && self.holds_pointer();
        self.retain_drag_observer_origin(&order);
        self.end_holds_of(&order);
        if let Some(focused) = self.focused().filter(|focused| order.contains(focused)) {
            self.focused = None;
            self.focus_revision = self.focus_revision.wrapping_add(1);
            self.editor_refocused();
            self.run_focus_within(Some(focused), None, &order);
        }
        if self.stale_focus.is_some_and(|stale| order.contains(&stale)) {
            self.stale_focus = None;
        }
        // A drag whose node is gone has nothing left to capture, and hover
        // only follows the pointer again once no press is held.
        if self.pressed.is_some_and(|pressed| order.contains(&pressed)) {
            self.pressed = None;
            self.early_release = EarlyRelease::Cancelled;
            if !self.holds_pointer() {
                self.hover_retarget = HoverRetarget::Pointer;
                if self.hover_membership_dirty {
                    self.clear_disabled_hover_membership();
                }
            }
        }
        if pending_hover_was_held && !self.holds_pointer() {
            self.pending_press_hover = None;
            self.hover_retarget = HoverRetarget::Pointer;
        }
        // A removed node keeps neither its autofocus request nor its trap:
        // the request is dropped, and the trap mounted before it, if any,
        // takes over. The focus goes back to where it was when the oldest
        // removed active trap became active, since every later one became
        // active inside it. A hidden trap already gave its focus back,
        // unless a dialog that still shows held it back. Then nothing gets
        // it back, since that would put the focus behind the dialog.
        self.pending_autofocus.retain(|id| !order.contains(id));
        self.pending_focus_first.retain(|id| !order.contains(id));
        self.focus_first.retain(|id| !order.contains(id));
        self.autofocused.retain(|id| !order.contains(id));
        self.focus_traps.retain(|trap| !order.contains(&trap.node));

        // Deepest node first, so every taffy node is still attached to a live
        // parent when it is removed, and so an owner's bindings stop before
        // the owners above it dispose the signals they read.
        self.recheck_reveals = true;
        let mut removed_taffy = Vec::new();
        for current in order.into_iter().rev() {
            self.measured_reveal.take_if(|(id, _, _)| *id == current);
            let Some(node) = self.nodes.get_mut(current) else {
                continue;
            };
            let owner = node.owner.clone();
            let painted = node.painted.take();
            let taffy = node.taffy;
            let exit = node.exit.take();
            owner.cleanup();
            if let Some(exit) = exit {
                exit.owner.cleanup();
            }
            self.forget_kept_node(current);
            self.focus_targets.remove(&current);
            if let Some(painted) = painted {
                self.pend_damage(&painted, 0);
            }
            self.leave_plane(current);
            self.taffy
                .remove(taffy)
                .expect("every widget node has a live layout node");
            self.externals.remove_widget(current);
            if let Some(tags) = &mut self.style_nodes {
                tags.forget(current);
            }
            if let Some(cascade) = &mut self.cascade {
                cascade.forget(current);
                self.sheet_hover_pins.retain(|&id| id != current);
            }
            self.part_styles.remove(&current);
            if let Some(containers) = &mut self.containers {
                containers.forget(current);
            }
            if let Some(ends) = &mut self.ends {
                ends.forget(current);
            }
            self.hover_clip_roots.remove(current);
            self.eligibility_clip_observations.remove(current);
            self.unacknowledged_clips.remove(&current);
            self.pending_clip_sources.remove(&current);
            self.inset_clip_outer_radii.remove(&current);
            self.filters.remove(current);
            self.backdrops.remove(current);
            self.hover_enabled_enters.remove(current);
            self.armed_clip_footprints.get_mut().remove(&current);
            self.projected_eligibility_clips.get_mut().remove(&current);
            self.hover_response_changes.remove(current);
            self.nodes.remove(current);
            #[cfg(not(target_arch = "wasm32"))]
            self.framed.take_if(|framed| *framed == current);
            removed_taffy.push(taffy);
        }

        if let Some(parent) = parent {
            if !overlay {
                self.mark(parent, Dirty::Layout);
            }
            self.push_a11y(parent);
        }
        self.drop_stale_hoisted_children(parent, &removed_taffy);
        if overlay && self.pointer_inside() && !self.holds_pointer() {
            self.refresh_hover();
        }
        self.give_focus_back(back);
    }

    /// Removes the root and every node below it, leaving the tree empty for a
    /// new root.
    ///
    /// A held press ends first, as [`WidgetTree::release_press`] ends it, so
    /// the pressed node hears `on_pointer_cancel` or, if unset, `on_pointer_up`
    /// while it still exists. The release that follows reaches no handler.
    /// The removal drops focus, focus traps and autofocus requests, as removing any subtree
    /// does, and the hover goes too, so the next layout pass hovers the new
    /// node under the pointer. The accessibility projection is marked for a
    /// rebuild from scratch, because every node it showed is gone. The
    /// theme, the pointer position and the keyboard navigation mode stay.
    pub(crate) fn unmount_root(&mut self) {
        let clear_hover = self.holds_pointer() || self.hover_retarget == HoverRetarget::Pointer;
        self.release_press();
        if clear_hover {
            self.set_hover_target(None);
        }
        if let Some(root) = self.root {
            self.remove_subtree(root, false);
        }
        self.staged_reveals.clear();
        self.finish_kept_moves();
        self.hovered = None;
        self.hover_hit = None;
        self.hover_regions.clear();
        self.hover_response_changes.clear();
        self.hover_layout_pinned = false;
        self.hover_membership_dirty = false;
        self.hover_clip_roots.clear();
        self.eligibility_clip_observations.clear();
        self.pair_eligibility_clips = false;
        self.unacknowledged_clips.clear();
        self.pending_clip_sources.clear();
        self.inset_clip_outer_radii.clear();
        self.hover_enabled_enters.clear();
        self.armed_clip_footprints.get_mut().clear();
        self.hover_clip_samples.get_mut().clear();
        self.projected_eligibility_clips.get_mut().clear();
        self.settled_eligibility_clips.clear();
        self.hover_retarget = HoverRetarget::None;
        self.pending_press_hover = None;
        self.a11y_reset = true;
    }

    /// Recreates the layout node of every ancestor, starting at `parent`,
    /// whose hoisted child list still names one of `removed_taffy` or a
    /// layout node this walk replaced.
    ///
    /// The layout engine records an absolutely positioned node in the hoisted
    /// child list of its containing block, and clears that list only when the
    /// block's own layout runs again. A block that lost its last child, or one
    /// that is hidden, runs no layout of its own, so it keeps the stale id and
    /// the next layout pass reads it and panics. A containing block is always
    /// an ancestor, so only the removed node's ancestors need checking. A
    /// recreated ancestor's old id goes stale too, so the blocks above it are
    /// checked for that id as well.
    fn drop_stale_hoisted_children(
        &mut self,
        parent: Option<WidgetId>,
        removed_taffy: &[taffy::NodeId],
    ) {
        let mut gone = removed_taffy.to_vec();
        let mut ancestor = parent;
        while let Some(id) = ancestor {
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            ancestor = node.parent;
            let old = node.taffy;
            let stale = self
                .taffy
                .hoisted_children(old)
                .expect("every widget node has a live layout node")
                .iter()
                .any(|hoisted| gone.contains(hoisted));
            if stale {
                self.recreate_layout_node(id);
                gone.push(old);
            }
        }
    }

    /// Replaces the layout node of `id` with a fresh one, which carries an
    /// empty hoisted child list that the next layout pass rebuilds.
    ///
    /// The fresh node takes the old node's place among its parent's layout
    /// children, because the engine only lays out nodes it reaches from the
    /// root, and an unattached node would keep the default empty layout.
    fn recreate_layout_node(&mut self, id: WidgetId) {
        let style = self.node_taffy_style(id);
        let old = self.nodes[id].taffy;
        let parent = self.taffy.parent(old);
        let index = parent.and_then(|parent| {
            self.taffy
                .children(parent)
                .expect("the parent is a live layout node")
                .iter()
                .position(|child| *child == old)
        });
        let children = self
            .taffy
            .children(old)
            .expect("every widget node has a live layout node");
        self.taffy
            .remove(old)
            .expect("every widget node has a live layout node");
        let taffy = self
            .taffy
            .new_leaf(style)
            .expect("the layout engine accepts a new leaf node");
        self.taffy
            .set_node_context(taffy, Some(id))
            .expect("the new layout node is live");
        for child in children {
            self.taffy
                .add_child(taffy, child)
                .expect("the reattached children are live layout nodes");
        }
        if let Some(parent) = parent {
            match index {
                Some(index) => self
                    .taffy
                    .insert_child_at_index(parent, index, taffy)
                    .expect("the index fits the parent's child list"),
                None => self
                    .taffy
                    .add_child(parent, taffy)
                    .expect("both layout nodes are live"),
            }
        }
        self.nodes.get_mut(id).expect("the node is live").taffy = taffy;
        self.mark(id, Dirty::Layout);
    }

    /// Moves a normal subtree to `index` in `new_parent`'s final child list.
    /// The widget IDs and owners are retained. A stale ID, a cycle, an
    /// overlay root or an index outside the final list does nothing.
    pub(crate) fn move_subtree(&mut self, id: WidgetId, new_parent: WidgetId, index: usize) {
        let Some(parent) = self.nodes.get(new_parent) else {
            return;
        };
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let same_parent = node.parent == Some(new_parent);
        if Some(id) == self.root
            || self.is_overlay_root(id)
            || self.is_within(new_parent, id)
            || index >= parent.children.len() + usize::from(!same_parent)
            || (same_parent && parent.children.get(index) == Some(&id))
        {
            return;
        }

        self.remember_move(id);
        self.detach_moved_child(id);
        let parent = &mut self.nodes[new_parent];
        parent.children.insert(index, id);
        let parent_taffy = parent.taffy;
        let node = &mut self.nodes[id];
        node.parent = Some(new_parent);
        let taffy = node.taffy;
        self.taffy
            .insert_child_at_index(parent_taffy, index, taffy)
            .expect("the parent and child are live and the index fits");
        self.children_changed(new_parent);
        self.forget_extent(new_parent);
        self.taffy
            .set_style(taffy, self.node_taffy_style(id))
            .expect("the moved layout node is live");
        self.taffy
            .mark_dirty(taffy)
            .expect("the moved layout node is live");
        self.mark(new_parent, Dirty::Layout);
        if !same_parent {
            self.refresh_writing_direction(id);
            self.styles_changed(cascade::StyleChange::Ancestry(id));
            if self.nodes[id].with_widget(Widget::uses_parent_text_color) {
                self.mark(id, Dirty::Paint);
            }
        }
        self.push_a11y(new_parent);
        self.push_a11y_visible_subtree(id);
        self.reparent_overlays(id);
        self.retry_pending_kept_placements(id);
    }

    /// Detaches a normal child for reattachment and records its painted area
    /// and the layout entries that the old ancestors can no longer hoist.
    fn detach_moved_child(&mut self, id: WidgetId) {
        let Some(parent) = self.nodes[id].parent else {
            return;
        };
        let child_taffy = self.nodes[id].taffy;
        let parent_node = &mut self.nodes[parent];
        parent_node.children.retain(|&child| child != id);
        self.taffy
            .remove_child(parent_node.taffy, child_taffy)
            .expect("the live layout child belongs to the old parent");
        self.nodes[id].parent = None;
        self.children_changed(parent);

        self.queue_subtree_damage(id);
        self.drop_moved_hoist(parent, child_taffy);
        self.mark(parent, Dirty::Layout);
        self.push_a11y(parent);
    }

    /// Clears a moved layout node from its old containing block. Every
    /// ancestor is itself a containing block, so only the old parent's
    /// hoisted list can name the child. A recreated parent can leave the
    /// same stale link in the block above it.
    fn drop_moved_hoist(&mut self, parent: WidgetId, child: taffy::NodeId) {
        let mut ancestor = Some(parent);
        let mut departed = child;
        while let Some(id) = ancestor {
            let node = &self.nodes[id];
            if !self
                .taffy
                .hoisted_children(node.taffy)
                .expect("every widget node has a live layout node")
                .contains(&departed)
            {
                break;
            }
            ancestor = node.parent;
            departed = node.taffy;
            self.recreate_layout_node(id);
        }
    }

    /// Reorders the children of `id` to `children` and marks the node for
    /// layout.
    ///
    /// A reorder that changes the order also queues the painted bounds of the
    /// whole subtree for a repaint, because the reorder restacks the pixels
    /// the children share without changing any rectangle that would announce
    /// it. The next frame repaints those bounds from the display list in the
    /// new order, which puts the new stacking on the screen even when nothing
    /// below `id` repaints on its own.
    ///
    /// # Panics
    ///
    /// Panics unless `children` is a permutation of the node's current children.
    /// Callers reorder children the node already has.
    pub(crate) fn set_children(&mut self, id: WidgetId, children: Vec<WidgetId>) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let taffy = node.taffy;
        let restacked = children_differ_in_order(&node.children, &children);

        let mut reordered_ids = children.clone();
        sort_by_key(&mut reordered_ids, |id| *id);
        let mut current = node.children.clone();
        sort_by_key(&mut current, |id| *id);
        assert_eq!(
            reordered_ids, current,
            "set_children reorders the children the node already has"
        );
        for child in &children {
            assert_eq!(
                self.nodes.get(*child).and_then(|node| node.parent),
                Some(id),
                "every new child is a child of the node"
            );
        }

        let taffy_children: Vec<taffy::NodeId> = children
            .iter()
            .map(|child| self.nodes[*child].taffy)
            .collect();
        self.taffy
            .set_children(taffy, &taffy_children)
            .expect("the children are live layout nodes of this parent");
        if restacked {
            self.note_raised_hover_branches(id, &children);
            self.queue_subtree_damage(id);
        }
        self.nodes[id].children = children;
        self.children_changed(id);
        self.forget_extent(id);
        self.mark(id, Dirty::Layout);
        self.push_a11y(id);
    }

    fn note_raised_hover_branches(&mut self, id: WidgetId, children: &[WidgetId]) {
        if !self.pointer_inside() {
            return;
        }
        let Some(branch) = std::iter::successors(self.hover_hit, |&hit| self.pointer_parent(hit))
            .find(|&hit| self.pointer_parent(hit) == Some(id))
        else {
            return;
        };
        let old = &self.nodes[id].children;
        let Some(old_index) = old.iter().position(|&child| child == branch) else {
            return;
        };
        let Some(new_index) = children.iter().position(|&child| child == branch) else {
            return;
        };
        let behind = &old[..old_index];
        let above = &children[new_index + 1..];
        if let ([first], _) | (_, [first]) = (behind, above) {
            if behind.contains(first) && above.contains(first) {
                self.hover_response_changes.raised.insert(*first);
            }
        } else if !behind.is_empty() && !above.is_empty() {
            let behind: HashSet<_> = behind.iter().copied().collect();
            for &child in above {
                if behind.contains(&child) {
                    self.hover_response_changes.raised.insert(child);
                }
            }
        }
    }

    /// Queues `bounds` as damage of the next frame, which the scroll of this
    /// number moved, if any. What lies on a turned plane goes there as it lies in
    /// the window now, because the plane can move until then.
    fn pend_damage(&mut self, bounds: &PaintedBounds, scroll: u8) {
        let bounds = match bounds.plane {
            0 => *bounds,
            _ => self.planes.flatten(bounds, self.scale),
        };
        self.pending_damage.push((bounds, scroll));
    }

    /// Adds the painted bounds of every node below `id`, `id` included, to the
    /// pending damage.
    ///
    /// A child reorder restacks the pixels the reordered subtrees share
    /// without moving or repainting any node, so no node is marked and no
    /// rectangle changes. Repainting these bounds from the display list in the
    /// new child order draws the new stacking.
    pub(super) fn queue_subtree_damage(&mut self, id: WidgetId) {
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            stack.extend_from_slice(&node.children);
            if let Some(painted) = node.painted {
                self.pend_damage(&painted, 0);
            }
        }
    }

    /// Records which fields of a mounted node's base style were authored.
    pub(crate) fn set_inline_fields(&mut self, id: WidgetId, fields: PropSet) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.inline_fields = fields;
        }
    }

    #[cfg(test)]
    pub(crate) fn inline_fields(&self, id: WidgetId) -> Option<PropSet> {
        self.nodes.get(id).map(|node| node.inline_fields)
    }

    #[cfg(test)]
    pub(crate) fn set_transition(&mut self, id: WidgetId, spring: Spring) {
        self.apply_paint(id, |paint| paint.transition = Some(spring));
    }

    /// Whether a node has ever mounted with a transition.
    pub(crate) fn transitions_mounted(&self) -> bool {
        self.transitions_mounted
    }

    /// Sets the time the next paint pass moves springs to.
    pub(crate) fn set_now(&mut self, now: Instant) {
        self.now = now;
    }

    /// Sets the app clock's time the tree's animation time counts from, so
    /// a frame's animation time is the clock's own span, which a test that
    /// advances the clock by hand moves exactly.
    pub(crate) fn set_epoch(&mut self, started: Instant) {
        self.started = started;
    }

    /// Sets whether springs jump to their targets instead of moving. A
    /// flip repaints every node once, so the widgets that take their still
    /// or moving look from the flag change at once, and those whose motion
    /// resumes rejoin the frames the window paces.
    pub(crate) fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion == reduced {
            return;
        }
        self.reduced_motion = reduced;
        self.set_style_environment();
        let ids: Vec<WidgetId> = self.nodes.keys().collect();
        for id in ids {
            self.mark_render(id, Dirty::Paint);
        }
    }

    /// Whether a spring was still moving at the last paint, so the next
    /// frame has motion to paint.
    pub(crate) fn is_animating(&self) -> bool {
        !self.animating.is_empty() || !self.exited.is_empty() || self.is_flinging()
    }

    /// Gives the node `id` a presence that fades it in under `enter` when it
    /// mounts and out under `exit` when a parent removes it, either of which
    /// may be absent. A stale id does nothing.
    pub(crate) fn set_presence(
        &mut self,
        id: WidgetId,
        enter: Option<Spring>,
        exit: Option<Spring>,
    ) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.presence = Some(Box::new(Presence::new(enter, exit)));
            self.transitions_mounted = true;
        }
    }

    /// Whether `id` names a live node.
    pub(crate) fn contains(&self, id: WidgetId) -> bool {
        self.nodes.contains_key(id)
    }

    /// The spring a stylesheet fades the node `id` in and out under.
    pub(crate) fn styled_fade(&self, id: WidgetId) -> Option<Spring> {
        self.nodes.get(id)?.resolved.paint.fade()
    }

    /// Makes the node `id`, which just mounted, fade in from the share of its
    /// opacity that the one it replaces had.
    pub(crate) fn fade_in_from(&mut self, id: WidgetId, share: f32) {
        if let Some(node) = self.nodes.get_mut(id)
            && let Some(presence) = node.presence.as_deref_mut()
        {
            presence.begin_at(share);
        }
    }

    /// Starts the node `id` fading out instead of removing it, when its
    /// element or a stylesheet asked for it, and keeps `owner` to clean up when the
    /// exit finishes. Hands `owner` back when the node has no exit, so the
    /// caller removes it at once.
    ///
    /// The node keeps its place in the layout until its fade ends, so
    /// nothing moves into it while it fades. A held press inside it ends
    /// first, as [`WidgetTree::release_press`] ends it. Its subtree then
    /// counts as withdrawn, as a hidden one does: it takes no input, the
    /// hover and the focus leave it, the focus goes back to where its removal
    /// would send it, and the accessibility projection drops it.
    pub(crate) fn begin_exit(&mut self, id: WidgetId, owner: Owner) -> Result<(), Owner> {
        let Some(node) = self.nodes.get(id) else {
            return Err(owner);
        };
        let own = node.presence.as_ref().and_then(|presence| presence.exit());
        let Some(spring) = own
            .or(node.resolved.paint.fade())
            .filter(|_| node.exit.is_none())
        else {
            return Err(owner);
        };
        // The press ends while the node still takes input, so the pressed
        // node hears its release and lets go of a grab it holds.
        if self
            .pressed
            .is_some_and(|pressed| self.is_within(pressed, id))
            && !self.defer_kept_press_release()
        {
            self.release_press();
        }
        let back = self.focus_back_from(|other| self.is_within(other, id));
        let node = self.nodes.get_mut(id).expect("the node is live");
        node.presence
            .get_or_insert_with(|| Box::new(Presence::new(None, None)))
            .set_exiting(Some(spring));
        node.exit = Some(Box::new(Exit {
            owner,
            rebuilds: own.is_none(),
        }));
        let parent = node.parent;
        self.transitions_mounted = true;
        // Marked for layout, though nothing moves, so the next frame paints
        // the fade and its layout pass resolves the focus traps.
        self.mark(id, Dirty::Layout);
        if let Some(parent) = parent {
            self.push_a11y(parent);
        }
        self.drop_focus_after_kept_moves();
        self.end_focus_traps(id);
        self.give_focus_back(back);
        if self.pointer_inside() && !self.holds_pointer() && !self.defer_kept_hover(id) {
            self.refresh_hover();
        }
        Ok(())
    }

    /// Stops the exit of the node `id`, which fades in again from where it
    /// is and takes the back action first, and returns the owner the exit
    /// kept.
    ///
    /// Returns an error when the node is gone or fades for a stylesheet alone,
    /// whose exit ends here. The caller then mounts another node, which goes
    /// on from the share of its opacity in the error.
    pub(crate) fn cancel_exit(&mut self, id: WidgetId) -> Result<Owner, f32> {
        let node = self.nodes.get_mut(id).ok_or(0.0_f32)?;
        let rebuilds = node.exit.as_ref().ok_or(0.0_f32)?.rebuilds;
        self.exited.retain(|exited| *exited != id);
        let presence = node.presence.as_deref_mut();
        if rebuilds {
            let share = presence.map_or(0.0, |presence| presence.at(self.now));
            self.remove(id);
            return Err(share);
        }
        let exit = node.exit.take().ok_or(0.0_f32)?;
        if let Some(presence) = presence {
            presence.set_exiting(None);
        }
        let parent = node.parent;
        // Marked for layout, though nothing moves, so the next frame paints
        // the fade and its layout pass resolves the focus traps.
        self.mark(id, Dirty::Layout);
        self.push_a11y_visible_subtree(id);
        self.resume_kept_placements(id);
        if let Some(parent) = parent {
            self.push_a11y(parent);
        }
        crate::back::renew(self, id, &exit.owner);
        Ok(exit.owner)
    }

    /// Removes every node whose exit finished at its last paint, and cleans
    /// up the owner each exit kept. The nodes stay withdrawn until they are
    /// gone, so the focus, which left them as they began to fade, stays where
    /// it is.
    pub(crate) fn finish_exits(&mut self) {
        let mut exited = std::mem::take(&mut self.exited);
        for id in exited.drain(..) {
            if self.nodes.get(id).is_some_and(|node| node.exit.is_some()) {
                self.remove(id);
            }
        }
        self.exited = exited;
    }

    /// Returns whether a node waits for the next paint.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn waits_for_paint(&self) -> bool {
        !self.paint_queue.is_empty() || !self.animating.is_empty()
    }

    /// Ends every exit as if its fade was over, for a tree that nobody sees.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn end_exits(&mut self) {
        let waiting = self.paint_queue.iter().chain(&self.animating);
        let exits =
            waiting.filter(|id| self.nodes.get(**id).is_some_and(|node| node.exit.is_some()));
        self.exited.extend(exits);
        self.finish_exits();
    }

    /// Queues for paint every node whose motion was still moving at the
    /// last paint, a spring or a widget that animates.
    ///
    /// The nodes are queued for paint alone, without the accessibility
    /// update a repaint of a projected node queues, since motion changes no
    /// semantics, and without their ancestors.
    pub(crate) fn queue_animations(&mut self) {
        std::mem::swap(&mut self.animating, &mut self.animating_taken);
        for id in self.animating_taken.drain(..) {
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            if node.dirty == Dirty::Clean {
                node.dirty = Dirty::Paint;
                self.paint_queue.push(id);
            }
        }
    }

    /// Forgets the queued nodes that are gone, and the damage when there are
    /// more pieces of it than nodes. A tree that takes updates without a frame
    /// would keep both for everything that came, went or moved.
    ///
    /// Returns whether damage was forgotten, so the next frame must repaint
    /// everything.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn trim_pending(&mut self) -> bool {
        let nodes = &self.nodes;
        self.paint_queue.retain(|id| nodes.contains_key(*id));
        let much = self.pending_damage.len() > self.nodes.len();
        if much {
            self.pending_damage.clear();
        }
        much
    }

    /// Raises the node's dirty flag to `dirty` and queues it for painting the
    /// first time it leaves [`Dirty::Clean`].
    ///
    /// Paint and layout changes independently mark the widget for accessibility.
    ///
    /// Marking the node for layout also invalidates the size the layout engine
    /// cached for it and its ancestors, because a widget can change what it
    /// measures without any change to its style.
    ///
    /// A stale id does nothing.
    pub(crate) fn mark(&mut self, id: WidgetId, dirty: Dirty) {
        if dirty != Dirty::Clean {
            self.mark_render(id, dirty);
            self.mark_a11y(id, dirty == Dirty::Layout);
        }
    }

    /// Marks what a widget returned for a change of its own.
    ///
    /// A layout mark of a widget that vouches for its measure waits until the
    /// widget measured again, because only another size concerns the nodes
    /// around it.
    pub(crate) fn mark_from_widget(&mut self, id: WidgetId, dirty: Dirty) {
        let node = self.nodes.get_mut(id).filter(|node| {
            dirty == Dirty::Layout && node.dirty < dirty && node.can_compare_measures()
        });
        let Some(node) = node else {
            self.mark(id, dirty);
            return;
        };
        if !std::mem::replace(&mut node.unmeasured, true) {
            self.unmeasured.push(id);
        }
        self.forget_wanted_size();
        self.mark_render(id, Dirty::Paint);
        self.mark_a11y(id, true);
    }

    /// Measures the nodes again whose widget asked for a layout, and marks
    /// those for layout that have another size now. Returns whether one kept
    /// its size.
    pub(super) fn compare_measures(&mut self) -> bool {
        let mut kept = false;
        let mut waiting = std::mem::take(&mut self.unmeasured);
        for id in waiting.drain(..) {
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            node.unmeasured = false;
            if node.dirty == Dirty::Layout {
                continue;
            }
            let same = !node.measures.is_empty() && node.measures_the_same();
            kept |= same;
            self.mark_render(id, if same { Dirty::Paint } else { Dirty::Layout });
        }
        self.unmeasured = waiting;
        kept
    }

    /// Marks rendering work alone, for a change that no description tells of.
    pub(crate) fn mark_render(&mut self, id: WidgetId, dirty: Dirty) {
        if dirty == Dirty::Layout {
            self.forget_wanted_size();
        }
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.dirty >= dirty {
            return;
        }
        if node.dirty == Dirty::Clean {
            self.paint_queue.push(id);
        }
        node.dirty = dirty;
        if dirty == Dirty::Layout {
            node.measures.clear();
            node.forgot_measure = false;
            let taffy = node.taffy;
            if !self.layout_dirty {
                self.request_layout(id);
            }
            self.taffy
                .mark_dirty(taffy)
                .expect("every widget node has a live layout node");
        }
    }

    /// Returns whether the element or widget supplies a role, regardless of visibility.
    pub(crate) fn has_role(&self, id: WidgetId) -> bool {
        self.nodes.get(id).and_then(Self::query_role).is_some()
    }

    /// Marks the rendering work requested by a widget binding. A departing
    /// node resolves to its projected parent when changes are taken. A new
    /// member needs both its own description and its parent's child list.
    pub(crate) fn mark_bound_widget(&mut self, id: WidgetId, dirty: Dirty, was_projected: bool) {
        if dirty == Dirty::Clean && was_projected != Self::query_role(&self.nodes[id]).is_some() {
            self.push_a11y(id);
        } else {
            self.mark_from_widget(id, dirty);
        }
    }

    /// Returns the direction of the app, which subtrees can override.
    pub(crate) fn default_writing_direction(&self) -> WritingDirection {
        self.writing_direction
    }

    /// Updates the app default and resolves the mounted tree against it.
    pub(crate) fn set_writing_direction(&mut self, direction: WritingDirection) {
        if self.writing_direction == direction {
            return;
        }
        self.writing_direction = direction;
        if let Some(root) = self.root {
            self.refresh_writing_direction(root);
        }
    }

    /// Sets a subtree override. A stale id or an unchanged effective
    /// direction does not invalidate layout.
    pub(crate) fn set_node_writing_direction(&mut self, id: WidgetId, direction: WritingDirection) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        node.writing_direction = Some(direction);
        self.refresh_writing_direction(id);
    }

    fn inherited_direction(&self, parent: Option<WidgetId>) -> WritingDirection {
        parent.map_or(self.writing_direction, |id| {
            self.nodes[id].resolved_direction
        })
    }

    fn refresh_writing_direction(&mut self, id: WidgetId) {
        let inherited = self.inherited_direction(self.nodes[id].parent);
        let mut changed = std::mem::take(&mut self.walk);
        if self.refresh_direction_branch(id, inherited, &mut changed) {
            self.refresh_overlay_directions(id, &mut changed);
        }
        for &id in &changed {
            let node = &mut self.nodes[id];
            node.owner.with(|| {
                node.widget
                    .writing_direction_changed(node.resolved_direction)
            });
        }
        for id in changed.drain(..) {
            self.styles_changed(cascade::StyleChange::Direction(id));
        }
        self.walk = changed;
    }

    /// Resolves each affected overlay independently of the others. Paint
    /// order need not visit an overlay before an overlay it hosts.
    fn refresh_overlay_directions(&mut self, changed: WidgetId, updates: &mut Vec<WidgetId>) {
        for i in 0..self.overlays.len() {
            let root = self.overlays[i].root;
            if root == changed || !self.is_within(root, changed) {
                continue;
            }
            let mut ancestor = self.nodes[root].parent;
            let mut inherited = self.writing_direction;
            while let Some(id) = ancestor {
                let node = &self.nodes[id];
                if let Some(direction) = node.writing_direction {
                    inherited = direction;
                    break;
                }
                ancestor = node.parent;
            }
            self.refresh_direction_branch(root, inherited, updates);
        }
    }

    /// Updates an ordinary subtree, skipping branches that keep their
    /// current effective direction. Overlay roots are handled separately.
    fn refresh_direction_branch(
        &mut self,
        root: WidgetId,
        inherited: WritingDirection,
        updates: &mut Vec<WidgetId>,
    ) -> bool {
        if !self.resolve_direction(root, inherited) {
            return false;
        }
        updates.push(root);
        self.inherited_walk
            .extend(self.nodes[root].children.iter().copied());
        while let Some(id) = self.inherited_walk.pop() {
            let inherited = self.inherited_direction(self.nodes[id].parent);
            if self.resolve_direction(id, inherited) {
                updates.push(id);
                self.inherited_walk
                    .extend(self.nodes[id].children.iter().copied());
            }
        }
        true
    }

    fn resolve_direction(&mut self, id: WidgetId, inherited: WritingDirection) -> bool {
        let node = &mut self.nodes[id];
        let resolved = node.writing_direction.unwrap_or(inherited);
        if node.resolved_direction == resolved {
            return false;
        }
        node.arm_direction_clip_retest();
        node.resolved_direction = resolved;
        self.sync_layout_style(id);
        true
    }

    fn sync_layout_style(&mut self, id: WidgetId) {
        let taffy = self.nodes[id].taffy;
        let was_block = self
            .taffy
            .style(taffy)
            .expect("every widget node has a live layout node")
            .display
            == taffy::Display::Block;
        let style = self.node_taffy_style(id);
        let is_block = style.display == taffy::Display::Block;
        self.taffy
            .set_style(taffy, style)
            .expect("every widget node has a live layout node");
        self.forget_extent(id);
        self.mark(id, Dirty::Layout);
        if was_block != is_block {
            for at in 0..self.nodes[id].children.len() {
                let child = self.nodes[id].children[at];
                let style = self.node_taffy_style(child);
                self.taffy
                    .set_style(self.nodes[child].taffy, style)
                    .expect("every widget node has a live layout node");
                self.mark(child, Dirty::Layout);
            }
        }
    }

    /// The layout engine's style for the live node `id`, from its resolved
    /// layout properties and its parent.
    fn node_taffy_style(&self, id: WidgetId) -> taffy::Style {
        let node = &self.nodes[id];
        let mut style = self.taffy_style(
            &node.resolved.layout,
            node.resolved_direction,
            node.parent,
            &node.theme,
        );
        if node.clears_covered
            && let Some(own) = fixed_padding(&style)
        {
            style.padding = self.padding_around_covered(own);
        }
        if let Some(limit) = self.overlay_max_height(id) {
            style.max_size.height = taffy::LengthPercentageAuto::length(limit);
        }
        style
    }

    /// The nodes that add what the system covers to a padding that is a share
    /// of the box around them, each with its style before that. Only a layout
    /// tells how large such a share is.
    pub(super) fn covered_shares(&mut self) -> Vec<(taffy::NodeId, taffy::Style)> {
        let nodes = &self.nodes;
        self.clearing.retain(|&id| nodes.contains_key(id));
        if self.covered == Edges::all(0.0) {
            return Vec::new();
        }
        self.clearing
            .iter()
            .map(|&id| (self.nodes[id].taffy, self.node_taffy_style(id)))
            .filter(|(_, style)| fixed_padding(style).is_none())
            .collect()
    }

    /// Adds what the system covers of the window to the padding `own`.
    pub(super) fn padding_around_covered(
        &self,
        own: taffy::Rect<f32>,
    ) -> taffy::Rect<taffy::LengthPercentage> {
        let covered = self.covered;
        taffy::Rect {
            left: taffy::LengthPercentage::length(own.left + covered.left),
            right: taffy::LengthPercentage::length(own.right + covered.right),
            top: taffy::LengthPercentage::length(own.top + covered.top),
            bottom: taffy::LengthPercentage::length(own.bottom + covered.bottom),
        }
    }

    /// Adds what the system covers of the window to the node's padding, as it
    /// is now.
    pub(crate) fn clear_covered(&mut self, id: WidgetId) {
        if let Some(node) = self.nodes.get_mut(id) {
            if !std::mem::replace(&mut node.clears_covered, true) {
                self.clearing.push(id);
            }
            self.sync_layout_style(id);
        }
    }

    /// The layout engine's style for `layout` under `parent`.
    ///
    /// A block lines its children up across its width by their
    /// `justify_self`, so a child of a block takes it from its
    /// [`LayoutProps::align_self`]. A grid reads `justify_self` on the
    /// other axis, so no other child sets it.
    fn taffy_style(
        &self,
        layout: &LayoutProps,
        direction: WritingDirection,
        parent: Option<WidgetId>,
        theme: &Theme,
    ) -> taffy::Style {
        let mut style = layout.to_taffy(direction, theme);
        if parent
            .and_then(|parent| self.nodes.get(parent))
            .is_some_and(|parent| parent.resolved.layout.display == Display::Block)
        {
            style.justify_self = style.align_self;
        }
        style
    }

    /// Returns the node's resolved style, with the active variant patches
    /// applied, or `None` when the id is stale.
    pub(crate) fn style(&self, id: WidgetId) -> Option<&Style> {
        self.nodes.get(id).map(|node| &node.resolved)
    }

    /// Sets the style patches the node resolves its style from, and resolves
    /// the style again.
    ///
    /// Called once, while the node is being mounted, before the interaction
    /// bits are set. A stale id does nothing.
    pub(crate) fn set_variants(&mut self, id: WidgetId, variants: Option<Rc<Variants>>) {
        if let Some(node) = self.nodes.get_mut(id) {
            if let Some(variants) = &variants
                && node.transition.is_none()
                && variants.has_spring()
            {
                node.transition = Some(Box::new(Transition::new(Spring::SMOOTH)));
                self.transitions_mounted = true;
            }
            node.variants = variants;
        }
        self.re_resolve(id);
    }

    /// Applies `apply` to the node's base layout properties, then resolves
    /// the style again.
    ///
    /// The resolved style decides what the change invalidated: when its
    /// layout properties differ from the ones the last resolution produced,
    /// the layout engine's style is updated and the node marked for layout;
    /// otherwise nothing happens when the resolved style did not change, or
    /// the node is marked for paint when only its paint properties changed. A
    /// patch can hold a base change back, and then no node is marked at all.
    /// A stale id does nothing.
    pub(crate) fn apply_layout(&mut self, id: WidgetId, apply: impl FnOnce(&mut LayoutProps)) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let mut layout = node.base.layout.clone();
        apply(&mut layout);
        if layout == node.base.layout {
            return;
        }
        node.base.layout = layout;
        self.re_resolve(id);
    }

    /// Applies `apply` to the node's base paint properties, then resolves the
    /// style again, as [`WidgetTree::apply_layout`] does for layout
    /// properties. A stale id does nothing.
    pub(crate) fn apply_paint(&mut self, id: WidgetId, apply: impl FnOnce(&mut PaintProps)) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let mut paint = node.base.paint.clone();
        apply(&mut paint);
        if paint == node.base.paint {
            return;
        }
        node.base.paint = paint;
        self.re_resolve(id);
    }

    /// Sets the node's own opacity, or leaves the opacity to the stylesheets.
    /// A stale id does nothing.
    pub(crate) fn apply_opacity(&mut self, id: WidgetId, opacity: Option<f32>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        match opacity {
            Some(_) => node.inline_fields.insert(StyleField::Opacity),
            None => node.inline_fields.remove(StyleField::Opacity),
        }
        node.base.paint.opacity = opacity.unwrap_or(1.0);
        self.re_resolve(id);
    }

    /// Writes a text binding, including its authored size unit.
    pub(crate) fn apply_text(&mut self, id: WidgetId, apply: impl FnOnce(&mut Style)) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let old = node.base.text.clone();
        let rest = |style: &Style| (style.font_size_in_em, style.letter_spacing());
        let was = rest(&node.base);
        apply(&mut node.base);
        if old != node.base.text || was != rest(&node.base) {
            self.re_resolve(id);
        }
    }

    /// Recomputes the node's resolved style from its base style, its variant
    /// patches and its interaction state, with the window's size for the top
    /// node of an overlay that covers the window, and marks the node for
    /// what the change invalidated.
    ///
    /// A change to the resolved layout properties updates the layout engine's
    /// style and marks the node for layout; a change to the paint properties
    /// alone marks it for paint. An equal resolved style does nothing, so a
    /// patch that rewrites a value the resolved style already has repaints
    /// nothing. A node that the resolution hid loses the keyboard focus at
    /// once, before the style can draw a focus ring on a hidden node. A stale
    /// id does nothing.
    pub(crate) fn re_resolve(&mut self, id: WidgetId) {
        let (dirty, scope) = self.re_resolve_one(id);
        if dirty != Dirty::Clean || scope {
            self.restyle_inherits(id, scope);
        }
    }

    fn sample_text(
        &self,
        id: WidgetId,
        style: &Style,
        target: Color,
        ink: &crate::stylesheet::Ink,
    ) -> Color {
        if let Some(spring) = style.paint.transition_of(Moved::Text)
            && style.text.color.is_some()
            && let Some(transition) = self.nodes[id].transition.as_ref()
        {
            let jump = self.reduced_motion
                || transition
                    .joining_text(ink)
                    .is_some_and(|owner| self.ink_moving(owner));
            transition
                .sample_text_color(target, self.now, jump, spring, ink)
                .0
        } else {
            target
        }
    }

    /// Gives the root and an overlay that covers the window the size of the
    /// window, over whatever size their base asks for. An overlay gets that one
    /// back once it stops covering, and a window can ask the root for it. The
    /// content of a frame fills what the frame leaves in the same way.
    fn take_window_size(&self, id: WidgetId, style: &mut Style) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.framed == Some(id) {
            style.layout.width = Length::pct(100.0);
            style.layout.height = Length::pct(100.0);
            return;
        }
        let Some(viewport) = self.viewport else {
            return;
        };
        let overlay = self.overlays.iter().find(|overlay| overlay.root == id);
        let placement = overlay.map(|overlay| overlay.placement);
        if self.root == Some(id) || placement == Some(overlay::Placement::Cover) {
            style.layout.width = Length::px(viewport.width);
            style.layout.height = Length::px(viewport.height);
        } else if placement == Some(overlay::Placement::Sheet)
            && let Some(sheets) = &self.sheets
        {
            (sheets.widen)(self, id, viewport.width, style);
        }
    }

    fn re_resolve_one(&mut self, id: WidgetId) -> (Dirty, bool) {
        let Some(node) = self.nodes.get(id) else {
            return (Dirty::Clean, false);
        };
        #[cfg(feature = "devtools")]
        {
            self.style_revision = self.style_revision.wrapping_add(1);
        }
        let empty = Variants::default();
        let variants = node.variants.as_deref().unwrap_or(&empty);
        let cascaded = self
            .style_hooks
            .and_then(|hooks| (hooks.resolve)(self, id, variants));
        let ink_changed = cascaded.as_ref().is_some_and(|result| result.ink_changed);
        let (cascaded_style, next_theme, text_paint) = cascaded
            .map_or((None, self.theme.clone(), Default::default()), |result| {
                (result.style, result.theme, result.text_paint)
            });
        let links_changed = ink_changed
            || node
                .transition
                .as_ref()
                .is_some_and(|t| t.text_paint != text_paint);
        let mut resolved =
            cascaded_style.unwrap_or_else(|| resolve(&node.base, variants, node.interaction));
        let font = self.font_below(node.parent);
        let font_size = font.authored(&resolved);
        let mut text = match node.parent {
            Some(parent) => resolved.compute_text(&self.nodes[parent].text, font, &next_theme),
            None => resolved.compute_text(&ComputedText::initial(&self.theme), font, &next_theme),
        };
        let target = text.color;
        let ink = text_paint
            .as_ref()
            .map_or(&crate::stylesheet::Ink::Independent, |paint| &paint.text);
        text.color = self.sample_text(id, &resolved, target, ink);
        let watchers = node.handlers.watchers.as_ref();
        if watchers.is_some_and(|watchers| watchers.height_follows_text) {
            let growth = self.text_scale.line_box_growth();
            for height in [&mut resolved.layout.height, &mut resolved.layout.min_height] {
                if let Length::Px(height) = height {
                    *height *= growth;
                }
            }
        }
        resolved.layout.compute_lengths(&text);
        let missing_text = resolved.text.color.map_or_else(
            || {
                node.parent
                    .is_some_and(|parent| self.nodes[parent].missing_text)
            },
            |value| value.unresolved(target, &next_theme),
        );
        let validity_changed = missing_text != node.missing_text;
        let text_changed = text != node.text || font_size != node.font_size || validity_changed;
        let scope_changed = next_theme != node.theme;
        let scope_paint = scope_changed && node.uses_tokens;
        let scope_layout =
            scope_changed && resolved.layout.spacing_changed(&node.theme, &next_theme);
        if self.root == Some(id) {
            let size = (resolved.layout.width, resolved.layout.height);
            if size != self.root_size {
                self.root_size = size;
                if let Some((_, answer)) = &mut self.wanted {
                    *answer = None;
                }
            }
        }
        self.take_window_size(id, &mut resolved);
        if resolved == node.resolved && !scope_changed && !text_changed && !links_changed {
            let parts = self.refresh_parts(id);
            self.mark_from_widget(id, parts);
            return (parts, false);
        }
        let became_hidden = resolved.layout.hidden && !node.resolved.layout.hidden;
        let became_visible = !resolved.layout.hidden && node.resolved.layout.hidden;
        let color_changed = text.color != node.text.color || validity_changed;
        let layout_changed = scope_layout
            || resolved.layout != node.resolved.layout
            || !node.text.same_metrics(&text);
        let paint_changed = scope_paint
            || links_changed
            || resolved.paint != node.resolved.paint
            || ((color_changed || text.align != node.text.align) && node.uses_text)
            || resolved.text != node.resolved.text
            || resolved.font_size_in_em != node.resolved.font_size_in_em
            || (node.transition.is_some() && scope_changed && resolved.text.color.is_some());
        let eligibility_clip =
            self.recheck_eligibility_clip && (self.holds_pointer() || self.pointer_inside());
        let clip_source = if self.recheck_eligibility_clip {
            ClipSource::External
        } else {
            self.resolving_hover_clip
        };
        let ordinary_hover = clip_source != ClipSource::External;
        let queued_eligibility = ordinary_hover && !self.hover_clip_roots.get(id).is_empty();
        let track_bound_clip = !ordinary_hover && (self.holds_pointer() || self.pointer_inside());
        let watching_clip = node.clip_retest.get().is_eligibility();
        let supersedes_unacknowledged_clip =
            ordinary_hover && self.unacknowledged_clips.contains_key(&id);
        let paired_clip = eligibility_clip
            || (track_bound_clip
                && (watching_clip || self.eligibility_clip_observations.contains(id)));
        let tracks_clip = eligibility_clip
            || queued_eligibility
            || track_bound_clip
            || watching_clip
            || supersedes_unacknowledged_clip;
        let animated_clip = node.transition.is_some() || resolved.paint.transition.is_some();
        let old_clips = node.resolved.layout.overflow.clips();
        let new_clips = resolved.layout.overflow.clips();
        if old_clips && !new_clips {
            self.inset_clip_outer_radii.remove(&id);
        }
        let mut clip_layout = ClipCorners::default();
        if old_clips != new_clips {
            clip_layout = ClipCorners::OVERFLOW;
        }
        if (old_clips || new_clips)
            && node.resolved.layout.border_width != resolved.layout.border_width
            && node
                .resolved
                .layout
                .border_width
                .resolve(node.resolved_direction)
                != resolved
                    .layout
                    .border_width
                    .resolve(node.resolved_direction)
        {
            clip_layout = clip_layout.union(ClipCorners::BORDER);
        }
        let remember_radius_source = !node.children.is_empty()
            && (node.resolved.paint.corner_radius != resolved.paint.corner_radius || scope_changed);
        let (older_radii, radius_changes) =
            if animated_clip || (tracks_clip && (old_clips || new_clips)) || remember_radius_source
            {
                let radii = |style, theme| {
                    crate::animation::provisional_corners(style, theme, node.resolved_direction)
                };
                let old = radii(&node.resolved, &node.theme);
                (
                    old,
                    ClipCorners::between(old, radii(&resolved, &next_theme)),
                )
            } else {
                (Corners::ZERO, ClipCorners::default())
            };
        let source_changes = radius_changes.union(clip_layout);
        if !node.children.is_empty() && !source_changes.is_empty() {
            let before = node
                .transition
                .as_deref()
                .filter(|_| node.resolved.paint.transition.is_some() && !self.reduced_motion)
                .map_or(older_radii, |transition| {
                    crate::animation::provisional_corners(
                        transition.animated(),
                        &node.theme,
                        node.resolved_direction,
                    )
                });
            self.pending_clip_sources
                .entry(id)
                .or_insert(PendingClipSources {
                    before,
                    seen: ClipCorners::default(),
                    ordinary: ClipCorners::default(),
                    resting: ClipCorners::default(),
                })
                .record(source_changes, before, clip_source);
            if !ordinary_hover && !self.eligibility_clip_observations.is_empty() {
                self.pair_eligibility_clips = true;
            }
        }
        let clip_changes = if tracks_clip && (old_clips || new_clips) {
            if clip_layout.changes_overflow()
                && new_clips
                && !ordinary_hover
                && let Some(pending) = self.pending_clip_sources.get(&id)
            {
                source_changes.union(pending.seen.without(pending.ordinary))
            } else {
                source_changes
            }
        } else {
            ClipCorners::default()
        };
        if !clip_changes.is_empty() {
            if (paired_clip || track_bound_clip)
                && !node.children.is_empty()
                && !node.withdrawn()
                && self.clip_holds(id, self.pointer)
            {
                UnacknowledgedClip::record(
                    &mut self.unacknowledged_clips,
                    id,
                    clip_changes,
                    node.clip_radii,
                );
                self.pair_eligibility_clips = true;
            }
            if paired_clip {
                self.eligibility_clip_observations.insert(id);
                self.pair_eligibility_clips = true;
                self.hover_clip_roots.insert(id, clip_changes);
            } else if ordinary_hover {
                UnacknowledgedClip::forget(&mut self.unacknowledged_clips, id, clip_changes);
                if queued_eligibility {
                    self.hover_clip_roots.forget(id, clip_changes);
                }
                if watching_clip {
                    let remaining = node.eligibility_clip_corners.get().without(clip_changes);
                    node.keep_eligibility_clip_corners(remaining);
                    if remaining.is_empty() {
                        self.armed_clip_footprints.get_mut().remove(&id);
                    }
                }
            }
        }
        if let Some(spring) = resolved.paint.transition
            && node.transition.is_none()
        {
            self.nodes[id].transition = Some(Box::new(Transition::new(spring)));
            self.transitions_mounted = true;
        }
        let node = &mut self.nodes[id];
        let content_changed = resolved.paint.content() != node.resolved.paint.content();
        let duration = resolved.paint.animation_duration();
        let duration_changed = duration != node.resolved.paint.animation_duration();
        if let Some(transition) = &mut node.transition {
            transition.text_paint = text_paint;
            if !radius_changes.is_empty() {
                transition.mark_radius_source(radius_changes, clip_source);
            }
        }
        self.transforms_mounted |= turned::opens(&resolved);
        node.resolved = resolved;
        node.theme = next_theme;
        node.missing_text = missing_text;
        let requested = if text_changed {
            node.text = text;
            node.font_size = font_size;
            node.owner.with(|| node.widget.text_changed(&node.text))
        } else {
            Dirty::Clean
        };
        let requested = if content_changed {
            let content = node.resolved.paint.shared_content();
            requested.max(node.owner.with(|| node.widget.content_changed(content)))
        } else {
            requested
        };
        if duration_changed {
            let node = &mut self.nodes[id];
            node.owner
                .with(|| node.widget.animation_duration_changed(duration));
        }
        if layout_changed {
            let node = &mut self.nodes[id];
            let layout = &node.resolved.layout;
            node.owner.with(|| node.widget.layout_style_changed(layout));
        }
        let requested = requested.max(self.refresh_parts(id));
        if color_changed {
            self.mark_text_color_children(id);
        }
        let dirty = if layout_changed {
            self.sync_layout_style(id);
            Dirty::Layout
        } else {
            let dirty = if paint_changed {
                requested.max(Dirty::Paint)
            } else {
                requested
            };
            self.mark_from_widget(id, dirty);
            dirty
        };
        if !clip_changes.is_empty() && paired_clip {
            self.start_eligibility_clip_watch(id, clip_changes.radii_only());
        }
        if became_hidden {
            self.drop_focus_after_kept_moves();
        }
        if (became_hidden || became_visible)
            && let Some(parent) = self.nodes.get(id).and_then(|node| node.parent)
        {
            self.push_a11y(parent);
        }
        if became_visible {
            self.push_a11y_visible_subtree(id);
        }
        (dirty, scope_changed || text_changed)
    }

    /// Repaints only children that opt into the parent's text color.
    pub(crate) fn mark_text_color_children(&mut self, parent: WidgetId) {
        let mut i = 0;
        while let Some(child) = self
            .nodes
            .get(parent)
            .and_then(|node| node.children.get(i))
            .copied()
        {
            if self.nodes[child].with_widget(Widget::uses_parent_text_color) {
                self.mark(child, Dirty::Paint);
            }
            i += 1;
        }
    }

    /// What the parts and children of `parent` take their font size from.
    fn font_below(&self, parent: Option<WidgetId>) -> FontSize {
        FontSize {
            parent: parent
                .and_then(|id| self.nodes.get(id))
                .map_or(FontSize::INITIAL, |node| node.font_size),
            scale: self.text_scale,
        }
    }

    /// Shows every text at the size `scale` gives it from the next layout on.
    ///
    /// Each widget hears of it, also where the size its node names stays the
    /// same, because it can hold text of other sizes.
    pub(crate) fn set_text_scale(&mut self, scale: TextScale) {
        if self.text_scale != scale {
            self.text_scale = scale;
            let ids: Vec<WidgetId> = self.nodes.keys().collect();
            for id in ids {
                let node = &mut self.nodes[id];
                let dirty = node.owner.with(|| node.widget.text_changed(&node.text));
                self.mark_from_widget(id, dirty);
            }
            self.rematch_all();
        }
    }

    /// Returns where the app's own view starts, which is the root unless a frame is
    /// around it.
    pub(crate) fn app_root(&self) -> Option<WidgetId> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.framed.is_some() {
            return self.framed;
        }
        self.root
    }

    pub(crate) fn root_theme(&self) -> &Theme {
        self.app_root()
            .and_then(|id| self.nodes.get(id))
            .map_or(&self.theme, |node| &node.theme)
    }

    /// Applies the effective scheme after the app override and system preference
    /// have been resolved. A change refreshes the palette and media environment.
    pub(crate) fn set_color_scheme(&mut self, scheme: ColorScheme) {
        if self.scheme != scheme {
            self.scheme = scheme;
            self.refresh_palette();
            self.set_style_environment();
        }
    }

    pub(crate) fn set_system_accent(&mut self, accent: Option<Color>) {
        let accent = accent.map(|color| Color { a: 255, ..color });
        if self.accent_system != accent {
            self.accent_system = accent;
            self.refresh_palette();
            self.rematch_all();
        }
    }

    pub(crate) fn set_system_contrast(&mut self, more: bool) {
        if self.more_contrast != more {
            self.more_contrast = more;
            self.refresh_palette();
            self.set_style_environment();
        }
    }

    pub(crate) fn set_reduced_transparency(&mut self, reduced: bool) {
        if self.reduced_transparency != reduced {
            self.reduced_transparency = reduced;
            self.set_style_environment();
        }
    }

    fn refresh_palette(&mut self) {
        self.theme =
            crate::stylesheet::default_palette(self.scheme, self.accent_system, self.more_contrast);
    }

    fn set_style_environment(&mut self) {
        let env = crate::stylesheet::media::MediaEnvironment::new(
            self.scheme,
            self.reduced_motion,
            self.more_contrast,
            self.reduced_transparency,
        );
        if self
            .cascade
            .as_mut()
            .is_some_and(|engine| engine.set_media_environment(env))
        {
            self.sheet_hover_dirty = true;
            self.rematch_all();
        }
    }

    pub(crate) fn sheet_observes_motion(&self) -> bool {
        self.cascade
            .as_ref()
            .is_some_and(|engine| engine.observes_motion())
    }

    /// Returns the node's widget as `W`, or `None` when the id is stale or the
    /// widget has another type.
    pub(crate) fn widget_mut<W: Widget>(&mut self, id: WidgetId) -> Option<&mut W> {
        let node = self.nodes.get_mut(id)?;
        (node.widget.as_mut() as &mut dyn Any).downcast_mut::<W>()
    }

    /// Returns the node's reactive owner, or `None` when the id is stale.
    pub(crate) fn owner(&self, id: WidgetId) -> Option<&Owner> {
        self.nodes.get(id).map(|node| &node.owner)
    }

    /// Visits every visible node in paint order, passing the node's depth, the
    /// name of its widget's concrete type and its absolute rectangle.
    ///
    /// The root has depth zero. A hidden node and its subtree are skipped,
    /// because they are laid out as empty and paint nothing. The tree itself
    /// stays private: this is how a caller outside the crate reads its
    /// structure.
    pub(crate) fn visit_nodes(&self, visit: &mut dyn FnMut(usize, &'static str, Rect)) {
        if let Some(root) = self.root {
            self.visit_from(root, 0, visit);
        }
        for overlay in &self.overlays {
            if self.overlay_shown(overlay) {
                self.visit_from(overlay.root, 0, visit);
            }
        }
    }

    /// Appends `id` and its subtree to the visit started by
    /// [`WidgetTree::visit_nodes`].
    fn visit_from(
        &self,
        id: WidgetId,
        depth: usize,
        visit: &mut dyn FnMut(usize, &'static str, Rect),
    ) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if node.resolved.layout.hidden {
            return;
        }
        visit(
            depth,
            node.widget.type_name(),
            self.window_rect(id, node.rect),
        );
        for &child in &node.children {
            self.visit_from(child, depth + 1, visit);
        }
    }

    /// Returns whether any projected accessibility state may have changed
    /// since the last successful accessibility update.
    pub(crate) fn has_a11y_changes(&self) -> bool {
        self.a11y_reset || !self.a11y_dirty.is_empty() || !self.announcements.is_empty()
    }

    /// Resolves the pending marks without acknowledging them. A change in
    /// reachable roots is committed along with the marks after delivery.
    pub(crate) fn pending_a11y_changes(&mut self) -> (A11yChanges, Option<Vec<WidgetId>>) {
        let mut changes = A11yChanges {
            reset: self.a11y_reset,
            ..A11yChanges::default()
        };
        let mut new_tops = None;
        if !self.a11y_tops().eq(self.a11y_tops.iter().copied()) {
            // A dialog opening or closing moves where the reader's reach
            // starts. What it hid comes back with nodes the projection
            // forgot, and what it now hides drops out, so the projection
            // builds everything anew. Overlays opening or closing above the
            // same start only change the roots.
            let tops: Vec<WidgetId> = self.a11y_tops().collect();
            changes.reset |= tops.first() != self.a11y_tops.first();
            new_tops = Some(tops);
            changes.roots_changed = true;
        }
        if changes.reset || self.a11y_dirty.is_empty() {
            return (changes, new_tops);
        }
        let tops = new_tops.as_deref().unwrap_or(&self.a11y_tops);
        let single = self.a11y_dirty.len() == 1;
        let mut reachable = std::mem::take(&mut self.a11y_reachable);
        let mut visited = std::mem::take(&mut self.walk);
        let mut seen = HashSet::new();
        let mut emit = |id| {
            if single || seen.insert(id) {
                changes.changed.push(id);
            }
        };
        for &id in &self.a11y_dirty {
            let visible = if single {
                self.is_present(id) && tops.contains(&self.a11y_top_of(id))
            } else {
                self.batch_reachable(id, tops, &mut reachable, &mut visited)
            };
            let mark = self
                .a11y_pending
                .get_mut(&id)
                .expect("each queued id has a mark");
            if !visible {
                mark.resolved = None;
                continue;
            }
            let node = &self.nodes[id];
            let projected = Self::query_role(node).is_some();
            mark.resolved = Some(projected);
            if projected {
                emit(id);
                if node.projected == Some(true) {
                    continue;
                }
            } else if node.projected == Some(false) && !mark.affects_parent {
                continue;
            }
            match self.nearest_projected_ancestor(id) {
                Some(parent) => emit(parent),
                None => changes.roots_changed = true,
            }
        }
        clear_a11y_batch(&mut reachable, &mut visited);
        self.a11y_reachable = reachable;
        self.walk = visited;
        (changes, new_tops)
    }

    /// Shares visibility results across the marked paths. Checking each path
    /// separately took 262,144 ancestor visits for 512 nested paint marks.
    /// Each overlay is a separate layout root. Only a visited layout root
    /// needs its layer and host visibility checked against the accessible tops.
    fn batch_reachable(
        &self,
        id: WidgetId,
        tops: &[WidgetId],
        reachable: &mut HashMap<WidgetId, bool>,
        visited: &mut Vec<WidgetId>,
    ) -> bool {
        let start = visited.len();
        let mut current = id;
        let visible = loop {
            if let Some(&visible) = reachable.get(&current) {
                break visible;
            }
            visited.push(current);
            let Some(node) = self.nodes.get(current) else {
                break false;
            };
            let Some(parent) = node
                .parent
                .filter(|_| self.taffy.parent(node.taffy).is_some())
            else {
                break tops.contains(&current);
            };
            if node.withdrawn() {
                break false;
            }
            current = parent;
        };
        for &id in &visited[start..] {
            reachable.insert(id, visible);
        }
        visible
    }

    /// Acknowledges a successfully resolved update, including stale widget ids.
    pub(crate) fn finish_a11y_changes(
        &mut self,
        new_tops: Option<Vec<WidgetId>>,
        reset: bool,
        full: Option<&[SemanticsNode]>,
    ) -> Vec<Announcement> {
        if reset || full.is_some() {
            for node in self.nodes.values_mut() {
                node.projected = full.map(|_| false);
            }
            if let Some(members) = full {
                for member in members {
                    if let Some(node) = self.nodes.get_mut(member.id) {
                        node.projected = Some(true);
                    }
                }
            }
        } else {
            for &id in &self.a11y_dirty {
                if let Some(node) = self.nodes.get_mut(id) {
                    node.projected = self.a11y_pending[&id].resolved;
                }
            }
        }
        if let Some(tops) = new_tops {
            self.a11y_tops = tops;
        }
        clear_a11y_batch(&mut self.a11y_pending, &mut self.a11y_dirty);
        self.a11y_reset = false;
        std::mem::take(&mut self.announcements)
            .into_iter()
            .map(|pending| pending.announcement)
            .collect()
    }

    /// Takes the current set of changes for an ID-only consumer.
    pub(crate) fn take_a11y_changes(&mut self) -> A11yChanges {
        let (mut changes, tops) = self.pending_a11y_changes();
        changes.announcements = self.finish_a11y_changes(tops, changes.reset, None);
        changes
    }

    /// Returns whether `id` is live and neither it nor an ancestor is hidden
    /// or fading out. This follows overlay hosts too, regardless of clipping.
    fn is_present(&self, id: WidgetId) -> bool {
        let mut next = Some(id);
        while let Some(current) = next {
            let Some(node) = self.nodes.get(current) else {
                return false;
            };
            if node.withdrawn() {
                return false;
            }
            next = node.parent;
        }
        true
    }

    /// Records that the projected state of `id` may have changed.
    ///
    /// Structural changes to an unprojected widget can affect its projected parent.
    pub(crate) fn push_a11y(&mut self, id: WidgetId) {
        self.mark_a11y(id, true);
    }

    /// Records that the description of `id` may have changed, and with
    /// `affects_parent` that its place among its parent's children may have.
    pub(crate) fn mark_a11y(&mut self, id: WidgetId, affects_parent: bool) {
        if self.a11y_reset || !self.nodes.contains_key(id) {
            return;
        }
        match self.a11y_pending.entry(id) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().affects_parent |= affects_parent;
            }
            Entry::Vacant(entry) => {
                if self.a11y_dirty.len() == A11Y_DIRTY_CAP {
                    self.a11y_reset = true;
                    return;
                }
                entry.insert(PendingA11y {
                    resolved: None,
                    affects_parent,
                });
                self.a11y_dirty.push(id);
            }
        }
    }

    /// Queues `messages`, which the announcer attached to `id` took, for the
    /// next projection, or drops them when `id` is gone, hidden or fading
    /// out.
    pub(crate) fn announce(
        &mut self,
        id: WidgetId,
        messages: impl IntoIterator<Item = crate::semantics::PendingAnnouncement>,
    ) {
        if !self.is_present(id) {
            return;
        }
        for message in messages {
            message.insert_in_posting_order(&mut self.announcements);
        }
    }

    /// Records `id` and its visible subtree as changed.
    ///
    /// A node that becomes visible again reattaches in the projection, so
    /// every descendant that is visible again has to be rebuilt too.
    fn push_a11y_visible_subtree(&mut self, id: WidgetId) {
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            if node.withdrawn() {
                continue;
            }
            let children = node.children.clone();
            self.push_a11y(current);
            stack.extend_from_slice(&children);
        }
    }

    /// Sets the role the projection reports for `id`.
    ///
    /// Called once, while the node is being mounted. A stale id does nothing.
    pub(crate) fn set_a11y_role(&mut self, id: WidgetId, role: Option<Role>) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.a11y_role = role;
        }
    }

    /// Sets the accessible label of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_label`](crate::element::Element::accessible_label)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_label(&mut self, id: WidgetId, label: Option<String>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.a11y_label == label {
            return;
        }
        node.a11y_label = label;
        self.push_a11y(id);
    }

    /// Sets the accessible name used if the widget does not report one.
    pub(crate) fn set_default_a11y_label(&mut self, id: WidgetId, label: String) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        node.a11y_extra.get_or_insert_default().default_label = Some(label);
        self.push_a11y(id);
    }

    /// Sets the accessible checked state of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_checked`](crate::element::Element::accessible_checked)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_checked(&mut self, id: WidgetId, checked: Option<Checked>) {
        let before = self.style_conditions(id);
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.a11y_checked == checked {
            return;
        }
        node.a11y_checked = checked;
        self.push_a11y(id);
        self.styles_changed(cascade::StyleChange::Conditions(id, before));
    }

    /// Sets the accessible description of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_description`](crate::element::Element::accessible_description)
    /// builder value. An empty description is none. A stale id does
    /// nothing.
    pub(crate) fn set_a11y_description(&mut self, id: WidgetId, text: String, is_default: bool) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let description = (!text.is_empty()).then_some(text);
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.description == description && extra.description_is_default == is_default {
            return;
        }
        extra.description = description;
        extra.description_is_default = is_default;
        self.push_a11y(id);
    }

    /// Sets the accessible value of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_value`](crate::element::Element::accessible_value)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_value(&mut self, id: WidgetId, value: Option<String>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.value == value {
            return;
        }
        extra.value = value;
        self.push_a11y(id);
    }

    /// Sets whether `id` is the picked choice of its set and records the
    /// change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_selected`](crate::element::Element::accessible_selected)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_selected(&mut self, id: WidgetId, selected: Option<bool>) {
        let before = self.style_conditions(id);
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.selected == selected {
            return;
        }
        extra.selected = selected;
        self.push_a11y(id);
        self.styles_changed(cascade::StyleChange::Conditions(id, before));
    }

    /// Makes `id` the node that the keys act on without the focus, or no
    /// longer that node, and records the change on the focused node.
    ///
    /// Called by the binding of an
    /// [`accessible_active`](crate::element::Element::accessible_active)
    /// builder value.
    pub(crate) fn set_a11y_active(&mut self, id: WidgetId, active: bool) {
        if active == (self.a11y_active == Some(id)) {
            return;
        }
        self.a11y_active = active.then_some(id);
        if let Some(focused) = self.focused() {
            self.push_a11y(focused);
        }
    }

    /// Returns the node that the keys act on while the focus is on another
    /// one, when a screen reader reaches both.
    pub(crate) fn active_descendant(&self) -> Option<WidgetId> {
        self.focused()?;
        self.a11y_active.filter(|&id| self.is_projected(id))
    }

    /// Sets whether what `id` opens is open and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_expanded`](crate::element::Element::accessible_expanded)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_expanded(&mut self, id: WidgetId, expanded: Option<bool>) {
        let before = self.style_conditions(id);
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.expanded == expanded {
            return;
        }
        extra.expanded = expanded;
        self.push_a11y(id);
        self.styles_changed(cascade::StyleChange::Conditions(id, before));
    }

    /// Sets the accessible value and range of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_range`](crate::element::Element::accessible_range)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_range(&mut self, id: WidgetId, range: Option<ValueRange>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.a11y_range.as_deref() == range.as_ref() {
            return;
        }
        node.a11y_range = range.map(Box::new);
        self.push_a11y(id);
    }

    /// Sets the place in its set of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_position`](crate::element::Element::accessible_position)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_position(&mut self, id: WidgetId, position: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.a11y_position == position {
            return;
        }
        node.a11y_position = position;
        self.push_a11y(id);
    }

    /// Sets the heading level of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_level`](crate::element::Element::accessible_level)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_level(&mut self, id: WidgetId, level: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.a11y_level == level {
            return;
        }
        node.a11y_level = level;
        self.push_a11y(id);
    }

    /// Sets the size of the set `id` holds and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_set_size`](crate::element::Element::accessible_set_size)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_set_size(&mut self, id: WidgetId, size: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.a11y_set_size == size {
            return;
        }
        node.a11y_set_size = size;
        self.push_a11y(id);
    }

    /// Sets the row index of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_row_index`](crate::element::Element::accessible_row_index)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_row_index(&mut self, id: WidgetId, index: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.row_index == index {
            return;
        }
        extra.row_index = index;
        self.push_a11y(id);
    }

    /// Sets the column index of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_column_index`](crate::element::Element::accessible_column_index)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_column_index(&mut self, id: WidgetId, index: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.column_index == index {
            return;
        }
        extra.column_index = index;
        self.push_a11y(id);
    }

    /// Sets the row count of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_row_count`](crate::element::Element::accessible_row_count)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_row_count(&mut self, id: WidgetId, count: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.row_count == count {
            return;
        }
        extra.row_count = count;
        self.push_a11y(id);
    }

    /// Sets the column count of `id` and records the change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_column_count`](crate::element::Element::accessible_column_count)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_column_count(&mut self, id: WidgetId, count: Option<usize>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.column_count == count {
            return;
        }
        extra.column_count = count;
        self.push_a11y(id);
    }

    /// Sets the way the column of `id` sorts its column and records the
    /// change.
    ///
    /// Called when the node mounts and again by the binding of an
    /// [`accessible_sort_direction`](crate::element::Element::accessible_sort_direction)
    /// builder value. A stale id does nothing.
    pub(crate) fn set_a11y_sort_direction(&mut self, id: WidgetId, sort: Option<SortDirection>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let extra = node.a11y_extra.get_or_insert_default();
        if extra.sort_direction == Some(sort) {
            return;
        }
        extra.sort_direction = Some(sort);
        self.push_a11y(id);
    }

    /// Projects every visible node in paint order, for an accessibility
    /// backend.
    ///
    /// A node is projected when its element set a role or its widget reports
    /// one; the children of an unprojected node attach to the nearest
    /// projected ancestor. A hidden node and its subtree are skipped, like
    /// in [`WidgetTree::visit_nodes`]. The tree itself stays private: this is
    /// how a caller outside the crate reads the accessibility tree.
    pub(crate) fn semantics_nodes(&self) -> Vec<SemanticsNode> {
        let mut nodes = Vec::new();
        let mut index_of = HashMap::new();
        for top in self.a11y_tops() {
            self.project_from(top, None, &mut nodes, &mut index_of);
        }
        nodes
    }

    /// Returns the top nodes a screen reader reaches, in paint order: the
    /// main tree's visible root and the top nodes of the overlays that show
    /// and are not fading out. While a dialog shows, they start at the topmost one,
    /// so a reader stays inside the dialog and never meets the tree behind
    /// it.
    pub(crate) fn a11y_tops(&self) -> impl Iterator<Item = WidgetId> + '_ {
        let shown = |overlay: &&overlay::Overlay| {
            self.overlay_shown(overlay)
                && self
                    .nodes
                    .get(overlay.root)
                    .is_some_and(|node| !node.withdrawn())
        };
        let dialog = self
            .overlays
            .iter()
            .rposition(|overlay| overlay.layer == overlay::Layer::Dialog && shown(&overlay));
        let root = if dialog.is_some() {
            None
        } else {
            self.root
                .filter(|id| self.nodes.get(*id).is_some_and(|node| !node.withdrawn()))
        };
        root.into_iter().chain(
            self.overlays[dialog.unwrap_or(0)..]
                .iter()
                .filter(shown)
                .map(|overlay| overlay.root),
        )
    }

    /// Returns the widget of `id`, or `None` when that is gone.
    pub(crate) fn widget(&self, id: WidgetId) -> Option<&dyn Widget> {
        self.nodes.get(id).map(|node| &*node.widget)
    }

    /// Returns the first widget that `is` picks out in a subtree of
    /// [`WidgetTree::a11y_tops`].
    pub(crate) fn find_widget(&self, is: &dyn Fn(&dyn Widget) -> bool) -> Option<WidgetId> {
        let mut stack: Vec<_> = self.a11y_tops().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(id).filter(|node| !node.withdrawn()) else {
                continue;
            };
            if is(&*node.widget) {
                return Some(id);
            }
            stack.extend(node.children.iter().rev());
        }
        None
    }

    /// Returns whether a screen reader and the keyboard reach `id`: whether
    /// the top node it hangs from is one of [`WidgetTree::a11y_tops`], so no
    /// dialog drawn above it hides it.
    pub(crate) fn within_reach(&self, id: WidgetId) -> bool {
        let top = self.a11y_top_of(id);
        self.a11y_tops().any(|reached| reached == top)
    }

    /// Returns the top node `id` hangs from: the main tree's root, or the
    /// top node of the overlay it sits in.
    fn a11y_top_of(&self, id: WidgetId) -> WidgetId {
        let mut top = id;
        while let Some(parent) = self.pointer_parent(top) {
            top = parent;
        }
        top
    }

    /// Returns the projected nodes that no projected ancestor holds, in paint
    /// order.
    pub(crate) fn semantics_roots(&self) -> Vec<WidgetId> {
        let mut roots = Vec::new();
        for top in self.a11y_tops() {
            let Some(node) = self.nodes.get(top) else {
                continue;
            };
            if node.withdrawn() {
                continue;
            }
            if Self::query_role(node).is_some() {
                roots.push(top);
            } else {
                self.collect_projected_children(top, &mut roots);
            }
        }
        roots
    }

    /// See [`App::arrow_axis`](crate::app::App::arrow_axis).
    pub(crate) fn arrow_axis(&self, id: WidgetId) -> Option<Direction> {
        match self.nodes.get(id)?.handlers.arrows? {
            interaction::ArrowNav::Axis(axis) => Some(axis),
            interaction::ArrowNav::Linear => None,
        }
    }

    /// Returns whether `id` projects: it is live, nothing above or at it is
    /// hidden, no dialog hides it, and it reports a role. Builds no
    /// description.
    pub(crate) fn is_projected(&self, id: WidgetId) -> bool {
        self.reachable_node(id).and_then(Self::query_role).is_some()
    }

    fn reachable_node(&self, id: WidgetId) -> Option<&Node> {
        if !self.is_present(id) || !self.within_reach(id) {
            return None;
        }
        self.nodes.get(id)
    }

    /// Projects one reachable node with the children the projection gives
    /// it. Returns [`None`] when [`Self::is_projected`] is false.
    pub(crate) fn semantics_node(&self, id: WidgetId) -> Option<SemanticsNode> {
        let node = self.reachable_node(id)?;
        let role = Self::query_role(node)?;
        let parent = self.nearest_projected_ancestor(id);
        let mut out = self.project_node(id, node, role, parent);
        self.collect_projected_children(id, &mut out.children);
        Some(out)
    }

    /// Returns the nearest ancestor of `id` that projects, or [`None`] when
    /// every ancestor is unprojected.
    fn nearest_projected_ancestor(&self, id: WidgetId) -> Option<WidgetId> {
        // The top node of an overlay projects as a root of its own, beside
        // the main tree, as the projection walks it.
        let mut next = self.pointer_parent(id);
        while let Some(current) = next {
            #[cfg(test)]
            tests::PROJECTED_PARENT_VISITS.set(tests::PROJECTED_PARENT_VISITS.get() + 1);
            let node = self.nodes.get(current)?;
            if !node.withdrawn() && Self::query_role(node).is_some() {
                return Some(current);
            }
            next = self.pointer_parent(current);
        }
        None
    }

    /// Walks `id`'s visible subtree in paint order and appends the projected
    /// nodes to `nodes`.
    fn project_from(
        &self,
        id: WidgetId,
        projected_parent: Option<WidgetId>,
        nodes: &mut Vec<SemanticsNode>,
        index_of: &mut HashMap<WidgetId, usize>,
    ) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if node.withdrawn() {
            return;
        }
        let Some(role) = Self::query_role(node) else {
            for &child in &node.children {
                self.project_from(child, projected_parent, nodes, index_of);
            }
            return;
        };
        let index = nodes.len();
        nodes.push(self.project_node(id, node, role, projected_parent));
        index_of.insert(id, index);
        if let Some(parent) = projected_parent
            && let Some(&parent_index) = index_of.get(&parent)
        {
            nodes[parent_index].children.push(id);
        }
        for &child in &node.children {
            self.project_from(child, Some(id), nodes, index_of);
        }
    }

    /// Builds the projected form of one node.
    fn project_node(
        &self,
        id: WidgetId,
        node: &Node,
        role: Role,
        parent: Option<WidgetId>,
    ) -> SemanticsNode {
        // The widget builds its description, value included, once per
        // projection, since a text widget copies its whole text into it.
        let semantics = node.with_widget(Widget::semantics);
        let mut semantics = semantics.unwrap_or_else(|| Semantics::new(role));
        let masked = [semantics.role, role].contains(&Role::PasswordInput);
        if masked && semantics.role != Role::PasswordInput {
            semantics.value = None;
            semantics.text_runs.clear();
            semantics.text_selection = None;
            semantics.links.clear();
        }
        let Semantics {
            label,
            value,
            checked,
            range,
            position,
            set_size,
            level,
            sort_direction,
            mut text_runs,
            text_selection,
            links,
            description,
            selected,
            expanded,
            invalid,
            placeholder,
            scroll,
            ..
        } = semantics;
        let content = node.content.origin();
        for run in &mut text_runs {
            run.bounds = self.window_rect(id, run.bounds.translated(content));
        }
        let extra = node.a11y_extra.as_deref();
        let default_label = extra
            .and_then(|extra| extra.default_label.clone())
            .filter(|name| !name.is_empty());
        let named_by_hint = label.is_some() && label == placeholder;
        let label = label.filter(|_| !named_by_hint || default_label.is_none());
        let mut label = node.a11y_label.clone().or(label).or(default_label);
        let mut value = extra.and_then(|extra| extra.value.clone()).or(value);
        // A screen reader announces a heading or a link by its name, so one
        // with no name of its own takes its text, and the text is no value
        // of it, which some readers would announce again or take for a
        // link's address.
        if matches!(role, Role::Heading | Role::Link) && !masked {
            let text = value.take();
            label = label.or(text);
        }
        let description = match extra {
            Some(extra) if extra.description_is_default => description
                .filter(|text| !text.is_empty())
                .or_else(|| extra.description.clone()),
            Some(extra) => extra.description.clone().or(description),
            None => description,
        };
        let placeholder =
            placeholder.filter(|hint| !hint.is_empty() && label.as_ref() != Some(hint));
        SemanticsNode {
            id,
            parent,
            children: Vec::new(),
            role,
            label,
            value,
            checked: node.a11y_checked.or(checked),
            range: node.a11y_range.as_deref().copied().or(range),
            position: node.a11y_position.or(position),
            set_size: node.a11y_set_size.or(set_size),
            level: node.a11y_level.or(level),
            row_index: extra.and_then(|extra| extra.row_index),
            column_index: extra.and_then(|extra| extra.column_index),
            row_count: extra.and_then(|extra| extra.row_count),
            column_count: extra.and_then(|extra| extra.column_count),
            sort_direction: extra
                .and_then(|extra| extra.sort_direction)
                .unwrap_or(sort_direction),
            text_runs,
            text_selection,
            links,
            description: description.filter(|description| !description.is_empty()),
            selected: extra.and_then(|extra| extra.selected).or(selected),
            expanded: extra.and_then(|extra| extra.expanded).or(expanded),
            bounds: self.window_rect(id, node.rect),
            focusable: node.interaction.has(Interaction::FOCUSABLE),
            disabled: node.interaction.has(Interaction::DISABLED),
            invalid: invalid || node.interaction.has(Interaction::INVALID),
            focused: node.interaction.has(Interaction::FOCUSED),
            pressable: node.handlers.on_press.is_some(),
            placeholder,
            scroll,
            masked,
        }
    }

    /// See [`App::visible_bounds`](crate::app::App::visible_bounds).
    pub(crate) fn visible_bounds(&self, id: WidgetId) -> Option<Rect> {
        let node = self.nodes.get(id)?;
        match node.plane {
            0 => visible_part(node.rect, node.clip),
            _ => Some(self.shown_rect(id, node.rect)).filter(|rect| !rect.is_empty()),
        }
    }

    /// See [`App::has_visible_part`](crate::app::App::has_visible_part).
    pub(crate) fn has_visible_part(&self, id: WidgetId) -> bool {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(id).filter(|node| !node.withdrawn()) else {
                continue;
            };
            let focused = self.focused.is_some_and(|focus| focus.id == id);
            if focused || self.visible_bounds(id).is_some() {
                return true;
            }
            stack.extend(&node.children);
        }
        false
    }

    /// Appends the ids of `id`'s projected descendants to `out`, walking
    /// through unprojected children.
    fn collect_projected_children(&self, id: WidgetId, out: &mut Vec<WidgetId>) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if node.withdrawn() {
            return;
        }
        for &child in &node.children {
            let Some(child_node) = self.nodes.get(child) else {
                continue;
            };
            if child_node.withdrawn() {
                continue;
            }
            if Self::query_role(child_node).is_some() {
                out.push(child);
            } else {
                self.collect_projected_children(child, out);
            }
        }
    }

    fn query_role(node: &Node) -> Option<Role> {
        node.a11y_role.or_else(|| node.with_widget(Widget::role))
    }

    /// Panics unless the layout engine's tree and the node store describe the
    /// same parents, children, contexts and layout styles.
    #[cfg(test)]
    pub(crate) fn debug_assert_consistent(&self) {
        assert_eq!(
            self.taffy.total_node_count(),
            self.nodes.len(),
            "every widget node has exactly one layout node"
        );
        for (id, node) in &self.nodes {
            let taffy_children = self
                .taffy
                .children(node.taffy)
                .expect("every widget node has a live layout node");
            assert_eq!(
                taffy_children.len(),
                node.children.len(),
                "the child count agrees"
            );
            for (child, taffy_child) in node.children.iter().zip(taffy_children) {
                let child_node = &self.nodes[*child];
                assert_eq!(child_node.taffy, taffy_child, "the child order agrees");
                assert_eq!(
                    child_node.parent,
                    Some(id),
                    "every child points back at its parent"
                );
            }
            let layout_parent = if self.is_overlay_root(id) {
                None
            } else {
                node.parent.map(|parent| self.nodes[parent].taffy)
            };
            assert_eq!(
                self.taffy.parent(node.taffy),
                layout_parent,
                "the parent agrees, and an overlay is a layout root"
            );
            assert_eq!(
                self.taffy.get_node_context(node.taffy),
                Some(&id),
                "the layout node's context is the widget id"
            );
            assert_eq!(
                self.taffy
                    .style(node.taffy)
                    .expect("every widget node has a live layout node"),
                &self.node_taffy_style(id),
                "the layout style agrees"
            );
        }
        for trap in &self.focus_traps {
            assert!(
                self.nodes.contains_key(trap.node),
                "every mounted focus trap is a live node"
            );
        }
        for overlay in &self.overlays {
            let host = self.nodes.get(overlay.root).and_then(|node| node.parent);
            assert!(
                host.is_some_and(|host| self
                    .nodes
                    .get(host)
                    .is_some_and(|host| !host.children.contains(&overlay.root))),
                "every overlay's top node is live, with a live host that does not list it"
            );
        }
        for id in &self.pending_autofocus {
            assert!(
                self.nodes.contains_key(*id),
                "every queued autofocus request belongs to a live node"
            );
        }
    }

    /// Returns whether any node needs a new layout pass, or may need one.
    pub(crate) fn layout_is_dirty(&self) -> bool {
        self.layout_dirty || !self.dirty_boxes.is_empty() || !self.unmeasured.is_empty()
    }

    /// Returns how many sizes the layout engine asked widgets for since the
    /// last call, and starts the count again.
    pub(crate) fn take_measure_queries(&mut self) -> (u32, u32) {
        let queries = std::mem::take(&mut self.measure_queries);
        (queries, std::mem::take(&mut self.measure_hits))
    }

    /// Returns the top node of the tree, once the app built it.
    pub(crate) fn top(&self) -> Option<WidgetId> {
        self.root
    }
}

/// The state that tests outside this module observe without reading the store.
#[cfg(test)]
impl WidgetTree {
    /// Returns the node's dirty flag, or `None` when the id is stale.
    pub(crate) fn dirty(&self, id: WidgetId) -> Option<Dirty> {
        self.nodes.get(id).map(|node| node.dirty)
    }

    /// Returns the node's absolute rectangle, or `None` when the id is stale.
    pub(crate) fn rect(&self, id: WidgetId) -> Option<Rect> {
        self.nodes.get(id).map(|node| node.rect)
    }

    /// Returns the rectangle the node is clipped to, or `None` when the id is
    /// stale.
    pub(crate) fn clip(&self, id: WidgetId) -> Option<Rect> {
        self.nodes.get(id).map(|node| node.clip)
    }

    /// Returns how many times the layout engine has run for this tree.
    pub(crate) fn layout_runs(&self) -> u64 {
        self.layout_runs
    }

    /// Returns the number of nodes in the tree.
    pub(crate) fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Clears the dirty state of the whole tree, as a frame does once it has
    /// laid the tree out and painted every queued node.
    pub(crate) fn clear_dirty(&mut self) {
        for node in self.nodes.values_mut() {
            node.dirty = Dirty::Clean;
        }
        self.paint_queue.clear();
        self.layout_dirty = false;
        self.dirty_boxes.clear();
        self.pending_damage.clear();
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
