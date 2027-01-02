//! Pointer routing: hit testing, hover and press.
//!
//! [`App::handle_event`](crate::app::App::handle_event) hands the pointer
//! events it receives to the tree, which finds the node under the pointer and
//! keeps the interaction bits current. That state lives on the nodes instead
//! of in signals: a change marks the node for style re-resolution, which is
//! where the style variants read it. Application code that needs a hover
//! change in its own logic writes its own signal from
//! [`on_hover`](crate::element::Element::on_hover). Keyboard focus and key
//! routing live beside it in [`super::focus`].

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::animation::ClipCorners;
#[cfg(not(target_arch = "wasm32"))]
use crate::drag::{DragAction, DragActions, DragPayload};
use crate::dropped_file::DroppedFile;
use crate::dropped_text::DroppedText;
use crate::editor::EditorOrigin;
use crate::element::GestureOrder;
use crate::geometry::{Corners, Point, Rect, Size};
use crate::input::{
    ButtonEvent, ClipboardAction, Drag, FingerDrag, GestureEvent, Handled, Key, KeyEvent, Pointer,
    PointerButton, PointerId, TextTouch, TouchSelection, set_finger_drag,
};
use crate::reactive::{RwSignal, prelude::*};
use crate::semantics::{Role, ScrollDirection};
use crate::style::WritingDirection;
use crate::widget::Widget;

use super::{
    ClipCauses, ClipFootprint, ClipRetest, Dirty, EarlyRelease, HoverClipRoots, HoverClipSample,
    HoverResponseChanges, HoverRetarget, Node, PointerPresence, WidgetId, WidgetTree,
    display_list_pass::Sight, touch,
};

pub(super) struct PendingPressHover {
    position: Point,
    target: Option<WidgetId>,
    ancestry: Vec<(WidgetId, bool)>,
}

impl PendingPressHover {
    fn disabled(&self, id: WidgetId) -> Option<bool> {
        self.ancestry
            .iter()
            .find_map(|&(ancestor, disabled)| (ancestor == id).then_some(disabled))
    }
}

#[derive(Default)]
pub(super) struct ClipHitWitness {
    opening: Cell<bool>,
    displaced: Cell<bool>,
}

pub(super) type EligibilityClipQuery<'a> = (&'a ClipCauses, &'a ClipHitWitness);
pub(super) type SettledClipQuery<'a> = (&'a HoverClipRoots, &'a ClipHitWitness);

#[derive(Clone, Copy)]
pub(super) struct HoverRegionSample {
    target: WidgetId,
    pointer: Point,
    local: Point,
}

#[derive(Clone, Copy, Default)]
pub(super) struct HoverPick {
    pub(super) raw: Option<WidgetId>,
    pub(super) target: Option<WidgetId>,
    projected: bool,
}

/// The interaction state of one node, kept as bits.
///
/// The routing sets and clears the bits as the pointer moves, buttons are
/// pressed and focus moves. A change marks the node for style re-resolution,
/// so a style that depends on the state of a node is resolved again before it
/// paints.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Interaction(u16);

impl Interaction {
    /// The pointer is over the node or over one of its descendants.
    pub(crate) const HOVERED: u16 = 1 << 0;

    /// A primary press started on the node and is still held.
    pub(crate) const PRESSED: u16 = 1 << 1;

    /// The node is left out of hit testing, so it receives no pointer events
    /// of its own.
    pub(crate) const DISABLED: u16 = 1 << 2;

    /// The node holds the keyboard focus.
    pub(crate) const FOCUSED: u16 = 1 << 3;

    /// The node holds the keyboard focus and the focus last moved by keyboard
    /// navigation, so a focus ring can draw for keyboard users alone.
    pub(crate) const KEYBOARD_FOCUS: u16 = 1 << 4;

    /// The node can take the keyboard focus, by a press or by Tab.
    pub(crate) const FOCUSABLE: u16 = 1 << 5;

    /// A press on the node leaves the keyboard focus where it is.
    pub(crate) const KEEPS_FOCUS: u16 = 1 << 6;

    /// The node holds a value the app rejects.
    pub(crate) const INVALID: u16 = 1 << 7;

    /// A drag whose payload the node accepts is held over it.
    pub(crate) const DROP: u16 = 1 << 8;

    /// The node or one below it has the focus, also through the hosts of
    /// overlays.
    pub(crate) const FOCUS_WITHIN: u16 = 1 << 9;

    /// The node is the first child of its parent, while rules ask for that.
    pub(crate) const FIRST_CHILD: u16 = 1 << 10;

    /// The node is the last child of its parent, while rules ask for that.
    pub(crate) const LAST_CHILD: u16 = 1 << 11;

    /// Returns whether `bit` is set.
    pub(crate) fn has(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    /// Sets or clears `bit`, and returns whether the state changed.
    pub(crate) fn set(&mut self, bit: u16, on: bool) -> bool {
        let changed = self.has(bit) != on;
        if changed {
            if on {
                self.0 |= bit;
            } else {
                self.0 &= !bit;
            }
        }
        changed
    }
}

/// A key handler: it decides whether the event stops bubbling to ancestors.
pub(crate) type KeyHandler = Box<dyn FnMut(&KeyEvent) -> Handled>;

/// A key handler with the resolved direction of the node handling the event.
pub(crate) type DirectionalKeyHandler = Box<dyn FnMut(&KeyEvent, WritingDirection) -> Handled>;

/// A commit handler: it inserts the text an input method committed.
pub(crate) type CommitHandler = Box<dyn FnMut(&str)>;

/// A preedit handler: it shows or clears the text an input method composes.
pub(crate) type PreeditHandler = Box<dyn FnMut(&str, Option<(usize, usize)>)>;

/// A button press handler: it decides whether the node takes the press, and
/// with it the moves and the release of the button.
pub(crate) type ButtonDownHandler = Box<dyn FnMut(ButtonEvent) -> Handled>;

/// A file hover handler: it hears the files over the node, or
/// `None` when they left it.
pub(crate) type FileHoverHandler = Box<dyn FnMut(Option<&[DroppedFile]>)>;

/// A file drop handler: it hears the files dropped on the node
/// and where they landed.
pub(crate) type FileDropHandler = Box<dyn FnMut(&[DroppedFile], Point)>;

/// Hears what text was dropped, and where on the node.
pub(crate) type TextDropHandler = Box<dyn FnMut(&DroppedText, Point)>;

/// The input handlers one node owns.
///
/// The builder methods on [`Element`](crate::element::Element) set them, and
/// the tree keeps them for as long as the node lives. Every handler runs
/// inside its node's reactive owner, so it sees the same context the node's
/// bindings see.
#[derive(Default)]
pub(crate) struct Handlers {
    /// Runs when the primary button is released over the node after a press
    /// that started on it.
    pub(crate) on_press: Option<Box<dyn FnMut()>>,
    /// Runs when the node enters or leaves the hovered chain.
    pub(crate) on_hover: Option<Box<dyn FnMut(bool)>>,
    /// Runs when a pointer button is pressed on the node.
    pub(crate) on_pointer_down: Option<Box<dyn FnMut(Point)>>,
    /// Runs when a primary press targets a node that is neither this node nor
    /// one of its descendants.
    pub(crate) on_press_outside: Option<Box<dyn FnMut()>>,
    /// Runs when a key event reaches the node while it or a descendant holds
    /// the focus. Returning [`Handled::Yes`] stops the event from bubbling.
    pub(crate) on_key: Option<DirectionalKeyHandler>,
    /// Runs when the wheel scrolls while the node is in the hovered chain.
    /// Returning [`Handled::Yes`] stops the event from bubbling.
    pub(crate) on_wheel: Option<Box<dyn FnMut(Point) -> Handled>>,
    /// Runs when a pointer move happens while a press on the node is held,
    /// or, with no press held, when the node is the hover target.
    pub(crate) on_pointer_move: Option<Box<dyn FnMut(Point)>>,
    /// Runs when the primary button is released after a press on the node,
    /// whether or not the release happened over the node, or, with no press
    /// held, when it happens over the node as the hover target.
    pub(crate) on_pointer_up: Option<Box<dyn FnMut(Point)>>,
    /// Text editing handlers, boxed so ordinary nodes pay only for the pointer.
    pub(crate) text: Option<Box<TextHandlers>>,
    /// Runs when the node gains or loses the keyboard focus.
    pub(crate) on_focus: Option<Box<dyn FnMut(bool)>>,
    /// Runs when the keyboard focus enters the node or its subtree from
    /// outside, or leaves both.
    pub(crate) on_focus_within: Option<Box<dyn FnMut(bool)>>,
    /// The drag-over handlers a node sets, boxed together since few nodes set
    /// either of them.
    pub(crate) drag_over: Option<Box<DragOverHandlers>>,
    /// The file drop handlers of a node, boxed together since few nodes set
    /// either of them.
    pub(crate) file: Option<Box<FileHandlers>>,
    /// The in-app drag-and-drop handlers of a node, boxed together since
    /// few nodes set any of them.
    pub(crate) dnd: Option<Box<DndHandlers>>,
    /// Runs while a primary press that began inside the node's rectangle is
    /// held, and when it ends. Returning [`Handled::Yes`] for a move keeps it
    /// from the observers around the node. It takes no part in hit testing.
    pub(crate) on_drag: Option<Box<dyn FnMut(Drag) -> Handled>>,
    /// Answers whether the node responds to the pointer at a point relative
    /// to its rectangle. Where it answers `false`, hit testing passes the
    /// node by as if it had no handlers.
    pub(crate) responds_at: Option<Box<dyn Fn(Point) -> bool>>,
    /// Runs with the node's new scroll offset when the tree scrolled the node
    /// to bring the focused node into view. Its presence is what lets the
    /// tree scroll the node for that, and it takes no part in hit testing.
    pub(crate) on_reveal: Option<Box<dyn FnMut(Point)>>,
    /// Runs when any pointer button is pressed while the node is in the
    /// chain of the press's target. Returning [`Handled::Yes`] takes the
    /// press: the node then hears the button's moves and its release, and
    /// the ancestors do not hear the press.
    pub(crate) on_button_down: Option<ButtonDownHandler>,
    /// Runs on every pointer move while a button press the node took is
    /// held.
    pub(crate) on_button_move: Option<Box<dyn FnMut(ButtonEvent)>>,
    /// Runs when the button of a press the node took is released, wherever
    /// the pointer is.
    pub(crate) on_button_up: Option<Box<dyn FnMut(ButtonEvent)>>,
    /// Runs with the pointer's raw motion while the node holds the pointer
    /// lock.
    pub(crate) on_pointer_motion: Option<Box<dyn FnMut(Point)>>,
    /// Runs when the node's context menu is asked for: by a secondary press
    /// in its chain that no button handler took, or by the context menu key
    /// or Shift+F10 while it or a descendant holds the focus. It hears the
    /// point to open the menu at, relative to the node's rectangle.
    pub(crate) on_context_menu: Option<Box<dyn FnMut(Point)>>,
    /// Whether a fresh press of Enter or Space runs the node's
    /// [`on_press`](Self::on_press) handler, which is how a button fires from
    /// the keyboard.
    pub(crate) activate_on_keys: bool,
    /// Report drag moves as window-space displacement from the press.
    pub(crate) drag_delta: bool,
    /// How the arrow keys move the focus among the focusable nodes inside
    /// this one, when they do.
    pub(crate) arrows: Option<ArrowNav>,
    /// Runs when the arrows of a container around this node land the focus
    /// on this one, set by
    /// [`Element::on_arrow_focus`](crate::element::Element::on_arrow_focus).
    pub(crate) on_arrow_focus: Option<Box<dyn FnMut()>>,
    /// What the library builds on the node watches of its hover and its
    /// presses beside the app's own handlers, boxed since few nodes have
    /// any.
    pub(crate) watchers: Option<Box<Watchers>>,
}

/// Focus-routed text handlers used by editors and selection scopes.
#[derive(Default)]
pub(crate) struct TextHandlers {
    /// Handles a clipboard action.
    pub(crate) clipboard: Option<Box<dyn FnMut(ClipboardAction) -> Handled>>,
    /// Inserts text committed by the input method.
    pub(crate) commit: Option<CommitHandler>,
    /// Shows or clears the text the input method is composing.
    pub(crate) preedit: Option<PreeditHandler>,
}

/// The drag-over handlers a node sets, boxed together since few nodes set
/// either of them.
#[derive(Default)]
pub(crate) struct DragOverHandlers {
    /// Records the press position before drag-over moves it.
    pub(crate) origin: Option<Box<dyn FnMut(Point)>>,
    /// Runs, while a primary press is held, when the node is the deepest one
    /// under the pointer that sets it. It takes no part in hit testing.
    pub(crate) over: Option<Box<dyn FnMut(Point)>>,
    /// Runs when a held press's drag-over leaves the node it last reached.
    /// It takes no part in hit testing.
    pub(crate) leave: Option<Box<dyn FnMut()>>,
}

/// The handlers a drop zone sets for what comes from outside the window. None takes part
/// in hit testing.
#[derive(Default)]
pub(crate) struct FileHandlers {
    /// Runs when files from outside the window hover over the node: with
    /// their paths when they enter it and on every report while they stay
    /// over it, and with `None` when they leave it or the hover is
    /// cancelled.
    pub(crate) hover: Option<FileHoverHandler>,
    /// Runs when files from outside the window are dropped on the node, with
    /// their paths and the position relative to the node's rectangle.
    pub(crate) drop: Option<FileDropHandler>,
    /// Runs with `true` while text or links from outside hover over the node, and with
    /// `false` once they do not anymore.
    pub(crate) text_hover: Option<Box<dyn FnMut(bool)>>,
    /// Runs when text or links from outside are dropped on the node, with the position
    /// relative to the node's rectangle.
    pub(crate) text_drop: Option<TextDropHandler>,
}

/// A payload builder: it builds what a drag of the node carries.
pub(crate) type SourceHandler = Box<dyn Fn() -> Rc<dyn Any>>;

/// A preview factory: it builds the element shown at the pointer while the
/// node's drag is in the air.
pub(crate) type PreviewFactory = Rc<dyn Fn() -> crate::element::AnyElement>;

/// A payload acceptor: it answers whether the node takes a drag that
/// carries this payload.
pub(crate) type AcceptsHandler = Box<dyn Fn(&Rc<dyn Any>) -> bool>;

/// A payload drop handler: it hears the payload dropped on the node and
/// where it landed.
pub(crate) type DropHandler = Box<dyn FnMut(Rc<dyn Any>, Point)>;

/// What the default drag preview draws: the surface the source resolved to
/// when the drag left it.
#[derive(Clone, Copy)]
pub(crate) struct PreviewSurface {
    /// The fill the source paints behind its content.
    pub(crate) background: crate::theme::ColorValue,
    /// The corner radii the source rounds its fill with.
    pub(crate) corners: crate::theme::CornerRadii,
    /// The size the source laid out at.
    pub(crate) size: crate::geometry::Size,
}

/// The in-app drag-and-drop handlers a node sets, boxed together since few
/// nodes set any of them.
#[derive(Default)]
pub(crate) struct DndHandlers {
    /// Builds the payload a drag of this node carries, once the drag leaves
    /// the node.
    pub(crate) source: Option<SourceHandler>,
    /// Answers whether this node takes a drag carrying the payload, while a
    /// drag is in the air.
    pub(crate) accepts: Option<AcceptsHandler>,
    /// Runs when a drag whose payload this node accepted is dropped on it,
    /// with the payload and the position relative to the top left of the
    /// node's content box.
    pub(crate) drop: Option<DropHandler>,
    /// Runs when a drag this node started ends, with whether a target took
    /// the payload.
    pub(crate) drag_end: Option<Box<dyn FnMut(bool)>>,
    /// Runs for a release inside the window with no accepting target.
    pub(crate) drag_miss: Option<Box<dyn FnMut(Point)>>,
    /// Builds what other apps get, and says what they may do with it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) out: Option<(Box<dyn Fn() -> DragPayload>, DragActions)>,
    /// Runs with what another app did with it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) drag_action: Option<Box<dyn FnMut(DragAction)>>,
    /// Builds the preview shown at the pointer while the drag is in the
    /// air, shared with the overlay the element mounted for the source, so
    /// a [`drag_preview`](crate::element::Element::drag_preview) set after
    /// a [`drag_source`](crate::element::Element::drag_source) reaches it.
    pub(crate) preview: Option<Rc<RefCell<Option<PreviewFactory>>>>,
    /// Whether the preview of this node's drag shows. Set once the drag
    /// leaves the node, read by the overlay the element mounted for it.
    pub(crate) preview_open: Option<RwSignal<bool>>,
    /// Where the preview sits, relative to the node's rectangle.
    pub(crate) preview_at: Option<RwSignal<Point>>,
    /// The surface the preview draws when the node set no preview of its
    /// own, written when the drag leaves the node.
    pub(crate) preview_surface: Option<RwSignal<PreviewSurface>>,
}

/// The keys a node set up with
/// [`navigate_with_arrows`](crate::element::Element::navigate_with_arrows)
/// or [`navigate_with_all_arrows`](crate::element::Element::navigate_with_all_arrows)
/// answers the arrows with.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum ArrowNav {
    /// The arrows along one layout axis move the focus: Down and Up through
    /// a column, Right and Left through a row.
    Axis(crate::style::Direction),
    /// Every arrow moves the focus in one order: Down and Right to the next
    /// node, Up and Left to the one before it, as a radio group does.
    Linear,
}

/// How a node scrolls under a finger.
pub(crate) struct PanHandlers {
    /// Answers how far the node can still scroll, as the rectangle of the
    /// steps it can take from where it is.
    pub(crate) room: Box<dyn Fn() -> Rect>,
    /// Scrolls the node by a step.
    pub(crate) scroll: Box<dyn FnMut(Point)>,
}

/// A handler of the size that layout gave a node before rounding.
pub(crate) struct ExactSize {
    /// The size the handler heard last.
    pub(crate) heard: Size,
    /// Runs with a size that differs from that one.
    pub(crate) handler: Box<dyn FnMut(Size)>,
}

/// Tells each of `watchers` whether the node has what they watch, inside the
/// owner of the node.
#[cfg_attr(target_family = "wasm", inline(never))]
fn run_watchers(owner: &crate::reactive::Owner, watchers: &mut [Box<dyn FnMut(bool)>], on: bool) {
    for watcher in watchers {
        owner.call(|| watcher(on));
    }
}

/// When the tooltips of a node show.
#[derive(Default)]
pub(crate) struct TooltipRules {
    /// How long the pointer rests first, or `None` for the time of the app.
    pub(crate) delay: Cell<Option<std::time::Duration>>,
    /// Whether the keyboard focus shows them too.
    pub(crate) on_focus: Cell<bool>,
}

/// Input and layout observers and fallback handlers that leave ordinary
/// handlers in place.
#[derive(Default)]
pub(crate) struct Watchers {
    /// Decides whether a drag replaces the captured click.
    pub(crate) drag_claim: Option<Box<dyn FnMut() -> Handled>>,
    /// Prevents ancestor claims of this node's captured press.
    pub(crate) keep_pointer_drag: bool,
    /// Leaves fingers to what is below the node and its descendants.
    pub(crate) passes_fingers: bool,
    /// Leaves everything but fingers to what is below the node and its
    /// descendants.
    pub(crate) only_fingers: bool,
    /// Lets the height of the node grow with the text the person wants.
    pub(crate) height_follows_text: bool,
    /// Keeps the node at an edge of the scroll view around it.
    pub(crate) sticky: Option<super::sticky::Sticky>,
    /// When the tooltips of the node show, which they read when the pointer
    /// enters and when the focus comes.
    pub(crate) tooltips: Option<Rc<TooltipRules>>,
    /// Clears state armed by a cancelled primary press.
    pub(crate) pointer_cancel: Option<Box<dyn FnMut()>>,
    /// Scrolls the node under a finger, or leaves a drag to the ancestors.
    pub(crate) pan: Option<PanHandlers>,
    /// Runs when a finger rests on the node or a descendant.
    pub(crate) long_press: Option<Box<dyn FnMut(Point)>>,
    /// The selection over the texts in the node, for a finger.
    pub(crate) touch_selection: Option<Rc<dyn TouchSelection>>,
    /// Runs through a pinch or a two-finger pan over the node.
    pub(crate) gesture: Option<Box<dyn FnMut(GestureEvent)>>,
    /// Whether a descendant press can focus this node as a fallback.
    pub(crate) focus_on_descendant_press: bool,
    /// The node that a press on this one focuses in its place.
    pub(crate) press_focus: Option<crate::element::FocusTarget>,
    /// Observes a primary focus gesture from the previous focus chain.
    pub(crate) pointer_focus_gesture: Option<Box<dyn FnMut()>>,
    /// Opens or closes what the node opens, for a reader that asks for it.
    pub(crate) expand: Option<Box<dyn FnMut(bool)>>,
    /// Runs for keys that no ordinary handler took in this focus chain.
    pub(crate) on_unhandled_key: Option<KeyHandler>,
    /// Runs for keys travelling down to the focused node before they
    /// bubble.
    pub(crate) on_key_capture: Option<KeyHandler>,
    /// Run with the node's handler when it enters or leaves the hovered
    /// chain.
    pub(crate) hover: Vec<Box<dyn FnMut(bool)>>,
    /// Run when the node gains or loses the look of keyboard focus.
    pub(crate) keyboard_focus: Vec<Box<dyn FnMut(bool)>>,
    /// Run when a press of any button begins on the node or a descendant.
    pub(crate) press: Vec<Box<dyn FnMut()>>,
    /// Runs with the node's rectangle in paint coordinates after a layout
    /// pass that changed it.
    pub(crate) on_layout: Option<Box<dyn FnMut(Rect)>>,
    /// Hears the size before rounding.
    pub(crate) on_exact_size: Option<ExactSize>,
}

/// The drag a held primary press makes, from the press until its release,
/// even when the node that took the press goes away.
pub(crate) struct DragState {
    /// The original press position in window coordinates.
    began_at: Point,
    /// Whether any observer is waiting for an offer to claim this gesture.
    claim_pending: bool,
    /// Whether this gesture pins hover independently of a click capture.
    pin_hover: bool,
    /// The deepest node the press began over, whose nearest scrolling
    /// ancestor gives the area a drag-over falls back to.
    origin: Option<WidgetId>,
    /// The deepest surviving pointer ancestor of the original hit, used to
    /// keep drag observers within its ancestry when content moves.
    pub(super) observer_origin: Option<WidgetId>,
    /// The visible area of the original hit when the press began, the
    /// fallback for an origin that went away.
    origin_clip: Rect,
    /// The drag observers, deepest first. Each sets `on_drag` or
    /// `on_drag_claim` and contained the point where the press began.
    observers: Vec<WidgetId>,
    /// The node and local position the last drag-over reached, so a delivery
    /// that would repeat it is skipped.
    last_over: Option<(WidgetId, Point)>,
    /// Whether the last drag-over delivery reached its node through the
    /// real pointer, so a fallback delivery that lands on the same node at
    /// the same position still runs the leave the pointer owes it.
    last_real: bool,
    /// Whether the pointer left every node the drag-over reaches, so the
    /// leave of the last one runs once until the pointer finds one again.
    left_listeners: bool,
}

/// How far the pointer must move from its press before it can be claimed
/// as a drag, in logical pixels.
const DRAG_SLOP: f32 = 4.0;

/// How much a distance to the side counts when a finger looks for the nearest
/// text. Past the end of a short line it stays on that line.
const ACROSS: f32 = 0.25;

pub(super) fn past_slop(start: Point, end: Point, slop: f32) -> bool {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    dx * dx + dy * dy >= slop * slop
}

/// The node that took the press of a button and hears its release.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ButtonHolder {
    /// The pointer whose button it is, as it was at the press.
    pointer: Pointer,
    button: PointerButton,
    node: WidgetId,
}

/// What a drag-over delivery runs.
enum DragDelivery {
    /// The delivery repeats the last one, so it runs nothing.
    Repeated,
    /// The delivery runs the over, and the leave of the node it displaced,
    /// when there is one.
    Fresh(Option<WidgetId>),
}

/// The in-app drag a held press on a drag source makes.
///
/// It is armed when the press captures the source, and left the source once
/// the pointer has moved [`DRAG_SLOP`] past the press, which is when the
/// payload is built and the preview shows. A release before that is a plain
/// press.
pub(crate) struct ActiveDrag {
    /// The node the drag started on, whose handlers built the payload, hear
    /// how the drag ended and own the preview.
    pub(super) source: WidgetId,
    /// What the source carries, held for the drag's duration. `None` while
    /// the drag has not left the source yet.
    pub(super) payload: Option<Rc<dyn Any>>,
    /// The point the press began at, in window coordinates, which decides
    /// when the drag leaves the source.
    began_at: Point,
    /// The node the drag hovers that accepts the payload, if one does.
    pub(super) target: Option<WidgetId>,
}

/// Returns `point` moved into `rect`, a hair inside its far edges so the
/// result still lies in it.
fn clamp_into(point: Point, rect: Rect) -> Point {
    let inside = |value: f32, low: f32, high: f32| value.max(low).min((high - 0.5).max(low));
    Point {
        x: inside(point.x, rect.x0, rect.x1),
        y: inside(point.y, rect.y0, rect.y1),
    }
}

impl Handlers {
    /// Returns whether any handler is set that makes the node a pointer
    /// target.
    ///
    /// Hit testing makes the deepest node under the pointer that can respond
    /// the target, so a node without any lets a press pass to its ancestors. A
    /// node can also respond by being focusable, which
    /// [`Interaction::FOCUSABLE`] tracks. A commit handler is left out,
    /// because a commit never comes from the pointer.
    pub(crate) fn has_any(&self) -> bool {
        self.watchers
            .as_ref()
            .is_some_and(|watchers| !watchers.hover.is_empty())
            || self.on_press.is_some()
            || self.on_hover.is_some()
            || self.on_pointer_down.is_some()
            || self.on_press_outside.is_some()
            || self.on_key.is_some()
            || self.on_wheel.is_some()
            || self.on_pointer_move.is_some()
            || self.on_pointer_up.is_some()
            || self
                .dnd
                .as_ref()
                .is_some_and(|dnd| dnd.accepts.is_some() || dnd.source.is_some())
    }

    /// Returns whether any handler is set that makes the node take a press.
    ///
    /// The wheel is left out: it reaches the hovered chain, so a node that
    /// only scrolls, such as a scroll view, lets presses on it pass to the
    /// nearest ancestor that takes them. A hover handler alone does not take
    /// a press. A drag source takes the press so the move that starts its
    /// drag is the press's own.
    pub(crate) fn takes_press(&self) -> bool {
        self.on_press.is_some()
            || self.on_pointer_down.is_some()
            || self.on_press_outside.is_some()
            || self.on_key.is_some()
            || self.on_pointer_move.is_some()
            || self.on_pointer_up.is_some()
            || self.dnd.as_ref().is_some_and(|dnd| dnd.source.is_some())
    }
}

impl WidgetTree {
    /// Returns whether a pointer that hovers is inside the window, which a
    /// finger does not.
    pub(super) fn pointer_inside(&self) -> bool {
        self.pointer_reported() && !self.touch.pressing()
    }

    fn pointer_reported(&self) -> bool {
        self.pointer_presence == PointerPresence::Inside
    }

    fn past_drag_slop(&self, start: Point, end: Point) -> bool {
        let slop = if self.touch.pressing() {
            touch::SLOP
        } else {
            DRAG_SLOP
        };
        past_slop(start, end, slop)
    }

    /// Returns whether a held press or a drag in the air pins the pointer:
    /// hover stays where it is while either lasts.
    pub(crate) fn holds_pointer(&self) -> bool {
        self.pressed.is_some()
            || self.drag.as_ref().is_some_and(|drag| drag.pin_hover)
            || self.dnd.as_ref().is_some_and(|drag| drag.payload.is_some())
    }

    /// Routes a pointer move to the node under `position`.
    ///
    /// While a press is held, the captured node keeps the pointer and hears
    /// its `on_pointer_move`, so a drag stays with the node the press started
    /// on; hover does not change and does not come back while the drag lasts,
    /// even when the pointer returns over the captured node. Without a press,
    /// the hovered chain becomes the new target and its ancestors, and the
    /// node under the pointer hears its `on_pointer_move`.
    pub(crate) fn pointer_move(&mut self, pointer: Pointer, position: Point) {
        self.pointer = position;
        self.pointer_presence = PointerPresence::Inside;
        self.acknowledge_painted_clip_footprints();
        self.run_button_moves(pointer, position);
        if self.drag.is_some() {
            self.deliver_drag_over();
        }
        let mut observers = self.drag.as_ref().map(|drag| drag.observers.clone());
        if let Some(ids) = &mut observers {
            self.retain_active_drag_observers(ids);
        }
        let captured = self.pressed.filter(|&id| self.can_receive_input(id));
        let previous = self.dnd.as_ref().and_then(|drag| drag.target);
        self.update_dnd(position);
        let changed = previous != self.dnd.as_ref().and_then(|drag| drag.target);
        if let Some(mut ids) = observers {
            if changed {
                self.retain_active_drag_observers(&mut ids);
            }
            self.deliver_drag(position, &ids);
        }
        if let Some(id) = self.pressed {
            if captured == Some(id) && (!changed || self.can_receive_input(id)) {
                self.run_pointer_move(id, position);
            }
            return;
        }
        if self.holds_pointer() || self.touch.pressing() {
            return;
        }
        self.pending_press_hover = None;
        let pick = if self.hover_event_waits_for_layout() {
            self.hover_pick(position)
        } else {
            let pick = self.hover_pick_for_event(position, false);
            self.set_pointer_event_hover(pick, false, None);
            pick
        };
        if let Some(receiver) = self.intrinsic_pointer_receiver(pick.target, position)
            && self.can_receive_input(receiver)
        {
            self.run_pointer_move(receiver, position);
        }
    }

    /// Routes a press of `pointer` at `position`.
    ///
    /// A primary press makes the node under the pointer the target, runs its
    /// `on_pointer_down` with the position, sets its pressed bit and captures
    /// it. Every node that asks for presses outside the target hears one. A
    /// press also updates hover, because a press can arrive without a move
    /// before it, except while a press is already held: a non-primary down
    /// then leaves hover and the capture alone, and a primary press replaces
    /// the capture. The captured node hears cancellation before the new node
    /// hears the press, so a drag it started still ends.
    /// Any processed press turns the keyboard navigation mode
    /// off, and a primary press focuses the target when it can take the focus,
    /// then falls back to an ancestor that opts in before clearing focus. While a focus trap is mounted, a
    /// press outside the trap leaves the focus where it is instead, and so
    /// does a press on a node built with
    /// [`keeps_focus`](crate::element::Element::keeps_focus).
    ///
    /// Before any of that, every button offers the press to the button
    /// handlers from the deepest node under the pointer up, deepest first, and the first that
    /// takes it hears the button's moves and release. A secondary press that
    /// no button handler took asks the chain for its context menu.
    ///
    /// While another pointer holds the primary press, a press of any other
    /// button leaves the pointer where that one has it.
    pub(crate) fn pointer_down(
        &mut self,
        pointer: Pointer,
        position: Point,
        button: PointerButton,
    ) {
        let order = GestureOrder::now();
        let held = self
            .touch
            .held_by_another(pointer.id)
            .then_some((self.pointer, self.pointer_presence));
        self.pointer = position;
        self.pointer_presence = PointerPresence::Inside;
        self.acknowledge_painted_clip_footprints();
        self.dismiss_outside(position);
        self.raise_floating(position);
        let was_held = self.holds_pointer();
        if was_held && button == PointerButton::Primary {
            if self.hover_membership_dirty {
                self.clear_disabled_hover_membership();
            }
            if let Some(previous) = self.pressed {
                self.set_bit(previous, Interaction::PRESSED, false);
            }
        }
        let target = self.target(position);
        self.run_press_watchers(self.hit_any(position, true));
        let touching = self.touch.pressing();
        let wait_for_hover = !touching && self.hover_event_waits_for_layout();
        let pending_hover = (wait_for_hover && button == PointerButton::Primary)
            .then(|| self.freeze_press_hover(position));
        if !was_held || button == PointerButton::Primary {
            if !wait_for_hover && !touching {
                let pick = self.hover_pick_for_event(position, was_held);
                self.set_pointer_event_hover(pick, was_held, None);
            }
            self.set_keyboard_nav(false);
        }
        // The button handlers and the context menu hear the press from the
        // deepest node under the pointer, so a node with only those takes
        // no primary press from a pressable node around it.
        let deepest = self.hit_any(position, false);
        let taken = self.run_button_down(deepest, pointer, button, position);
        if button == PointerButton::Secondary && !taken {
            self.run_context_menu(deepest, position);
        }
        if button != PointerButton::Primary {
            if let Some((position, presence)) = held {
                self.pointer = position;
                self.pointer_presence = presence;
            }
            return;
        }
        self.touch.set_presser(Some(pointer.id));
        self.early_release = EarlyRelease::None;
        let target = target.filter(|&id| self.is_present(id));
        // A press outside the active focus trap is not a focus gesture: the
        // focus stays wherever the trap holds it, on nothing when it holds
        // nothing.
        let outside_trap = self
            .active_focus_trap()
            .is_some_and(|trap| target.is_none_or(|target| !self.is_within(target, trap)));
        // The node that takes the press decides, and a press that lands on a
        // disabled node and goes nowhere is decided by that node.
        let keeps_focus = target.or_else(|| self.landing(position)).is_some_and(|id| {
            self.nodes
                .get(id)
                .is_some_and(|node| node.interaction.has(Interaction::KEEPS_FOCUS))
        });
        if !outside_trap && !keeps_focus {
            self.user_moved_focus(order);
            self.activate_reveal(order);
            let previous = self.focused();
            let focus = target.and_then(|id| self.press_focus_target(id));
            self.set_focus(focus);
            // A press is a focus gesture, so it also ends the reach of a
            // focus that a disabled or hidden node lost earlier, and drops a
            // reveal an earlier focus move asked for, even when the press
            // lands on the node that move focused.
            self.stale_focus = None;
            self.reveal_focus = false;
            self.run_pointer_focus_gesture(previous);
        }
        self.drag_left();
        self.end_drag(false);
        // A primary press ends a drag that is still in the air: the
        // button it waited for is gone. One that never left its source dies
        // with the press it armed, so the new press cannot re-arm it from a
        // threshold measured at the press that is being replaced.
        if let Some(drag) = self.dnd.take()
            && drag.payload.is_some()
        {
            if let Some(old) = drag.target {
                self.set_bit(old, Interaction::DROP, false);
            }
            self.close_preview(drag.source);
            self.run_drag_end(drag.source, false);
        }
        self.cancel_capture(position);
        self.run_press_outside(target);
        let blocked = target.is_none() && self.landing(position).is_some();
        if !blocked && let Some(origin) = deepest.filter(|&id| self.is_present(id)) {
            self.start_drag(origin, position, target.is_none());
            self.deliver_drag_over();
        }
        let Some(target) = target.filter(|&id| self.is_present(id)) else {
            if self.holds_pointer() {
                self.pending_press_hover = pending_hover;
            }
            return;
        };
        self.run_pointer_down(target, position);
        if !wait_for_hover {
            self.set_bit(target, Interaction::PRESSED, true);
        }
        self.pressed = Some(target);
        self.pending_press_hover = pending_hover;
        self.arm_source(target, position);
    }

    /// Hands the held press on to the drag source `id`, around the node that
    /// has it, as if it had begun there at `position`.
    pub(super) fn press_source(&mut self, id: WidgetId, position: Point) {
        self.cancel_capture(position);
        if !self.is_present(id) {
            return;
        }
        self.run_pointer_down(id, position);
        self.set_bit(id, Interaction::PRESSED, true);
        self.pressed = Some(id);
        self.arm_source(id, position);
    }

    /// Lets a move of the held press pick `target` up, when it can be dragged.
    fn arm_source(&mut self, target: WidgetId, position: Point) {
        let holds_source = self
            .nodes
            .get(target)
            .is_some_and(|node| super::touch::is_source(&node.handlers));
        if holds_source {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.lifted = None;
            }
            self.dnd = Some(ActiveDrag {
                source: target,
                payload: None,
                began_at: position,
                target: None,
            });
        }
    }

    /// Routes a release of `pointer` at `position`.
    ///
    /// The node that took the button's press through its button handlers
    /// hears the release first, wherever the pointer is. Releasing the
    /// primary button clears the captured node's pressed bit,
    /// runs its `on_press` when the release happens over the captured node,
    /// which is the case when the node under the pointer is the captured node
    /// or one of its descendants. A capture withdrawn before or during the
    /// release hears cancellation instead. Otherwise it hears `on_pointer_up` whether or not
    /// the release happened over it, so a drag that ends elsewhere still
    /// hears the button come up. A release that ends an in-app drag is
    /// heard as a drop or as a cancellation instead, and runs no press. With
    /// no press held, the hover target hears
    /// `on_pointer_up` unless the press was already cancelled by a drag claim
    /// or by [`WidgetTree::release_press`]. After the pointer leaves, a
    /// release at its last reported position does not count as reentry.
    pub(crate) fn pointer_up(&mut self, pointer: Pointer, position: Point, button: PointerButton) {
        self.run_button_up(pointer, button, position);
        if button != PointerButton::Primary {
            return;
        }
        self.touch.set_presser(None);
        self.pending_press_hover = None;
        let was_held = self.holds_pointer();
        if self.early_release != EarlyRelease::Cancelled || was_held {
            self.pointer = position;
            self.acknowledge_painted_clip_footprints();
        }
        self.drag_left();
        // The drag outlives the capture: the node that took the press may be
        // gone, and the observers still hear the release.
        self.end_drag(true);
        // A drag that left its source ends with the release: it is heard as
        // a drop or as a cancellation, and never as a press.
        if let Some(mut drag) = self.dnd.take()
            && let Some(payload) = drag.payload.take()
        {
            self.early_release = EarlyRelease::None;
            self.finish_dnd(drag, payload, position);
            return;
        }
        let captured = self.pressed.take();
        let early = std::mem::take(&mut self.early_release);
        if early == EarlyRelease::Cancelled && !was_held {
            return;
        }
        if self.pointer_presence == PointerPresence::Unreported {
            self.pointer_presence = PointerPresence::Inside;
        }
        let mut pick = if self.pointer_reported() {
            self.hover_pick(position)
        } else {
            HoverPick::default()
        };
        let hovered = pick.target;
        if self.touch.pressing() {
            pick = HoverPick::default();
        }
        let Some(captured) = captured else {
            self.reconcile_hover_after_hold(pick);
            if early != EarlyRelease::None {
                return;
            }
            if let Some(receiver) = self.intrinsic_pointer_receiver(hovered, position)
                && self.can_receive_input(receiver)
            {
                self.run_pointer_up(receiver, position);
            }
            return;
        };
        let was_present = self.is_present(captured);
        self.set_bit(captured, Interaction::PRESSED, false);
        self.reconcile_hover_after_hold(pick);
        if !was_present || !self.is_present(captured) {
            self.notify_pointer_cancel(captured, position);
            return;
        }
        // The release counts over the captured node by the hover target, which
        // passes over disabled content, so a press is not lost to a disabled
        // control inside the node it started on.
        let is_over = |target: Option<WidgetId>| {
            target.is_some_and(|target| self.chain(Some(target)).contains(&captured))
        };
        let came_down = || self.touch.pressed_at().map(|at| self.hover_pick(at));
        if !self.touch.spent()
            && (is_over(hovered) || came_down().is_some_and(|pick| is_over(pick.target)))
        {
            self.run_press(captured);
        }
        self.run_pointer_up(captured, position);
    }

    /// Records that `id` locks the pointer while `signal` reads `true`.
    ///
    /// Called once, while the node is being mounted.
    pub(crate) fn add_pointer_lock(&mut self, id: WidgetId, signal: RwSignal<bool>) {
        self.pointer_locks.push((id, signal));
    }

    /// Returns the node that holds the pointer lock, with its signal: the
    /// last mounted enabled node whose signal reads `true` and whose path
    /// contains no hidden or exiting node.
    pub(crate) fn pointer_lock_holder(&self) -> Option<(WidgetId, RwSignal<bool>)> {
        self.pointer_locks
            .iter()
            .rev()
            .find(|(id, signal)| signal.get() && self.can_receive_input(*id))
            .cloned()
    }

    /// Hands `delta`, the pointer's raw motion in the device's units, to the
    /// node that holds the pointer lock. Without one it does nothing.
    pub(crate) fn pointer_motion(&mut self, delta: Point) {
        let Some((id, _)) = self.pointer_lock_holder() else {
            return;
        };
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_pointer_motion) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_pointer_motion.as_mut())
            {
                on_pointer_motion(delta);
            }
        });
    }

    /// Ends the pointer lock, as Escape and the window losing the focus do:
    /// the signal of every node that asks for it reads `false` from now on.
    /// Returns whether a node held it.
    pub(crate) fn release_pointer_lock(&mut self) -> bool {
        let Some(_) = self.pointer_lock_holder() else {
            return false;
        };
        // Every node that asks lets go, so the lock does not pass to the
        // next one.
        for (_, signal) in &self.pointer_locks {
            if signal.get() {
                signal.set(false);
            }
        }
        true
    }

    /// Delivers the release of every button held by a node of `removed`,
    /// at the pointer, while the nodes still live, and drops the pointer
    /// locks they asked for.
    pub(crate) fn end_holds_of(&mut self, removed: &[WidgetId]) {
        while let Some(at) = self
            .button_holders
            .iter()
            .position(|holder| removed.contains(&holder.node))
        {
            let holder = self.button_holders[at];
            self.run_button_up(holder.pointer, holder.button, self.pointer);
        }
        self.pointer_locks.retain(|(id, _)| !removed.contains(id));
    }

    /// Asks for the context menu of the focused node, as the context menu
    /// key and Shift+F10 do, when `event` is a fresh press of one of them:
    /// the nearest node in the focused node's chain that has a context menu
    /// hears the focused node's top left. Returns whether a node heard it.
    pub(crate) fn context_menu_key(&mut self, event: &KeyEvent) -> bool {
        let asks = event.pressed
            && !event.repeat
            && match event.key {
                Key::ContextMenu => true,
                Key::Function(10) => event.modifiers.shift,
                _ => false,
            };
        let Some(focused) = self.focused().filter(|&focused| {
            asks && self.can_receive_input(focused) && !self.behind_trap(focused)
        }) else {
            return false;
        };
        let corner = self
            .nodes
            .get(focused)
            .map(|node| self.window_point(focused, node.rect.origin()))
            .unwrap_or_default();
        self.run_context_menu(Some(focused), corner)
    }

    /// Ends the held press without a release: the captured node loses its
    /// pressed bit and hears cancellation, not `on_press`, and the node that
    /// took the press through its button
    /// handlers hears the release too, so a hold it keeps ends, whether or
    /// not a node is captured. Hover follows the pointer after layout. The
    /// press's own release, when it still arrives, reaches no handler,
    /// because the window system may refuse the gesture it was released
    /// for.
    pub(crate) fn release_press(&mut self) {
        self.drop_contacts();
        self.end_press(None);
    }

    /// Ends what the pointer `cancelled` holds, whose nodes hear only the
    /// cancellation, or for [`WidgetTree::release_press`] what any pointer
    /// holds.
    pub(super) fn end_press(&mut self, cancelled: Option<PointerId>) {
        let ends_press = cancelled.is_none_or(|id| self.touch.presser() == Some(id));
        let held_hover = ends_press && self.holds_pointer();
        if ends_press {
            self.touch.set_presser(None);
            if held_hover
                || self.drag.is_some()
                || self
                    .button_holders
                    .iter()
                    .any(|holder| holder.button == PointerButton::Primary)
            {
                self.early_release = EarlyRelease::Cancelled;
            }
            self.drag_left();
            self.end_drag(false);
            // A drag in the air ends with the press that held it, and its
            // source hears that nothing took the payload.
            if let Some(drag) = self.dnd.take()
                && drag.payload.is_some()
            {
                if let Some(old) = drag.target {
                    self.set_bit(old, Interaction::DROP, false);
                }
                self.close_preview(drag.source);
                self.run_drag_end(drag.source, false);
            }
        }
        let mut next = 0;
        while let Some(&holder) = self.button_holders.get(next) {
            if cancelled.is_none() {
                self.run_button_up(holder.pointer, holder.button, self.pointer);
            } else if cancelled != Some(holder.pointer.id) {
                next += 1;
            } else {
                self.button_holders.remove(next);
                let captured = ends_press && self.pressed == Some(holder.node);
                if !captured
                    && !self.button_holders.iter().any(|other| {
                        cancelled == Some(other.pointer.id) && other.node == holder.node
                    })
                {
                    self.run_pointer_cancel(holder.node);
                }
            }
        }
        if !ends_press {
            return;
        }
        if cancelled.is_none() {
            self.cancel_capture(self.pointer);
        } else {
            self.pending_press_hover = None;
            if let Some(id) = self.pressed.take() {
                self.set_bit(id, Interaction::PRESSED, false);
                self.run_pointer_cancel(id);
            }
        }
        if held_hover || self.hover_membership_dirty {
            self.hover_retarget = HoverRetarget::Pointer;
            self.clear_disabled_hover_membership();
        }
    }

    /// Clears the hover of the whole tree, as when the pointer leaves the
    /// window.
    ///
    /// A press that is still held keeps its capture, so a drag that leaves
    /// the window stays with the node it started on, and the drag-over
    /// target hears its leave, so nothing stays lit while the drag waits
    /// outside.
    pub(crate) fn pointer_left(&mut self) {
        self.pointer_presence = PointerPresence::Outside;
        if self.pending_press_hover.take().is_some()
            && let Some(target) = self.pressed
        {
            self.set_bit(target, Interaction::PRESSED, true);
        }
        self.unacknowledged_clips.clear();
        if !self.holds_pointer() {
            self.hover_enabled_enters.clear();
        }
        self.hover_hit = None;
        self.set_hover_target(None);
        self.drag_left();
        if let Some(mut drag) = self.dnd.take() {
            if let Some(target) = drag.target.take() {
                self.set_bit(target, Interaction::DROP, false);
            }
            self.dnd = Some(drag);
        }
    }

    /// Routes a wheel scroll to the deepest node in the hovered chain that
    /// takes it.
    ///
    /// The hovered chain is the chain of the node under the pointer that can
    /// respond, deepest first, so content inside a scroll view is walked
    /// before the view itself. The first handler that returns
    /// [`Handled::Yes`] takes the whole event, so of two nested scroll views
    /// the one under the pointer scrolls and the one around it does not, and
    /// a handler that returns [`Handled::No`] lets the event bubble on. A
    /// disabled or hidden node's handler never runs, and the event keeps
    /// bubbling past it, as key routing does.
    ///
    /// While a pen holds a press, the mouse can be elsewhere, and the wheel
    /// belongs to the mouse.
    ///
    /// While Shift is held, a delta with no horizontal part reaches the
    /// handlers turned sideways, so a plain mouse wheel scrolls a wide view.
    pub(crate) fn wheel(&mut self, delta: Point) {
        let position = self.touch.aside().unwrap_or(self.pointer);
        let Some(target) = self.hover_target(position) else {
            return;
        };
        let order = GestureOrder::now();
        self.catch_fling(Some(target));
        let delta = if self.modifiers.shift && delta.x == 0.0 {
            Point { x: delta.y, y: 0.0 }
        } else {
            delta
        };
        for id in self.chain(Some(target)) {
            if self
                .nodes
                .get(id)
                .is_some_and(|node| node.interaction.has(Interaction::DISABLED) || node.withdrawn())
            {
                continue;
            }
            if self.run_wheel(id, delta) == Handled::Yes {
                self.reserve_reveal_order(order);
                return;
            }
        }
    }

    /// Runs the wheel handler of `id` alone, if it has one.
    fn run_wheel(&mut self, id: WidgetId, delta: Point) -> Handled {
        let Some(owner) = self.owner(id).cloned() else {
            return Handled::No;
        };
        let mut handled = Handled::No;
        owner.call(|| {
            if let Some(on_wheel) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_wheel.as_mut())
            {
                handled = on_wheel(delta);
            }
        });
        handled
    }

    /// Scrolls `id` by a page less one row or line through its wheel handler,
    /// and returns whether it moved. The event does not bubble. A node that
    /// reports no [`Semantics::scroll`](crate::semantics::Semantics::scroll)
    /// or no room in `direction` runs nothing, and neither does one a reader
    /// cannot reach.
    pub(crate) fn scroll(&mut self, id: WidgetId, direction: ScrollDirection) -> bool {
        if !self.can_receive_input(id) {
            return false;
        }
        let Some(node) = self.reachable_node(id) else {
            return false;
        };
        let room = node
            .with_widget(Widget::semantics)
            .and_then(|semantics| semantics.scroll);
        if room.is_none_or(|room| room.toward(direction) <= 0.0) {
            return false;
        }
        let step = self.page_step(id, node, direction);
        let sideways = match node.resolved_direction {
            WritingDirection::LeftToRight => step,
            WritingDirection::RightToLeft => -step,
        };
        let delta = match direction {
            ScrollDirection::Up => Point { x: 0.0, y: -step },
            ScrollDirection::Down => Point { x: 0.0, y: step },
            ScrollDirection::Left => Point {
                x: -sideways,
                y: 0.0,
            },
            ScrollDirection::Right => Point {
                x: sideways,
                y: 0.0,
            },
        };
        let order = GestureOrder::now();
        self.catch_fling(Some(id));
        let moved = self.run_wheel(id, delta) == Handled::Yes;
        if moved {
            self.reserve_reveal_order(order);
        }
        moved
    }

    /// Returns how far a page of `node` goes in `direction`: until the row at
    /// the edge it scrolls towards lies whole at the other edge, or what shows
    /// of it less a line when no row is at that edge. A row that does not fit
    /// or lies there already does not hold the view, which goes at least half
    /// of what shows then.
    fn page_step(&self, id: WidgetId, node: &Node, direction: ScrollDirection) -> f32 {
        let sideways = matches!(direction, ScrollDirection::Left | ScrollDirection::Right);
        let forward = matches!(direction, ScrollDirection::Down | ScrollDirection::Right);
        let along = |rect: Rect| {
            if sideways {
                (rect.x0, rect.x1)
            } else {
                (rect.y0, rect.y1)
            }
        };
        let shown = node.content.intersect(self.clip_in(id));
        let (start, end) = along(if shown.is_empty() {
            node.content
        } else {
            shown
        });
        let mut edge: Option<(f32, f32)> = None;
        let mut stack = vec![id];
        while let Some(parent) = stack.pop() {
            for &child in &self.nodes[parent].children {
                let node = &self.nodes[child];
                if node.withdrawn() {
                    continue;
                }
                if !matches!(
                    Self::query_role(node),
                    Some(
                        Role::ListItem
                            | Role::Row
                            | Role::TreeItem
                            | Role::ListBoxOption
                            | Role::MenuItem
                            | Role::MenuItemCheckBox
                    )
                ) {
                    if !node.resolved.layout.overflow.clips() {
                        stack.push(child);
                    }
                    continue;
                }
                let row = along(node.rect);
                if row.1 > start
                    && row.0 < end
                    && edge.is_none_or(|edge| {
                        if forward {
                            row.1 > edge.1
                        } else {
                            row.0 < edge.0
                        }
                    })
                {
                    edge = Some(row);
                }
            }
        }
        let page = end - start;
        let to_row = edge.and_then(|row| {
            let (beyond, step) = if forward {
                (end - row.1, row.0 - start)
            } else {
                (row.0 - start, end - row.1)
            };
            let size = row.1 - row.0;
            (beyond < size).then_some((step, size <= page && step >= 1.0))
        });
        match to_row {
            Some((step, true)) => step,
            Some((step, false)) => step.max(page * 0.5),
            None => (page - node.text.size * node.text.line_height).max(page * 0.5),
        }
    }

    /// Returns whether the tree holds work only a frame can finish: a node to
    /// lay out or paint, a focused node to scroll into view, or the pixels of
    /// a removed node to clear.
    pub(crate) fn has_pending_work(&self) -> bool {
        self.has_shared_work() || !self.paint_queue.is_empty() || !self.pending_damage.is_empty()
    }

    /// Returns whether work waits that concerns the whole tree.
    pub(super) fn has_shared_work(&self) -> bool {
        self.layout_is_dirty()
            || ((self.hover_membership_dirty
                || !self.hover_clip_roots.is_empty()
                || !self.hover_response_changes.is_empty()
                || self.hover_retarget != HoverRetarget::None
                || (self.sheet_hover_dirty && self.pointer_inside()))
                && !self.holds_pointer())
            || self.reveal_focus
            || self.has_reveal_request()
            || self.has_fresh_fling()
    }

    /// Installs the handlers a node was mounted with.
    ///
    /// Called once, while the node is being mounted. A stale id does nothing.
    pub(crate) fn set_handlers(&mut self, id: WidgetId, handlers: Handlers) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.handlers = handlers;
        }
    }

    /// Sets the cursor the pointer shows over the node, or `None` to leave
    /// the choice to an ancestor.
    ///
    /// Called when a node mounts and again by the binding of a
    /// [`cursor`](crate::element::Element::cursor) builder value. A stale id
    /// does nothing.
    pub(crate) fn set_cursor(&mut self, id: WidgetId, cursor: Option<crate::window::Cursor>) {
        if let Some(node) = self.nodes.get_mut(id) {
            node.cursor = cursor;
        }
    }

    /// Returns the cursor of the deepest enabled node under the pointer that
    /// set one, or the platform default when none did.
    ///
    /// The walk starts at the deepest node the pointer hits, not at the hover
    /// target, so a node that sets only a cursor shows it without becoming a
    /// target. A node whose [`responds_at`](Handlers::responds_at) region
    /// leaves the pointer out shows no cursor of its own there. While a
    /// press is held, the walk starts there only when that node lies inside
    /// the captured node, and at the captured node otherwise, because hover
    /// stays with the capture during a drag. A pointer outside the window
    /// shows the default, unless a press is held.
    pub(crate) fn cursor(&self) -> crate::window::Cursor {
        let hit = if self.pointer_inside() {
            self.hit_any(self.pointer, false)
        } else {
            None
        };
        let mut next = match self.pressed.filter(|&id| self.is_present(id)) {
            Some(pressed) => Some(
                hit.filter(|&hit| self.is_within(hit, pressed))
                    .unwrap_or(pressed),
            ),
            None => hit,
        };
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            if !node.interaction.has(Interaction::DISABLED)
                && let Some(cursor) = node.cursor.or(node.resolved.paint.cursor())
                && self.in_region(node, self.pointer)
            {
                return cursor;
            }
            next = self.pointer_parent(id);
        }
        crate::window::Cursor::default()
    }

    /// Sets whether the node is disabled, and marks the node when the state
    /// changed.
    ///
    /// Called when a node mounts and again by the binding of a
    /// [`disabled`](crate::element::Element::disabled) builder value. A node
    /// that is switched off loses the keyboard focus and, while no press is
    /// held, gives up its place in the hovered chain, because hover passes
    /// over a disabled node. Enabling a hovered node's ancestor lets that
    /// ancestor join without a new pointer event. A stale id does nothing.
    pub(crate) fn set_disabled(&mut self, id: WidgetId, disabled: bool) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let changed = node.interaction.has(Interaction::DISABLED) != disabled;
        self.set_bit(id, Interaction::DISABLED, disabled);
        self.push_a11y(id);
        if disabled {
            let node = &mut self.nodes[id];
            node.owner.with(|| node.widget.switched_off());
            let previous = self.recheck_eligibility_clip;
            self.recheck_eligibility_clip |= changed;
            self.drop_invalid_focus();
            self.recheck_eligibility_clip = previous;
        }
        if !changed {
            return;
        }
        let in_path = |leaf| {
            std::iter::successors(leaf, |&node| self.pointer_parent(node)).any(|node| node == id)
        };
        let within_hover = in_path(self.hovered);
        let before_move = self.retained.hover_before.as_ref();
        let formerly_hovered = before_move.is_some_and(|path| path.contains(&id));
        let held = self.holds_pointer();
        let held_path = held && {
            let drag_origin = self
                .drag
                .as_ref()
                .filter(|drag| drag.pin_hover)
                .and_then(|drag| drag.observer_origin.or(drag.origin));
            let dnd_source = self.dnd.as_ref().map(|drag| drag.source);
            in_path(self.pressed) || in_path(drag_origin) || in_path(dnd_source)
        };
        let affected_path = within_hover || formerly_hovered || held_path;
        let affects_raw = in_path(self.hover_hit);
        if disabled {
            self.hover_enabled_enters.remove(id);
        } else if (held || self.pointer_inside())
            && (affected_path || affects_raw || self.clip_holds(id, self.pointer))
        {
            self.hover_enabled_enters.insert(id);
        }
        if (held || self.pointer_inside()) && (affected_path || affects_raw) {
            self.hover_response_changes.recheck_cached |=
                std::iter::successors(self.hover_hit.or(self.hovered), |&node| {
                    self.pointer_parent(node)
                })
                .any(|node| {
                    self.nodes
                        .get(node)
                        .is_some_and(|node| node.handlers.responds_at.is_some())
                });
        }
        if held || self.pointer_inside() {
            self.observe_eligibility_clip(id);
        }
        if held {
            self.hover_membership_dirty |= affected_path;
            return;
        }
        if affected_path
            && ((disabled && self.hovered == Some(id))
                || self.hover_layout_pinned
                || self.hover_hit_outside_layout())
        {
            self.hover_retarget = self.hover_retarget.max(HoverRetarget::Layout);
        }
        if disabled {
            if affected_path {
                self.set_bit(id, Interaction::HOVERED, false);
            }
        } else if within_hover {
            self.hover_membership_dirty = true;
        }
        if !affected_path && self.pointer_inside() && self.clip_holds(id, self.pointer) {
            self.hover_response_changes.insert_disabled(id);
        }
    }

    pub(super) fn hover_hit_outside_layout(&self) -> bool {
        self.hovered.is_some()
            && self
                .hover_hit
                .filter(|&id| self.nodes.contains_key(id))
                .is_some_and(|id| {
                    !self.rect_holds(id, self.pointer) || !self.clip_holds(id, self.pointer)
                })
    }

    /// Sets whether the node holds a value the app rejects, which restyles it
    /// and tells a screen reader. A stale id does nothing.
    pub(crate) fn set_invalid(&mut self, id: WidgetId, invalid: bool) {
        let was = self
            .nodes
            .get(id)
            .is_some_and(|node| node.interaction.has(Interaction::INVALID));
        if was != invalid {
            self.set_bit(id, Interaction::INVALID, invalid);
            self.push_a11y(id);
        }
    }

    /// Sets whether the node can take the keyboard focus, and marks the node
    /// when the state changed.
    ///
    /// Called once, while the node is being mounted. A stale id does nothing.
    pub(crate) fn set_focusable(&mut self, id: WidgetId, focusable: bool) {
        self.set_bit(id, Interaction::FOCUSABLE, focusable);
    }

    /// Sets whether a press on the node leaves the keyboard focus where it
    /// is, as the [`keeps_focus`](crate::element::Element::keeps_focus)
    /// builder asks. A stale id does nothing.
    pub(crate) fn set_keeps_focus(&mut self, id: WidgetId, keeps: bool) {
        self.set_bit(id, Interaction::KEEPS_FOCUS, keeps);
    }

    /// Returns the deepest node under `position` that takes a press, or
    /// `None` when no node under the pointer takes one.
    ///
    /// The deepest hit node starts the search, and the first ancestor that
    /// takes a press becomes the target. A node that only scrolls with the
    /// wheel takes none, so a press on a scroll view reaches what is around
    /// it. When that ancestor is disabled, the press
    /// lands nowhere: a disabled control swallows presses on its content
    /// rather than passing them to the nodes around it.
    pub(super) fn target(&self, position: Point) -> Option<WidgetId> {
        let id = self.press_landing(self.hit_any(position, false), position)?;
        let disabled = self.nodes.get(id)?.interaction.has(Interaction::DISABLED);
        (!disabled).then_some(id)
    }

    /// Returns the node a press at `position` lands on, a disabled one
    /// included: the deepest node under it, disabled or not, or the first
    /// ancestor of that node that takes a press.
    fn landing(&self, position: Point) -> Option<WidgetId> {
        self.press_landing(self.hit_any(position, true), position)
    }

    fn press_landing(&self, mut next: Option<WidgetId>, position: Point) -> Option<WidgetId> {
        let mut style_only = None;
        while let Some(id) = next {
            if self.takes_press_at(id, position) {
                return Some(id);
            }
            if style_only.is_none()
                && self.styles_want_state(id, Interaction::PRESSED)
                && self
                    .nodes
                    .get(id)
                    .is_some_and(|node| self.in_region(node, position))
            {
                style_only = Some(id);
            }
            next = self.pointer_parent(id);
        }
        style_only
    }

    /// Returns the deepest node under `position` that hover lands on, or
    /// `None` when no enabled node under the pointer can respond.
    ///
    /// Unlike a press, hover passes over a disabled node to the nearest
    /// enabled one that can respond, so a container stays hovered while the
    /// pointer is over a disabled control inside it.
    pub(super) fn hover_target(&self, position: Point) -> Option<WidgetId> {
        self.hover_pick(position).target
    }

    fn cached_hover_hit(&self, responders: Option<&HoverClipRoots>) -> Option<WidgetId> {
        let raw = self.hover_hit.filter(|&raw| {
            !self.hover_layout_pinned
                && self.outside_withdrawn(Some(raw)) == Some(raw)
                && self.nodes.get(raw).is_some_and(|node| {
                    self.clip_holds(raw, self.pointer)
                        && !node.interaction.has(Interaction::DISABLED)
                })
        })?;
        if responders.is_some_and(|roots| {
            !roots.contains(raw) && !self.accepted_hit_ancestors().any(|id| roots.contains(id))
        }) {
            return None;
        }
        Some(raw)
    }

    pub(super) fn restore_cached_hover_response(
        &mut self,
        responders: Option<&HoverClipRoots>,
    ) -> bool {
        let Some(raw) = self.cached_hover_hit(responders) else {
            return false;
        };
        let previous = self.hovered;
        self.publish_hover_response(self.pick_from_hit(Some(raw), self.pointer), false, None);
        if previous != self.hovered {
            self.follow_cached_stylesheet_hover();
        }
        true
    }

    pub(super) fn follow_cached_stylesheet_hover(&mut self) {
        if !self.cascade_active() {
            return;
        }
        let Some(raw) = self.cached_hover_hit(None) else {
            return;
        };
        while let Some(next) = self.hover_target_below(Some(raw), self.pointer, self.hovered, true)
        {
            self.set_hover_target(Some(next));
            self.remember_hover_regions(false);
            if self.hovered != Some(next) || !self.is_present(raw) {
                break;
            }
        }
    }

    fn accepted_hit_ancestors(&self) -> impl Iterator<Item = WidgetId> + '_ {
        std::iter::successors(
            self.hover_hit.and_then(|raw| self.pointer_parent(raw)),
            |&node| self.pointer_parent(node),
        )
    }

    pub(super) fn hover_pick(&self, position: Point) -> HoverPick {
        self.pick_from_hit(self.hit_any(position, false), position)
    }

    fn hover_event_waits_for_layout(&self) -> bool {
        self.hover_retarget == HoverRetarget::Pointer && self.layout_is_dirty()
    }

    fn hover_ancestry(&self, raw: Option<WidgetId>) -> Vec<(WidgetId, bool)> {
        std::iter::successors(raw, |&id| self.pointer_parent(id))
            .map(|id| (id, self.nodes[id].interaction.has(Interaction::DISABLED)))
            .collect()
    }

    fn freeze_press_hover(&self, position: Point) -> PendingPressHover {
        let raw = self.hit_any(position, false);
        let ancestry = self.hover_ancestry(raw);
        let target = if self.cascade_active() {
            self.project_css_hover_target(&ancestry, position)
        } else {
            self.hover_target_below(raw, position, None, false)
        };
        PendingPressHover {
            position,
            target,
            ancestry,
        }
    }

    fn project_hover_pick(&self, raw: Option<WidgetId>, position: Point) -> HoverPick {
        if !self.cascade_active() {
            return self.live_hover_pick(raw, position);
        }
        HoverPick {
            raw,
            target: self.project_css_hover_target(&self.hover_ancestry(raw), position),
            projected: true,
        }
    }

    fn projected_hover_member(path: &[(WidgetId, bool)], member: WidgetId) -> bool {
        path.iter().any(|&(id, disabled)| id == member && !disabled)
    }

    fn project_css_hover_target(
        &self,
        ancestry: &[(WidgetId, bool)],
        position: Point,
    ) -> Option<WidgetId> {
        let still_hovered = |id| {
            Self::projected_hover_member(ancestry, id)
                && self.nodes[id].interaction.has(Interaction::HOVERED)
        };
        let mut first = ancestry
            .iter()
            .enumerate()
            .position(|(index, &(id, disabled))| {
                let hovered = |member| {
                    if self.hover_membership_dirty && self.hovered == Some(id) {
                        Self::projected_hover_member(&ancestry[index..], member)
                    } else {
                        still_hovered(member)
                    }
                };
                !disabled
                    && (self.can_respond(id) || self.sheet_wants_projected_hover(id, hovered))
                    && self.in_region(&self.nodes[id], position)
            })?;
        loop {
            let hovered = |member| Self::projected_hover_member(&ancestry[first..], member);
            let deeper = ancestry[..first].iter().position(|&(id, disabled)| {
                !disabled
                    && !self.can_respond(id)
                    && self.sheet_wants_projected_hover(id, hovered)
                    && self.in_region(&self.nodes[id], position)
            });
            let Some(deeper) = deeper else {
                return Some(ancestry[first].0);
            };
            first = deeper;
        }
    }

    pub(super) fn settle_pending_press_hover(&mut self) {
        if self.layout_is_dirty() {
            return;
        }
        let Some(press) = self.pending_press_hover.take() else {
            return;
        };
        let position = press.position;
        let latest = std::mem::replace(&mut self.pointer, position);
        self.arm_queued_eligibility_clips();
        let live = |id| self.is_present(id);
        let raw = press
            .ancestry
            .iter()
            .find_map(|&(id, _)| live(id).then_some(id));
        let target = press.target.and_then(|first| {
            press
                .ancestry
                .iter()
                .skip_while(|&&(id, _)| id != first)
                .find_map(|&(id, disabled)| (!disabled && live(id)).then_some(id))
        });
        self.set_pointer_event_hover(
            HoverPick {
                raw,
                target,
                projected: true,
            },
            true,
            Some(&press),
        );
        if let Some(target) = self.pressed {
            self.set_bit(target, Interaction::PRESSED, true);
        }
        self.pointer = latest;
    }

    fn hover_pick_for_event(&mut self, position: Point, replacing_capture: bool) -> HoverPick {
        let release_pending = self.hover_retarget == HoverRetarget::Pointer;
        if release_pending {
            self.pair_related_eligibility_clips();
        }
        let scopes = (release_pending && !self.hover_clip_roots.is_empty())
            .then_some(&self.hover_clip_roots);
        let raw = if (scopes.is_some() || !self.projected_eligibility_clips.borrow().is_empty())
            && let Some(hit) = self.layout_hover_hit(position, scopes, None, false)
        {
            self.apply_hover_clip_samples();
            hit
        } else {
            self.hit_any(position, false)
        };
        if release_pending || replacing_capture {
            self.project_hover_pick(raw, position)
        } else {
            self.pick_from_hit(raw, position)
        }
    }

    fn pick_from_hit(&self, raw: Option<WidgetId>, position: Point) -> HoverPick {
        let eligibility_changed = self.hover_membership_dirty && !self.holds_pointer();
        if (eligibility_changed || !self.overlays.is_empty())
            && self.cascade_active()
            && (eligibility_changed || raw.is_some_and(|hit| self.hover_crosses_pointer_root(hit)))
        {
            self.project_hover_pick(raw, position)
        } else {
            self.live_hover_pick(raw, position)
        }
    }

    fn hover_crosses_pointer_root(&self, hit: WidgetId) -> bool {
        let root = |id| {
            std::iter::successors(Some(id), |&node| self.pointer_parent(node))
                .last()
                .unwrap_or(id)
        };
        let previous = self
            .retained
            .hover_before
            .as_deref()
            .and_then(|path| path.last().copied())
            .or_else(|| self.hovered.map(root));
        previous.is_some_and(|previous| previous != root(hit))
    }

    fn live_hover_pick(&self, raw: Option<WidgetId>, position: Point) -> HoverPick {
        HoverPick {
            raw,
            target: self.hover_target_below(raw, position, None, false),
            projected: false,
        }
    }

    fn hit_stacks_above(&self, mut above: WidgetId, mut below: WidgetId) -> bool {
        let lineage = |id| {
            std::iter::successors(Some(id), |&node| self.pointer_parent(node))
                .fold((id, 0), |(_, depth), node| (node, depth + 1))
        };
        let (above_root, above_depth) = lineage(above);
        let (below_root, below_depth) = lineage(below);
        if above_root != below_root {
            let position = |root| {
                self.overlays
                    .iter()
                    .position(|overlay| overlay.root == root)
            };
            return position(above_root) > position(below_root);
        }
        for _ in below_depth..above_depth {
            let Some(parent) = self.pointer_parent(above) else {
                return false;
            };
            above = parent;
        }
        for _ in above_depth..below_depth {
            let Some(parent) = self.pointer_parent(below) else {
                return false;
            };
            below = parent;
        }
        if above == below {
            return above_depth > below_depth;
        }
        while let (Some(above_parent), Some(below_parent)) =
            (self.pointer_parent(above), self.pointer_parent(below))
        {
            if above_parent == below_parent {
                return self.nodes[above_parent]
                    .children
                    .iter()
                    .rev()
                    .find(|&&id| id == above || id == below)
                    == Some(&above);
            }
            above = above_parent;
            below = below_parent;
        }
        false
    }

    fn eligibility_changes_raw_hit(
        &self,
        hit: Option<WidgetId>,
        witness: &ClipHitWitness,
        changes: Option<&HoverResponseChanges>,
    ) -> bool {
        let changed = |id: Option<WidgetId>| {
            id.is_some_and(|id| changes.is_some_and(|changes| changes.raw.contains(id)))
        };
        if hit == self.hover_hit {
            return witness.opening.get() || witness.displaced.get();
        }
        if witness.displaced.get() || changed(self.hover_hit) {
            return true;
        }
        let Some(hit) = hit else {
            return false;
        };
        let raised = changes.is_some_and(|changes| {
            !changes.raised.is_empty()
                && std::iter::successors(Some(hit), |&id| self.pointer_parent(id))
                    .any(|id| changes.raised.contains(id))
        });
        (witness.opening.get() || changed(Some(hit)) || raised)
            && self
                .hover_hit
                .is_none_or(|previous| self.hit_stacks_above(hit, previous))
    }

    pub(super) fn layout_hover_target(
        &self,
        position: Point,
        eligibility: Option<&ClipCauses>,
        changes: Option<&HoverResponseChanges>,
        require_eligible_change: bool,
    ) -> Option<HoverPick> {
        let raw = self.layout_hover_hit(position, eligibility, changes, require_eligible_change)?;
        Some(self.pick_from_hit(raw, position))
    }

    pub(super) fn layout_release_hover_target(
        &self,
        position: Point,
        eligibility: &ClipCauses,
    ) -> Option<HoverPick> {
        let raw = self.layout_hover_hit(position, Some(eligibility), None, false)?;
        Some(self.project_hover_pick(raw, position))
    }

    fn layout_hover_hit(
        &self,
        position: Point,
        eligibility: Option<&ClipCauses>,
        changes: Option<&HoverResponseChanges>,
        require_eligible_change: bool,
    ) -> Option<Option<WidgetId>> {
        self.hover_clip_samples.borrow_mut().clear();
        let witness = ClipHitWitness::default();
        let hit = if let Some(scopes) = eligibility.filter(|scopes| !scopes.is_empty()) {
            let query = Some((scopes, &witness));
            let hit = self.hit_any_with_clip::<true, true>(position, false, query, None);
            if require_eligible_change && !witness.displaced.get() && hit != self.hover_hit {
                for id in self.accepted_hit_ancestors() {
                    if !scopes.get(id).is_empty()
                        && let Some(at) = self.planes.back(self.plane_around(id), position)
                    {
                        self.hit::<true, true, false>(id, at, false, query, None);
                        if witness.displaced.get() {
                            break;
                        }
                    }
                }
            }
            hit
        } else {
            self.hit_any_with_clip::<false, true>(position, false, None, None)
        };
        if require_eligible_change && !self.eligibility_changes_raw_hit(hit, &witness, changes) {
            self.hover_clip_samples.borrow_mut().clear();
            return None;
        }
        Some(hit)
    }

    pub(super) fn apply_hover_clip_samples(&mut self) {
        let mut samples = std::mem::take(self.hover_clip_samples.get_mut());
        for HoverClipSample { id, footprint, arm } in samples.drain(..) {
            if !arm.is_empty() {
                self.start_eligibility_clip_watch(id, arm);
            }
            if self
                .nodes
                .get(id)
                .is_some_and(|node| node.clip_retest.get().is_eligibility())
            {
                self.armed_clip_footprints.get_mut().insert(id, footprint);
            }
        }
        *self.hover_clip_samples.get_mut() = samples;
    }

    fn moving_eligibility_clip(&self, id: WidgetId, newly_exposed: bool) -> ClipCorners {
        self.nodes
            .get(id)
            .filter(|node| node.clips_children())
            .and_then(|node| node.transition.as_ref())
            .map_or_else(ClipCorners::default, |motion| {
                if newly_exposed {
                    motion
                        .external_radius_motion()
                        .union(motion.resting_radius_motion())
                } else {
                    motion.external_radius_motion()
                }
            })
    }

    fn observe_eligibility_clip(&mut self, id: WidgetId) {
        self.eligibility_clip_observations.insert(id);
        self.pair_eligibility_clips = true;
    }

    pub(super) fn pair_related_eligibility_clips(&mut self) {
        if !(std::mem::take(&mut self.pair_eligibility_clips)
            || (self.hover_retarget == HoverRetarget::Pointer
                && self.pointer_inside()
                && !self.holds_pointer()))
        {
            return;
        }
        let observations = &self.eligibility_clip_observations;
        if !observations.is_empty()
            && (!self.unacknowledged_clips.is_empty()
                || !self.animating.is_empty()
                || !self.pending_clip_sources.is_empty())
        {
            let mut ancestors = HoverClipRoots::default();
            for id in observations.ids() {
                for ancestor in std::iter::successors(Some(id), |&node| self.pointer_parent(node)) {
                    if ancestors.contains(ancestor) {
                        break;
                    }
                    ancestors.insert(ancestor);
                }
            }
            let related = |id| {
                ancestors.contains(id)
                    || std::iter::successors(self.pointer_parent(id), |&node| {
                        self.pointer_parent(node)
                    })
                    .any(|parent| observations.contains(parent))
            };
            let can_use_resting_shape = |id| {
                !self.holds_pointer()
                    && !std::iter::successors(self.hovered, |&node| self.pointer_parent(node))
                        .any(|ancestor| ancestor == id)
            };
            let mut paired = ClipCauses::default();
            for (&id, history) in &self.unacknowledged_clips {
                if related(id) {
                    paired.insert(id, history.corners);
                }
            }
            for &id in &self.animating {
                let moving = self.moving_eligibility_clip(id, can_use_resting_shape(id));
                if !moving.is_empty() && related(id) {
                    paired.insert(id, moving);
                }
            }
            for (&id, pending) in &self.pending_clip_sources {
                let Some(node) = self.nodes.get(id) else {
                    continue;
                };
                let external = pending.seen.without(pending.ordinary);
                let changes = if can_use_resting_shape(id) {
                    external.union(pending.resting)
                } else {
                    external
                };
                if !changes.is_empty()
                    && (node.clips_children()
                        || (changes.changes_overflow()
                            && !node.withdrawn()
                            && !node.children.is_empty()))
                    && related(id)
                {
                    paired.insert(id, changes);
                }
            }
            for (id, corners) in paired.0 {
                self.hover_clip_roots.insert(id, corners);
                self.start_eligibility_clip_watch(id, corners.radii_only());
            }
        }
    }

    pub(super) fn arm_queued_eligibility_clips(&self) {
        for (&id, &corners) in &self.hover_clip_roots.0 {
            self.start_eligibility_clip_watch(id, corners.radii_only());
        }
    }

    fn unacknowledged_clip_radii(&self, id: WidgetId, fallback: Corners) -> Corners {
        self.unacknowledged_clips
            .get(&id)
            .map_or(fallback, |clip| clip.corners.select(clip.radii, fallback))
    }

    pub(super) fn start_eligibility_clip_watch(&self, id: WidgetId, corners: ClipCorners) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if corners.is_empty()
            || self.reduced_motion
            || !node.can_watch_clip()
            || node.resolved.paint.transition.is_none()
            || matches!(
                node.clip_retest.get(),
                ClipRetest::Direction | ClipRetest::DirectionChanged
            )
        {
            return;
        }
        node.keep_eligibility_clip_corners(node.eligibility_clip_corners.get().union(corners));
        self.forget_extent(id);
        self.armed_clip_footprints
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| ClipFootprint {
                inside: node.paint_shift.rect(self.inside_border(id)),
                radii: self.unacknowledged_clip_radii(id, node.clip_radii),
            });
    }

    fn acknowledge_painted_clip_footprints(&self) {
        self.armed_clip_footprints
            .borrow_mut()
            .retain(|&id, footprint| {
                let Some(node) = self.nodes.get(id) else {
                    return false;
                };
                if !node.can_watch_clip() || !node.clip_retest.get().is_eligibility() {
                    return false;
                }
                *footprint = ClipFootprint {
                    inside: node.paint_shift.rect(self.inside_border(id)),
                    radii: node.clip_radii,
                };
                true
            });
    }

    pub(super) fn settled_clip_hover_target(
        &self,
        position: Point,
        clips: &HoverClipRoots,
    ) -> Option<HoverPick> {
        self.hover_clip_samples.borrow_mut().clear();
        let witness = ClipHitWitness::default();
        let query = Some((clips, &witness));
        let hit = self.hit_any_with_clip::<false, false>(position, false, None, query);
        if !witness.displaced.get() && hit != self.hover_hit {
            for id in self.accepted_hit_ancestors() {
                if clips.contains(id)
                    && let Some(at) = self.planes.back(self.plane_around(id), position)
                {
                    self.hit::<false, false, false>(id, at, false, None, query);
                    if witness.displaced.get() {
                        break;
                    }
                }
            }
        }
        if !self.eligibility_changes_raw_hit(hit, &witness, None) {
            self.hover_clip_samples.borrow_mut().clear();
            return None;
        }
        Some(self.pick_from_hit(hit, position))
    }

    fn hover_target_below(
        &self,
        hit: Option<WidgetId>,
        position: Point,
        ancestor: Option<WidgetId>,
        stylesheet_only: bool,
    ) -> Option<WidgetId> {
        let mut id = hit?;
        loop {
            if Some(id) == ancestor {
                return None;
            }
            let node = self.nodes.get(id)?;
            if !node.interaction.has(Interaction::DISABLED) {
                let responds = if stylesheet_only {
                    !self.can_respond(id)
                        && self.styles_want_state(id, Interaction::HOVERED | Interaction::PRESSED)
                        && self.in_region(node, position)
                } else {
                    self.can_respond_at(id, position)
                };
                if responds {
                    return Some(id);
                }
            }
            id = self.pointer_parent(id)?;
        }
    }

    /// Returns whether a press or hover can land on the node: it has a
    /// handler, it can take the focus, or it carries a style variant, which
    /// makes a press or a hover visible without any handler.
    pub(super) fn can_respond(&self, id: WidgetId) -> bool {
        let Some(node) = self.nodes.get(id) else {
            return false;
        };
        node.handlers.has_any()
            || node.interaction.has(Interaction::FOCUSABLE)
            || node
                .variants
                .as_ref()
                .is_some_and(|variants| !variants.is_empty())
    }

    fn intrinsic_pointer_receiver(
        &self,
        mut target: Option<WidgetId>,
        position: Point,
    ) -> Option<WidgetId> {
        while let Some(id) = target {
            if self.intrinsic_response_at(id, position) {
                return Some(id);
            }
            target = self.pointer_parent(id);
        }
        None
    }

    fn intrinsic_response_at(&self, id: WidgetId, position: Point) -> bool {
        self.can_respond(id)
            && self.nodes.get(id).is_some_and(|node| {
                !node.interaction.has(Interaction::DISABLED) && self.in_region(node, position)
            })
    }

    /// Returns whether `position` in the window lies in the region where `node`
    /// responds to the pointer, which is everywhere unless it set
    /// [`responds_at`](Handlers::responds_at).
    fn in_region(&self, node: &super::Node, position: Point) -> bool {
        node.handlers.responds_at.as_ref().is_none_or(|region| {
            let Some(position) = self.planes.back(node.plane, position) else {
                return false;
            };
            let origin = node.rect.origin();
            node.owner.call(|| {
                region(Point {
                    x: position.x - origin.x,
                    y: position.y - origin.y,
                })
            })
        })
    }

    /// Returns whether a press or hover at `position` can land on the node:
    /// it can respond, and its [`responds_at`](Handlers::responds_at) region,
    /// when it sets one, holds the point.
    pub(super) fn can_respond_at(&self, id: WidgetId, position: Point) -> bool {
        if !self.can_respond(id)
            && !self.styles_want_state(id, Interaction::HOVERED | Interaction::PRESSED)
        {
            return false;
        }
        self.nodes
            .get(id)
            .is_some_and(|node| self.in_region(node, position))
    }

    /// Returns whether a press at `position` can land on the node: its
    /// handlers, its focus or its style variants take one, and its
    /// [`responds_at`](Handlers::responds_at) region, when it sets one, holds
    /// the point.
    fn takes_press_at(&self, id: WidgetId, position: Point) -> bool {
        self.nodes.get(id).is_some_and(|node| {
            (node.handlers.takes_press()
                || node.interaction.has(Interaction::FOCUSABLE)
                || node
                    .variants
                    .as_ref()
                    .is_some_and(|variants| variants.pressed.is_some()))
                && self.in_region(node, position)
        })
    }

    fn press_focus_target(&self, target: WidgetId) -> Option<WidgetId> {
        let watchers = self.nodes.get(target)?.handlers.watchers.as_ref();
        if let Some(to) = watchers.and_then(|watchers| watchers.press_focus.as_ref()) {
            return to
                .mounted()
                .map(|(id, _)| id)
                .filter(|&id| self.can_hold_focus(id) && !self.behind_trap(id));
        }
        if self.focusable(target) {
            return Some(target);
        }
        let mut next = self.pointer_parent(target);
        while let Some(id) = next {
            let node = self.nodes.get(id)?;
            if node
                .handlers
                .watchers
                .as_ref()
                .is_some_and(|w| w.focus_on_descendant_press)
                && self.can_hold_focus(id)
                && !self.behind_trap(id)
            {
                return Some(id);
            }
            next = self.pointer_parent(id);
        }
        None
    }

    /// Returns whether the node can take the keyboard focus.
    pub(super) fn focusable(&self, id: WidgetId) -> bool {
        self.nodes
            .get(id)
            .is_some_and(|node| node.interaction.has(Interaction::FOCUSABLE))
    }

    /// Returns the deepest node that `position` hits, walking children in
    /// reverse paint order so the topmost node wins.
    ///
    /// A node is hit when the point is inside its rectangle and its clip,
    /// and it is neither hidden, fading out, nor disabled, unless `disabled`
    /// lets a disabled node be hit too. The children of a node are visited
    /// even when the point is outside the node's own rectangle, because a
    /// child of a node that does not clip its children reaches past them.
    /// Otherwise a disabled node is not hit, but its children still are.
    /// A node that clips its children to rounded corners passes a point on
    /// to them only inside those corners.
    pub(super) fn hit<const PROJECTED: bool, const PENDING: bool, const RECORD: bool>(
        &self,
        id: WidgetId,
        position: Point,
        disabled: bool,
        eligibility: Option<EligibilityClipQuery<'_>>,
        settled_clips: Option<SettledClipQuery<'_>>,
    ) -> Option<WidgetId> {
        let node = self.nodes.get(id)?;
        let passes = || {
            let watchers = node.handlers.watchers.as_ref();
            watchers.is_some_and(|watchers| {
                if self.touch.by_finger() {
                    watchers.passes_fingers
                } else {
                    watchers.only_fingers
                }
            })
        };
        if node.withdrawn() || !self.clip_around(id).contains(position) || passes() {
            return None;
        }
        let position = self.step_in(id, position)?;
        let animating_style = node.resolved.paint.transition.is_some() && !self.reduced_motion;
        let clipping = node.resolved.layout.overflow.clips();
        let has_children = !node.children.is_empty();
        let corners = eligibility.map_or_else(ClipCorners::default, |(scopes, _)| scopes.get(id));
        let in_eligibility_scope =
            has_children && (clipping || node.clip_radii != Corners::ZERO) && !corners.is_empty();
        let around_pointer = || {
            node.paint_shift
                .rect(self.inside_border(id))
                .contains(position)
        };
        let scoped = in_eligibility_scope && (!clipping || around_pointer());
        let watching = RECORD
            && (PENDING || settled_clips.is_some())
            && has_children
            && node.clip_retest.get().is_eligibility()
            && (!clipping || around_pointer());
        let settled_scope = has_children
            && settled_clips.is_some_and(|(clips, _)| clips.contains(id))
            && around_pointer();
        let eligibility_projection = PROJECTED && in_eligibility_scope;
        let pending = PENDING
            .then(|| self.projected_eligibility_clips.borrow().get(&id).copied())
            .flatten();
        let inner =
            |outer| super::paint_pass::inner_radii(outer, node.paint_rect, self.inside_border(id));
        let projection = eligibility_projection
            || (RECORD && PENDING && node.clip_retest.get() != ClipRetest::Idle);
        let previously_used =
            pending.map_or(node.clip_radii, |outer| outer.map_or(Corners::ZERO, inner));
        let mut should_arm_clip = false;
        let radii = if pending.is_some() && !eligibility_projection {
            previously_used
        } else if projection && (node.dirty != Dirty::Clean || animating_style) {
            let (outer, settled) = if node.resolved.layout.overflow.clips() {
                let transition = node.transition.as_deref().filter(|_| animating_style);
                let (outer, settled) = transition.map_or_else(
                    || {
                        (
                            crate::animation::provisional_corners(
                                &node.resolved,
                                &node.theme,
                                node.resolved_direction,
                            ),
                            true,
                        )
                    },
                    |motion| {
                        motion.projected_radius(
                            &node.resolved,
                            &node.theme,
                            node.resolved_direction,
                            self.now,
                        )
                    },
                );
                let outer = if eligibility_projection && corners.changes_overflow() {
                    self.pending_clip_sources.get(&id).map_or(outer, |source| {
                        source
                            .ordinary
                            .without(corners)
                            .select(source.before, outer)
                    })
                } else if eligibility_projection {
                    let before = pending.flatten().unwrap_or_else(|| {
                        self.inset_clip_outer_radii
                            .get(&id)
                            .copied()
                            .unwrap_or(node.clip_radii)
                    });
                    corners.radii_only().select(outer, before)
                } else {
                    outer
                };
                (Some(outer), settled)
            } else {
                (None, true)
            };
            let projected = outer.map_or(Corners::ZERO, inner);
            if eligibility_projection && RECORD {
                if pending.is_some() || !settled || projected != node.clip_radii {
                    self.projected_eligibility_clips
                        .borrow_mut()
                        .insert(id, outer);
                }
                should_arm_clip = !settled;
            }
            projected
        } else {
            node.clip_radii
        };
        let admits = |radii| {
            radii == Corners::ZERO
                || inside_rounded(
                    node.paint_shift.rect(self.inside_border(id)),
                    radii,
                    position,
                )
        };
        let reaches_children = admits(radii);
        let note_clip = || {
            let note = |witness: &ClipHitWitness| {
                if reaches_children {
                    witness.opening.set(true);
                } else if self.accepted_hit_ancestors().any(|ancestor| ancestor == id) {
                    witness.displaced.set(true);
                }
            };
            if scoped && let Some((_, witness)) = eligibility {
                let before = if pending.is_some() {
                    previously_used
                } else {
                    self.unacknowledged_clip_radii(id, previously_used)
                };
                let before = if corners.changes_border() || corners.changes_overflow() {
                    before
                } else {
                    corners.select(before, radii)
                };
                if reaches_children != admits(before) {
                    note(witness);
                }
            }
            let arm = if RECORD && scoped && should_arm_clip {
                corners.radii_only()
            } else {
                ClipCorners::default()
            };
            if watching
                || !arm.is_empty()
                || (RECORD && scoped && node.clip_retest.get().is_eligibility())
            {
                self.hover_clip_samples.borrow_mut().push(HoverClipSample {
                    id,
                    footprint: ClipFootprint {
                        inside: node.paint_shift.rect(self.inside_border(id)),
                        radii,
                    },
                    arm,
                });
            }
            if settled_scope && let Some((_, witness)) = settled_clips {
                note(witness);
            }
        };
        let mut sight = Sight::default();
        let at = Rect::new(position.x, position.y, position.x, position.y);
        for child in self.paint_order(node).rev().filter(|_| reaches_children) {
            if eligibility.is_none() && self.misses(child, at, &mut sight) {
                continue;
            }
            if let Some(hit) = self.hit::<PROJECTED, PENDING, RECORD>(
                child,
                position,
                disabled,
                eligibility,
                settled_clips,
            ) {
                note_clip();
                return Some(hit);
            }
        }
        if !reaches_children
            && (scoped || watching || settled_scope)
            && (self.accepted_hit_ancestors().any(|ancestor| ancestor == id)
                || node.children.iter().rev().any(|&child| {
                    self.hit::<false, PENDING, false>(child, position, disabled, None, None)
                        .is_some()
                }))
        {
            note_clip();
        }
        if node.rect.contains(position)
            && (disabled || !node.interaction.has(Interaction::DISABLED))
        {
            return Some(id);
        }
        None
    }

    /// Returns `target` and its ancestors as the pointer sees them,
    /// deepest first: the chain ends at the top node of an overlay, whose
    /// host lies elsewhere on the screen.
    ///
    /// A stale id, which a removed node can leave behind, ends the chain
    /// there.
    pub(super) fn chain(&self, target: Option<WidgetId>) -> Vec<WidgetId> {
        let mut chain = Vec::new();
        let mut next = target;
        while let Some(id) = next {
            chain.push(id);
            next = self.pointer_parent(id);
        }
        chain
    }

    /// Returns the nodes a drag that began on `origin` can be heard by,
    /// deepest first, and how many of them lie in the same overlay. From one
    /// that marks a rectangle of its host, the chain goes on through the host.
    fn drag_chain(&self, origin: Option<WidgetId>) -> (Vec<WidgetId>, usize) {
        let mut chain = self.chain(origin);
        let inside = chain.len();
        while let Some(host) = chain.last().and_then(|&top| self.marked_host(top)) {
            chain.extend(self.chain(Some(host)));
        }
        (chain, inside)
    }

    /// Returns what the node hears of a finger at `position` that extends a
    /// selection and went down at `began_at`.
    fn finger_drag(&self, id: WidgetId, position: Point, began_at: Point) -> FingerDrag {
        let node = &self.nodes[id];
        let window = self.viewport.unwrap_or_default();
        let window = Rect::new(0.0, 0.0, window.width, window.height);
        let origin = Point {
            x: -node.rect.x0,
            y: -node.rect.y0,
        };
        FingerDrag {
            shown: node.rect.intersect(self.clip_in(id)).translated(origin),
            window: self.rect_in(id, window).translated(origin),
            went: self.step_between(id, began_at, position),
        }
    }

    /// Lets the nodes in `subtree` that keep a drag after a long press hear
    /// it again, because a scroll moved them under a pointer that rests. That
    /// pointer is a finger, so whether one hovers the window does not matter.
    pub(super) fn redeliver_drag(&mut self, subtree: WidgetId) {
        let Some(drag) = &self.drag else {
            return;
        };
        let moved: Vec<_> = drag
            .observers
            .iter()
            .copied()
            .filter(|&id| {
                self.enabled_hit(id)
                    && self.is_within(id, subtree)
                    && super::touch::drags_after_long_press(&self.nodes[id].handlers)
            })
            .collect();
        let began_at = drag.began_at;
        for id in moved {
            set_finger_drag(Some(self.finger_drag(id, self.pointer, began_at)));
            self.run_drag(id, Drag::Moved(self.local_position(id, self.pointer)));
        }
        set_finger_drag(None);
    }

    /// Returns `target` and every ancestor, deepest first, through the
    /// hosts of overlays, so a node inside an overlay lies inside the node
    /// that opened it.
    pub(super) fn lineage(&self, target: Option<WidgetId>) -> Vec<WidgetId> {
        let mut chain = Vec::new();
        let mut next = target;
        while let Some(id) = next {
            chain.push(id);
            next = self.nodes.get(id).and_then(|node| node.parent);
        }
        chain
    }

    pub(super) fn clear_disabled_hover_membership(&mut self) {
        let mut next = self.hovered;
        while let Some(current) = next {
            next = self.pointer_parent(current);
            if self
                .nodes
                .get(current)
                .is_some_and(|node| node.interaction.has(Interaction::DISABLED))
            {
                self.set_bit(current, Interaction::HOVERED, false);
            }
        }
    }

    fn reconcile_hover_after_hold(&mut self, mut pick: HoverPick) {
        if !self.holds_pointer() {
            self.pair_eligibility_clips |=
                self.pointer_inside() && !self.eligibility_clip_observations.is_empty();
            if self.hover_membership_dirty || self.layout_is_dirty() {
                if self.hover_membership_dirty {
                    self.clear_disabled_hover_membership();
                }
                self.hover_retarget = HoverRetarget::Pointer;
                return;
            }
            self.pair_related_eligibility_clips();
            if self.pointer_inside()
                && !self.hover_clip_roots.is_empty()
                && let Some(projected) =
                    self.layout_release_hover_target(self.pointer, &self.hover_clip_roots)
            {
                self.apply_hover_clip_samples();
                pick = projected;
            } else if self.cascade_active() {
                pick = self.project_hover_pick(pick.raw, self.pointer);
            }
        }
        self.set_pointer_event_hover(pick, false, None);
    }

    fn set_pointer_event_hover(
        &mut self,
        pick: HoverPick,
        replacing_capture: bool,
        press: Option<&PendingPressHover>,
    ) {
        let eligibility_work = !self.hover_response_changes.is_empty()
            || !self.hover_clip_roots.is_empty()
            || !self.eligibility_clip_observations.is_empty()
            || self.hover_membership_dirty
            || self.hover_retarget == HoverRetarget::Pointer;
        self.hover_response_changes.clear();
        self.sheet_hover_dirty = false;
        self.unacknowledged_clips.clear();
        self.hover_layout_pinned = false;
        self.hover_retarget = if self.hover_retarget == HoverRetarget::Pointer {
            HoverRetarget::None
        } else {
            self.hover_retarget.min(HoverRetarget::Layout)
        };
        self.hover_hit = pick.raw;
        self.publish_hover_response(pick, true, press);
        if press.is_none()
            && (eligibility_work || self.hover_response_changes.recheck_cached)
            && self.pointer_inside()
            && (replacing_capture || !self.holds_pointer())
        {
            self.follow_cached_stylesheet_hover();
            self.hover_response_changes.recheck_cached = false;
        }
    }

    pub(super) fn accept_hover_pick(&mut self, pick: HoverPick, fresh_event: bool) {
        self.unacknowledged_clips.clear();
        self.hover_hit = pick.raw;
        self.publish_hover_response(pick, fresh_event, None);
    }

    fn publish_hover_response(
        &mut self,
        pick: HoverPick,
        fresh_event: bool,
        press: Option<&PendingPressHover>,
    ) {
        let defer_membership = !fresh_event && self.hover_membership_dirty && self.holds_pointer();
        if !pick.projected
            && press.is_none()
            && self.hover_membership_dirty
            && !defer_membership
            && self.cascade_active()
            && let (Some(raw), Some(first)) = (pick.raw, pick.target)
            && (std::iter::successors(Some(raw), |&id| self.pointer_parent(id))
                .any(|id| self.hovered == Some(id))
                || std::iter::successors(self.hovered, |&id| self.pointer_parent(id))
                    .any(|id| id == first))
        {
            let mut target = first;
            let mut previous = None;
            let mut entered = Vec::new();
            loop {
                let branch: Vec<_> =
                    std::iter::successors(Some(target), |&id| self.pointer_parent(id))
                        .take_while(|&id| Some(id) != previous)
                        .collect();
                for id in branch.into_iter().rev() {
                    let newly_hovered = self.nodes.get_mut(id).is_some_and(|node| {
                        !node.interaction.has(Interaction::DISABLED)
                            && node.interaction.set(Interaction::HOVERED, true)
                    });
                    if newly_hovered {
                        self.interaction_style_changed(id, Interaction::HOVERED, false);
                        entered.push(id);
                    }
                }
                let Some(deeper) =
                    self.hover_target_below(Some(raw), self.pointer, Some(target), true)
                else {
                    break;
                };
                previous = Some(target);
                target = deeper;
            }
            self.reconcile_hover_target(Some(target), false, None);
            for id in entered {
                self.notify_hover_bit(id, true, false);
            }
            self.remember_hover_regions(fresh_event);
            return;
        }
        self.reconcile_hover_target(pick.target, defer_membership, press);
        self.remember_hover_regions(fresh_event);
    }

    pub(super) fn remember_hover_regions(&mut self, fresh_event: bool) {
        if fresh_event {
            self.hover_regions.clear();
            let mut next = self.hovered;
            while let Some(id) = next {
                self.sample_hover_region(id);
                next = self.pointer_parent(id);
            }
        } else {
            self.hover_regions.retain(|sample| {
                self.nodes.get(sample.target).is_some_and(|node| {
                    node.interaction.has(Interaction::HOVERED) && sample.pointer == self.pointer
                })
            });
            if let Some(id) = self.hovered {
                self.sample_hover_region(id);
            }
        }
    }

    fn sample_hover_region(&mut self, target: WidgetId) {
        if !self.nodes.get(target).is_some_and(|node| {
            node.interaction.has(Interaction::HOVERED) && node.handlers.responds_at.is_some()
        }) {
            return;
        }
        let sample = HoverRegionSample {
            target,
            pointer: self.pointer,
            local: self.local_position(target, self.pointer),
        };
        if let Some(current) = self.hover_regions.iter_mut().find(|s| s.target == target) {
            *current = sample;
        } else {
            self.hover_regions.push(sample);
        }
    }

    pub(super) fn pinned_hover_can_respond(&self, target: WidgetId) -> bool {
        let Some(node) = self.nodes.get(target) else {
            return false;
        };
        if !self.can_respond(target) {
            if !self.cascade_active() {
                return false;
            }
            let path = self.hover_ancestry(Some(target));
            if !self
                .sheet_wants_projected_hover(target, |id| Self::projected_hover_member(&path, id))
            {
                return false;
            }
        }
        node.handlers.responds_at.as_ref().is_none_or(|region| {
            let local = self
                .hover_regions
                .iter()
                .find(|sample| sample.target == target && sample.pointer == self.pointer)
                .map_or_else(
                    || self.local_position(target, self.pointer),
                    |sample| sample.local,
                );
            node.owner.with(|| region(local))
        })
    }

    /// Makes `target` and its enabled ancestors the hovered chain.
    ///
    /// A disabled ancestor gives up its place when the pointer is free,
    /// while enabled nodes around it still count as hovered.
    ///
    /// The nodes that leave the chain clear their bit and hear `on_hover`
    /// with `false` before the nodes that join it are set and hear `on_hover`
    /// with `true`.
    pub(super) fn set_hover_target(&mut self, target: Option<WidgetId>) {
        let defer_membership = self.hover_membership_dirty && self.holds_pointer();
        self.reconcile_hover_target(target, defer_membership, None);
    }

    fn hover_disabled(
        id: WidgetId,
        interaction: Interaction,
        press: Option<&PendingPressHover>,
    ) -> bool {
        press
            .and_then(|press| press.disabled(id))
            .unwrap_or_else(|| interaction.has(Interaction::DISABLED))
    }

    /// The deepest member that may enter. A popup's host is outside the
    /// pointer path, but withdrawing the host still withdraws the whole popup.
    fn hover_entry_start(&self, path: &[WidgetId]) -> usize {
        let target = path.first().copied();
        let boundary = self.outside_withdrawn(target);
        if boundary == target {
            return 0;
        }
        path.iter()
            .position(|&id| Some(id) == boundary)
            .unwrap_or(path.len())
    }

    fn reconcile_hover_target(
        &mut self,
        target: Option<WidgetId>,
        defer_membership: bool,
        press: Option<&PendingPressHover>,
    ) {
        let same =
            target == self.hovered && self.retained.hover_before.is_none() && press.is_none();
        if same && (!self.hover_membership_dirty || defer_membership) {
            return;
        }
        let path = self.chain(target);
        let mut start = self.hover_entry_start(&path);
        let old = if same {
            self.clear_disabled_hover_membership();
            Vec::new()
        } else {
            let old = self
                .retained
                .hover_before
                .take()
                .unwrap_or_else(|| self.chain(self.hovered));
            for &id in &old {
                if let Some(node) = self.nodes.get(id)
                    && node.interaction.has(Interaction::HOVERED)
                    && (!path.contains(&id)
                        || (!defer_membership && Self::hover_disabled(id, node.interaction, press)))
                {
                    self.set_bit(id, Interaction::HOVERED, false);
                }
            }
            old
        };
        if self.layout_is_dirty() {
            let after_leaves = self.hover_entry_start(&path);
            if after_leaves > start {
                self.hover_retarget = self.hover_retarget.max(HoverRetarget::Layout);
                start = after_leaves;
            }
        }
        self.hover_membership_dirty = defer_membership || press.is_some();
        let mut interrupted = start > 0;
        for &id in path[start..].iter().rev() {
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            if node.interaction.has(Interaction::HOVERED)
                || (defer_membership && old.contains(&id))
                || Self::hover_disabled(id, node.interaction, press)
            {
                continue;
            }
            self.set_bit(id, Interaction::HOVERED, true);
            if self.nodes[id].withdrawn() {
                interrupted = true;
                break;
            }
        }
        let target = if interrupted && self.holds_pointer() {
            self.hover_membership_dirty = true;
            target
        } else if interrupted {
            path.into_iter().find(|&id| {
                self.nodes
                    .get(id)
                    .is_some_and(|node| node.interaction.has(Interaction::HOVERED))
            })
        } else {
            target
        };
        if target != self.hovered {
            self.hover_layout_pinned = false;
        }
        self.hovered = target;
    }

    /// Sets or clears one interaction bit of `id`, and reports the change to
    /// the node.
    ///
    /// A stale id does nothing.
    pub(super) fn set_bit(&mut self, id: WidgetId, bit: u16, on: bool) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if !node.interaction.set(bit, on) {
            return;
        }
        if bit == Interaction::KEYBOARD_FOCUS
            && let Some(watchers) = node.handlers.watchers.as_deref_mut()
        {
            run_watchers(&node.owner, &mut watchers.keyboard_focus, on);
        }
        let recheck_clip = bit == Interaction::DISABLED
            || (bit == Interaction::HOVERED && !on && node.interaction.has(Interaction::DISABLED));
        self.interaction_style_changed(id, bit, recheck_clip);
        if bit == Interaction::HOVERED {
            self.notify_hover_bit(id, on, recheck_clip);
        } else if bit == Interaction::FOCUSED {
            self.run_focus(id, on);
        }
    }

    fn notify_hover_bit(&mut self, id: WidgetId, on: bool, recheck_clip: bool) {
        if on {
            self.sample_hover_region(id);
        } else {
            self.hover_regions.retain(|sample| sample.target != id);
        }
        if on && self.hover_enabled_enters.contains(id) {
            self.hover_enabled_enters.remove(id);
            self.hover_response_changes.recheck_cached |= self.cascade_active();
        }
        self.run_hover(id, on, recheck_clip);
    }

    /// Runs `on_hover` of `id` inside the node's owner.
    fn run_hover(&mut self, id: WidgetId, hovered: bool, eligibility: bool) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            let Some(handlers) = self.nodes.get_mut(id).map(|node| &mut node.handlers) else {
                return;
            };
            if handlers.on_hover.is_none()
                && handlers
                    .watchers
                    .as_ref()
                    .is_none_or(|watchers| watchers.hover.is_empty())
            {
                return;
            }
            use crate::reactive::runtime::Trigger;
            let trigger = if eligibility {
                Trigger::HoverEligibility
            } else if hovered {
                Trigger::HoverFeedback
            } else {
                Trigger::HoverResting
            };
            crate::reactive::runtime::with_trigger(trigger, || {
                if let Some(on_hover) = handlers.on_hover.as_mut() {
                    on_hover(hovered);
                }
                if let Some(watchers) = handlers.watchers.as_deref_mut() {
                    run_watchers(&owner, &mut watchers.hover, hovered);
                }
            });
        });
    }

    /// Runs the press watchers of `target` and its ancestors as the pointer
    /// sees them, each inside its node's owner.
    fn run_press_watchers(&mut self, target: Option<WidgetId>) {
        for id in self.chain(target) {
            if let Some(node) = self.nodes.get_mut(id)
                && let Some(watchers) = node.handlers.watchers.as_deref_mut()
            {
                for watcher in &mut watchers.press {
                    node.owner.call(watcher);
                }
            }
        }
    }

    /// Delivers the gesture from the previously focused node up through its
    /// ancestors, including hosts of overlays.
    fn run_pointer_focus_gesture(&mut self, mut next: Option<WidgetId>) {
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                return;
            };
            next = node.parent;
            if node
                .handlers
                .watchers
                .as_deref()
                .is_some_and(|watchers| watchers.pointer_focus_gesture.is_some())
                && self.can_receive_input(id)
                && let Some(owner) = self.owner(id).cloned()
            {
                owner.call(|| {
                    if let Some(handler) = self
                        .nodes
                        .get_mut(id)
                        .and_then(|node| node.handlers.watchers.as_deref_mut())
                        .and_then(|watchers| watchers.pointer_focus_gesture.as_mut())
                    {
                        handler();
                    }
                });
            }
        }
    }

    /// Runs `on_focus` of `id` inside the node's owner.
    fn run_focus(&mut self, id: WidgetId, focused: bool) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_focus) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_focus.as_mut())
            {
                on_focus(focused);
            }
        });
    }

    /// Runs `on_press` of `id` inside the node's owner, and returns whether
    /// the handler ran.
    ///
    /// A node that became disabled or hidden while its press was held does not
    /// run it, because a disabled node's handlers never run. Key activation
    /// shares this path, so a button fires the same handler from either input.
    pub(crate) fn run_press(&mut self, id: WidgetId) -> bool {
        if !self.can_receive_input(id) {
            return false;
        }
        let Some(owner) = self.owner(id).cloned() else {
            return false;
        };
        let mut ran = false;
        owner.call(|| {
            if let Some(on_press) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_press.as_mut())
            {
                on_press();
                ran = true;
            }
        });
        ran
    }

    /// Opens or closes what `id` opens. See
    /// [`App::set_expanded`](crate::app::App::set_expanded).
    pub(crate) fn expand(&mut self, id: WidgetId, open: bool) -> bool {
        let state = self.semantics_node(id).and_then(|node| node.expanded);
        if state != Some(!open) || !self.can_receive_input(id) {
            return false;
        }
        let own = |node: &super::Node| {
            let watchers = node.handlers.watchers.as_ref();
            watchers.is_some_and(|watchers| watchers.expand.is_some())
        };
        if !self.nodes.get(id).is_some_and(own) {
            return self.run_press(id);
        }
        let Some(owner) = self.owner(id).cloned() else {
            return false;
        };
        owner.call(|| {
            if let Some(expand) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.watchers.as_mut())
                .and_then(|watchers| watchers.expand.as_mut())
            {
                expand(open);
            }
        });
        true
    }

    /// Runs the action of the link at `index` of the node `id`, as a screen
    /// reader's press on it does, and returns whether one ran. A disabled or
    /// withdrawn node runs nothing.
    pub(crate) fn run_link(&mut self, id: WidgetId, index: usize) -> bool {
        if !self.can_receive_input(id) {
            return false;
        }
        let Some(action) = self.nodes[id].with_widget(|widget| widget.link_action(index)) else {
            return false;
        };
        let Some(owner) = self.owner(id).cloned() else {
            return false;
        };
        owner.call(|| action());
        true
    }

    pub(crate) fn text_editable(&self, id: WidgetId) -> bool {
        self.nodes
            .get(id)
            .is_some_and(|node| node.with_widget(|widget| widget.text_editable()))
    }

    pub(crate) fn edit_accessible_text(
        &mut self,
        id: WidgetId,
        dirty: super::Dirty,
        edit: impl FnOnce(&mut dyn crate::widget::Widget) -> bool,
    ) -> bool {
        let composing = |id| {
            self.nodes
                .get(id)
                .is_some_and(|node| node.with_widget(|widget| widget.composing()))
        };
        if !self.text_editable(id)
            || self.behind_trap(id)
            || !self.can_hold_focus(id)
            || composing(id)
            || self.focused().is_some_and(composing)
            || !self.request_focus(id)
        {
            return false;
        }
        let Some(owner) = self.owner(id).cloned() else {
            return false;
        };
        let origin = self.editor_origin(EditorOrigin::Accessibility);
        if !owner.call(|| edit(self.nodes[id].widget.as_mut())) {
            return false;
        }
        drop(origin);
        self.mark(id, dirty);
        true
    }

    /// Returns `position`, in window coordinates, relative to the top left of
    /// the rectangle of `id`, which is where the node's pointer handlers
    /// measure from. A stale id leaves it as it is.
    pub(super) fn local_position(&self, id: WidgetId, position: Point) -> Point {
        let position = self.heard_in(id, position);
        let origin = self
            .nodes
            .get(id)
            .map(|node| node.rect.origin())
            .unwrap_or_default();
        Point {
            x: position.x - origin.x,
            y: position.y - origin.y,
        }
    }

    /// Returns `position` relative to the top left of the content box of
    /// `id`, inside its border and padding, which is where its drag-over
    /// handler measures from. A stale id leaves it as it is.
    pub(super) fn content_position(&self, id: WidgetId, position: Point) -> Point {
        let position = self.heard_in(id, position);
        let origin = self
            .nodes
            .get(id)
            .map(|node| node.content.origin())
            .unwrap_or_default();
        Point {
            x: position.x - origin.x,
            y: position.y - origin.y,
        }
    }

    /// Starts the drag of a primary press that began at `position`: records
    /// the visible area of the node under it and the nodes that observe a
    /// drag that begins inside them.
    fn start_drag(&mut self, origin: WidgetId, position: Point, pin_hover: bool) {
        let origin_clip = self.window_clip(origin).unwrap_or_default();
        let origin = Some(origin);
        let (chain, inside) = self.drag_chain(origin);
        let observers: Vec<_> = chain
            .into_iter()
            .enumerate()
            .filter(|&(at, id)| {
                self.nodes.get(id).is_some_and(|node| {
                    (node.handlers.on_drag.is_some()
                        || (self.enabled_hit(id) && self.observes_drag_claim(id)))
                        && (at >= inside
                            || self.rect_holds(id, position)
                            || self.selects_by_touch(id))
                })
            })
            .map(|(_, id)| id)
            .collect();
        let claimant = observers
            .iter()
            .copied()
            .find(|&id| self.enabled_hit(id) && self.observes_drag_claim(id));
        if let Some(scope) = claimant {
            self.deliver_drag_origin(origin, scope, position);
        }
        self.drag = Some(DragState {
            began_at: position,
            claim_pending: claimant.is_some(),
            pin_hover,
            origin,
            observer_origin: origin,
            origin_clip,
            observers,
            last_over: None,
            last_real: false,
            left_listeners: false,
        });
    }

    /// Tells every observer that still exists that the drag ended, and
    /// forgets the drag. `lifted` tells whether the button was released.
    fn end_drag(&mut self, lifted: bool) {
        if let Some((id, selection)) = self.dragged_selection()
            && let Some(owner) = self.owner(id)
        {
            owner.call(|| selection.let_go(lifted));
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        for id in drag.observers {
            self.run_drag(id, Drag::Ended);
        }
    }

    pub(super) fn retain_drag_observer_origin(&mut self, removed: &[WidgetId]) {
        let Some(origin) = self.drag.as_ref().and_then(|drag| drag.observer_origin) else {
            return;
        };
        if removed.contains(&origin) {
            let surviving = self
                .chain(Some(origin))
                .into_iter()
                .find(|id| !removed.contains(id));
            if let Some(drag) = &mut self.drag {
                drag.observer_origin = surviving;
            }
        }
    }

    pub(super) fn finish_drag_move(&mut self) {
        let selection = self.dragged_selection();
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let (mut chain, _) = self.drag_chain(drag.observer_origin);
        for &id in &drag.observers {
            if !chain.contains(&id) {
                if let Some((_, selection)) = selection.as_ref().filter(|(scope, _)| *scope == id)
                    && let Some(owner) = self.owner(id)
                {
                    owner.call(|| selection.let_go(false));
                }
                self.run_drag(id, Drag::Ended);
            }
        }
        chain.retain(|id| drag.observers.contains(id));
        drag.observers.clear();
        drag.observers.extend_from_slice(&chain);
        self.drag = Some(drag);
    }

    /// Filters the shared observer path in place so a change of drop style
    /// can narrow the same move's recipients without allocating again.
    /// Checking every path separately took 196 ms for 10,000 moves at 129
    /// observers, compared with 38 ms before checking ancestors.
    fn retain_active_drag_observers(&self, observers: &mut Vec<WidgetId>) {
        observers.retain(|&id| self.enabled_hit(id));
        let mut next = observers.first().copied();
        let mut seen = 0;
        let mut skip = 0;
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                observers.clear();
                return;
            };
            if observers.get(seen) == Some(&id) {
                seen += 1;
            }
            if node.withdrawn() {
                skip = seen;
            }
            next = node.parent;
        }
        observers.drain(..skip);
    }

    /// Runs `on_drag` of the observers of the held drag with the move to
    /// `position`, deepest first. Once one returns [`Handled::Yes`], the ones
    /// around it hear [`Drag::Taken`] instead. An observer that became
    /// disabled or hidden skips the move.
    fn deliver_drag(&mut self, position: Point, observers: &[WidgetId]) {
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        let selects = self.dragged_selection().is_some();
        let mut may_claim = drag.claim_pending
            && !selects
            && self.past_drag_slop(drag.began_at, position)
            && !self.pressed.is_some_and(|id| {
                self.nodes
                    .get(id)
                    .and_then(|node| node.handlers.watchers.as_ref())
                    .is_some_and(|watchers| watchers.keep_pointer_drag)
            })
            && self.dnd.as_ref().is_none_or(|drag| drag.payload.is_none())
            && !self.button_holders.iter().any(|holder| {
                holder.button == PointerButton::Primary
                    && Some(holder.pointer.id) == self.touch.presser()
            });
        let began_at = drag.began_at;
        let finger = selects
            || self.touch.pressing()
                && observers
                    .iter()
                    .any(|&id| super::touch::drags_after_long_press(&self.nodes[id].handlers));
        let mut taken = false;
        for &id in observers {
            set_finger_drag(finger.then(|| self.finger_drag(id, position, began_at)));
            let step = if taken {
                Drag::Taken
            } else if self.nodes[id].handlers.drag_delta {
                Drag::Moved(self.step_between(id, began_at, position))
            } else {
                Drag::Moved(self.local_position(id, position))
            };
            if self.run_drag(id, step) == Handled::Yes {
                taken = true;
            }
            if may_claim
                && !taken
                && self
                    .pressed
                    .is_none_or(|pressed| self.is_within(pressed, id))
            {
                if self.selects_by_touch(id) {
                    self.claim_press(id, position);
                    continue;
                }
                if !self.run_drag_claim(id) {
                    continue;
                }
                let pending_origin = if self.pressed != Some(id) {
                    let origin = self.pending_press_hover.take();
                    self.cancel_capture(position);
                    self.early_release = EarlyRelease::Claimed;
                    origin
                } else {
                    None
                };
                if let Some(drag) = &mut self.drag {
                    drag.claim_pending = false;
                    drag.pin_hover = true;
                    if pending_origin.is_some() {
                        self.pending_press_hover = pending_origin;
                    }
                }
                may_claim = false;
            }
        }
        set_finger_drag(None);
    }

    /// Returns the area a drag-over falls back to, as it is now, so a drag
    /// past a scroll view's edge reaches the row at that edge while the view
    /// scrolls: the visible area of the nearest scrolling ancestor of the
    /// node the press began over whose content reaches past it on an axis
    /// the pointer left it by. A view that has no room that way, such as a
    /// strip that scrolls only sideways when the pointer left it downward,
    /// gives way to one around it, until one holds the pointer, where the
    /// nearest scrolling ancestor's area is used, as it is when none
    /// qualifies. Without one, it
    /// is the visible area of that node, and once that node is gone, the area
    /// it had when the press began.
    fn drag_fallback_area(&self, drag: &DragState) -> Rect {
        let pointer = self.pointer;
        let mut nearest = None;
        let mut next = drag.origin;
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            if node.resolved.layout.overflow == crate::style::Overflow::Scroll {
                let area = self.shown_rect(id, self.children_clip(id).unwrap_or(node.clip));
                let end = self.scroll_end_offset(id).unwrap_or_default();
                let beyond_x = pointer.x < area.x0 || pointer.x > area.x1;
                let beyond_y = pointer.y < area.y0 || pointer.y > area.y1;
                // Once a view holds the pointer, the nearest view clamps it,
                // so a drag beside a list inside a page stays with the list.
                if !beyond_x && !beyond_y {
                    return nearest.unwrap_or(area);
                }
                if (beyond_x && end.x != 0.0) || (beyond_y && end.y > 0.0) {
                    return area;
                }
                nearest.get_or_insert(area);
            }
            next = self.pointer_parent(id);
        }
        if let Some(area) = nearest {
            return area;
        }
        drag.origin
            .and_then(|id| self.window_clip(id))
            .unwrap_or(drag.origin_clip)
    }

    /// Runs `on_drag_over` of the deepest node under the pointer that sets it,
    /// while a primary press is held.
    ///
    /// When nothing under the pointer listens, as when the pointer left the
    /// scroll view the drag began in, the pointer is moved into the visible
    /// area the press began over, so the drag reaches the content at that
    /// area's edge. This runs on every move of the press, and again when
    /// content moves under a still pointer inside the window; one that left
    /// the window hears nothing until it returns. The node a delivery moves the
    /// drag off, and one the pointer leaves for none that listens, hears
    /// its `on_drag_leave` first.
    pub(super) fn deliver_drag_over(&mut self) {
        if let Some((scope, selection)) = self.dragged_selection() {
            self.extend_selection(scope, &*selection);
            return;
        }
        let Some(area) = self.drag.as_ref().map(|drag| self.drag_fallback_area(drag)) else {
            return;
        };
        let pointer = self.pointer;
        let real = self.drag_over_target(pointer);
        let found = real.map(|id| (id, pointer)).or_else(|| {
            let clamped = clamp_into(pointer, area);
            (clamped != pointer)
                .then(|| self.drag_over_target(clamped).map(|id| (id, clamped)))
                .flatten()
        });
        let Some((id, position)) = found else {
            self.drag_left();
            return;
        };
        let local = self.content_position(id, position);
        match self.track_drag_over(id, local, real.is_some()) {
            DragDelivery::Repeated => return,
            DragDelivery::Fresh(leave) => {
                if let Some(prev) = leave {
                    self.notify_drag_leave(prev);
                }
            }
        }
        self.run_drag_over(id, local);
    }

    /// Returns the selection that the pressing finger extends.
    fn dragged_selection(&self) -> Option<(WidgetId, Rc<dyn TouchSelection>)> {
        let drag = self.drag.as_ref().filter(|_| self.touch.pressing())?;
        drag.observers.iter().find_map(|&id| {
            let selection = super::touch::touch_selection(&self.nodes.get(id)?.handlers)?;
            (selection.touch() == TextTouch::Drags).then(|| (id, Rc::clone(selection)))
        })
    }

    /// Lets the content that moved under a pointer that rests inside the window
    /// hear the drag again. A finger only moves a selection so.
    pub(super) fn redeliver_drag_over(&mut self) {
        if self.pointer_inside() {
            self.deliver_drag_over();
            self.redeliver_dnd();
        } else if let Some((scope, selection)) = self.dragged_selection() {
            self.extend_selection(scope, &*selection);
        }
    }

    /// Runs `on_drag_over` of the text in `scope` that lies the nearest to
    /// where `selection` puts the end that the finger drags.
    fn extend_selection(&mut self, scope: WidgetId, selection: &dyn TouchSelection) {
        let Some(began_at) = self.drag.as_ref().map(|drag| drag.began_at) else {
            return;
        };
        let finger = self.pointer;
        let went = Point {
            x: finger.x - began_at.x,
            y: finger.y - began_at.y,
        };
        let held = selection.held().and_then(|(id, line)| {
            let line = line.translated(self.content_origin(id)?);
            Some((id, self.window_rect(id, line)))
        });
        let (target, stays) = selection.aim(finger, went, held.map(|(_, line)| line));
        let mut nearest = None;
        for &child in self.nodes.get(scope).map_or(&[][..], |node| &node.children) {
            self.nearest_drag_origin(child, target, ACROSS, &mut nearest);
        }
        if let Some((held, _)) = held.filter(|_| stays)
            && nearest.is_some_and(|(_, _, distance)| distance > 0.0)
            && let Some(rect) = self.drag_origin_rect(held)
        {
            nearest = Some((held, clamp_into(target, rect), 0.0));
        }
        if let Some((id, point, _)) = nearest {
            self.run_drag_over(id, self.content_position(id, point));
        }
    }

    fn content_origin(&self, id: WidgetId) -> Option<Point> {
        Some(self.nodes.get(id)?.content.origin())
    }

    pub(super) fn run_drag_over(&mut self, id: WidgetId, local: Point) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_drag_over) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.drag_over.as_mut())
                .and_then(|drag_over| drag_over.over.as_mut())
            {
                on_drag_over(local);
            }
        });
    }

    /// Records that a drag-over reached `id` at `local`, and returns what the
    /// delivery runs: nothing when it repeats the last one, or the over with
    /// the node whose `on_drag_leave` it displaces, which is the one the drag
    /// moved off, or the last one when the pointer is over no node that
    /// listens. A fallback delivery that repeats a real one still runs, so
    /// the pointer leaving every listener is heard even when the fallback
    /// lands where the pointer was.
    fn track_drag_over(&mut self, id: WidgetId, local: Point, real: bool) -> DragDelivery {
        let Some(drag) = self.drag.as_mut() else {
            return DragDelivery::Fresh(None);
        };
        if real {
            drag.left_listeners = false;
        }
        if drag.last_over == Some((id, local)) && (real || !drag.last_real) {
            drag.last_real = real;
            return DragDelivery::Repeated;
        }
        let displaced = match drag.last_over {
            Some((prev, _)) if prev != id => Some(prev),
            _ => None,
        };
        let leave = if !real && !drag.left_listeners {
            drag.left_listeners = true;
            displaced.or(drag.last_over.map(|(prev, _)| prev))
        } else {
            displaced
        };
        drag.last_over = Some((id, local));
        drag.last_real = real;
        DragDelivery::Fresh(leave)
    }

    /// Runs the `on_drag_leave` of the node the drag-over last reached,
    /// whether the pointer left every node that listens or the drag ended,
    /// and forgets the delivery so a return to the same place delivers
    /// again.
    fn drag_left(&mut self) {
        let leave = if let Some(drag) = self.drag.as_mut() {
            drag.left_listeners = true;
            drag.last_over.take().map(|(prev, _)| prev)
        } else {
            return;
        };
        if let Some(prev) = leave {
            self.notify_drag_leave(prev);
        }
    }

    /// Runs `on_drag_leave` of the node `id` inside its owner.
    fn notify_drag_leave(&mut self, id: WidgetId) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_drag_leave) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.drag_over.as_mut())
                .and_then(|drag_over| drag_over.leave.as_mut())
            {
                on_drag_leave();
            }
        });
    }

    /// Returns the deepest enabled node under `position` that sets a
    /// drag-over handler.
    fn drag_over_target(&self, position: Point) -> Option<WidgetId> {
        let mut next = self.hit_any(position, false);
        while let Some(id) = next {
            let node = self.nodes.get(id)?;
            let listens = node
                .handlers
                .drag_over
                .as_ref()
                .is_some_and(|handlers| handlers.over.is_some() || handlers.leave.is_some());
            if listens && !node.interaction.has(Interaction::DISABLED) {
                return Some(id);
            }
            next = self.pointer_parent(id);
        }
        None
    }

    /// Moves the in-app drag of a held press to `position`.
    ///
    /// A drag that has not left its source yet leaves it once the pointer
    /// has moved [`DRAG_SLOP`] past the press, which builds the payload and
    /// shows the preview. One that has re-resolves the target under the
    /// pointer and moves the preview with the pointer. This runs on every
    /// move of the press, and, once the drag has left its source, again
    /// when content moves under a still pointer.
    fn update_dnd(&mut self, position: Point) {
        let Some(mut drag) = self.dnd.take() else {
            return;
        };
        let payload = match drag.payload.clone() {
            Some(payload) => payload,
            None => {
                if !self.past_drag_slop(drag.began_at, position) {
                    self.dnd = Some(drag);
                    return;
                }
                let source = drag.source;
                // A source that went disabled or vanished while the press
                // held it builds no payload, and its drag dies with the
                // threshold it never passed.
                if !self.can_receive_input(source) {
                    return;
                }
                let Some(payload) = self.build_payload(source) else {
                    return;
                };
                self.open_preview(source);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.dnd_began = true;
                }
                drag.payload = Some(payload.clone());
                payload
            }
        };
        let target = self.drop_target_at(position, &payload);
        if target != drag.target {
            if let Some(old) = drag.target {
                self.set_bit(old, Interaction::DROP, false);
            }
            if let Some(new) = target {
                self.set_bit(new, Interaction::DROP, true);
            }
            drag.target = target;
        }
        let (preview_at, open) = match self.preview_signals(drag.source) {
            Some((open, preview_at)) => (preview_at, open),
            None => {
                self.dnd = Some(drag);
                return;
            }
        };
        preview_at.set(self.local_position(drag.source, position));
        if !open.read(|open| *open) {
            open.set(true);
        }
        self.dnd = Some(drag);
    }

    /// Returns the deepest enabled node under `position` whose drop target
    /// accepts `payload`.
    pub(super) fn drop_target_at(
        &self,
        position: Point,
        payload: &Rc<dyn Any>,
    ) -> Option<WidgetId> {
        let mut next = self.hit_any(position, false);
        while let Some(id) = next {
            let node = self.nodes.get(id)?;
            let accepts = node
                .handlers
                .dnd
                .as_ref()
                .and_then(|dnd| dnd.accepts.as_ref());
            if let Some(accepts) = accepts
                && !node.interaction.has(Interaction::DISABLED)
                && !node.withdrawn()
                && node.owner.call(|| accepts(payload))
            {
                return Some(id);
            }
            next = self.pointer_parent(id);
        }
        None
    }

    /// Builds the payload of the drag source `source` inside its owner.
    ///
    /// A source whose node went away carries nothing, and its drag ends
    /// before it began.
    fn build_payload(&mut self, source: WidgetId) -> Option<Rc<dyn Any>> {
        let build = self
            .nodes
            .get(source)
            .and_then(|node| node.handlers.dnd.as_ref())
            .and_then(|dnd| dnd.source.as_ref())?;
        let owner = self.owner(source).cloned()?;
        owner.call(|| Some(build()))
    }

    /// Returns the preview signals of the drag source `source`.
    fn preview_signals(&self, source: WidgetId) -> Option<(RwSignal<bool>, RwSignal<Point>)> {
        let dnd = self
            .nodes
            .get(source)
            .and_then(|node| node.handlers.dnd.as_ref())?;
        Some((dnd.preview_open.clone()?, dnd.preview_at.clone()?))
    }

    /// Samples the surface of the drag of `source`, which the preview the
    /// source's element mounted draws when it has no preview of its own.
    fn open_preview(&mut self, source: WidgetId) {
        let Some(surface) = self
            .nodes
            .get(source)
            .and_then(|node| node.handlers.dnd.as_ref())
            .and_then(|dnd| dnd.preview_surface.clone())
        else {
            return;
        };
        let Some(node) = self.nodes.get(source) else {
            return;
        };
        surface.set(PreviewSurface {
            background: node
                .resolved
                .paint
                .background
                .unwrap_or(crate::theme::ColorValue::Token(
                    crate::theme::ColorToken::SURFACE,
                )),
            corners: node
                .resolved
                .paint
                .corner_radius
                .physical(node.resolved_direction),
            size: crate::geometry::Size {
                width: node.rect.width(),
                height: node.rect.height(),
            },
        });
    }

    /// Hides the preview of the drag of `source`.
    pub(super) fn close_preview(&mut self, source: WidgetId) {
        if let Some(dnd) = self
            .nodes
            .get(source)
            .and_then(|node| node.handlers.dnd.as_ref())
            && let Some(open) = dnd.preview_open.clone()
        {
            open.set(false);
        }
    }

    /// Ends an in-app drag that left its source, at the release over
    /// `position`.
    ///
    /// The deepest target under the pointer that accepts the payload hears
    /// the drop, and the source hears whether the payload was taken. The
    /// release ends the capture but runs no press: a drag is not a click.
    fn finish_dnd(&mut self, drag: ActiveDrag, payload: Rc<dyn Any>, position: Point) {
        if !self.viewport.is_some_and(|size| {
            position.x >= 0.0
                && position.y >= 0.0
                && position.x < size.width
                && position.y < size.height
        }) {
            self.pointer_presence = PointerPresence::Outside;
        }
        let inside = self.pointer_reported();
        let target = inside
            .then(|| self.drop_target_at(position, &payload))
            .flatten();
        let source_eligible = drag.target.is_none() || self.can_receive_input(drag.source);
        if let Some(old) = drag.target {
            self.set_bit(old, Interaction::DROP, false);
        }
        self.close_preview(drag.source);
        let dropped = match target.filter(|&id| self.can_receive_input(id)) {
            Some(id) => {
                let local = self.content_position(id, position);
                self.run_drop(id, payload, local);
                true
            }
            None if source_eligible && inside => {
                self.run_drag_miss(drag.source, position);
                false
            }
            None => false,
        };
        self.run_drag_end(drag.source, dropped);
        let pick = if self.pointer_inside() {
            self.hover_pick(position)
        } else {
            HoverPick::default()
        };
        self.cancel_capture(position);
        self.reconcile_hover_after_hold(pick);
    }

    /// Cancels the in-app drag in the air, if it left its source, and
    /// returns whether there was one to spend Escape on.
    ///
    /// A drag that has not left its source yet stays where it is: a press
    /// below the drag threshold is not a drag for Escape to end. One that
    /// left takes the press capture with it, so the release that still
    /// arrives runs no press: a cancelled drag is not a click.
    pub(crate) fn cancel_dnd(&mut self) -> bool {
        let Some(drag) = self.dnd.take() else {
            return false;
        };
        if drag.payload.is_none() {
            self.dnd = Some(drag);
            return false;
        }
        if let Some(old) = drag.target {
            self.set_bit(old, Interaction::DROP, false);
        }
        self.close_preview(drag.source);
        self.drag_left();
        self.run_drag_end(drag.source, false);
        self.end_drag(false);
        self.early_release = EarlyRelease::Cancelled;
        self.cancel_capture(self.pointer);
        let pick = if self.pointer_inside() {
            self.hover_pick(self.pointer)
        } else {
            HoverPick::default()
        };
        self.reconcile_hover_after_hold(pick);
        true
    }

    /// Runs the drop handler of the target `id` with `payload` inside its
    /// owner.
    pub(super) fn run_drop(&mut self, id: WidgetId, payload: Rc<dyn Any>, at: Point) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(drop) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.dnd.as_mut())
                .and_then(|dnd| dnd.drop.as_mut())
            {
                drop(payload, at);
            }
        });
    }

    pub(super) fn run_drag_miss(&mut self, id: WidgetId, position: Point) {
        if !self.can_receive_input(id) {
            return;
        }
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(miss) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.dnd.as_mut())
                .and_then(|dnd| dnd.drag_miss.as_mut())
            {
                miss(position);
            }
        });
    }

    /// Runs the drag-end handler of the source `id` inside its owner.
    pub(super) fn run_drag_end(&mut self, id: WidgetId, dropped: bool) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(drag_end) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.dnd.as_mut())
                .and_then(|dnd| dnd.drag_end.as_mut())
            {
                drag_end(dropped);
            }
        });
    }

    /// Runs the handler of the source `id` that hears what another app did.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn run_drag_action(&mut self, id: WidgetId, action: DragAction) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(handler) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.dnd.as_mut())
                .and_then(|dnd| dnd.drag_action.as_mut())
            {
                handler(action);
            }
        });
    }

    /// Re-resolves the target of an in-app drag under a still pointer, as
    /// [`Self::deliver_drag_over`] does for a drag-over.
    pub(super) fn redeliver_dnd(&mut self) {
        if self.dnd.as_ref().is_none_or(|drag| drag.payload.is_none()) {
            return;
        }
        self.update_dnd(self.pointer);
    }

    /// Whether any mounted element requested file hover reports.
    pub(crate) fn wants_file_hover(&self) -> bool {
        self.nodes.values().any(|node| {
            node.handlers
                .file
                .as_ref()
                .is_some_and(|file| file.hover.is_some())
        })
    }

    /// Routes a hover of `files` over the window at `position` to the drop
    /// zones under it.
    ///
    /// The zone that hears it is the deepest enabled node under `position`
    /// that sets `on_file_hover`, and it hears every report, so a list of
    /// files that grows reaches it. A hover moving from one zone to another
    /// tells the first `None` before it tells the second the files, and a
    /// hover that leaves every zone tells the zone it last hovered `None`.
    pub(crate) fn file_hover(&mut self, files: &[DroppedFile], position: Point) {
        self.clear_text_hover();
        match self.file_target(position, |h| {
            h.file.as_ref().is_some_and(|f| f.hover.is_some())
        }) {
            Some(id) => {
                if self.file_hover != Some(id) {
                    self.clear_file_hover();
                    self.file_hover = Some(id);
                }
                self.run_file_hover(id, Some(files));
            }
            None => self.clear_file_hover(),
        }
    }

    /// Routes a drop of `files` at `position` to the drop zone under it.
    ///
    /// The zone that receives it is the deepest enabled node under
    /// `position` that sets `on_file_drop`, so a zone inside a zone takes
    /// the drop and the one around it hears nothing. A drop always ends
    /// the current file hover, even when no zone receives the files.
    pub(crate) fn file_drop(&mut self, files: &[DroppedFile], position: Point) {
        let target = self.file_target(position, |h| {
            h.file.as_ref().is_some_and(|f| f.drop.is_some())
        });
        self.file_hover_cancel();
        let Some(id) = target else {
            return;
        };
        let local = self.local_position(id, position);
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_file_drop) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.file.as_mut())
                .and_then(|file| file.drop.as_mut())
            {
                on_file_drop(files, local);
            }
        });
    }

    /// Ends the hover of files or text, as when the drag that carries them left the
    /// window or the source cancelled it. The zone that heard the hover is told.
    pub(crate) fn file_hover_cancel(&mut self) {
        self.clear_file_hover();
        self.clear_text_hover();
    }

    /// Whether any mounted element hears of text that hovers.
    pub(crate) fn wants_text_hover(&self) -> bool {
        let mut files = self
            .nodes
            .values()
            .filter_map(|node| node.handlers.file.as_ref());
        files.any(|file| file.text_hover.is_some())
    }

    /// Whether any mounted element takes a text that is dropped.
    pub(crate) fn wants_text_drop(&self) -> bool {
        let mut files = self
            .nodes
            .values()
            .filter_map(|node| node.handlers.file.as_ref());
        files.any(|file| file.text_drop.is_some())
    }

    /// Routes a hover of text at `position` as [`Self::file_hover`] does with files.
    pub(crate) fn text_hover(&mut self, position: Point) {
        self.clear_file_hover();
        let target = self.file_target(position, |h| {
            h.file.as_ref().is_some_and(|f| f.text_hover.is_some())
        });
        if self.text_hover != target {
            self.clear_text_hover();
            self.text_hover = target;
        }
        if let Some(id) = target {
            self.run_text_hover(id, true);
        }
    }

    /// Routes a drop of `text` at `position` as [`Self::file_drop`] does with files.
    pub(crate) fn text_drop(&mut self, text: &DroppedText, position: Point) {
        let target = self.file_target(position, |h| {
            h.file.as_ref().is_some_and(|f| f.text_drop.is_some())
        });
        self.file_hover_cancel();
        let Some(id) = target else {
            return;
        };
        let local = self.local_position(id, position);
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            let node = self.nodes.get_mut(id);
            if let Some(file) = node.and_then(|node| node.handlers.file.as_mut())
                && let Some(on_text_drop) = file.text_drop.as_mut()
            {
                on_text_drop(text, local);
            }
        });
    }

    /// Tells the zone that hears a hover of text that it is over.
    fn clear_text_hover(&mut self) {
        if let Some(id) = self.text_hover.take() {
            self.run_text_hover(id, false);
        }
    }

    /// Runs `on_text_hover` of `id` inside the node's owner.
    fn run_text_hover(&mut self, id: WidgetId, is_over: bool) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            let node = self.nodes.get_mut(id);
            if let Some(file) = node.and_then(|node| node.handlers.file.as_mut())
                && let Some(on_text_hover) = file.text_hover.as_mut()
            {
                on_text_hover(is_over);
            }
        });
    }

    /// Tells the zone that hears a file hover with `None` and forgets it.
    fn clear_file_hover(&mut self) {
        let Some(id) = self.file_hover.take() else {
            return;
        };
        self.run_file_hover(id, None);
    }

    /// Runs `on_file_hover` of `id` inside the node's owner with `files`.
    fn run_file_hover(&mut self, id: WidgetId, files: Option<&[DroppedFile]>) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_file_hover) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.file.as_mut())
                .and_then(|file| file.hover.as_mut())
            {
                on_file_hover(files);
            }
        });
    }

    /// Returns the deepest enabled node under `position` that sets the
    /// handler `sets` names.
    fn file_target(&self, position: Point, sets: fn(&Handlers) -> bool) -> Option<WidgetId> {
        let mut next = self.hit_any(position, false);
        while let Some(id) = next {
            let node = self.nodes.get(id)?;
            if sets(&node.handlers) && !node.interaction.has(Interaction::DISABLED) {
                return Some(id);
            }
            next = self.pointer_parent(id);
        }
        None
    }

    /// Runs `on_drag` of `id` inside the node's owner and returns what it
    /// answered, or [`Handled::No`] when the node is gone.
    fn run_drag(&mut self, id: WidgetId, step: Drag) -> Handled {
        let Some(owner) = self.owner(id).cloned() else {
            return Handled::No;
        };
        let mut handled = Handled::No;
        owner.call(|| {
            if let Some(on_drag) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_drag.as_mut())
            {
                handled = on_drag(step);
            }
        });
        handled
    }

    fn observes_drag_claim(&self, id: WidgetId) -> bool {
        self.nodes.get(id).is_some_and(|node| {
            node.handlers
                .watchers
                .as_ref()
                .is_some_and(|w| w.drag_claim.is_some())
        })
    }

    fn run_drag_claim(&mut self, id: WidgetId) -> bool {
        let Some(owner) = self.owner(id).cloned() else {
            return false;
        };
        self.nodes
            .get_mut(id)
            .and_then(|node| node.handlers.watchers.as_mut())
            .and_then(|w| w.drag_claim.as_mut())
            .is_some_and(|handler| owner.call(|| handler() == Handled::Yes))
    }

    fn deliver_drag_origin(&mut self, origin: Option<WidgetId>, scope: WidgetId, position: Point) {
        let mut next = origin;
        let mut found = None;
        while let Some(id) = next.filter(|&id| id != scope) {
            if self
                .drag_origin_rect(id)
                .is_some_and(|rect| rect.contains(position))
            {
                found = Some((id, position));
                break;
            }
            next = self.pointer_parent(id);
        }
        let found = found.or_else(|| {
            let mut nearest = None;
            for &child in &self.nodes.get(scope)?.children {
                self.nearest_drag_origin(child, position, 1.0, &mut nearest);
            }
            nearest.map(|(id, point, _)| (id, point))
        });
        let Some((id, point)) = found else {
            return;
        };
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        let local = self.content_position(id, point);
        if let Some(handler) = self
            .nodes
            .get_mut(id)
            .and_then(|node| node.handlers.drag_over.as_mut())
            .and_then(|h| h.origin.as_mut())
        {
            owner.call(|| handler(local));
        }
    }

    fn drag_origin_rect(&self, id: WidgetId) -> Option<Rect> {
        let node = self.nodes.get(id)?;
        if !self.enabled_hit(id)
            || !node
                .handlers
                .drag_over
                .as_ref()
                .is_some_and(|h| h.origin.is_some())
        {
            return None;
        }
        let rect = self.shown_rect(id, node.rect);
        (!rect.is_empty()).then_some(rect)
    }

    /// Finds the text in `id` that lies the nearest to `position`. A distance
    /// to the side counts `across` times.
    fn nearest_drag_origin(
        &self,
        id: WidgetId,
        position: Point,
        across: f32,
        nearest: &mut Option<(WidgetId, Point, f32)>,
    ) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if node.withdrawn() || self.observes_drag_claim(id) {
            return;
        }
        for child in self.paint_order(node).rev() {
            self.nearest_drag_origin(child, position, across, nearest);
        }
        if let Some(rect) = self.drag_origin_rect(id) {
            let point = clamp_into(position, rect);
            let dx = (rect.x0 - position.x).max(position.x - rect.x1).max(0.0);
            let dy = (rect.y0 - position.y).max(position.y - rect.y1).max(0.0);
            let distance = dx * dx * across * across + dy * dy;
            if nearest.is_none_or(|(_, _, best)| distance < best) {
                *nearest = Some((id, point, distance));
            }
        }
    }

    /// Takes the held press from the node that has it, unless that is `id`,
    /// because the finger drags from here on.
    pub(super) fn claim_press(&mut self, id: WidgetId, position: Point) {
        if self.pressed.is_some_and(|pressed| pressed != id) {
            self.cancel_capture(position);
            self.early_release = EarlyRelease::Claimed;
        }
    }

    fn cancel_capture(&mut self, position: Point) {
        self.pending_press_hover = None;
        let Some(id) = self.pressed.take() else {
            return;
        };
        self.set_bit(id, Interaction::PRESSED, false);
        self.notify_pointer_cancel(id, position);
    }

    /// A withdrawn control may still hold a drag that only its release
    /// handler can end. An explicit cancellation handler replaces that fallback.
    pub(super) fn notify_pointer_cancel(&mut self, id: WidgetId, position: Point) {
        if !self.run_pointer_cancel(id) {
            self.run_pointer_up(id, position);
        }
    }

    /// Runs `on_pointer_cancel` of the node and returns whether it has one.
    fn run_pointer_cancel(&mut self, id: WidgetId) -> bool {
        let Some(owner) = self.owner(id).cloned() else {
            return true;
        };
        let handler = self
            .nodes
            .get_mut(id)
            .and_then(|node| node.handlers.watchers.as_mut())
            .and_then(|w| w.pointer_cancel.as_mut());
        let heard = handler.is_some();
        if let Some(handler) = handler {
            owner.call(handler);
        }
        heard
    }

    /// A saved target must still be present. Only its own disabled state
    /// matters, since an enabled child can respond under a disabled parent.
    pub(super) fn can_receive_input(&self, id: WidgetId) -> bool {
        self.is_present(id) && !self.nodes[id].interaction.has(Interaction::DISABLED)
    }

    /// Checks the node itself on a path already visited by hit testing.
    pub(super) fn enabled_hit(&self, id: WidgetId) -> bool {
        self.nodes
            .get(id)
            .is_some_and(|node| !node.interaction.has(Interaction::DISABLED) && !node.withdrawn())
    }

    /// Builds the button event a node hears for `button` of `pointer` at
    /// `position`.
    fn button_event(
        &self,
        id: WidgetId,
        pointer: Pointer,
        button: PointerButton,
        position: Point,
    ) -> ButtonEvent {
        ButtonEvent {
            button,
            position: self.local_position(id, position),
            modifiers: self.modifiers,
            pointer,
        }
    }

    /// Offers a press of `button` of `pointer` at `position` to the button
    /// handlers of `target`'s chain, deepest first, and returns whether one
    /// took it. The node that took it holds the button until its release, in place of
    /// any node that held it before, and the node it replaced hears the
    /// release at once, because the release of its own press never arrives.
    fn run_button_down(
        &mut self,
        target: Option<WidgetId>,
        pointer: Pointer,
        button: PointerButton,
        position: Point,
    ) -> bool {
        self.run_button_up(pointer, button, position);
        for id in self.chain(target) {
            if !self.enabled_hit(id) {
                continue;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let event = self.button_event(id, pointer, button, position);
            let mut handled = Handled::No;
            owner.call(|| {
                if let Some(on_button_down) = self
                    .nodes
                    .get_mut(id)
                    .and_then(|node| node.handlers.on_button_down.as_mut())
                {
                    handled = on_button_down(event);
                }
            });
            if handled == Handled::Yes {
                self.button_holders.push(ButtonHolder {
                    pointer,
                    button,
                    node: id,
                });
                return true;
            }
        }
        false
    }

    /// Runs `on_button_move` of every node that holds a button of `pointer`,
    /// which is at `position`.
    pub(super) fn run_button_moves(&mut self, pointer: Pointer, position: Point) {
        for at in 0..self.button_holders.len() {
            let Some(&holder) = self.button_holders.get(at) else {
                return;
            };
            let (button, id) = (holder.button, holder.node);
            if holder.pointer.id != pointer.id || !self.can_receive_input(id) {
                continue;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let event = self.button_event(id, pointer, button, position);
            owner.call(|| {
                if let Some(on_button_move) = self
                    .nodes
                    .get_mut(id)
                    .and_then(|node| node.handlers.on_button_move.as_mut())
                {
                    on_button_move(event);
                }
            });
        }
    }

    /// Ends the hold on `button` of `pointer`: the node that took its press
    /// hears the release at `position`.
    pub(super) fn run_button_up(
        &mut self,
        pointer: Pointer,
        button: PointerButton,
        position: Point,
    ) {
        let Some(at) = self
            .button_holders
            .iter()
            .position(|holder| holder.pointer.id == pointer.id && holder.button == button)
        else {
            return;
        };
        // A holder that became disabled or hidden while the button was held
        // still hears its release, so it lets go of what it holds.
        let id = self.button_holders.remove(at).node;
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        let event = self.button_event(id, pointer, button, position);
        owner.call(|| {
            if let Some(on_button_up) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_button_up.as_mut())
            {
                on_button_up(event);
            }
        });
    }

    /// Runs the context menu handler of the nearest node in `start`'s chain
    /// that has one, with `position` relative to that node, and returns
    /// whether a node heard it.
    pub(super) fn run_context_menu(&mut self, start: Option<WidgetId>, position: Point) -> bool {
        let Some(id) = self.chain(start).into_iter().find(|&id| {
            self.enabled_hit(id)
                && self
                    .nodes
                    .get(id)
                    .is_some_and(|node| node.handlers.on_context_menu.is_some())
        }) else {
            return false;
        };
        let Some(owner) = self.owner(id).cloned() else {
            return false;
        };
        let local = self.local_position(id, position);
        owner.call(|| {
            if let Some(on_context_menu) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_context_menu.as_mut())
            {
                on_context_menu(local);
            }
        });
        true
    }

    /// Returns whether the pressing finger leaves the press and the drag of the
    /// node alone, because they are how a mouse selects there.
    fn selects_by_touch(&self, id: WidgetId) -> bool {
        self.touch.pressing()
            && self
                .nodes
                .get(id)
                .is_some_and(|node| super::touch::touch_selection(&node.handlers).is_some())
    }

    fn run_pointer_down(&mut self, id: WidgetId, position: Point) {
        let Some(owner) = self
            .owner(id)
            .filter(|_| !self.selects_by_touch(id))
            .cloned()
        else {
            return;
        };
        let local = self.local_position(id, position);
        owner.call(|| {
            if let Some(on_pointer_down) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_pointer_down.as_mut())
            {
                on_pointer_down(local);
            }
        });
    }

    /// Runs `on_pointer_move` of the eligible receiver inside its owner.
    fn run_pointer_move(&mut self, id: WidgetId, position: Point) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        let local = self.local_position(id, position);
        owner.call(|| {
            if let Some(on_pointer_move) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_pointer_move.as_mut())
            {
                on_pointer_move(local);
            }
        });
    }

    /// Delivers a release or the fallback cleanup for a cancelled press.
    fn run_pointer_up(&mut self, id: WidgetId, position: Point) {
        if self
            .nodes
            .get(id)
            .is_none_or(|node| node.interaction.has(Interaction::DISABLED))
        {
            return;
        }
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        let local = self.local_position(id, position);
        owner.call(|| {
            if let Some(on_pointer_up) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_pointer_up.as_mut())
            {
                on_pointer_up(local);
            }
        });
    }

    /// Runs `on_press_outside` of every node that is not in the target's
    /// chain, in paint order.
    ///
    /// A press with no target is outside every node, so a press on the empty
    /// window closes every popup that asks.
    fn run_press_outside(&mut self, target: Option<WidgetId>) {
        let chain = self.lineage(target);
        let mut outside = Vec::new();
        self.collect_press_outside(self.root, &mut outside);
        let overlays: Vec<WidgetId> = self
            .overlays
            .iter()
            .filter(|overlay| self.overlay_shown(overlay))
            .map(|overlay| overlay.root)
            .collect();
        for root in overlays {
            self.collect_press_outside(Some(root), &mut outside);
        }
        for id in outside {
            if chain.contains(&id) {
                continue;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            owner.call(|| {
                if let Some(on_press_outside) = self
                    .nodes
                    .get_mut(id)
                    .and_then(|node| node.handlers.on_press_outside.as_mut())
                {
                    on_press_outside();
                }
            });
        }
    }

    /// Appends every node of the subtree that asks for presses outside it, in
    /// paint order.
    ///
    /// A hidden node and its subtree are skipped, and a disabled node is
    /// skipped while its children are still visited, because the handlers of
    /// a hidden or disabled node never run.
    fn collect_press_outside(&self, id: Option<WidgetId>, outside: &mut Vec<WidgetId>) {
        let Some(id) = id else {
            return;
        };
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if node.withdrawn() {
            return;
        }
        if node.handlers.on_press_outside.is_some() && !node.interaction.has(Interaction::DISABLED)
        {
            outside.push(id);
        }
        for &child in &node.children {
            self.collect_press_outside(Some(child), outside);
        }
    }
}

/// Returns whether `point` lies inside `rect` with its corners rounded by
/// `radii`, each clamped to half the rectangle's shorter side as renderers
/// clamp them.
pub(super) fn inside_rounded(rect: Rect, radii: Corners, point: Point) -> bool {
    if !rect.contains(point) {
        return false;
    }
    let limit = rect.width().min(rect.height()) / 2.0;
    let fit = |radius: f32| radius.max(0.0).min(limit);
    let (left, right) = (point.x - rect.x0, rect.x1 - point.x);
    let (top, bottom) = (point.y - rect.y0, rect.y1 - point.y);
    [
        (fit(radii.top_left), left, top),
        (fit(radii.top_right), right, top),
        (fit(radii.bottom_right), right, bottom),
        (fit(radii.bottom_left), left, bottom),
    ]
    .into_iter()
    .all(|(radius, across, down)| {
        across >= radius || down >= radius || (radius - across).hypot(radius - down) <= radius
    })
}

#[cfg(test)]
#[path = "interaction_tests.rs"]
mod tests;
