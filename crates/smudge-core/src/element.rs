//! Elements: the builder that describes one node, and the bindings that keep
//! its properties current.
//!
//! An element holds a widget, a style, the bindings that update parts of that
//! style, and its children. Building one touches no tree: mounting creates the
//! nodes and installs one render effect per binding inside the node's owner.
//!
//! A binding never writes to the tree itself. Its effect reads the value and
//! pushes an update onto the shared update queue, and the frame applies the
//! queued updates before it lays anything out. That is what keeps every write
//! to the tree in one place and in one order.
//!
//! Every builder takes either a plain value or a closure. A plain value is
//! written when the element is built and costs nothing afterwards. A closure
//! becomes a binding: it is read when the node mounts and again whenever a
//! signal it reads changes, and it updates that one property without rebuilding
//! the element or its children.
//!
//! ```
//! use smudge_core::geometry::Color;
//! use smudge_core::reactive::{self, prelude::*};
//! use smudge_core::style::px;
//! use smudge_core::widget::panel;
//!
//! let (on, _set_on) = reactive::signal_local(false);
//! let card = panel()
//!     .width(px(120.0))
//!     .height(px(40.0))
//!     .corner_radius(6.0)
//!     .background(move || {
//!         if on.get() {
//!             Color::rgb(220, 60, 60).into()
//!         } else {
//!             Color::rgb(60, 60, 220).into()
//!         }
//!     })
//!     .child(panel().width(px(20.0)).height(px(20.0)).background(Color::WHITE));
//! ```

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::rc::{Rc, Weak};

use crate::animation::Spring;
use crate::brush::BoxGradient;
use crate::drag::{DragAction, DragActions, DragPayload};
use crate::dropped_file::DroppedFile;
use crate::dropped_text::DroppedText;
use crate::filter::Filter;
use crate::geometry::{Color, Corners, Point, Rect, Size};
use crate::input::{ButtonEvent, ClipboardAction, GestureEvent, Handled, KeyEvent};
use crate::paint::PaintOp;
use crate::path::{LineCap, LineJoin};
use crate::reactive::{
    Owner, RenderEffect, RwSignal,
    prelude::{Get, Set},
    runtime,
};
use crate::semantics::{
    ANNOUNCEMENT_CAP, Announcer, Checked, PendingAnnouncement, Role, SortDirection, ValueRange,
};
use crate::style::{
    Align, Direction, Display, EdgeValues, Edges, FontFamilies, FontFamily, GradientSlot, Justify,
    LayoutProps, Length, Overflow, PaintProps, Position, PropSet, Shadow, Style, StyleField,
    TextAlign, Track, WritingDirection,
};
use crate::theme::{
    ColorToken, ColorValue, CornerRadii, CornerValues, LengthValue, RadiusToken, RadiusValue,
    SpaceToken, Spacing,
};
use crate::transform::Transform;
pub use crate::tree::container::ContainerAxis;
use crate::tree::interaction::{Handlers, PanHandlers};
use crate::tree::overlay::Opening;
pub use crate::tree::overlay::{Layer, Placement};
use crate::tree::{Dirty, WidgetId, WidgetTree};
use crate::variants::{PatchBuilder, StylePatch, Variants};
use crate::widget::{PaintCx, Widget};
use crate::widget_text::WidgetText;

mod boundary;
mod focus_target;
mod keep_alive;

#[cfg(panic = "unwind")]
pub(crate) use boundary::report;
pub use boundary::{PanicInfo, Reset, catch_error};
pub use focus_target::{FocusTarget, clear_focus};

pub use keep_alive::KeepAlive;
pub(crate) use keep_alive::{KeptContent, KeptPlacement};

/// The order of a navigation gesture, captured by its initiating handler.
///
/// Use the same order when delivering a delayed selection rectangle to
/// [`Element::reveal_ordered`] in the same app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GestureOrder(pub(crate) u64);

impl GestureOrder {
    #[inline(never)]
    pub(crate) fn now() -> Self {
        Self(crate::reactive::runtime::next_gesture())
    }

    /// Records a selection gesture in the current app. It supersedes older
    /// measured reveals and ordered carets even when the selection has no
    /// caret to scroll to.
    /// The returned order follows its caret through mounting and paint retries.
    /// Outside an app owner only the order is recorded.
    ///
    /// # Panics
    ///
    /// Panics if the thread exhausts its 64-bit activation counter.
    ///
    /// ```
    /// use smudge_core::element::GestureOrder;
    /// use smudge_core::widget::panel;
    ///
    /// let selection = panel().on_press(|| { GestureOrder::selection_changed(); });
    /// ```
    pub fn selection_changed() -> Self {
        let order = Self::now();
        if let Some((owner, queue)) =
            crate::reactive::runtime::app_service(|root| &root.update_queue)
        {
            let scope = Rc::clone(&owner.scope);
            drop(owner);
            UpdateQueue(queue).push(Box::new(move |tree| {
                tree.reserve_reveal_order(order);
            }));
            focus_target::wake(&scope);
        }
        order
    }

    /// Brings an offscreen caret into the mounted tree after layout and pending
    /// navigation settle. Runs only while this selection is current in the
    /// initiating app and its containing view is live. Return true when the
    /// view accepts the mount. Its eventual caret uses this same order. Keep
    /// the returned cancellation flag until the caret mounts. Dropping its
    /// last caller-held copy before preparation skips the callback. Dropping
    /// it after acceptance ends the wait for delivery. Discard the pending
    /// caret if the flag is set. A discarded preparation sets the flag even
    /// when its callback never ran.
    ///
    /// # Panics
    ///
    /// A panic from the callback propagates from the frame that runs it.
    pub fn prepare_caret(
        self,
        view: &FocusTarget,
        prepare: impl Fn() -> bool + 'static,
    ) -> Rc<Cell<bool>> {
        let retired = Rc::new(Cell::new(false));
        let flag = PreparationFlag {
            retired: Rc::downgrade(&retired),
            caret: true,
        };
        flag.queue(self, Some(view), Box::new(crate::hot::wrap(prepare)));
        retired
    }
}

/// The activation order of a measured reveal on the UI thread.
///
/// Capture this in the initiating handler when a reactive binding or a
/// later mount will deliver the request. Each app compares only its own
/// navigation. See [`Element::reveal_measured`] for an example.
/// Clones refer to the same activation. Use an activation in a single app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealOrder {
    pub(crate) gesture: GestureOrder,
    pub(crate) retired: Rc<Cell<bool>>,
}

/// Follows one preparation from queueing through acceptance. Discarding a
/// caret preparation notifies its caller, even when its callback never ran.
/// Measured orders can also have independent claims on the same activation.
pub(crate) struct PreparationFlag {
    pub(crate) retired: Weak<Cell<bool>>,
    pub(crate) caret: bool,
}

impl PreparationFlag {
    pub(crate) fn new(order: &RevealOrder) -> Self {
        Self {
            retired: Rc::downgrade(&order.retired),
            caret: false,
        }
    }

    pub(crate) fn retire(&self) {
        if let Some(flag) = self.retired.upgrade() {
            flag.set(true);
        }
    }

    pub(crate) fn waiting(&self) -> bool {
        self.retired.upgrade().is_some_and(|flag| !flag.get())
    }

    fn queue(
        self,
        order: GestureOrder,
        view: Option<&FocusTarget>,
        prepare: Box<dyn FnOnce() -> bool>,
    ) {
        let Some((owner, queue)) = crate::reactive::runtime::app_service(|root| &root.update_queue)
        else {
            return;
        };
        let scope = Rc::clone(&owner.scope);
        let view = match view {
            Some(target) => {
                let Some((id, _)) = target.mounted().filter(|(_, app)| Rc::ptr_eq(app, &scope))
                else {
                    self.retire();
                    return;
                };
                Some(id)
            }
            None => None,
        };
        let weak = Rc::downgrade(&owner);
        drop(owner);
        UpdateQueue(queue).push(Box::new(move |tree| {
            tree.prepare_reveal(order, self, weak, view, prepare);
        }));
        focus_target::wake(&scope);
    }
}

impl Drop for PreparationFlag {
    fn drop(&mut self) {
        if self.caret {
            self.retire();
        }
    }
}

impl RevealOrder {
    /// Records a new activation. Call this in the binding when the binding
    /// itself initiates the request.
    ///
    /// # Panics
    ///
    /// Panics if the thread exhausts its 64-bit activation counter.
    pub fn now() -> Self {
        Self {
            gesture: GestureOrder::now(),
            retired: Rc::new(Cell::new(false)),
        }
    }

    /// Queues the step that brings a destination into the mounted tree.
    /// The app runs it in the initiating owner after pending navigation, layout
    /// and their handlers settle, if the request is still current and live.
    /// A callback runs at most once. On success, deliver the measured
    /// destination with this same order after it mounts. The queue keeps a copy
    /// of the order until the callback runs. The callback must check that the
    /// destination is still available and return false if it is gone. After
    /// acceptance, dropping the last destination-side copy ends the wait for delivery.
    /// Returning true accepts the jump and supersedes earlier activations,
    /// even if its destination is later withdrawn. Returning false retires
    /// this activation. The app settles any updates from the callback before
    /// considering an earlier live request.
    /// Pass a target attached to the containing view to require that mount
    /// to remain eligible, even while the destination itself is offscreen.
    /// With no target, only the initiating owner is required.
    /// Queuing the callback does not keep its owner alive. Outside a live
    /// app the callback is discarded.
    ///
    /// # Panics
    ///
    /// A panic from the callback propagates from the frame that runs it.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::element::{FocusTarget, RevealOrder};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let view = FocusTarget::default();
    /// let row = RwSignal::new(None);
    /// let document = panel().focus_target(&view).on_press(move || {
    ///     let row = row.clone();
    ///     RevealOrder::now().prepare(Some(&view), move || {
    ///         row.set(Some(3));
    ///         true
    ///     });
    /// });
    /// ```
    pub fn prepare(&self, view: Option<&FocusTarget>, prepare: impl Fn() -> bool + 'static) {
        let retired = self.retired.clone();
        let prepare = crate::hot::wrap(prepare);
        PreparationFlag::new(self).queue(
            self.gesture,
            view,
            Box::new(move || {
                let _order = retired;
                prepare()
            }),
        );
    }
}

type BindingUpdate = Box<dyn FnOnce(&mut WidgetTree)>;

/// One change to the widget tree, applied by the frame's apply step.
pub(crate) enum Update {
    Binding(BindingUpdate, crate::reactive::runtime::Trigger),
    /// The update of a [late](Element::bind_late) binding, with the node and
    /// the property it writes. The flag tells whether an earlier
    /// [`UpdateQueue::apply`] left it here for the frame.
    Late(
        (WidgetId, Key),
        BindingUpdate,
        crate::reactive::runtime::Trigger,
        bool,
    ),
    Announcements(Box<StagedAnnouncements>),
}

impl Update {
    fn run(self, tree: &mut WidgetTree) {
        match self {
            Self::Binding(update, crate::reactive::runtime::Trigger::External) => update(tree),
            Self::Binding(update, trigger) => {
                crate::reactive::runtime::with_trigger(trigger, || {
                    tree.apply_hover_binding(trigger, update)
                });
            }
            Self::Late(_, update, trigger, _) => Self::Binding(update, trigger).run(tree),
            Self::Announcements(batch) => tree.announce(batch.widget, batch.messages),
        }
    }

    fn announcements(&mut self) -> Option<&mut StagedAnnouncements> {
        match self {
            Self::Binding(..) | Self::Late(..) => None,
            Self::Announcements(batch) => Some(batch),
        }
    }
}

type ChildStyle = Rc<dyn Fn(&Style, PatchBuilder) -> PatchBuilder>;

#[derive(Default)]
enum ChildStyling {
    #[default]
    None,
    One(ChildStyle),
    Many(Vec<ChildStyle>),
}

impl ChildStyling {
    fn push(&mut self, style: ChildStyle) {
        *self = match std::mem::take(self) {
            Self::None => Self::One(style),
            Self::One(previous) => Self::Many(vec![previous, style]),
            Self::Many(mut styles) => {
                styles.push(style);
                Self::Many(styles)
            }
        };
    }

    fn apply_to(&self, child: &mut AnyElement) {
        let styles = match self {
            Self::None => return,
            Self::One(style) => std::slice::from_ref(style),
            Self::Many(styles) => styles.as_slice(),
        };
        for style in styles {
            child.apply_child_style(style.as_ref());
        }
    }
}

type InstallStyleTags = fn(&mut WidgetTree, WidgetId, StyleTags) -> bool;
type StyleRegistration = Box<dyn FnOnce(&mut WidgetTree, WidgetId) -> bool>;

struct StyleTags {
    install: InstallStyleTags,
    name: Option<&'static str>,
    classes: Vec<&'static str>,
    dynamic: Vec<&'static str>,
    registrations: Vec<StyleRegistration>,
}

impl StyleTags {
    fn new() -> Box<Self> {
        Box::new(Self {
            install: Self::install,
            name: None,
            classes: Vec::new(),
            dynamic: Vec::new(),
            registrations: Vec::new(),
        })
    }

    fn install(tree: &mut WidgetTree, id: WidgetId, tags: Self) -> bool {
        tree.mount_style_tags(id, tags.name, tags.classes, tags.dynamic);
        let mut changed = false;
        for register in tags.registrations {
            changed |= register(tree, id);
        }
        changed
    }
}

/// The updates that are waiting to be applied.
///
/// Every binding shares one queue, so a frame applies the effects of all of
/// them in the order the effects were queued.
#[derive(Clone, Default)]
pub(crate) struct UpdateQueue(Rc<RefCell<VecDeque<Update>>>);

/// An update queue held without keeping its app alive.
pub(crate) type WeakUpdateQueue = Weak<RefCell<VecDeque<Update>>>;

pub(crate) struct StagedAnnouncements {
    widget: WidgetId,
    source: Rc<()>,
    messages: VecDeque<PendingAnnouncement>,
}

impl UpdateQueue {
    /// Returns a handle that reaches this queue while its app lives.
    pub(crate) fn downgrade(&self) -> WeakUpdateQueue {
        Rc::downgrade(&self.0)
    }

    /// Returns the queue behind an upgraded weak handle.
    pub(crate) fn from_shared(queue: Rc<RefCell<VecDeque<Update>>>) -> UpdateQueue {
        UpdateQueue(queue)
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.0.borrow().is_empty()
    }

    /// Returns the nodes whose late bindings wait for the next frame.
    pub(crate) fn late_nodes(&self) -> Vec<WidgetId> {
        let updates = self.0.borrow();
        let late = updates.iter().filter_map(|update| match update {
            Update::Late((id, _), ..) => Some(*id),
            _ => None,
        });
        late.collect()
    }

    /// Queues an update to run in the next apply step.
    pub(crate) fn push(&self, update: BindingUpdate) {
        let trigger = crate::reactive::runtime::current_trigger();
        self.0
            .borrow_mut()
            .push_back(Update::Binding(update, trigger));
    }

    fn push_late(&self, target: (WidgetId, Key), update: BindingUpdate) {
        let trigger = crate::reactive::runtime::current_trigger();
        self.0
            .borrow_mut()
            .push_back(Update::Late(target, update, trigger, false));
    }

    /// Queues work for a mounted host. A pending mount borrows the queue
    /// only while it runs, so dropping the queue releases its captures.
    fn push_mount(
        &self,
        host: WidgetId,
        mount: impl FnOnce(&mut WidgetTree, &UpdateQueue) + 'static,
    ) {
        let queue = self.downgrade();
        self.push(Box::new(move |tree| {
            if tree.contains(host)
                && let Some(queue) = queue.upgrade()
            {
                let mounted = runtime::attempt(|| mount(tree, &UpdateQueue(queue)));
                if let Err(payload) = mounted {
                    let owner = tree.owner(host).map(|owner| Rc::clone(owner.data()));
                    boundary::report(owner, payload);
                }
            }
        }));
    }

    /// Coalesces a source within the pending announcement-only suffix.
    /// An ordinary update is a barrier because it can change eligibility.
    fn stage_announcements(
        &self,
        widget: WidgetId,
        source: &Rc<()>,
        mut messages: VecDeque<PendingAnnouncement>,
    ) {
        let mut updates = self.0.borrow_mut();
        let mut suffix = updates.iter_mut().rev().map_while(Update::announcements);
        if let Some(batch) = suffix.find(|batch| Rc::ptr_eq(&batch.source, source)) {
            let excess = (batch.messages.len() + messages.len()).saturating_sub(ANNOUNCEMENT_CAP);
            drop(batch.messages.drain(..excess));
            batch.messages.append(&mut messages);
        } else {
            updates.push_back(Update::Announcements(Box::new(StagedAnnouncements {
                widget,
                source: source.clone(),
                messages,
            })));
        }
    }

    /// Applies every queued update to `tree`, in the order they were queued,
    /// and returns whether any ran.
    ///
    /// An update may queue another update, as mounting a child does when its
    /// bindings run. Those run after the updates that were already waiting, in
    /// the same call, so one call settles everything the queue holds.
    ///
    /// The updates of late bindings run when no other update waits, because
    /// they are worked out from what the others write. `ahead` of a frame, the
    /// last one of every late binding stays for that frame.
    pub(crate) fn apply(&self, tree: &mut WidgetTree, ahead: bool) -> bool {
        tree.set_applying_updates(true);
        let mut late: VecDeque<((WidgetId, Key), _, _)> = VecDeque::new();
        let mut applied = false;
        loop {
            let next = self.0.borrow_mut().pop_front();
            match next {
                Some(Update::Late(target, update, trigger, waits)) => {
                    if ahead {
                        if !waits {
                            tree.forget_wanted_size();
                        }
                        late.retain(|(other, ..)| *other != target);
                    }
                    late.push_back((target, update, trigger));
                }
                Some(update) => {
                    applied = true;
                    update.run(tree);
                }
                None if ahead => break,
                None => {
                    let Some((_, update, trigger)) = late.pop_front() else {
                        break;
                    };
                    applied = true;
                    Update::Binding(update, trigger).run(tree);
                }
            }
        }
        tree.set_applying_updates(false);
        self.0.borrow_mut().extend(
            late.into_iter()
                .filter(|((id, _), ..)| tree.contains(*id))
                .map(|(target, update, trigger)| Update::Late(target, update, trigger, true)),
        );
        applied
    }
}

/// A property that is either fixed or computed from signals.
///
/// [`Value::Static`] is written once, when the element is built. [`Value::Dynamic`]
/// becomes a binding: the closure is read when the node mounts and again
/// whenever a signal it reads changes.
///
/// A value converts into this type, so a builder method can take either one.
#[derive(Clone)]
pub enum Value<T> {
    /// A value that never changes.
    Static(T),
    /// A closure that reads the value from signals.
    ///
    /// A closure that arrives through [`From`] goes through the hot reload
    /// wrapper, so a patch replaces it. A closure the application erased
    /// itself, with `Value::Dynamic(Rc::new(...))`, does not: it keeps the
    /// code it was built with until a remount rebuilds it. Take the
    /// `From` path when a binding should be hot.
    Dynamic(Rc<dyn Fn() -> T>),
}

/// Implements the conversion from a plain value for every property type.
macro_rules! static_values {
    ($($property:ty),* $(,)?) => {
        $(
            impl From<$property> for Value<$property> {
                fn from(value: $property) -> Value<$property> {
                    Value::Static(value)
                }
            }
        )*
    };
}

static_values!(
    BoxGradient,
    ColorValue,
    FontFamily,
    RadiusValue,
    CornerRadii,
    CornerValues,
    LengthValue,
    Spacing,
    Length,
    Size,
    Edges<Length>,
    Edges<f32>,
    EdgeValues<f32>,
    EdgeValues<Length>,
    Checked,
    ValueRange,
    usize,
    u16,
    f32,
    bool,
    Direction,
    WritingDirection,
    Display,
    Align,
    Justify,
    Overflow,
    TextAlign,
    LineCap,
    LineJoin,
    Vec<Track>,
    Point,
    Placement,
    Transform,
    Filter,
    (f32, f32),
);

impl From<crate::window::Cursor> for Value<Option<crate::window::Cursor>> {
    fn from(cursor: crate::window::Cursor) -> Value<Option<crate::window::Cursor>> {
        Value::Static(Some(cursor))
    }
}

impl From<Option<crate::window::Cursor>> for Value<Option<crate::window::Cursor>> {
    fn from(cursor: Option<crate::window::Cursor>) -> Value<Option<crate::window::Cursor>> {
        Value::Static(cursor)
    }
}

impl From<crate::path::Dash> for Value<Option<crate::path::Dash>> {
    fn from(dash: crate::path::Dash) -> Value<Option<crate::path::Dash>> {
        Value::Static(Some(dash))
    }
}

impl From<Option<crate::path::Dash>> for Value<Option<crate::path::Dash>> {
    fn from(dash: Option<crate::path::Dash>) -> Value<Option<crate::path::Dash>> {
        Value::Static(dash)
    }
}

impl From<Option<u32>> for Value<Option<u32>> {
    fn from(value: Option<u32>) -> Value<Option<u32>> {
        Value::Static(value)
    }
}

impl From<f32> for Value<Option<f32>> {
    fn from(fraction: f32) -> Value<Option<f32>> {
        Value::Static(Some(fraction))
    }
}

impl From<Option<f32>> for Value<Option<f32>> {
    fn from(fraction: Option<f32>) -> Value<Option<f32>> {
        Value::Static(fraction)
    }
}

impl From<u32> for Value<u32> {
    fn from(value: u32) -> Value<u32> {
        Value::Static(value)
    }
}

impl From<String> for Value<String> {
    fn from(text: String) -> Value<String> {
        Value::Static(text)
    }
}

impl From<&str> for Value<String> {
    fn from(text: &str) -> Value<String> {
        Value::Static(text.to_owned())
    }
}

impl From<Color> for Value<ColorValue> {
    fn from(color: Color) -> Value<ColorValue> {
        Value::Static(color.into())
    }
}

impl From<ColorToken> for Value<ColorValue> {
    fn from(token: ColorToken) -> Value<ColorValue> {
        Value::Static(token.into())
    }
}

impl From<Length> for Value<LengthValue> {
    fn from(length: Length) -> Value<LengthValue> {
        Value::Static(length.into())
    }
}

impl From<SpaceToken> for Value<LengthValue> {
    fn from(token: SpaceToken) -> Value<LengthValue> {
        Value::Static(token.into())
    }
}

impl From<Size> for Value<Spacing> {
    fn from(size: Size) -> Value<Spacing> {
        Value::Static(size.into())
    }
}

impl From<f32> for Value<Spacing> {
    fn from(length: f32) -> Value<Spacing> {
        Value::Static(length.into())
    }
}

impl From<SpaceToken> for Value<Spacing> {
    fn from(token: SpaceToken) -> Value<Spacing> {
        Value::Static(token.into())
    }
}

impl From<Length> for Value<Spacing> {
    fn from(length: Length) -> Value<Spacing> {
        Value::Static(length.into())
    }
}

impl From<f32> for Value<Size> {
    /// Uses the same number of logical pixels on both axes.
    ///
    /// ```
    /// use smudge_core::element::Value;
    /// use smudge_core::geometry::Size;
    ///
    /// assert!(matches!(Value::<Size>::from(8.0), Value::Static(size)
    ///     if size == Size::new(8.0, 8.0)));
    /// ```
    fn from(length: f32) -> Value<Size> {
        Value::Static(Size::new(length, length))
    }
}

impl From<f32> for Value<RadiusValue> {
    fn from(radius: f32) -> Value<RadiusValue> {
        Value::Static(radius.into())
    }
}

impl From<bool> for Value<Checked> {
    fn from(checked: bool) -> Value<Checked> {
        Value::Static(checked.into())
    }
}

impl From<Corners> for Value<CornerRadii> {
    fn from(radius: Corners) -> Value<CornerRadii> {
        Value::Static(radius.into())
    }
}

impl From<RadiusToken> for Value<RadiusValue> {
    fn from(token: RadiusToken) -> Value<RadiusValue> {
        Value::Static(token.into())
    }
}

impl<T: 'static> From<Rc<[T]>> for Value<Rc<[T]>> {
    fn from(items: Rc<[T]>) -> Value<Rc<[T]>> {
        Value::Static(items)
    }
}

impl<F: Fn() -> T + 'static, T: 'static> From<F> for Value<T> {
    fn from(get: F) -> Value<T> {
        Value::Dynamic(Rc::new(crate::hot::wrap(get)))
    }
}

/// A fixed or reactive font size for [`Element::font_size`]. Pass a
/// number of logical pixels, a length, or a closure returning either.
pub struct FontSize(Value<Length>);

impl From<f32> for FontSize {
    fn from(size: f32) -> Self {
        Self(Value::Static(Length::px(size)))
    }
}

impl From<Length> for FontSize {
    fn from(size: Length) -> Self {
        Self(Value::Static(size))
    }
}

impl<F: Fn() -> T + 'static, T: Into<Length> + 'static> From<F> for FontSize {
    fn from(get: F) -> Self {
        Self(Value::from(move || get().into()))
    }
}

impl<T: Into<Length> + 'static> From<Value<T>> for FontSize {
    fn from(size: Value<T>) -> Self {
        Self(match size {
            Value::Static(size) => Value::Static(size.into()),
            Value::Dynamic(get) => Value::Dynamic(Rc::new(move || get().into())),
        })
    }
}

/// Installs a binding's effect inside a node's owner and returns its handle.
type Install = Box<dyn FnOnce(WidgetId, &UpdateQueue) -> RenderEffect>;

/// One property of one node that a render effect keeps up to date.
struct Binding {
    /// Creates the effect inside the node's owner and returns its handle.
    ///
    /// The effect runs once immediately and queues an update every time it
    /// runs.
    install: Install,
    /// The property the binding writes, when it writes one the element's
    /// builders can set again.
    key: Option<Key>,
}

/// What a binding writes, so a later write of the same thing can replace an
/// earlier binding of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// A property of the node's style or state.
    Style(Prop),
    /// A property of the node's widget, named by the marker type given to
    /// [`Element::bind`].
    Widget(TypeId),
}

/// A property an element's builders write, so a later write of the same
/// property can replace an earlier binding of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Prop {
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    Padding,
    Margin,
    Gap,
    Direction,
    WritingDirection,
    Display,
    Wrap,
    Grow,
    Shrink,
    Basis,
    AlignItems,
    AlignSelf,
    JustifyContent,
    GridColumns,
    GridRows,
    ColumnSpan,
    RowSpan,
    Inset,
    BorderWidth,
    Overflow,
    Hidden,
    Background,
    Shadows,
    InnerShadows,
    BorderColor,
    BorderDash,
    StrokeCap,
    StrokeJoin,
    StrokeWidth,
    TextColor,
    FontSize,
    FontFamily,
    FontWeight,
    Italic,
    LineHeight,
    LetterSpacing,
    TextAlign,
    Radius,
    Underline,
    Strikethrough,
    Opacity,
    Transform,
    TransformOrigin,
    Filter,
    BackdropFilter,
    ScrollOffset,
    Disabled,
    Invalid,
    Cursor,
    Pin,
    Reveal,
    MeasuredReveal,
}

impl Prop {
    fn field(self) -> Option<StyleField> {
        Some(match self {
            Self::Display => StyleField::Display,
            Self::Hidden => StyleField::Hidden,
            Self::Direction => StyleField::Direction,
            Self::Wrap => StyleField::Wrap,
            Self::Grow => StyleField::Grow,
            Self::Shrink => StyleField::Shrink,
            Self::Basis => StyleField::Basis,
            Self::Width => StyleField::Width,
            Self::Height => StyleField::Height,
            Self::MinWidth => StyleField::MinWidth,
            Self::MinHeight => StyleField::MinHeight,
            Self::MaxWidth => StyleField::MaxWidth,
            Self::MaxHeight => StyleField::MaxHeight,
            Self::Padding => StyleField::Padding,
            Self::Margin => StyleField::Margin,
            Self::Gap => StyleField::Gap,
            Self::AlignItems => StyleField::AlignItems,
            Self::AlignSelf => StyleField::AlignSelf,
            Self::JustifyContent => StyleField::JustifyContent,
            Self::Inset => StyleField::Inset,
            Self::BorderWidth => StyleField::BorderWidth,
            Self::Overflow => StyleField::Overflow,
            Self::GridColumns => StyleField::GridColumns,
            Self::GridRows => StyleField::GridRows,
            Self::ColumnSpan => StyleField::ColumnSpan,
            Self::RowSpan => StyleField::RowSpan,
            Self::Shadows | Self::InnerShadows => StyleField::Shadows,
            Self::Background => StyleField::Background,
            Self::BorderColor => StyleField::BorderColor,
            Self::BorderDash => StyleField::BorderDash,
            Self::StrokeCap => StyleField::StrokeCap,
            Self::StrokeJoin => StyleField::StrokeJoin,
            Self::StrokeWidth => StyleField::StrokeWidth,
            Self::TextColor => StyleField::TextColor,
            Self::FontSize => StyleField::FontSize,
            Self::FontFamily => StyleField::FontFamily,
            Self::FontWeight => StyleField::FontWeight,
            Self::Italic => StyleField::Italic,
            Self::LineHeight => StyleField::LineHeight,
            Self::LetterSpacing => StyleField::LetterSpacing,
            Self::TextAlign => StyleField::TextAlign,
            Self::Underline | Self::Strikethrough => StyleField::TextLines,
            Self::Opacity => StyleField::Opacity,
            Self::Transform => StyleField::Transform,
            Self::TransformOrigin => StyleField::TransformOrigin,
            Self::Filter => StyleField::Filter,
            Self::BackdropFilter => StyleField::BackdropFilter,
            Self::Radius => StyleField::CornerRadius,
            Self::WritingDirection
            | Self::ScrollOffset
            | Self::Disabled
            | Self::Invalid
            | Self::Cursor
            | Self::Pin
            | Self::Reveal
            | Self::MeasuredReveal => return None,
        })
    }
}

impl Binding {
    /// A binding that writes one layout property.
    fn layout<T: 'static>(
        prop: Prop,
        get: Rc<dyn Fn() -> T>,
        write: fn(&mut LayoutProps, T),
    ) -> Binding {
        Binding {
            key: Some(Key::Style(prop)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.apply_layout(id, move |layout| write(layout, value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes one paint property.
    fn paint<T: 'static>(
        prop: Prop,
        get: Rc<dyn Fn() -> T>,
        write: fn(&mut PaintProps, T),
    ) -> Binding {
        Binding {
            key: Some(Key::Style(prop)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.apply_paint(id, move |paint| write(paint, value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes one text property.
    fn text<T: 'static>(prop: Prop, get: Rc<dyn Fn() -> T>, write: fn(&mut Style, T)) -> Binding {
        Binding {
            key: Some(Key::Style(prop)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.apply_text(id, move |text| write(text, value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's disabled bit.
    fn disabled(get: Rc<dyn Fn() -> bool>) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::Disabled)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_disabled(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that requests the keyboard focus while `get` reads `true`.
    fn focus_when(get: Rc<dyn Fn() -> bool>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    if get() {
                        let order = GestureOrder::now();
                        queue.push(Box::new(move |tree| {
                            tree.request_ordered_focus(id, order);
                        }));
                    }
                })
            }),
        }
    }

    /// A binding that asks for the focus while `wanted` reads `true` and
    /// leaves the decision to `claim` once the frame's mounts are done.
    fn focus_on_request(wanted: Rc<dyn Fn() -> bool>, claim: Rc<dyn Fn() -> bool>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    if wanted() {
                        let (order, claim) = (GestureOrder::now(), Rc::clone(&claim));
                        queue.push(Box::new(move |tree| {
                            tree.pending_focus_requests.push((id, claim, order));
                        }));
                    }
                })
            }),
        }
    }

    /// A binding that writes whether the node holds a value the app rejects.
    fn invalid(get: Rc<dyn Fn() -> bool>) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::Invalid)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_invalid(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's accessible label.
    fn a11y_label(get: Rc<dyn Fn() -> String>, is_default: bool) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        if is_default {
                            tree.set_default_a11y_label(id, value);
                        } else {
                            tree.set_a11y_label(id, Some(value));
                        }
                    }));
                })
            }),
        }
    }

    /// A binding that hands what `announcer` announces to the tree.
    fn announcer(announcer: Announcer) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                let source = Rc::new(());
                RenderEffect::new_unwrapped(move || {
                    let messages = announcer.take();
                    if !messages.is_empty() {
                        queue.stage_announcements(id, &source, messages);
                    }
                })
            }),
        }
    }

    /// A binding that writes the node's accessible description.
    fn a11y_description(get: Rc<dyn Fn() -> String>, is_default: bool) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_description(id, value, is_default);
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's accessible value.
    fn a11y_value(get: Rc<dyn Fn() -> String>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_value(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes whether what the node opens is open.
    fn a11y_expanded(get: Rc<dyn Fn() -> bool>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_expanded(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes whether the node is the picked choice.
    fn a11y_selected(get: Rc<dyn Fn() -> bool>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_selected(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's checked state.
    fn a11y_checked(get: Rc<dyn Fn() -> Checked>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_checked(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's value and range.
    fn a11y_range(get: Rc<dyn Fn() -> ValueRange>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_range(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's heading level.
    fn a11y_level(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_level(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's row index in a table.
    fn a11y_row_index(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_row_index(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's column index in a table.
    fn a11y_column_index(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_column_index(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes how many rows the node's table holds.
    fn a11y_row_count(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_row_count(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes how many columns the node's table holds.
    fn a11y_column_count(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_column_count(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the way the node's column sorts its column,
    /// which a `None` clears.
    fn a11y_sort_direction(get: Rc<dyn Fn() -> Option<SortDirection>>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_sort_direction(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that writes the size of the set the node holds.
    fn a11y_set_size(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_set_size(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's place in its set.
    fn a11y_position(get: Rc<dyn Fn() -> usize>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_a11y_position(id, Some(value));
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's scroll offset.
    ///
    /// The write moves the node's flowing descendants without running the
    /// layout engine, which is what a scroll view does on every wheel tick.
    fn scroll_offset(get: Rc<dyn Fn() -> Point>) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::ScrollOffset)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_bound_scroll_offset(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that writes which flowing child the node pins, and where.
    fn pin_child(get: Rc<dyn Fn() -> Option<(usize, f32)>>) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::Pin)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_pin(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that pins the node to its end once `signal` turns true, also
    /// in a frame without a layout.
    fn follow(signal: RwSignal<bool>) -> Binding {
        Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    if signal.get() {
                        queue.push(Box::new(move |tree| tree.follow_now(id)));
                    }
                })
            }),
        }
    }

    /// A binding that asks the tree to show a rectangle of the node.
    fn reveal(get: impl Fn() -> Option<Rect> + 'static, nearest_only: bool) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::Reveal)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                let mut requested = false;
                RenderEffect::new_unwrapped(move || {
                    let request = get();
                    if nearest_only {
                        let request = request.map(|rect| (rect, GestureOrder::now()));
                        if request.is_some() || requested {
                            queue.push(Box::new(move |tree| {
                                tree.request_nearest_reveal(id, request);
                            }));
                        }
                        requested = request.is_some();
                    } else if let Some(rect) = request {
                        let order = GestureOrder::now();
                        queue.push(Box::new(move |tree| {
                            tree.request_rect_reveal(id, rect, order)
                        }));
                    }
                })
            }),
        }
    }

    /// A binding that updates the writing direction of a subtree.
    fn writing_direction(get: Rc<dyn Fn() -> WritingDirection>) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::WritingDirection)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    queue.push(Box::new(move |tree| {
                        tree.set_node_writing_direction(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that writes the node's cursor.
    fn cursor(get: Rc<dyn Fn() -> Option<crate::window::Cursor>>) -> Binding {
        Binding {
            key: Some(Key::Style(Prop::Cursor)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let value = get();
                    let queue = queue.clone();
                    queue.push(Box::new(move |tree| {
                        tree.set_cursor(id, value);
                    }));
                })
            }),
        }
    }

    /// A binding that writes one property of the node's widget.
    ///
    /// The apply function reports how much of the node its write invalidated,
    /// and the node is marked with that. A write that changes what the widget
    /// measures returns [`Dirty::Layout`], which also invalidates the size the
    /// layout engine cached for the node.
    fn widget<W: Widget, T: 'static>(
        key: Key,
        get: Rc<dyn Fn() -> T>,
        apply: fn(&mut W, T) -> Dirty,
        late: bool,
    ) -> Binding {
        Binding {
            key: Some(key),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_widget_binding(move || {
                    let value = get();
                    let update: BindingUpdate = Box::new(move |tree| {
                        let was_projected = tree.has_role(id);
                        let Some(widget) = tree.widget_mut::<W>(id) else {
                            return;
                        };
                        let dirty = apply(widget, value);
                        tree.mark_bound_widget(id, dirty, was_projected);
                    });
                    if late {
                        queue.push_late((id, key), update);
                    } else {
                        queue.push(update);
                    }
                })
            }),
        }
    }
}

/// A node under construction: its widget, its style, its pending bindings and
/// its children.
///
/// Build one with a widget constructor such as [`panel`](crate::widget::panel),
/// then chain the builder methods. Add it to a parent with [`Element::child`]
/// or return it from the builder that [`show`] runs.
///
/// A builder takes either a plain value, which is written into the style
/// immediately, or a closure, which becomes a binding that is read at mount and
/// again whenever a signal it reads changes.
///
/// Return `Element<W>` from a view helper when callers should be able to
/// continue styling it. Name the widget type the constructor returns.
///
/// ```
/// use smudge_core::element::Element;
/// use smudge_core::style::px;
/// use smudge_core::theme::ColorToken;
/// use smudge_core::widget::{Panel, panel};
///
/// fn divider() -> Element<Panel> {
///     panel().height(px(1.0)).background(ColorToken::BORDER)
/// }
///
/// let view = panel().child(divider().width(px(120.0)));
/// ```
///
/// If callers only place the result, return [`impl IntoElement`](IntoElement)
/// instead.
pub struct Element<W: Widget> {
    /// The widget the node will own.
    widget: W,
    /// The style the node starts with.
    style: Style,
    /// Fields explicitly authored on the element.
    inline_fields: PropSet,
    style_tags: Option<Box<StyleTags>>,
    /// Bindings installed when the node mounts.
    bindings: Vec<Binding>,
    /// The style patches per interaction state, when a variant builder ran.
    variants: Option<Variants>,
    /// The input handlers the node will own.
    handlers: Handlers,
    /// Whether the node starts disabled.
    disabled: bool,
    /// Whether the node starts invalid.
    invalid: Option<bool>,
    /// The cursor the node sets for the pointer over it, when its element
    /// set a static one.
    cursor: Option<crate::window::Cursor>,
    /// A fixed direction for this subtree, when the element sets one.
    writing_direction: Option<WritingDirection>,
    /// Whether the node can take the keyboard focus.
    focusable: bool,
    /// Whether a press on the node leaves the keyboard focus where it is.
    keeps_focus: bool,
    /// Whether the node requests the focus on the first frame after it is
    /// laid out.
    autofocus: bool,
    /// Whether the node gives the focus to the first focusable node inside
    /// it once it is laid out visible.
    autofocus_first: bool,
    /// Whether the node keeps Tab movement inside its subtree while it is
    /// mounted.
    trap_focus: bool,
    /// The signal that pins the node's scroll offset to the end of its
    /// content while it reads `true`.
    follow_end: Option<RwSignal<bool>>,
    /// The signal that locks the pointer to the node while it reads `true`.
    pointer_lock: Option<RwSignal<bool>>,
    /// The spring the node fades in under when it mounts, when the element
    /// asked for one.
    enter: Option<Spring>,
    /// The spring the node fades out under when a parent removes it, when
    /// the element asked for one.
    exit: Option<Spring>,
    /// The role the accessibility projection reports, when an element set
    /// one.
    a11y_role: Option<Role>,
    /// The accessible label an element set, when it set one.
    a11y_label: Option<Value<String>>,
    /// The accessible name used only when the control supplies none.
    default_a11y_label: Option<Value<String>>,
    /// The checked state an element set, when it set one.
    a11y_checked: Option<Value<Checked>>,
    /// The accessible description the element sets, when it sets one.
    a11y_description: Option<Value<String>>,
    /// The accessible description used only when the control supplies none.
    default_a11y_description: Option<Value<String>>,
    /// The accessible value the element sets, when it sets one.
    a11y_value: Option<Value<String>>,
    /// Whether the element sets the node as the picked choice, when it does.
    a11y_selected: Option<Value<bool>>,
    /// Whether the element sets what the node opens as open, when it does.
    a11y_expanded: Option<Value<bool>>,
    /// The value and range an element set, when it set one.
    a11y_range: Option<Value<ValueRange>>,
    /// The place in a set an element set, when it set one.
    a11y_position: Option<Value<usize>>,
    /// The size of the set an element holds, when it set one.
    a11y_set_size: Option<Value<usize>>,
    /// The heading level an element set, when it set one.
    a11y_level: Option<Value<usize>>,
    /// The row index an element set, when it set one.
    a11y_row_index: Option<Value<usize>>,
    /// The column index an element set, when it set one.
    a11y_column_index: Option<Value<usize>>,
    /// The row count an element set, when it set one.
    a11y_row_count: Option<Value<usize>>,
    /// The column count an element set, when it set one.
    a11y_column_count: Option<Value<usize>>,
    /// The sort direction an element set, when it set one.
    a11y_sort_direction: Option<Value<Option<SortDirection>>>,
    /// The scroll offset written to the node when it mounts.
    scroll_offset: Point,
    /// Applied to the style of every child as it is added.
    child_styling: ChildStyling,
    /// The children, in paint order.
    children: Vec<AnyElement>,
    /// Where the element was created, for the devtools.
    #[cfg(feature = "devtools")]
    created_at: &'static std::panic::Location<'static>,
}

impl<W: Widget> Element<W> {
    /// Creates an element for `widget` with the default style.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::widget::Panel;
    ///
    /// let element = Element::new(Panel);
    /// ```
    ///
    /// With the `devtools` feature, the element records where it was
    /// created, which is the caller of this function, or the caller of a
    /// constructor that passes its own caller on.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new(widget: W) -> Element<W> {
        Element {
            widget,
            style: Style::default(),
            inline_fields: PropSet::default(),
            style_tags: None,
            bindings: Vec::new(),
            variants: None,
            handlers: Handlers::default(),
            disabled: false,
            invalid: None,
            cursor: None,
            writing_direction: None,
            focusable: false,
            keeps_focus: false,
            autofocus: false,
            autofocus_first: false,
            trap_focus: false,
            follow_end: None,
            pointer_lock: None,
            enter: None,
            exit: None,
            a11y_role: None,
            a11y_label: None,
            default_a11y_label: None,
            a11y_checked: None,
            a11y_description: None,
            default_a11y_description: None,
            a11y_value: None,
            a11y_selected: None,
            a11y_expanded: None,
            a11y_range: None,
            a11y_position: None,
            a11y_set_size: None,
            a11y_level: None,
            a11y_sort_direction: None,
            a11y_row_index: None,
            a11y_column_index: None,
            a11y_row_count: None,
            a11y_column_count: None,
            scroll_offset: Point::default(),
            child_styling: ChildStyling::default(),
            children: Vec::new(),
            #[cfg(feature = "devtools")]
            created_at: std::panic::Location::caller(),
        }
    }

    /// Sets the name a stylesheet's type selector matches.
    ///
    /// A later call replaces the node's own name. It does not change
    /// the name its container supplies with [`style_slot`](Self::style_slot).
    pub fn style_name(mut self, name: &'static str) -> Self {
        self.style_tags.get_or_insert_with(StyleTags::new).name = Some(name);
        self
    }

    /// Gives this node a name for its place in a composite widget.
    ///
    /// A type selector can match either the slot or the node's own
    /// [`style_name`](Self::style_name). Both refer to this same box, so
    /// the cascade decides between their rules in the usual order. There
    /// is no extra ancestor. A second call replaces only the slot.
    ///
    /// ```
    /// use smudge_core::widget::panel;
    ///
    /// let form = panel().style_name("form").style_slot("dialog");
    /// ```
    pub fn style_slot(mut self, name: &'static str) -> Self {
        self.style_tags
            .get_or_insert_with(StyleTags::new)
            .registrations
            .push(Box::new(move |tree, id| {
                tree.mount_style_slot(id, name);
                false
            }));
        self
    }

    /// Makes this node a container of the `name`, whose size the `@container`
    /// rules of a stylesheet can ask for.
    ///
    /// On the axes of `axis`, the size of the node does not follow what is
    /// inside. It is what the node would have without children: from its own
    /// width, height, limits and padding, and from what the parent gives it by
    /// stretching or growing it. So an inline container needs a width from one
    /// of these, or it is only as wide as its padding.
    ///
    /// A rule asks for the content box, the size without padding and border,
    /// of the nearest ancestor of the name. It never matches the container
    /// itself. A rule for a side that the container does not contain matches
    /// nothing, which a debug build reports once.
    ///
    /// ```
    /// use smudge_core::element::ContainerAxis;
    /// use smudge_core::style::px;
    /// use smudge_core::stylesheet::Stylesheet;
    /// use smudge_core::widget::panel;
    ///
    /// let sheet = Stylesheet::parse(
    ///     "app.css",
    ///     "@container side (max-width: 240px) { .detail { padding: 4px; } }",
    /// );
    /// assert!(sheet.diagnostics().is_empty());
    /// let side = panel()
    ///     .container("side", ContainerAxis::Inline)
    ///     .width(px(200.0))
    ///     .child(panel().class("detail"));
    /// ```
    pub fn container(mut self, name: &'static str, axis: ContainerAxis) -> Self {
        self.style_tags
            .get_or_insert_with(StyleTags::new)
            .registrations
            .push(Box::new(move |tree, id| {
                tree.set_container(id, name, axis);
                false
            }));
        self
    }

    /// Lets the overlay with this top node open as a sheet along the bottom of
    /// the window while the window is narrower than `--sheet-breakpoint`.
    ///
    /// The overlay then takes [`Placement::Sheet`] in the place of its own, and
    /// the node gets the class `sheet`, for the stylesheet to dress it. One
    /// that covers the window keeps that, and only gets the class. The overlay
    /// changes with the window while it is open. On a phone the keyboard does
    /// not count.
    ///
    /// The breakpoint is a custom property that the node inherits, a length in
    /// `px`. Without it nothing is a sheet.
    ///
    /// ```
    /// use smudge_core::element::Placement;
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::widget::panel;
    ///
    /// let open = RwSignal::new(false);
    /// let more = panel().overlay(open, Placement::Below, || {
    ///     panel().style_name("details").sheet_when_narrow()
    /// });
    /// ```
    pub fn sheet_when_narrow(self) -> Self {
        self.sheet(None)
    }

    /// Lets the overlay open as a sheet, as
    /// [`sheet_when_narrow`](Self::sheet_when_narrow) does, and writes to
    /// `is_sheet` whether it is one now.
    ///
    /// The overlay can then hold what only a sheet needs, such as a way back
    /// for a finger. The signal changes before the frame draws.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let is_sheet = RwSignal::new(false);
    /// let shown = is_sheet.clone();
    /// let details = panel()
    ///     .sheet_when_narrow_telling(is_sheet)
    ///     .child(panel().style_name("back").hidden(move || !shown.get()));
    /// ```
    pub fn sheet_when_narrow_telling(self, is_sheet: RwSignal<bool>) -> Self {
        self.sheet(Some(is_sheet))
    }

    fn sheet(mut self, is_sheet: Option<RwSignal<bool>>) -> Self {
        self.style_tags
            .get_or_insert_with(StyleTags::new)
            .registrations
            .push(Box::new(move |tree, id| {
                tree.add_sheet(id, is_sheet);
                false
            }));
        self
    }

    /// Adds a class that a stylesheet can match on this node.
    pub fn class(mut self, name: &'static str) -> Self {
        self.style_tags
            .get_or_insert_with(StyleTags::new)
            .classes
            .push(name);
        self
    }

    /// Adds a class while `on` is true.
    ///
    /// A signal or closure updates the class when its value changes. Other
    /// declarations of the same class keep it present while they are true.
    pub fn class_if(mut self, name: &'static str, on: impl Into<Value<bool>>) -> Self {
        match on.into() {
            Value::Static(true) => self.class(name),
            Value::Static(false) => self,
            Value::Dynamic(get) => {
                self.style_tags
                    .get_or_insert_with(StyleTags::new)
                    .dynamic
                    .push(name);
                self.bindings.push(Binding {
                    key: None,
                    install: Box::new(move |id, queue| {
                        let queue = queue.clone();
                        let previous = Cell::new(false);
                        RenderEffect::new_unwrapped(move || {
                            let active = get();
                            if previous.replace(active) != active {
                                queue.push(Box::new(move |tree| {
                                    tree.change_class(id, name, active)
                                }));
                            }
                        })
                    }),
                });
                self
            }
        }
    }

    /// Registers a widget library's default stylesheet when this node mounts.
    ///
    /// A parsed sheet is registered only once per app and stays registered
    /// after the widget unmounts. Default sheets own the type names they
    /// select with a single compound. To style another library's type,
    /// require an ancestor your sheet owns. Use a prefix on your names to
    /// avoid conflicts. Only the core's built-in sheet can use `:root` or
    /// omit the subject's type name. Default sheets cannot use `!important`.
    pub fn default_stylesheet(mut self, sheet: crate::stylesheet::Stylesheet) -> Self {
        self.style_tags
            .get_or_insert_with(StyleTags::new)
            .registrations
            .push(Box::new(move |tree, _| {
                tree.register_default_stylesheet(sheet)
            }));
        self
    }

    /// Appends `child` after the children the element already has.
    ///
    /// Applies the patches registered by [`Element::style_children`] to
    /// this child in order.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        let mut child = child.into_any();
        self.child_styling.apply_to(&mut child);
        self.children.push(child);
        self
    }

    /// Appends every child of `children`, in order.
    ///
    /// Applies the patches registered by [`Element::style_children`] to
    /// each child in order.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.children.extend(children.into_iter().map(|child| {
            let mut child = child.into_any();
            self.child_styling.apply_to(&mut child);
            child
        }));
        self
    }

    /// Applies a patch to every direct child of this element, including
    /// children added before or after this call. The closure reads the
    /// child's inline style and returns a patch for the fields it sets.
    ///
    /// Patches apply in call order. Each closure sees the inline result of
    /// the previous patches, and a later patch wins on fields both set.
    ///
    /// The children of a child keep their own style, and a child that mounts
    /// later through [`show`] mounts under a slot, so it is styled only
    /// through that slot. A binding on the same field of a child applies when
    /// the child mounts, after this style, so the binding wins.
    ///
    /// This is how a container decides how its children sit: a stack applies
    /// the absolute position that makes children overlap, for example.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::widget::Panel;
    ///
    /// let layers = Element::new(Panel).style_children(|_, patch| patch.corner_radius(4.0));
    /// ```
    pub fn style_children(
        mut self,
        style: impl Fn(&Style, PatchBuilder) -> PatchBuilder + 'static,
    ) -> Self {
        let style: ChildStyle = Rc::new(crate::hot::wrap2_ref(style));
        for child in &mut self.children {
            child.apply_child_style(style.as_ref());
        }
        self.child_styling.push(style);
        self
    }

    /// Writes one layout property, or records a binding for it.
    fn layout_value<T: 'static>(
        mut self,
        prop: Prop,
        value: impl Into<Value<T>>,
        write: fn(&mut LayoutProps, T),
    ) -> Self {
        self.replace_binding(prop);
        match value.into() {
            Value::Static(value) => write(&mut self.style.layout, value),
            Value::Dynamic(get) => self.bindings.push(Binding::layout(prop, get, write)),
        }
        self
    }

    /// Drops the bindings recorded for `prop` so far, because a later write
    /// of the same property, fixed or bound, replaces them: the last builder
    /// call for a property wins, as it does between two fixed values. Also
    /// records style fields for the cascade; non-style keys only replace.
    #[inline(never)]
    fn replace_binding(&mut self, prop: Prop) {
        self.drop_bindings(Key::Style(prop));
        if let Some(field) = prop.field() {
            self.inline_fields.insert(field);
        }
    }

    /// Drops the bindings recorded for `key` so far.
    fn drop_bindings(&mut self, key: Key) {
        self.bindings.retain(|binding| binding.key != Some(key));
    }

    /// Writes one paint property, or records a binding for it.
    fn paint_value<T: 'static>(
        mut self,
        prop: Prop,
        value: impl Into<Value<T>>,
        write: fn(&mut PaintProps, T),
    ) -> Self {
        self.replace_binding(prop);
        match value.into() {
            Value::Static(value) => write(&mut self.style.paint, value),
            Value::Dynamic(get) => self.bindings.push(Binding::paint(prop, get, write)),
        }
        self
    }

    /// Writes one text property, or records a binding for it.
    fn text_value<T: 'static>(
        mut self,
        prop: Prop,
        value: impl Into<Value<T>>,
        write: fn(&mut Style, T),
    ) -> Self {
        self.replace_binding(prop);
        match value.into() {
            Value::Static(value) => write(&mut self.style, value),
            Value::Dynamic(get) => self.bindings.push(Binding::text(prop, get, write)),
        }
        self
    }

    /// Sets the width. This takes part in layout.
    pub fn width(self, width: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::Width, width, |layout, width| layout.width = width)
    }

    /// Sets the height. This takes part in layout.
    pub fn height(self, height: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::Height, height, |layout, height| {
            layout.height = height
        })
    }

    /// Sets the width and the height, in logical pixels. This takes part in
    /// layout.
    pub fn size(self, size: impl Into<Value<Size>>) -> Self {
        let (width, height): (Value<Length>, Value<Length>) = match size.into() {
            Value::Static(size) => (
                Value::Static(Length::px(size.width)),
                Value::Static(Length::px(size.height)),
            ),
            Value::Dynamic(get) => {
                let get_height = Rc::clone(&get);
                (
                    Value::Dynamic(Rc::new(move || Length::px(get().width))),
                    Value::Dynamic(Rc::new(move || Length::px(get_height().height))),
                )
            }
        };
        self.width(width).height(height)
    }

    /// Sets the lower bound of the width. This takes part in layout.
    pub fn min_width(self, width: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::MinWidth, width, |layout, width| {
            layout.min_width = width
        })
    }

    /// Sets the lower bound of the height. This takes part in layout.
    pub fn min_height(self, height: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::MinHeight, height, |layout, height| {
            layout.min_height = height
        })
    }

    /// Sets the upper bound of the width. This takes part in layout.
    pub fn max_width(self, width: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::MaxWidth, width, |layout, width| {
            layout.max_width = width
        })
    }

    /// Sets the upper bound of the height. This takes part in layout.
    ///
    /// On the top node of an overlay a percentage is a share of the room that
    /// the overlay has, as [`Placement`] describes. The root of a window that
    /// takes the size of its content, such as a popup, names pixels or 100
    /// percent, since a smaller share would count again in the window it asked
    /// for.
    pub fn max_height(self, height: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::MaxHeight, height, |layout, height| {
            layout.max_height = height
        })
    }

    /// Sets the same padding on all four sides from a length or a theme token.
    pub fn padding(self, padding: impl Into<Value<LengthValue>>) -> Self {
        self.layout_value(Prop::Padding, padding, |layout, padding| {
            layout.padding = Edges::all(padding).into();
        })
    }

    /// Sets the horizontal padding from `width` and the vertical padding from
    /// `height`. Each axis can have a length or a theme token.
    pub fn padding_xy(self, padding: impl Into<Value<Spacing>>) -> Self {
        self.layout_value(Prop::Padding, padding, |layout, padding| {
            layout.padding = Edges::xy(padding.width, padding.height).into();
        })
    }

    /// Sets the padding of each side on its own, in logical pixels. This
    /// takes part in layout.
    ///
    /// ```
    /// use smudge_core::style::Edges;
    /// use smudge_core::widget::panel;
    ///
    /// let header = panel().padding_edges(Edges {
    ///     top: 20.0,
    ///     right: 20.0,
    ///     bottom: 8.0,
    ///     left: 20.0,
    /// });
    /// ```
    pub fn padding_edges<T: Into<EdgeValues<f32>> + 'static>(
        self,
        padding: impl Into<Value<T>>,
    ) -> Self {
        self.layout_value(Prop::Padding, padding, |layout, padding| {
            layout.padding = padding.into().map(|value| Length::px(value).into());
        })
    }

    /// Adds what the system covers at each edge of the window to the node's
    /// padding, so its children stay clear of the bars, the cutout and the
    /// on-screen keyboard.
    ///
    /// It is meant for a node that fills the window, such as the root. Its
    /// background still reaches the edges of the screen. A scroll view inside it
    /// ends above the keyboard, so its last field can be reached. What is covered
    /// is [`window::safe_area`](crate::window::safe_area), and
    /// [`window::keyboard_inset`](crate::window::keyboard_inset) above it at the
    /// bottom. On a desktop and on the web it is nothing.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::style::{pct, px};
    /// use smudge_core::widget::panel;
    ///
    /// let root = panel()
    ///     .width(pct(100.0))
    ///     .height(pct(100.0))
    ///     .background(Color::rgb(24, 26, 32))
    ///     .padding(px(16.0))
    ///     .safe_area_padding()
    ///     .child(panel());
    /// ```
    pub fn safe_area_padding(mut self) -> Self {
        self.bindings.push(Binding {
            key: None,
            install: Box::new(|id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    crate::window::safe_area();
                    crate::window::keyboard_inset();
                    queue.push(Box::new(move |tree| tree.clear_covered(id)));
                })
            }),
        });
        self
    }

    /// Returns the widget, for a builder method that adds a child which shares
    /// state with it.
    #[doc(hidden)]
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// Paints the node again whenever `read` runs again. Unlike a binding of
    /// the widget it does not make assistive technology ask for the node's
    /// description, which suits a drawing that changes with every frame.
    #[doc(hidden)]
    pub fn repaint_with(self, read: impl Fn() + 'static) -> Self {
        self.mark_with(read, |tree, id| tree.mark_render(id, Dirty::Paint))
    }

    /// Makes assistive technology ask for what the widget says of itself
    /// whenever `read` runs again, without painting the node.
    #[doc(hidden)]
    pub fn describe_with(self, read: impl Fn() + 'static) -> Self {
        self.mark_with(read, |tree, id| tree.mark_a11y(id, false))
    }

    fn mark_with(mut self, read: impl Fn() + 'static, mark: fn(&mut WidgetTree, WidgetId)) -> Self {
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    read();
                    queue.push(Box::new(move |tree| mark(tree, id)));
                })
            }),
        });
        self
    }

    /// Sets the same margin on all four sides from a length or a theme token.
    pub fn margin(self, margin: impl Into<Value<LengthValue>>) -> Self {
        self.layout_value(Prop::Margin, margin, |layout, margin| {
            layout.margin = Edges::all(margin).into();
        })
    }

    /// Sets physical or logical per-side margins in logical pixels.
    pub fn margin_edges<T: Into<EdgeValues<f32>> + 'static>(
        self,
        margin: impl Into<Value<T>>,
    ) -> Self {
        self.layout_value(Prop::Margin, margin, |layout, margin| {
            layout.margin = margin.into().map(|value| Length::px(value).into());
        })
    }

    /// Sets the space between adjacent children using lengths or theme tokens.
    pub fn gap(self, gap: impl Into<Value<Spacing>>) -> Self {
        self.layout_value(Prop::Gap, gap, |layout, gap| layout.gap = gap)
    }

    /// Sets the main axis of the children's flex layout. This takes part in
    /// layout.
    pub fn direction(self, direction: impl Into<Value<Direction>>) -> Self {
        self.layout_value(Prop::Direction, direction, |layout, direction| {
            layout.direction = direction;
        })
    }

    /// Sets the writing direction for this node and its descendants, except
    /// where a descendant sets its own direction. Without this builder the
    /// node inherits its parent's direction or the application default.
    ///
    /// This takes a fixed direction or a closure that reads signals. Rows
    /// and horizontal start and end alignment mirror when the direction
    /// changes, but named left and right edges stay physical.
    ///
    /// ```
    /// use smudge_core::style::WritingDirection;
    /// use smudge_core::widget::panel;
    ///
    /// let numbers = panel().row().writing_direction(WritingDirection::LeftToRight);
    /// ```
    pub fn writing_direction(mut self, direction: impl Into<Value<WritingDirection>>) -> Self {
        self.replace_binding(Prop::WritingDirection);
        self.writing_direction = match direction.into() {
            Value::Static(direction) => Some(direction),
            Value::Dynamic(get) => {
                self.bindings.push(Binding::writing_direction(get));
                None
            }
        };
        self
    }

    /// Lays the children out in writing order. This takes part in layout.
    pub fn row(mut self) -> Self {
        self.replace_binding(Prop::Direction);
        self.style.layout.direction = Direction::Row;
        self
    }

    /// Lays the children out top to bottom. This takes part in layout.
    pub fn column(mut self) -> Self {
        self.replace_binding(Prop::Direction);
        self.style.layout.direction = Direction::Column;
        self
    }

    /// Lets children that do not fit move to a new line instead of shrinking.
    /// This takes part in layout.
    pub fn wrap(self, wrap: impl Into<Value<bool>>) -> Self {
        self.layout_value(Prop::Wrap, wrap, |layout, wrap| layout.wrap = wrap)
    }

    /// Sets the share of the leftover space on the main axis this node takes.
    /// This takes part in layout.
    pub fn grow(self, grow: impl Into<Value<f32>>) -> Self {
        self.layout_value(Prop::Grow, grow, |layout, grow| layout.grow = grow)
    }

    /// Sets how readily this node gives up space when its siblings overflow.
    /// This takes part in layout.
    pub fn shrink(self, shrink: impl Into<Value<f32>>) -> Self {
        self.layout_value(Prop::Shrink, shrink, |layout, shrink| {
            layout.shrink = shrink
        })
    }

    /// Sets the main axis size the node starts from before growing or
    /// shrinking. This takes part in layout.
    pub fn basis(self, basis: impl Into<Value<Length>>) -> Self {
        self.layout_value(Prop::Basis, basis, |layout, basis| layout.basis = basis)
    }

    /// Sets how the children line up across the main axis. This takes part in
    /// layout.
    pub fn align_items(self, align: impl Into<Value<Align>>) -> Self {
        self.layout_value(Prop::AlignItems, align, |layout, align| {
            layout.align_items = Some(align)
        })
    }

    /// Sets how this node lines up across the cross axis of its parent,
    /// overriding the parent's alignment for this node alone. This takes part
    /// in layout.
    pub fn align_self(self, align: impl Into<Value<Align>>) -> Self {
        self.layout_value(Prop::AlignSelf, align, |layout, align| {
            layout.align_self = Some(align)
        })
    }

    /// Sets how the children are spread along the main axis. This takes part in
    /// layout.
    pub fn justify_content(self, justify: impl Into<Value<Justify>>) -> Self {
        self.layout_value(Prop::JustifyContent, justify, |layout, justify| {
            layout.justify_content = Some(justify);
        })
    }

    /// Chooses which layout algorithm arranges the children: the flex row or
    /// column [`Element::row`] and [`Element::column`] set, the block flow of
    /// [`Display::Block`], or the grid of [`Display::Grid`]. This takes part
    /// in layout.
    pub fn display(self, display: impl Into<Value<Display>>) -> Self {
        self.layout_value(Prop::Display, display, |layout, display| {
            layout.display = display
        })
    }

    /// Names the column tracks of a grid. This takes part in layout and has
    /// an effect only when [`Element::display`] is [`Display::Grid`].
    ///
    /// Children flow into the cells in writing order and then top to
    /// bottom. They wrap onto a row of their own when the columns run out. A
    /// row the [`Element::grid_rows`] template does not name is as tall as
    /// its tallest child. The gap between tracks is the node's own
    /// [`Element::gap`].
    pub fn grid_columns(self, tracks: impl Into<Value<Vec<Track>>>) -> Self {
        self.layout_value(Prop::GridColumns, tracks, |layout, tracks| {
            layout.grid_columns = tracks
        })
    }

    /// Names the row tracks of a grid. This takes part in layout and has an
    /// effect only when [`Element::display`] is [`Display::Grid`]. Rows the
    /// template does not name are as tall as their tallest child, and the
    /// gap between tracks is the node's own [`Element::gap`].
    pub fn grid_rows(self, tracks: impl Into<Value<Vec<Track>>>) -> Self {
        self.layout_value(Prop::GridRows, tracks, |layout, tracks| {
            layout.grid_rows = tracks
        })
    }

    /// Places this child of a grid across `span` columns, from one, so it
    /// takes one cell per column. This takes part in layout. A span that is
    /// not at least one is one.
    pub fn column_span(self, span: impl Into<Value<u16>>) -> Self {
        self.layout_value(Prop::ColumnSpan, span, |layout, span| {
            layout.column_span = span
        })
    }

    /// Places this child of a grid across `span` rows, from one, so it takes
    /// one cell per row. This takes part in layout. A span that is not at
    /// least one is one.
    pub fn row_span(self, span: impl Into<Value<u16>>) -> Self {
        self.layout_value(Prop::RowSpan, span, |layout, span| layout.row_span = span)
    }

    /// Takes the node out of normal flow, so its insets place it against its
    /// containing block and its siblings are laid out as if it were not there.
    /// This takes part in layout.
    pub fn absolute(mut self) -> Self {
        self.inline_fields.insert(StyleField::Position);
        self.style.layout.position = Position::Absolute;
        self
    }

    /// Sets the offsets from the containing block's edges. This takes part in
    /// layout.
    pub fn inset<T: Into<EdgeValues<Length>> + 'static>(self, inset: impl Into<Value<T>>) -> Self {
        self.layout_value(Prop::Inset, inset, |layout, inset| {
            layout.inset = inset.into()
        })
    }

    /// Sets the border width, the same on all four sides. This takes part in
    /// layout, because the border takes space away from the content. The border
    /// is painted in the color set by [`Element::border_color`].
    pub fn border(self, width: impl Into<Value<f32>>) -> Self {
        self.layout_value(Prop::BorderWidth, width, |layout, width| {
            layout.border_width = Edges::all(width).into();
        })
    }

    /// Sets the border width of each side, such as a bottom border alone
    /// under a header. This takes part in layout, because the border takes
    /// space away from the content. The border is painted in the color set
    /// by [`Element::border_color`].
    ///
    /// Where two sides of different widths meet at a rounded corner, the
    /// border's inner edge curves as a quarter ellipse whose radii are the
    /// corner radius less each side's width, so the band narrows smoothly
    /// along the curve from the wider side to the narrower one. Four equal
    /// sides draw as [`Element::border`] does.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::style::Edges;
    /// use smudge_core::widget::panel;
    ///
    /// let header = panel()
    ///     .border_edges(Edges {
    ///         top: 0.0,
    ///         right: 0.0,
    ///         bottom: 1.0,
    ///         left: 0.0,
    ///     })
    ///     .border_color(Color::rgb(200, 200, 200));
    /// ```
    pub fn border_edges<T: Into<EdgeValues<f32>> + 'static>(
        self,
        widths: impl Into<Value<T>>,
    ) -> Self {
        self.layout_value(Prop::BorderWidth, widths, |layout, widths| {
            layout.border_width = widths.into();
        })
    }

    /// Clips the children to the node's bounds. This takes part in layout,
    /// because clipping also changes the automatic minimum size of a flex item.
    ///
    /// The children are clipped to the area inside the border. When the node
    /// has rounded corners, the clip follows them: each corner keeps the
    /// node's radius less the wider of the two border sides that meet there,
    /// so a child never covers the corners, and a press in a cut-off corner
    /// does not reach it.
    pub fn clip(self, clip: impl Into<Value<bool>>) -> Self {
        self.layout_value(Prop::Overflow, clip, |layout, clip| {
            layout.overflow = if clip {
                Overflow::Clip
            } else {
                Overflow::Visible
            };
        })
    }

    /// Sets what happens to children that do not fit inside the node. This
    /// takes part in layout: [`Overflow::Scroll`] makes the node a scroll
    /// container, whose automatic minimum size as a flex item is zero, and
    /// [`Element::clip`] is the shorthand for [`Overflow::Clip`].
    pub fn overflow(self, overflow: impl Into<Value<Overflow>>) -> Self {
        self.layout_value(Prop::Overflow, overflow, |layout, overflow| {
            layout.overflow = overflow;
        })
    }

    /// Hides the node and its subtree, or shows them again. This takes part in
    /// layout, because a hidden node is not laid out and paints nothing.
    pub fn hidden(self, hidden: impl Into<Value<bool>>) -> Self {
        self.layout_value(Prop::Hidden, hidden, |layout, hidden| {
            layout.hidden = hidden
        })
    }

    /// Translates the node's flowing children by this offset after layout,
    /// outside the layout engine.
    ///
    /// This is what a scroll view changes when it scrolls: every child that
    /// stays in the flow moves by minus the offset in the window, without
    /// running the layout engine again. The frame damages the areas the
    /// children moved out of and into and wraps them in an offset display
    /// item, so a child that only moved does not paint again. An absolutely
    /// positioned child is left where its insets place it, so chrome drawn
    /// over the content does not scroll away with it.
    ///
    /// The offset can be bound to a signal, like the style builders. It is a
    /// position, not a style: it takes part in no layout comparison, and an
    /// equal offset changes nothing.
    pub fn scroll_offset(mut self, offset: impl Into<Value<Point>>) -> Self {
        self.replace_binding(Prop::ScrollOffset);
        match offset.into() {
            Value::Static(offset) => self.scroll_offset = offset,
            Value::Dynamic(get) => self.bindings.push(Binding::scroll_offset(get)),
        }
        self
    }

    /// Keeps one flowing child at a fixed place inside the node, whatever
    /// the heights of the children before it.
    ///
    /// While `pin` returns `Some((index, y))`, every layout pass ends with
    /// the top of the flowing child at `index` sitting `y` logical pixels
    /// below the top of the node's content box. The children keep their
    /// order and the sizes the pass gave them, so the ones before the pinned
    /// child stack upward from it and the ones after it stack downward,
    /// edge to edge. A child that grows therefore pushes its neighbours away
    /// from the pinned child in the frame it grows, and never overlaps them.
    ///
    /// The pin moves the children the way [`Element::scroll_offset`] does,
    /// outside the layout engine, so do not give the node a scroll offset
    /// too. `None`, an index past the last child, or a pinned child that is
    /// hidden or absolutely positioned leaves the children where they are. A change of the pin alone moves them without a
    /// layout pass.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::style::px;
    /// use smudge_core::widget::{Panel, panel};
    ///
    /// // The second row stays 100 pixels down, however tall the first is.
    /// let rows = Element::new(Panel)
    ///     .column()
    ///     .pin_child(|| Some((1, 100.0)))
    ///     .child(panel().height(px(30.0)))
    ///     .child(panel().height(px(30.0)));
    /// ```
    pub fn pin_child(mut self, pin: impl Fn() -> Option<(usize, f32)> + 'static) -> Self {
        self.replace_binding(Prop::Pin);
        self.bindings
            .push(Binding::pin_child(Rc::new(crate::hot::wrap(pin))));
        self
    }

    /// Scrolls the scroll views around the node so `rect` shows, each time
    /// `rect` returns a rectangle.
    ///
    /// The rectangle is in logical pixels, relative to the top left of the
    /// node's content box, inside its border and padding, and can lie past
    /// the node's edges. The views move as they do to show a node that takes
    /// the keyboard focus: each scroll view around the node moves by the
    /// least that brings the rectangle in, innermost first, in the frame
    /// after the request. Returning `None` asks for nothing, and returning
    /// the same rectangle again asks again, since the binding runs only when
    /// the signals it reads change. A selection uses it to keep the end the
    /// keyboard moves in view.
    ///
    /// ```
    /// use smudge_core::geometry::Rect;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let caret = RwSignal::new(None::<Rect>);
    /// let shown = caret.clone();
    /// let line = panel().reveal(move || shown.get());
    /// caret.set(Some(Rect::new(0.0, 40.0, 1.0, 60.0)));
    /// ```
    pub fn reveal(mut self, rect: impl Fn() -> Option<Rect> + 'static) -> Self {
        self.replace_binding(Prop::Reveal);
        self.bindings
            .push(Binding::reveal(crate::hot::wrap(rect), false));
        self
    }

    /// Requests a caret from the settled layout for a selection gesture.
    /// The binding captures the position to reveal. Its query reads the
    /// bounds after layout while the gesture is current in this app.
    /// Once a live query supplies bounds, its gesture is spent. Delivery can
    /// still retry after reflow or paint. A fresh gesture can request another caret.
    /// With no gesture, the binding reads the rectangle immediately as in
    /// [`Self::reveal`]. Returning no request asks for nothing.
    ///
    /// # Panics
    ///
    /// Propagates a panic from either callback. A fresh request panics if
    /// the UI thread exhausts its 64-bit activation counter.
    ///
    /// ```
    /// use smudge_core::element::GestureOrder;
    /// use smudge_core::geometry::Rect;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let caret = RwSignal::new(None);
    /// let read = caret.clone();
    /// let text = panel().reveal_ordered(move || {
    ///     let (gesture, y) = read.get()?;
    ///     Some((Some(gesture), move || Some(Rect::new(0.0, y, 1.0, y + 20.0))))
    /// }).on_press(move || caret.set(Some((GestureOrder::selection_changed(), 40.0))));
    /// ```
    pub fn reveal_ordered<F>(
        mut self,
        request: impl Fn() -> Option<(Option<GestureOrder>, F)> + 'static,
    ) -> Self
    where
        F: Fn() -> Option<Rect> + 'static,
    {
        self.replace_binding(Prop::Reveal);
        let request = crate::hot::wrap(request);
        self.bindings.push(Binding {
            key: Some(Key::Style(Prop::Reveal)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let Some((gesture, query)) = request() else {
                        return;
                    };
                    let (order, bounds) = if let Some(order) = gesture {
                        let query = crate::hot::wrap(query);
                        (
                            order,
                            crate::tree::RevealCandidate::Measured {
                                caret: true,
                                origin: None,
                                query: Box::new(move |_, _| query()),
                            },
                        )
                    } else {
                        let Some(rect) = query() else { return };
                        (
                            GestureOrder::now(),
                            crate::tree::RevealCandidate::Fixed(rect),
                        )
                    };
                    queue.push(Box::new(move |tree| {
                        tree.stage_ordered_reveal(id, order, bounds)
                    }));
                })
            }),
        });
        self
    }

    /// Requests a scroll to geometry computed from the widget after layout.
    /// The binding reads reactive inputs. For each request it returns a query
    /// that reads the mounted widget in its owner, in content coordinates.
    /// The second argument is the smallest content height of the enclosing
    /// scroll views that can reveal this widget, or infinity if there are none.
    /// The app chooses the newest eligible request before paint, after layout,
    /// focus moves, local scrolls and their handlers settle. A direct request
    /// wins when its mounted widget can accept input and supplies bounds.
    /// If its query returns no bounds, an earlier eligible request can win.
    /// A successful [preparation](RevealOrder::prepare) with a live origin
    /// has already accepted its jump. Missing bounds after acceptance or on
    /// a carried retry end delivery and leave earlier scrolling in place.
    /// Returning no query withdraws the binding's request. Submission spends
    /// the order even if the request is withdrawn or its query finds no bounds.
    /// A newer focus move or reveal in the same app supersedes an older
    /// measured request, even when its destination mounts later. A partially
    /// applied request can continue across paint while more of the target
    /// becomes reachable. If layout changes during delivery, the app
    /// queries the settled bounds before deciding whether to retry.
    /// It ends on delivery, removal, withdrawal, or independent scrolling.
    /// A handled wheel or a pointer focus gesture supersedes an older request.
    /// Reusing its order after a remount cannot repeat the scroll. Capture a
    /// fresh order to reveal the same destination again.
    ///
    /// This binding can accompany [`Self::reveal`].
    ///
    /// # Panics
    ///
    /// Propagates a panic from the request or geometry callback when it runs.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::element::{Element, RevealOrder};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::Widget;
    ///
    /// fn reveal_stop<W: Widget>(
    ///     element: Element<W>,
    ///     stop: RwSignal<Option<(RevealOrder, usize)>>,
    /// ) -> Element<W> {
    ///     element.reveal_measured(move || {
    ///         let (order, index) = stop.get()?;
    ///         Some((order, move |widget: &W, _| widget.stop_rect(index)))
    ///     })
    /// }
    /// ```
    pub fn reveal_measured<F>(
        mut self,
        request: impl Fn() -> Option<(RevealOrder, F)> + 'static,
    ) -> Self
    where
        F: Fn(&W, f32) -> Option<Rect> + 'static,
    {
        self.replace_binding(Prop::MeasuredReveal);
        let request = crate::hot::wrap(request);
        self.bindings.push(Binding {
            key: Some(Key::Style(Prop::MeasuredReveal)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                let mut active = None;
                RenderEffect::new_unwrapped(move || {
                    if let Some((order, query)) = request() {
                        let previous = active.replace(order.gesture);
                        let query = crate::hot::wrap2_ref(query);
                        queue.push(Box::new(move |tree| {
                            if let Some(previous) =
                                previous.filter(|gesture| *gesture != order.gesture)
                            {
                                tree.withdraw_reveal(id, previous);
                            }
                            tree.request_measured_reveal(
                                id,
                                order,
                                Box::new(move |widget, height| {
                                    (widget as &dyn std::any::Any)
                                        .downcast_ref::<W>()
                                        .and_then(|widget| query(widget, height))
                                }),
                            );
                        }));
                    } else if let Some(previous) = active.take() {
                        queue.push(Box::new(move |tree| tree.withdraw_reveal(id, previous)));
                    }
                })
            }),
        });
        self
    }

    /// Reveals a content-relative rectangle in only the nearest scroll view.
    ///
    /// Unlike [`Self::reveal`], this does not scroll enclosing views. Requests
    /// in different scroll views can be applied in the same frame. A hidden
    /// target waits until it is shown. Returning `None` withdraws this node's
    /// unsettled request. A tab strip uses this to reveal its selected tab
    /// without moving the page.
    pub fn reveal_in_nearest_view(mut self, rect: impl Fn() -> Option<Rect> + 'static) -> Self {
        self.replace_binding(Prop::Reveal);
        self.bindings
            .push(Binding::reveal(crate::hot::wrap(rect), true));
        self
    }

    /// Paints outer shadow layers before the node's own fill and content,
    /// in order with the first layer lowest. Each layer uses the largest
    /// corner radius when the node's corners differ. Spread grows the box
    /// and radius before blur, with the radius never below zero.
    ///
    /// Blur is twice the Gaussian standard deviation. It grows paint bounds
    /// and damage by three standard deviations on each side, rounded out.
    /// Changing layers or their theme colors repaints without layout.
    ///
    /// ```
    /// use std::rc::Rc;
    /// use smudge_core::geometry::{Color, Point};
    /// use smudge_core::style::Shadow;
    /// use smudge_core::widget::panel;
    ///
    /// let card = panel().shadows(Rc::<[Shadow]>::from([
    ///     Shadow::new(Point { x: 0.0, y: 2.0 }, 4.0, Color::rgba(0, 0, 0, 70)),
    ///     Shadow::new(Point { x: 0.0, y: 8.0 }, 20.0, Color::rgba(0, 0, 0, 30)),
    /// ]));
    /// ```
    pub fn shadows(self, layers: impl Into<Value<Rc<[Shadow]>>>) -> Self {
        self.paint_value(Prop::Shadows, layers, |paint, layers| {
            paint.shadows = (!layers.is_empty()).then_some(layers)
        })
    }

    /// Paints shadows that the edge of the node casts into it, as into a well or
    /// a pressed button, in order with the first layer lowest. They lie over the
    /// fill and under the border and the content, and never leave the area
    /// inside of the border.
    ///
    /// The offset moves the free area, so a shadow with a positive `y` falls
    /// from the upper edge. Spread makes the free area smaller before blur, and
    /// with it its corner radius. Changing layers repaints without layout. In a
    /// stylesheet these are the `inset` layers of `box-shadow`, and a shadow set
    /// in code takes the place of both kinds.
    ///
    /// ```
    /// use std::rc::Rc;
    /// use smudge_core::geometry::{Color, Point};
    /// use smudge_core::style::Shadow;
    /// use smudge_core::widget::panel;
    ///
    /// let well = panel().inner_shadows(Rc::<[Shadow]>::from([Shadow::new(
    ///     Point { x: 0.0, y: 2.0 },
    ///     6.0,
    ///     Color::rgba(0, 0, 0, 90),
    /// )]));
    /// ```
    pub fn inner_shadows(self, layers: impl Into<Value<Rc<[Shadow]>>>) -> Self {
        self.paint_value(Prop::InnerShadows, layers, |paint, layers| {
            paint.set_inner_shadows(Some(layers))
        })
    }

    /// Sets the fill painted behind the node. This repaints the node without
    /// laying it out again.
    ///
    /// The color can be a [`Color`] or a
    /// [`ColorToken`]. A token resolves against the
    /// theme that is current when the node paints.
    pub fn background(self, color: impl Into<Value<ColorValue>>) -> Self {
        self.paint_value(Prop::Background, color, |paint, color| {
            paint.background = Some(color);
            paint.set_gradient(GradientSlot::Background, None);
        })
    }

    /// Fills the node with a gradient in the place of the color that
    /// [`Element::background`] sets. This repaints the node without laying it
    /// out again.
    ///
    /// ```
    /// use smudge_core::brush::BoxGradient;
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    ///
    /// let sky = BoxGradient::linear(180.0)
    ///     .with_color(Color::rgb(70, 130, 230))
    ///     .with_color(Color::rgb(190, 220, 250));
    /// let card = panel().background_gradient(sky).corner_radius(12.0);
    /// ```
    pub fn background_gradient(self, gradient: impl Into<Value<BoxGradient>>) -> Self {
        self.paint_value(Prop::Background, gradient, |paint, gradient| {
            paint.background = Some(gradient.stand_in());
            paint.set_gradient(GradientSlot::Background, Some(Rc::new(gradient)));
        })
    }

    /// Sets the color of the border whose width [`Element::border`] sets. This
    /// repaints the node without laying it out again.
    ///
    /// The color can be a [`Color`] or a
    /// [`ColorToken`]. A token resolves against the
    /// theme that is current when the node paints.
    pub fn border_color(self, color: impl Into<Value<ColorValue>>) -> Self {
        self.paint_value(Prop::BorderColor, color, |paint, color| {
            paint.border_color = Some(color);
            paint.set_gradient(GradientSlot::Border, None);
        })
    }

    /// Paints the border whose width [`Element::border`] sets with a gradient in
    /// the place of a color. It runs across the whole box of the node.
    pub fn border_gradient(self, gradient: impl Into<Value<BoxGradient>>) -> Self {
        self.paint_value(Prop::BorderColor, gradient, |paint, gradient| {
            paint.border_color = Some(gradient.stand_in());
            paint.set_gradient(GradientSlot::Border, Some(Rc::new(gradient)));
        })
    }

    /// Sets the dash pattern of the border, or `None` for a solid border.
    /// This repaints the node without laying it out again.
    ///
    /// A dashed border strokes one line along the middle of the border
    /// around the rounded border box, through the path's
    /// [`Dash`](crate::path::Dash) rules, so an invalid pattern draws the
    /// border solid. When the sides have different widths, the dashed line
    /// takes the widest side's width all the way round.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::path::Dash;
    /// use smudge_core::widget::panel;
    ///
    /// let drop_zone = panel()
    ///     .border(2.0)
    ///     .border_color(Color::rgb(120, 120, 140))
    ///     .border_dash(Dash::new([6.0, 4.0]))
    ///     .corner_radius(8.0);
    /// ```
    pub fn border_dash(self, dash: impl Into<Value<Option<crate::path::Dash>>>) -> Self {
        self.paint_value(Prop::BorderDash, dash, |paint, dash| {
            paint.border_dash = dash.map(Rc::new)
        })
    }

    /// Sets how the lines the widget draws end, for a widget that follows the
    /// stroke of its style, such as a spinner or a live line. Without it each
    /// shape has ends of its own. This repaints the node without laying it out
    /// again.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::path::LineCap;
    /// use smudge_core::widget::Widget;
    ///
    /// fn square_ends<W: Widget>(shape: Element<W>) -> Element<W> {
    ///     shape.stroke_cap(LineCap::Butt)
    /// }
    /// ```
    pub fn stroke_cap(self, cap: impl Into<Value<LineCap>>) -> Self {
        self.paint_value(Prop::StrokeCap, cap, |paint, cap| {
            paint.stroke_cap = Some(cap)
        })
    }

    /// Sets how the lines the widget draws turn a corner, as
    /// [`Element::stroke_cap`] sets how they end.
    pub fn stroke_join(self, join: impl Into<Value<LineJoin>>) -> Self {
        self.paint_value(Prop::StrokeJoin, join, |paint, join| {
            paint.stroke_join = Some(join)
        })
    }

    /// Sets how wide the lines the widget draws are, in logical pixels, as
    /// [`Element::stroke_cap`] sets how they end. A width that is not finite
    /// and positive draws no line.
    pub fn stroke_width(self, width: impl Into<Value<f32>>) -> Self {
        self.paint_value(Prop::StrokeWidth, width, |paint, width| {
            paint.stroke_width = Some(width)
        })
    }

    /// Sets the text color for this node and its inheriting descendants.
    /// A token resolves in this node's theme. Changing color alone does
    /// not invalidate text measurements.
    pub fn text_color(self, color: impl Into<Value<ColorValue>>) -> Self {
        self.text_value(Prop::TextColor, color, |style, color| {
            style.text.color = Some(color);
            style.paint.set_gradient(GradientSlot::Text, None);
        })
    }

    /// Paints the text of this node with a gradient across its content box in the
    /// place of a color. This is for a label or a rich text itself.
    ///
    /// Descendants do not inherit the gradient. They take
    /// [`BoxGradient::stand_in`] as their text color, and so does everything of
    /// this node that can have only one color.
    pub fn text_gradient(self, gradient: impl Into<Value<BoxGradient>>) -> Self {
        self.text_value(Prop::TextColor, gradient, |style, gradient| {
            style.text.color = Some(gradient.stand_in());
            style
                .paint
                .set_gradient(GradientSlot::Text, Some(Rc::new(gradient)));
        })
    }

    /// Sets a family or an ordered list of fallback families to inherit.
    ///
    /// ```
    /// use smudge_core::style::{FontFamilies, FontFamily};
    /// use smudge_core::widget::panel;
    ///
    /// let families = FontFamilies::from([FontFamily::named("Example"), FontFamily::SansSerif]);
    /// let article = panel().font_family(families);
    /// ```
    pub fn font_family<T: Into<FontFamilies> + 'static>(self, family: impl Into<Value<T>>) -> Self {
        self.text_value(Prop::FontFamily, family, |style, family| {
            style.text.family = Some(family.into())
        })
    }

    /// Sets the inherited font size. A number is in logical pixels.
    /// An `em` length is relative to the parent's computed size. Other
    /// units besides `px` and `em` inherit unchanged.
    ///
    /// Where the system lets the person choose how large text is, the text shows
    /// at the size that [`text_scale`](crate::text::text_scale) makes of it.
    pub fn font_size(self, size: impl Into<FontSize>) -> Self {
        self.text_value(Prop::FontSize, size.into().0, Style::set_size)
    }

    /// Sets the inherited font weight. Regular is 400 and bold is 700.
    pub fn font_weight(self, weight: impl Into<Value<u16>>) -> Self {
        self.text_value(Prop::FontWeight, weight, |style, weight| {
            style.text.weight = Some(weight)
        })
    }

    /// Sets whether this node and its inheriting descendants use italic text.
    pub fn italic(self, italic: impl Into<Value<bool>>) -> Self {
        self.text_value(Prop::Italic, italic, |style, italic| {
            style.text.italic = Some(italic)
        })
    }

    /// Sets the inherited line height as a multiple of the font size.
    pub fn line_height(self, height: impl Into<Value<f32>>) -> Self {
        self.text_value(Prop::LineHeight, height, |style, height| {
            style.text.line_height = Some(height)
        })
    }

    /// Sets the inherited space added after each letter, in logical pixels or
    /// as a share of this node's font size. A negative one draws the letters
    /// closer together.
    ///
    /// ```
    /// use smudge_core::style::Length;
    /// use smudge_core::widget::panel;
    ///
    /// let heading = panel().letter_spacing(Length::Em(0.08));
    /// ```
    pub fn letter_spacing(self, space: impl Into<Value<Length>>) -> Self {
        self.text_value(Prop::LetterSpacing, space, |style, space| {
            style.set_letter_spacing(Some(space))
        })
    }

    /// Sets where the lines of the text sit in a box wider than they are.
    ///
    /// Descendants inherit it, except controls such as buttons, menus,
    /// dropdowns, tables, text fields, code views and diff views, which take it
    /// only from a builder or a stylesheet rule of their own. A label is as
    /// wide as its text in a row, so give it the width to spare with
    /// [`Element::grow`], or place it with [`Element::justify_content`] on the
    /// row, which is also how a button centers its caption. A change repaints
    /// the text without measuring it again.
    ///
    /// ```
    /// use smudge_core::style::TextAlign;
    /// use smudge_core::widget::panel;
    ///
    /// let card = panel().text_align(TextAlign::Center);
    /// ```
    pub fn text_align(self, align: impl Into<Value<TextAlign>>) -> Self {
        self.text_value(Prop::TextAlign, align, |style, align| {
            style.text.align = Some(align)
        })
    }

    /// Sets whether the node's text draws an underline, in its text color.
    /// This repaints the node without laying it out again.
    ///
    /// A label reads it and underlines its own text; a rich text paragraph
    /// underlines only its link spans, and widgets without text ignore it.
    pub fn underline(self, underline: impl Into<Value<bool>>) -> Self {
        self.paint_value(Prop::Underline, underline, |paint, underline| {
            paint.underline = underline
        })
    }

    /// Sets whether a line runs through the node's text, in its text color, as
    /// for a price that no longer counts. This repaints the node without laying
    /// it out again.
    ///
    /// A label reads it. A rich text paragraph strikes out single spans instead,
    /// and widgets without text ignore it. Like
    /// [`underline`](Element::underline), it takes the place of the
    /// `text-decoration` of a stylesheet, which sets both lines.
    pub fn strikethrough(self, strikethrough: impl Into<Value<bool>>) -> Self {
        self.paint_value(
            Prop::Strikethrough,
            strikethrough,
            |paint, strikethrough| paint.strikethrough = strikethrough,
        )
    }

    /// Sets the corner radius of the background and the border, the same on all
    /// four corners. An image widget rounds the pixels it paints by the same
    /// radius. This repaints the node without laying it out again.
    ///
    /// The radius can be an [`f32`] or a
    /// [`RadiusToken`]. A token resolves against
    /// the theme that is current when the node paints.
    pub fn corner_radius(self, radius: impl Into<Value<RadiusValue>>) -> Self {
        self.paint_value(Prop::Radius, radius, |paint, radius| {
            paint.corner_radius = CornerValues::all(radius);
        })
    }

    /// Sets the radius of each corner of the background and the border on
    /// its own, such as a card whose top corners are square under a header.
    /// An image widget rounds the pixels it paints by the same radii. This
    /// repaints the node without laying it out again.
    ///
    /// The radii can be a [`Corners`] of [`f32`] values, a [`CornerRadii`]
    /// that names a [`RadiusToken`] for any corner, or a closure returning a
    /// [`CornerRadii`]. A token resolves against the theme that is current
    /// when the node paints.
    /// Logical corner names resolve in this node’s writing direction.
    ///
    /// ```
    /// use smudge_core::geometry::Corners;
    /// use smudge_core::theme::{CornerRadii, RadiusToken};
    /// use smudge_core::widget::panel;
    ///
    /// let footer = panel().corner_radii(Corners {
    ///     top_left: 0.0,
    ///     top_right: 0.0,
    ///     bottom_right: 8.0,
    ///     bottom_left: 8.0,
    /// });
    /// let tab = panel().corner_radii(CornerRadii {
    ///     top_left: RadiusToken::MEDIUM.into(),
    ///     top_right: RadiusToken::MEDIUM.into(),
    ///     ..CornerRadii::default()
    /// });
    /// ```
    pub fn corner_radii<T: Into<CornerValues> + 'static>(self, radii: impl Into<Value<T>>) -> Self {
        self.paint_value(Prop::Radius, radii, |paint, radii| {
            paint.corner_radius = radii.into();
        })
    }

    /// Sets how opaque the node and everything under it draw, from 0.0 to
    /// 1.0, the default. The subtree is drawn as one group and blended at
    /// this opacity, so overlapping children do not show through each
    /// other. A node at 0.0 draws nothing but still takes part in layout
    /// and hit testing. A value outside the range draws at its nearest end,
    /// and one that is not a number draws as usual. This repaints the node
    /// without laying it out again, and a
    /// [`transition`](Element::transition) moves it like a color.
    ///
    /// ```
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let faded = panel().width(px(80.0)).height(px(24.0)).opacity(0.5);
    /// ```
    pub fn opacity(self, opacity: impl Into<Value<f32>>) -> Self {
        self.paint_value(Prop::Opacity, opacity, |paint, opacity| {
            paint.opacity = opacity;
        })
    }

    /// Rotates, scales, skews or moves the node and everything in it.
    ///
    /// The layout does not change, so the nodes around it stay where they are
    /// and the node may be drawn over them. The pointer finds the node where it
    /// is drawn, and the handlers in it hear places in its own coordinates. A
    /// scroll view and any other parent that clips cuts it off as usual. The
    /// menus and tooltips that the node opens stay upright and go beside it.
    ///
    /// A [`transition`](Element::transition) moves it from one transform to the
    /// next, each of its parts on its own, so a rotation from 0 to 360 degrees
    /// goes all the way around. Neither that nor a value that a signal changes
    /// lays anything out. The first transform of a node gives it coordinates of
    /// its own, which it keeps. From then on what it holds is painted also where
    /// it lies outside of the window.
    ///
    /// ```
    /// use smudge_core::animation::Spring;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::transform::Transform;
    /// use smudge_core::widget::panel;
    ///
    /// let open = RwSignal::new(false);
    /// let arrow = panel()
    ///     .transform(move || Transform::new().rotate(if open.get() { 90.0 } else { 0.0 }))
    ///     .transition(Spring::SNAPPY);
    /// ```
    pub fn transform(self, transform: impl Into<Value<Transform>>) -> Self {
        self.paint_value(Prop::Transform, transform, |paint, transform| {
            paint.set_transform(Some(transform));
        })
    }

    /// Sets the point that [`Element::transform`] leaves in place, in percent of
    /// the width and the height of the node from its top left corner. Without
    /// it, that is the center, which is `(50.0, 50.0)`.
    ///
    /// ```
    /// use smudge_core::transform::Transform;
    /// use smudge_core::widget::panel;
    ///
    /// let sign = panel()
    ///     .transform(Transform::new().rotate(8.0))
    ///     .transform_origin((0.0, 0.0));
    /// ```
    pub fn transform_origin(self, origin: impl Into<Value<(f32, f32)>>) -> Self {
        self.paint_value(Prop::TransformOrigin, origin, |paint, (x, y)| {
            paint.set_transform_origin(Some(Point {
                x: x / 100.0,
                y: y / 100.0,
            }));
        })
    }

    /// Blurs the node and everything in it, or changes their colors.
    ///
    /// The layout and the pointer do not change. A blur reaches past the node,
    /// and a parent that clips cuts it off. It goes with a
    /// [`transform`](Element::transform), and the [`opacity`](Element::opacity)
    /// applies to the finished picture. Menus and tooltips that the node opens
    /// are not filtered.
    ///
    /// A [`transition`](Element::transition) moves it from one filter to the
    /// next. Every frame that draws a part of the node filters that part again,
    /// so a large blur on something that changes all the time costs the most.
    ///
    /// ```
    /// use smudge_core::filter::Filter;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let locked = RwSignal::new(true);
    /// let page = panel().filter(move || {
    ///     let filter = Filter::new();
    ///     if locked.get() { filter.blur(8.0) } else { filter }
    /// });
    /// ```
    pub fn filter(self, filter: impl Into<Value<Filter>>) -> Self {
        self.paint_value(Prop::Filter, filter, |paint, filter| {
            paint.set_filter(Some(filter));
        })
    }

    /// Blurs what lies behind the node, or changes its colors, as frosted glass
    /// does.
    ///
    /// Behind the node is everything that is drawn before it in the same window,
    /// also what lies outside of its parent. The filtered picture fills the box
    /// of the node up to its rounded corners, and the background of the node
    /// goes over it, so give it a translucent one. It is left out in a node that
    /// has a [`filter`](Element::filter) around it or itself, and it does not see
    /// what lies behind the window or behind a popup with a window of its own.
    ///
    /// A [`transition`](Element::transition) moves it from one filter to the
    /// next. When something behind the node changes, that part is filtered
    /// again, so it costs the most over something that moves all the time.
    ///
    /// ```
    /// use smudge_core::filter::Filter;
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    ///
    /// let glass = panel()
    ///     .corner_radius(12.0)
    ///     .background(Color::rgba(255, 255, 255, 140))
    ///     .backdrop_filter(Filter::new().blur(12.0).saturate(1.4));
    /// # let _ = glass;
    /// ```
    pub fn backdrop_filter(self, filter: impl Into<Value<Filter>>) -> Self {
        self.paint_value(Prop::BackdropFilter, filter, |paint, filter| {
            paint.set_backdrop_filter(Some(filter));
        })
    }

    /// Sets how opaque the element is drawn while `opacity` returns a number,
    /// as [`Element::opacity`] does, and leaves it to the stylesheets
    /// otherwise.
    #[doc(hidden)]
    pub fn opacity_while(mut self, opacity: impl Fn() -> Option<f32> + 'static) -> Self {
        self.drop_bindings(Key::Style(Prop::Opacity));
        self.bindings.push(Binding {
            key: Some(Key::Style(Prop::Opacity)),
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                let previous = Cell::new(None);
                RenderEffect::new_unwrapped(move || {
                    let opacity = opacity();
                    if previous.replace(opacity) != opacity {
                        queue.push(Box::new(move |tree| tree.apply_opacity(id, opacity)));
                    }
                })
            }),
        });
        self
    }

    /// Records a patch built by `build` into one slot of the element's
    /// variants.
    fn variant(
        mut self,
        select: impl FnOnce(&mut Variants) -> &mut Option<StylePatch>,
        build: impl FnOnce(PatchBuilder) -> PatchBuilder,
    ) -> Self {
        let builder = build(PatchBuilder::default());
        let variants = self.variants.get_or_insert_with(Variants::default);
        *select(variants) = Some(builder.patch());
        self
    }

    /// Applies a patch while the node is in the hovered chain, which is the
    /// node under the pointer that can respond and its ancestors.
    ///
    /// The closure records static values into a [`PatchBuilder`]; a reactive
    /// value has no place in a patch, so the patch methods take plain values.
    /// While the pointer is over the node the patch overrides the fields it
    /// sets, and when the pointer leaves, the base style stands again. A hover
    /// patch makes the node a hover target without making it take presses.
    ///
    /// A change of hover re-resolves the style: a patch that touches only
    /// paint properties repaints the node, one that touches layout
    /// properties lays it out again. Hover also follows a layout that moves
    /// nodes under a resting pointer, except that a layout never takes the
    /// hover away from a node whose hover patch changes its layout: such a
    /// patch can move the node off the pointer, and the node then stays
    /// hovered until the pointer moves, instead of flickering.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    ///
    /// let card = panel()
    ///     .background(Color::rgb(50, 50, 50))
    ///     .hover(|p| p.background(Color::rgb(70, 70, 70)));
    /// ```
    pub fn hover(self, patch: impl FnOnce(PatchBuilder) -> PatchBuilder) -> Self {
        self.variant(|variants| &mut variants.hovered, patch)
    }

    /// Applies a patch while the node holds the keyboard focus and the focus
    /// last moved by keyboard navigation.
    ///
    /// The focus a press moved draws no focus style, so a ring follows Tab and
    /// not a mouse click. Everything else works as
    /// [`hover`](Element::hover) does.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let field = panel()
    ///     .width(px(120.0))
    ///     .height(px(24.0))
    ///     .focusable()
    ///     .focused(|p| p.border(1.0).border_color(Color::rgb(0, 120, 215)));
    /// ```
    pub fn focused(self, patch: impl FnOnce(PatchBuilder) -> PatchBuilder) -> Self {
        self.variant(|variants| &mut variants.focused, patch)
    }

    /// Applies a patch while a primary press is held on the node.
    ///
    /// Everything works as [`hover`](Element::hover) does; the pressed state
    /// starts when the button goes down on the node and ends when it is
    /// released.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    ///
    /// let button = panel()
    ///     .background(Color::rgb(50, 50, 50))
    ///     .pressed(|p| p.background(Color::rgb(30, 30, 30)));
    /// ```
    pub fn pressed(self, patch: impl FnOnce(PatchBuilder) -> PatchBuilder) -> Self {
        self.variant(|variants| &mut variants.pressed, patch)
    }

    /// Applies a patch while a drag whose payload the node accepts is held
    /// over it.
    ///
    /// The state starts when a drag that began on a
    /// [`drag_source`](Element::drag_source) moves over the node, and only
    /// while [`drop_target`](Element::drop_target) accepts its payload, so
    /// a folder highlights for a file but not for a color. It wins over
    /// the hovered one and loses to the invalid, focused, pressed and
    /// disabled ones, the same order the other states keep. Everything
    /// else works as [`hover`](Element::hover) does.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    ///
    /// let folder = panel()
    ///     .background(Color::rgb(50, 50, 50))
    ///     .drop_style(|p| p.background(Color::rgb(70, 90, 70)));
    /// ```
    pub fn drop_style(self, patch: impl FnOnce(PatchBuilder) -> PatchBuilder) -> Self {
        self.variant(|variants| &mut variants.drop, patch)
    }

    /// Applies a patch while the node is disabled.
    ///
    /// The patch wins over every other state, so a disabled control keeps its
    /// switched-off look while it is hovered or pressed. Everything else
    /// works as [`hover`](Element::hover) does.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    ///
    /// let button = panel()
    ///     .background(Color::rgb(50, 50, 50))
    ///     .disabled_style(|p| p.background(Color::rgb(35, 35, 35)));
    /// ```
    pub fn disabled_style(self, patch: impl FnOnce(PatchBuilder) -> PatchBuilder) -> Self {
        self.variant(|variants| &mut variants.disabled, patch)
    }

    /// Declares how the node looks while it holds a value the app rejects,
    /// as [`invalid`](Self::invalid) sets.
    ///
    /// The patch applies over the hovered one, so an invalid field keeps its
    /// error look while the pointer is over it, and under the focused,
    /// pressed and disabled ones, so a focus ring still shows on it for a
    /// keyboard user and a disabled field looks disabled. A later
    /// call replaces an earlier one, as a widget's own look is replaced by
    /// the app's.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::theme::ColorToken;
    /// use smudge_core::widget::panel;
    ///
    /// let wrong = RwSignal::new(true);
    /// let field = panel()
    ///     .border(1.0)
    ///     .border_color(ColorToken::BORDER)
    ///     .invalid(move || wrong.get())
    ///     .invalid_style(|p| p.border_color(ColorToken::ERROR));
    /// ```
    pub fn invalid_style(self, patch: impl FnOnce(PatchBuilder) -> PatchBuilder) -> Self {
        self.variant(|variants| &mut variants.invalid, patch)
    }

    /// Runs `handler` when the primary button is released over the node after
    /// a press that started on it.
    ///
    /// The press is captured: between the press and the release the node keeps
    /// the pointer even when it moves away, and the handler runs only when the
    /// release happens over the node again. A press released elsewhere runs
    /// nothing.
    ///
    /// ```
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Point, Size};
    /// use smudge_core::input::{InputEvent, PointerButton};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let presses = Rc::new(Cell::new(0u32));
    /// let counted = Rc::clone(&presses);
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 100.0,
    ///             height: 60.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     move || {
    ///         panel().width(px(40.0)).height(px(20.0)).on_press(move || {
    ///             counted.set(counted.get() + 1);
    ///         })
    ///     },
    /// );
    /// app.frame();
    ///
    /// let corner = Point { x: 10.0, y: 5.0 };
    /// app.handle_event(InputEvent::pointer_moved(corner));
    /// app.handle_event(InputEvent::pointer_down(corner, PointerButton::Primary));
    /// app.handle_event(InputEvent::pointer_up(corner, PointerButton::Primary));
    /// assert_eq!(presses.get(), 1);
    /// ```
    pub fn on_press(mut self, handler: impl FnMut() + 'static) -> Self {
        self.handlers.on_press = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Runs `handler` when the node enters (`true`) or leaves (`false`) the
    /// hovered chain.
    ///
    /// The hovered chain is the nearest enabled node under the pointer that can
    /// respond and its enabled ancestors. Disabling a member makes it leave.
    /// Re-enabling it can make it enter without a pointer move. A press holds
    /// hover until release. The handler runs inside the node's owner, so it can
    /// write the signals the element's bindings read.
    pub fn on_hover(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        self.handlers.on_hover = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the primary pointer button is pressed on the node.
    ///
    /// The position is in logical pixels, relative to the top left of the
    /// node's rectangle, so it does not depend on where layout or a scroll
    /// view put the node. Other buttons do not run it.
    pub fn on_pointer_down(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        self.handlers.on_pointer_down = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when any pointer button is pressed on the node or on a
    /// descendant, with the button, the position relative to the top left of
    /// the node's rectangle, and the keyboard modifiers held.
    ///
    /// The press goes to the deepest node under the pointer and then to its
    /// ancestors, deepest first, until a handler returns
    /// [`Handled::Yes`]. That node takes the press: it hears every move
    /// through [`on_button_move`](Self::on_button_move) and the release
    /// through [`on_button_up`](Self::on_button_up), wherever the pointer
    /// goes, until the button comes up. A middle drag pans a view this way.
    ///
    /// It runs for the primary button too, before what a primary press runs
    /// today, which taking the press does not stop: the primary press still
    /// focuses, presses and drags as it would. Other buttons take no focus
    /// and start no selection. A secondary press that no handler takes asks
    /// for the context menu, as [`on_context_menu`](Self::on_context_menu)
    /// describes.
    ///
    /// ```
    /// use smudge_core::input::{Handled, PointerButton};
    /// use smudge_core::widget::panel;
    ///
    /// let view = panel().on_button_down(|event| {
    ///     if event.button == PointerButton::Middle {
    ///         Handled::Yes
    ///     } else {
    ///         Handled::No
    ///     }
    /// });
    /// ```
    pub fn on_button_down(mut self, handler: impl FnMut(ButtonEvent) -> Handled + 'static) -> Self {
        self.handlers.on_button_down = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` on every pointer move while a button press that the
    /// node took through [`on_button_down`](Self::on_button_down) is held,
    /// with the position relative to the top left of the node's rectangle,
    /// which can lie outside it.
    pub fn on_button_move(mut self, handler: impl FnMut(ButtonEvent) + 'static) -> Self {
        self.handlers.on_button_move = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the button of a press that the node took through
    /// [`on_button_down`](Self::on_button_down) is released, wherever the
    /// pointer is.
    ///
    /// A finger or another pointer that the system takes away releases
    /// nothing, so a node that keeps state while a button is held clears it
    /// in [`on_pointer_cancel`](Self::on_pointer_cancel) as well.
    pub fn on_button_up(mut self, handler: impl FnMut(ButtonEvent) + 'static) -> Self {
        self.handlers.on_button_up = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the node's context menu is asked for, with the
    /// point to open it at, relative to the top left of the node's
    /// rectangle.
    ///
    /// A secondary press on the node or on a descendant asks for it at the
    /// pointer, unless a button handler took the press. So does a finger that
    /// rests there for half a second. Over a
    /// [`drag_source`](Self::drag_source) inside the node, the menu waits
    /// until that finger is lifted, and a finger that moves on drags the
    /// source instead. The context menu key
    /// and Shift+F10 ask for it at the top left of the focused node, while
    /// the node or a descendant holds the focus and no key handler took the
    /// key. The nearest node with a context menu hears it, and its ancestors
    /// do not. A disabled or hidden node hears nothing.
    ///
    /// ```
    /// use smudge_core::widget::panel;
    ///
    /// let row = panel().focusable().on_context_menu(|at| {
    ///     let _ = at;
    /// });
    /// ```
    pub fn on_context_menu(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        self.handlers.on_context_menu = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` with the pointer's position relative to the top left of
    /// the node's content box, inside its border and padding, while a primary
    /// press that a node took is held, and the node is the deepest one under
    /// the pointer that sets this handler or
    /// [`on_drag_leave`](Self::on_drag_leave). A node that sets only the
    /// leave still takes the hover, so it hears no positions and keeps an
    /// outer node with this handler from hearing them while the pointer is
    /// over it.
    ///
    /// It runs when the press begins, before the pressed node's
    /// [`on_pointer_down`](Self::on_pointer_down), on every move while the
    /// press is held, before the pressed node's
    /// [`on_pointer_move`](Self::on_pointer_move), and again when a frame
    /// moves content under a pointer that stays still inside the window,
    /// as a scroll does.
    /// When nothing that sets it lies under the pointer, as when a drag left
    /// the scroll view it began in, the pointer is moved into the visible area
    /// the press began over first, so the content at that area's edge hears
    /// it. That area is the visible part of the nearest scroll container
    /// around where the press began, inside its border, as it is when the
    /// handler runs. A delivery that would repeat the last one, to the same
    /// node at the same position, is skipped, unless the fallback area
    /// delivers it after the pointer left every node that listens, which
    /// runs the leave the pointer owes first. Setting it does not make the
    /// node take presses or hover: a paragraph uses it to tell which
    /// character a drag that another node owns is over.
    pub fn on_drag_over(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        let drag_over = self.handlers.drag_over.get_or_insert_with(Default::default);
        drag_over.over = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when a held press's drag-over leaves this node, which
    /// is the deepest node under the pointer that sets
    /// [`on_drag_over`](Self::on_drag_over) or this handler. A node that sets
    /// only this handler takes the hover the same way, so it hears the leave
    /// but never the positions, and an outer node with `on_drag_over` stops
    /// hearing them while the pointer is over this node.
    ///
    /// The leave runs when the drag's hover moves onto another node that
    /// sets it, when the pointer is over none, even while the fallback
    /// area keeps delivering overs at its edge, and when the pointer
    /// leaves the window while the drag waits outside it. Every over the
    /// drag-over delivers is closed by one leave, so no hover outlives the
    /// drag: one that ends, by a release, an Escape or a press taken away,
    /// runs the leave of its last over before the drop or the end the
    /// handlers of the drag hear. Like
    /// [`on_drag_over`](Self::on_drag_over), it takes no part in hit
    /// testing: setting it does not make the node respond to the pointer.
    pub fn on_drag_leave(mut self, handler: impl FnMut() + 'static) -> Self {
        let drag_over = self.handlers.drag_over.get_or_insert_with(Default::default);
        drag_over.leave = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Runs `handler` while files from outside the window hover over the
    /// node.
    ///
    /// It hears the dropped-file values when they enter the node and on every
    /// report the platform makes while they stay over it, so a list of
    /// files that grows reaches it too, and `None` when they leave it or
    /// the drag that carries them is cancelled. The node that hears a hover
    /// is the deepest one under the pointer that sets the handler, and a
    /// hover moving from one node to another tells the first `None` before
    /// it tells the second the files. Like
    /// [`on_drag_over`](Self::on_drag_over), it takes no
    /// part in hit testing: setting it does not make the node respond to
    /// the pointer.
    ///
    /// A [`FileDropped`](crate::input::InputEvent::FileDropped) event ends
    /// the hover even when no zone handles the drop. If still present, the
    /// previous hover handler hears `None` before any
    /// [`on_file_drop`](Self::on_file_drop) handler receives the files.
    pub fn on_file_hover(mut self, handler: impl FnMut(Option<&[DroppedFile]>) + 'static) -> Self {
        let file = self.handlers.file.get_or_insert_with(Default::default);
        file.hover = Some(Box::new(crate::hot::wrap1_opt_ref_mut(handler)));
        self
    }

    /// Runs `handler` when files from outside the window are dropped on the
    /// node.
    ///
    /// It hears the dropped-file values and the position relative to the top left
    /// of the node's rectangle. The node that receives a drop is the deepest
    /// one under the position that sets the handler, so a zone inside a zone
    /// takes the drop and the one around it hears nothing. Like
    /// [`on_drag_over`](Self::on_drag_over), it takes no
    /// part in hit testing: setting it does not make the node respond to
    /// the pointer.
    pub fn on_file_drop(mut self, handler: impl FnMut(&[DroppedFile], Point) + 'static) -> Self {
        let file = self.handlers.file.get_or_insert_with(Default::default);
        file.drop = Some(Box::new(crate::hot::wrap2_ref_mut(handler)));
        self
    }

    /// Runs `handler` with `true` while text or links from another program hover over the
    /// node, on every report of the platform, and with `false` once they left it, were
    /// dropped or the drag ended.
    ///
    /// The node that hears it is the deepest enabled one under the pointer that sets the
    /// handler. Setting it does not make the node respond to the pointer. What
    /// carries files is no text, so [`on_file_hover`](Self::on_file_hover) hears that.
    pub fn on_text_hover(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        let file = self.handlers.file.get_or_insert_with(Default::default);
        file.text_hover = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when another program drops text or links on the node, with them and
    /// the position relative to the top left of the node's rectangle.
    ///
    /// The deepest enabled node under the position that sets the handler receives the
    /// drop. Setting it does not make the node respond to the pointer. A drag that
    /// carries files besides its text drops the files, which
    /// [`on_file_drop`](Self::on_file_drop) receives.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::reactive::prelude::*;
    /// use smudge_core::widget::panel;
    ///
    /// let links = RwSignal::new(Vec::new());
    /// panel().on_text_drop(move |dropped, _at| {
    ///     links.update(|links| links.extend_from_slice(dropped.links()));
    /// });
    /// ```
    pub fn on_text_drop(mut self, handler: impl FnMut(&DroppedText, Point) + 'static) -> Self {
        let file = self.handlers.file.get_or_insert_with(Default::default);
        file.text_drop = Some(Box::new(crate::hot::wrap2_ref_mut(handler)));
        self
    }

    /// Runs `handler` while a primary press is held, when
    /// the press began over this node or one of its descendants inside its
    /// rectangle, and once more when the press ends.
    ///
    /// Each move arrives as [`Drag::Moved`](crate::input::Drag::Moved) with
    /// the position relative to the top left of the node's rectangle, which
    /// lies outside the node when the pointer left it. The observers hear a
    /// move deepest first, before the pressed node's
    /// [`on_pointer_move`](Self::on_pointer_move), and one that returns
    /// [`Handled::Yes`] keeps it from the ones around it, which hear
    /// [`Drag::Taken`](crate::input::Drag::Taken) instead. A disabled or
    /// hidden observer skips the moves. The release, or a press taken away,
    /// arrives as
    /// [`Drag::Ended`](crate::input::Drag::Ended) at every observer that
    /// still exists, even one disabled or hidden meanwhile, and even when the
    /// node that took the press went away. Setting it does not make the node
    /// take presses or hover: a scroll view uses it to scroll while a drag
    /// that began inside it is held past its edge, and the innermost view
    /// that can still scroll that way takes the move.
    pub fn on_drag(
        mut self,
        handler: impl FnMut(crate::input::Drag) -> crate::input::Handled + 'static,
    ) -> Self {
        self.handlers.drag_delta = false;
        self.handlers.on_drag = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Like [`Self::on_drag`], but a move reports its displacement from the
    /// original press in window logical pixels, not a node-local position.
    /// Use it when the drag can resize, scroll, or otherwise move the node.
    /// Replaces a previously set [`Self::on_drag`] handler.
    pub fn on_drag_delta(
        mut self,
        handler: impl FnMut(crate::input::Drag) -> crate::input::Handled + 'static,
    ) -> Self {
        self.handlers.drag_delta = true;
        self.handlers.on_drag = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Offers this node the primary drag that began in its rectangle once
    /// the pointer has moved at least four logical pixels. Return
    /// [`Handled::Yes`] to claim it and cancel a captured descendant's
    /// click. This does not take the move from other drag observers.
    ///
    /// The offer runs after this node's [`Self::on_drag`] handler, if no
    /// deeper node took the move. It repeats on eligible moves until a node
    /// claims the gesture or the press ends. In-app drag sources and primary
    /// button holds take priority. Setting this does not take presses.
    pub fn on_drag_claim(mut self, handler: impl FnMut() -> Handled + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.drag_claim = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Keeps this node's captured primary drag from being claimed by an ancestor.
    ///
    /// Other drag observers still receive moves, so a scroll view can
    /// autoscroll while this node handles the drag. This does not take presses
    /// by itself. Use it for controls that need their captured pointer moves,
    /// such as an editor extending a selection.
    ///
    /// A finger that drags on the node drags it along every axis and scrolls
    /// nothing around it, unless the node has
    /// [`on_long_press`](Self::on_long_press), which such a drag then waits
    /// for.
    pub fn keep_pointer_drag(mut self) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.keep_pointer_drag = true;
        self
    }

    /// Keeps the node at `edge` of the scroll view around it while its parent is
    /// in view, such as the header of a section above the rows that scroll.
    ///
    /// The node scrolls with its siblings until it would leave the view at that
    /// edge. There it stays, until the far edge of its parent pushes it out, so
    /// the header of the next section takes its place. Give each section a
    /// parent of its own for that. A node right in the scroll view stays to the
    /// end. It keeps its place in the layout, and where it lies then is also
    /// where it takes the pointer and where a screen reader finds it. A focused
    /// row scrolls into the part of the view that such a node leaves free.
    ///
    /// The nearest scroll view counts, along whatever axis it scrolls. The
    /// sticky children of a node paint above their siblings there, so give them
    /// a background. The Tab order and the order for a screen reader stay those
    /// of the children. Outside a scroll view, and on an absolutely positioned
    /// node, this does nothing.
    ///
    /// ```
    /// use smudge_core::style::{Edge, Overflow, px};
    /// use smudge_core::theme::ColorToken;
    /// use smudge_core::widget::panel;
    ///
    /// let header = panel().height(px(24.0)).background(ColorToken::SURFACE);
    /// let section = panel()
    ///     .column()
    ///     .child(header.sticky(Edge::Top))
    ///     .child(panel().height(px(400.0)));
    /// let view = panel().column().overflow(Overflow::Scroll).child(section);
    /// ```
    pub fn sticky(mut self, edge: crate::style::Edge) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.sticky = Some(crate::tree::sticky::Sticky::new(edge));
        self
    }

    /// Leaves fingers to what lies below the node, as if the node and its
    /// descendants were not there. A mouse and a pen still reach them.
    #[doc(hidden)]
    pub fn passes_fingers(mut self) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.passes_fingers = true;
        self
    }

    /// Leaves a mouse and a pen to what lies below the node, as if the node
    /// and its descendants were not there. Fingers still reach them.
    #[doc(hidden)]
    pub fn only_fingers(mut self) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.only_fingers = true;
        self
    }

    /// Runs `handler` with the size that layout gave the node before it
    /// rounded the edges to whole pixels, whenever that size changes.
    ///
    /// The rounded size also depends on where the node starts, so a handler
    /// of [`on_layout`](Self::on_layout) that moves the node by its size can
    /// change that size again without end. This size stays the same wherever
    /// the node lies.
    #[doc(hidden)]
    pub fn on_exact_size(mut self, handler: impl FnMut(Size) + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.on_exact_size = Some(crate::tree::interaction::ExactSize {
            heard: Size::default(),
            handler: Box::new(crate::hot::wrap1_mut(handler)),
        });
        self
    }

    /// Makes a `height` and a `min-height` in pixels as much higher as the
    /// person wants body text larger, wherever they come from. This suits a
    /// box around one line of text whose height a stylesheet sets.
    #[doc(hidden)]
    pub fn height_follows_text(mut self) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.height_follows_text = true;
        self
    }

    /// Records where a primary press began for the closest enclosing
    /// [`Self::on_drag_claim`] observer.
    ///
    /// At the press, the deepest origin handler under the pointer runs.
    /// In a gap, the handler on the nearest visible origin runs instead.
    /// The position is relative to the node's content box and is clamped
    /// to the visible rectangle for a press in a gap. This does not affect
    /// press routing or later [`Self::on_drag_over`] deliveries.
    pub fn on_drag_origin(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        let drag_over = self.handlers.drag_over.get_or_insert_with(Default::default);
        drag_over.origin = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Makes the node the source of a drag that carries what `payload`
    /// builds.
    ///
    /// A press on the node that moves four logical pixels while it is held
    /// becomes a drag: the payload is built once then, and the pointer now
    /// carries it until a release, Escape, another press or the loss of the
    /// window's input focus ends the drag. A release before that is a plain
    /// press, so a drag source still hears
    /// [`on_press`](Self::on_press) from a click. The payload type decides
    /// what takes the drag: a [`drop_target`](Self::drop_target) of the same
    /// type hears it, and one of another type lets it pass. The source hears
    /// how the drag ended through [`on_drag_end`](Self::on_drag_end).
    ///
    /// While the drag is in the air, a preview follows the pointer: what
    /// [`drag_preview`](Self::drag_preview) builds, or the surface the node
    /// resolves to when it sets none. Set this builder once: calling it
    /// again mounts a second preview. The node takes presses, so a drag
    /// source inside a list row keeps the presses of the row from reaching
    /// the row.
    ///
    /// ```
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let file = panel()
    ///     .width(px(80.0))
    ///     .height(px(20.0))
    ///     .drag_source(|| "report.pdf".to_string());
    /// ```
    pub fn drag_source<T: 'static>(mut self, payload: impl Fn() -> T + 'static) -> Self {
        let payload = crate::hot::wrap(payload);
        let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
        dnd.source = Some(Box::new(move || Rc::new(payload())));
        let (open, at, surface) = (
            dnd.preview_open.get_or_insert_with(|| RwSignal::new(false)),
            dnd.preview_at
                .get_or_insert_with(|| RwSignal::new(Point::default())),
            dnd.preview_surface.get_or_insert_with(|| {
                RwSignal::new(crate::tree::interaction::PreviewSurface {
                    background: crate::theme::ColorValue::Token(crate::theme::ColorToken::SURFACE),
                    corners: crate::theme::CornerRadii::default(),
                    size: crate::geometry::Size::default(),
                })
            }),
        );
        let (open, at, surface) = (open.clone(), at.clone(), surface.clone());
        let preview = dnd
            .preview
            .get_or_insert_with(|| Rc::new(RefCell::new(None)))
            .clone();
        let build = Rc::new(move || match preview.borrow().clone() {
            Some(preview) => preview(),
            None => {
                let surface = surface.get();
                crate::widget::panel()
                    .width(crate::style::px(surface.size.width))
                    .height(crate::style::px(surface.size.height))
                    .background(surface.background)
                    .corner_radii(surface.corners)
                    .opacity(0.6)
                    .into_any()
            }
        });
        self.with_overlay(
            open,
            Value::Dynamic(Rc::new(move || Placement::At(at.get()))),
            build,
            [true, false],
            Layer::Dialog,
        )
    }

    /// Builds the element shown at the pointer while a drag of the node is
    /// in the air.
    ///
    /// The build runs once when the drag leaves the node, and the element it
    /// builds is mounted in an overlay that follows the pointer and lets it
    /// pass through to whatever lies under it. Without one, the preview
    /// draws the surface the node resolves to when the drag starts: its
    /// background, corner radii and size, drawn faintly. It takes no part in
    /// hit testing and hears nothing. It needs a
    /// [`drag_source`](Self::drag_source) on the same element: without one,
    /// nothing ever flies.
    ///
    /// ```
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let file = panel()
    ///     .width(px(80.0))
    ///     .height(px(20.0))
    ///     .drag_source(|| "report.pdf".to_string())
    ///     .drag_preview(|| panel().width(px(80.0)).height(px(20.0)));
    /// ```
    pub fn drag_preview<E: IntoElement>(mut self, build: impl Fn() -> E + 'static) -> Self {
        let build = crate::hot::wrap(build);
        let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
        let preview = dnd
            .preview
            .get_or_insert_with(|| Rc::new(RefCell::new(None)))
            .clone();
        *preview.borrow_mut() = Some(Rc::new(move || build().into_any()));
        self
    }

    /// Makes the node take drags that carry a payload of type `T`, when
    /// `accepts` wants this one.
    ///
    /// While a drag whose payload `accepts` takes is over the node, the
    /// [`drop_style`](Self::drop_style) variant applies to it, and a
    /// release over it hands the payload to `on_drop` with the position
    /// relative to the top left of the node's content box, which is where
    /// [`on_drag_over`](Self::on_drag_over) measures from too. A release
    /// over a node that refuses the payload, or over none, cancels the
    /// drag: the source hears nothing was taken through
    /// [`on_drag_end`](Self::on_drag_end). The node answers hover like any
    /// node with handlers, but takes no presses: a release lands on the
    /// node under the pointer, and the nearest accepting node around it,
    /// out through its ancestors, takes the drop.
    ///
    /// The payload clone passed to `on_drop` must follow the
    /// [value trait rules](../reactive/index.html#value-trait-implementations).
    ///
    /// ```
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let dropped = Rc::new(Cell::new(String::new()));
    /// let folder = panel()
    ///     .width(px(120.0))
    ///     .height(px(80.0))
    ///     .drop_target(
    ///         |name: &String| name.ends_with(".pdf"),
    ///         {
    ///             let dropped = Rc::clone(&dropped);
    ///             move |name: String, _at| dropped.set(name)
    ///         },
    ///     );
    /// ```
    pub fn drop_target<T: Clone + 'static>(
        mut self,
        accepts: impl Fn(&T) -> bool + 'static,
        on_drop: impl FnMut(T, Point) + 'static,
    ) -> Self {
        let accepts = crate::hot::wrap1_ref(accepts);
        let mut on_drop = crate::hot::wrap2_mut(on_drop);
        let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
        dnd.accepts = Some(Box::new(move |payload| {
            payload
                .downcast_ref::<T>()
                .is_some_and(|payload: &T| accepts(payload))
        }));
        dnd.drop = Some(Box::new(move |payload, at| {
            if let Ok(payload) = payload.downcast::<T>() {
                on_drop((*payload).clone(), at);
            }
        }));
        self
    }

    /// Runs `handler` when a drag this node started ends, with whether a
    /// target took its payload.
    ///
    /// It runs once per drag: `true` when a release handed the payload to a
    /// [`drop_target`](Self::drop_target) that accepted it or when another app took
    /// what [`drag_out`](Self::drag_out) gave it, `false` when the
    /// release happened over nothing or over a node that refused it, when
    /// Escape ended the drag, when another press took the pointer while the
    /// drag was in the air, or when the window lost the input focus while
    /// the drag was in the air.
    pub fn on_drag_end(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
        dnd.drag_end = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Gives other apps what `payload` builds when a drag of the node reaches them, and
    /// lets them do one of `actions` with it.
    ///
    /// It needs a [`drag_source`](Self::drag_source) on the same element, whose payload
    /// is still what the targets inside of the app get, in every window of the app.
    /// `payload` runs once, when the drag leaves the node. What another app did with it
    /// comes to [`on_drag_action`](Self::on_drag_action), and
    /// [`on_drag_end`](Self::on_drag_end) hears `true` then.
    ///
    /// This has no effect without
    /// [`Capability::DragOut`](crate::window::Capability::DragOut), for a drag with a
    /// finger, and where the window system knows none of `actions`. The drag stays in
    /// its window there. A drag with a pen leaves it only where the window system takes
    /// a drag from a pen.
    ///
    /// ```
    /// use smudge_core::drag::{DragAction, DragActions, DragPayload};
    /// use smudge_core::widget::panel;
    ///
    /// let note = "Buy milk".to_string();
    /// let text = note.clone();
    /// let row = panel()
    ///     .drag_source(move || note.clone())
    ///     .drag_out(
    ///         move || DragPayload::Text(text.clone()),
    ///         DragActions::COPY | DragActions::MOVE,
    ///     )
    ///     .on_drag_action(|action| {
    ///         if action == DragAction::Move {
    ///             // Remove the note.
    ///         }
    ///     });
    /// ```
    pub fn drag_out(
        mut self,
        payload: impl Fn() -> DragPayload + 'static,
        actions: DragActions,
    ) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let payload = crate::hot::wrap(payload);
            let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
            dnd.out = Some((Box::new(payload), actions));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (&mut self, payload, actions);
        self
    }

    /// Runs `handler` once when another app has taken a drag of this node, with what it
    /// did, before [`on_drag_end`](Self::on_drag_end) hears `true`.
    ///
    /// It never runs for a drop inside of the app, nor for a drag that another app let
    /// go of before it had everything. So a source can delete what it gave away at
    /// [`DragAction::Move`].
    pub fn on_drag_action(mut self, handler: impl FnMut(DragAction) + 'static) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
            dnd.drag_action = Some(Box::new(crate::hot::wrap1_mut(handler)));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (&mut self, handler);
        self
    }

    /// Runs `handler` with the window position when a drag from this node
    /// is released inside the window without a target accepting it.
    /// Cancelling the drag or releasing outside the window does not run it.
    /// The regular [`Self::on_drag_end`] handler still runs afterwards.
    pub fn on_drag_miss(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        let dnd = self.handlers.dnd.get_or_insert_with(Default::default);
        dnd.drag_miss = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Limits where the node responds to the pointer to the points `region`
    /// answers `true` for.
    ///
    /// The point is in logical pixels, relative to the top left of the
    /// node's rectangle. Where `region` answers `false`, presses, hover and
    /// pointer moves pass the node by as if it had no handlers, so they land
    /// on the nearest ancestor that responds, and the pointer shows the
    /// cursor of the nearest ancestor that sets one. A held press keeps
    /// going to the node it started on, wherever the pointer moves. A paragraph whose links take
    /// clicks answers `true` over its links alone, so a press on its plain
    /// words still reaches the row around it. Without a region the node
    /// responds over its whole rectangle.
    ///
    /// The region runs during hit testing, on every pointer event over the
    /// node, so keep it cheap, and let it read state without changing any.
    ///
    /// ```
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// // Only the left half of the panel takes presses.
    /// let half = panel()
    ///     .width(px(80.0))
    ///     .height(px(24.0))
    ///     .on_press(|| println!("pressed"))
    ///     .responds_at(|point| point.x < 40.0);
    /// ```
    pub fn responds_at(mut self, region: impl Fn(Point) -> bool + 'static) -> Self {
        self.handlers.responds_at = Some(Box::new(crate::hot::wrap1(region)));
        self
    }

    /// Runs `handler` when a primary press targets a node that is neither this
    /// node nor one of its descendants.
    ///
    /// A press on the node itself, on a child, or on a deeper descendant does
    /// not run it, so a popup asks for presses outside itself and closes on
    /// the ones it gets. A press that reaches no node at all is outside every
    /// node.
    pub fn on_press_outside(mut self, handler: impl FnMut() + 'static) -> Self {
        self.handlers.on_press_outside = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Runs `handler` when the wheel scrolls while the node is in the hovered
    /// chain, which is the case when the pointer is over the node or over one
    /// of its descendants.
    ///
    /// The delta is in logical pixels, positive for scrolling right and down.
    /// While Shift is held, a delta with no horizontal part arrives turned
    /// sideways, as its x part, so a handler that gives Shift and the wheel
    /// another meaning, such as a zoom, reads the x part then.
    /// The handlers run from the deepest node in the hovered chain outward,
    /// and the first that returns [`Handled::Yes`] takes the whole event, so
    /// of two nested scroll views the one under the pointer scrolls and the
    /// one around it does not. A handler that cannot use the event, such as
    /// a view already scrolled to its end in the wheel's direction, returns
    /// [`Handled::No`] and the event bubbles to the next one. The handler
    /// runs inside the node's owner, so it can write the signals the
    /// element's bindings read.
    pub fn on_wheel(mut self, handler: impl FnMut(Point) -> Handled + 'static) -> Self {
        self.handlers.on_wheel = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Lets a finger that drags on the node or a descendant scroll it.
    ///
    /// `room` answers how far the node can still scroll, as the rectangle of
    /// the steps it can take from where it is: from as far left and up as it
    /// goes to as far right and down. `scroll` scrolls it by a step in
    /// logical pixels, positive to the right and down, so the content moves
    /// the other way and follows the finger. Lifting a moving finger keeps
    /// the steps coming, slower and slower, until the content stops, `room`
    /// has none left that way or the app scrolls the content itself. A step
    /// can be longer than the room that is left, so `scroll` stops at the
    /// ends, and `room` answers with what `scroll` has just written.
    ///
    /// While the node has room, a press under the finger waits for the
    /// finger to be lifted. The finger scrolls once it moved eight logical
    /// pixels along an axis, and then presses nothing. Of nested nodes, the
    /// deepest that can scroll the way the finger goes takes it, until the
    /// finger is lifted. The mouse and a pen do not scroll this way. Both
    /// closures run inside the node's owner.
    ///
    /// ```
    /// use smudge_core::geometry::Rect;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let offset = RwSignal::new(0.0_f32);
    /// let read = offset.clone();
    /// let view = panel().on_pan(
    ///     move || Rect::new(0.0, -read.get(), 0.0, 500.0 - read.get()),
    ///     move |step| {
    ///         offset.update(|offset| *offset = (*offset + step.y).clamp(0.0, 500.0));
    ///     },
    /// );
    /// ```
    pub fn on_pan(
        mut self,
        room: impl Fn() -> Rect + 'static,
        scroll: impl FnMut(Point) + 'static,
    ) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.pan = Some(PanHandlers {
            room: Box::new(crate::hot::wrap(room)),
            scroll: Box::new(crate::hot::wrap1_mut(scroll)),
        });
        self
    }

    /// Runs `handler` when a finger rests on the node or a descendant for
    /// half a second, or for the time that
    /// [`App::set_long_press_time`](crate::app::App::set_long_press_time)
    /// sets, with its position relative to the top left of the node's
    /// rectangle.
    ///
    /// The nearest node with this handler or
    /// [`on_context_menu`](Self::on_context_menu) hears it. The press under
    /// the finger then belongs to a drag: [`on_pointer_down`](Self::on_pointer_down)
    /// has run, the moves and the release follow, nothing scrolls under the
    /// finger, and lifting it runs no [`on_press`](Self::on_press).
    ///
    /// On a node that also has [`keep_pointer_drag`](Self::keep_pointer_drag),
    /// the second tap of a double tap is a long press as soon as the finger
    /// comes down, so a drag can follow it at once.
    ///
    /// A finger that rested feels [`Haptic::LongPress`](crate::window::Haptic::LongPress)
    /// where the system has such effects, or what the handler asks for with
    /// [`window::haptic`](crate::window::haptic) instead.
    pub fn on_long_press(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.long_press = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Lets a finger change `selection`, which goes over the texts below the
    /// node that set [`on_drag_origin`](Self::on_drag_origin).
    ///
    /// A long press on one of them starts it, as the second tap of a double
    /// tap does. The end that the finger drags then reaches the
    /// [`on_drag_over`](Self::on_drag_over) of the text that lies the nearest
    /// to it. A tap ends the selection and still presses what it is on.
    #[doc(hidden)]
    pub fn touch_selection(mut self, selection: Rc<dyn crate::input::TouchSelection>) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.touch_selection = Some(selection);
        self
    }

    /// Puts the id of the node into `id` once it is there.
    #[doc(hidden)]
    pub fn keeps_id(mut self, id: Rc<Cell<Option<WidgetId>>>) -> Self {
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |node, _| {
                id.set(Some(node));
                RenderEffect::new_unwrapped(|| ())
            }),
        });
        self
    }

    /// Runs `handler` through a pinch or a pan of two fingers on the node or
    /// its descendants, for content that zooms.
    ///
    /// It hears [`GesturePhase::Started`](crate::input::GesturePhase::Started)
    /// when the second finger comes down, which ends the press or the scroll
    /// the first one had, then each step, and the end when a finger is
    /// lifted. The deepest node with this handler under both fingers takes
    /// the gesture. If it is disabled or hidden meanwhile, the gesture is
    /// cancelled. A touchpad gesture that the platform reports goes to the
    /// deepest one under the pointer.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let zoom = RwSignal::new(1.0_f32);
    /// let photo = panel().on_gesture(move |step| {
    ///     zoom.update(|zoom| *zoom = (*zoom * step.scale).clamp(1.0, 8.0));
    /// });
    /// ```
    pub fn on_gesture(mut self, handler: impl FnMut(GestureEvent) + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.gesture = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the pointer moves while a press that started on
    /// the node is held, which is how a drag reaches the node it started on.
    ///
    /// With no press held, the handler runs when the node is the hover target
    /// and the pointer moves, so a node can follow the pointer without being
    /// pressed. While a press is held, hover does not change, and the moves
    /// go to the captured node alone. The position is in logical pixels,
    /// relative to the top left of the node's rectangle. The handler runs
    /// inside the node's owner, so it can write the signals the element's
    /// bindings read.
    pub fn on_pointer_move(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        self.handlers.on_pointer_move = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the primary button is released.
    ///
    /// After a press on the node, the handler runs when the button comes up
    /// wherever that happens, which is how a drag ends even when the pointer
    /// is no longer over the node. With no press held, the handler runs when
    /// the release happens over the node as the hover target. The position is
    /// in logical pixels, relative to the top left of the node's rectangle.
    /// The handler runs inside the node's owner, so it can write the signals the
    /// element's bindings read.
    pub fn on_pointer_up(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        self.handlers.on_pointer_up = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when this node's captured primary press is cancelled,
    /// for example when an ancestor claims its drag or the window loses focus,
    /// or when the system takes away the pointer whose button the node holds.
    /// Use it to clear state armed by [`Self::on_pointer_down`] or
    /// [`Self::on_button_down`] without treating the cancellation as a
    /// release.
    ///
    /// A cancellation calls this handler instead of [`Self::on_pointer_up`].
    /// An ordinary release still calls `on_pointer_up`. A node without this
    /// handler hears a press that the window or an ancestor ended as a
    /// release, and hears nothing of a finger or a pen that was taken away.
    pub fn on_pointer_cancel(mut self, handler: impl FnMut() + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.pointer_cancel = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Runs `handler` for a clipboard action on the node or a focused descendant.
    ///
    /// Both keyboard shortcuts and platform clipboard events can request an
    /// action. A key handler on the same node gets the shortcut first.
    /// Returning [`Handled::Yes`] stops the action from bubbling. The handler
    /// runs inside the node's owner, with access to [`crate::clipboard::with`].
    /// This does not make the node focusable by itself.
    pub fn on_clipboard(
        mut self,
        handler: impl FnMut(ClipboardAction) -> Handled + 'static,
    ) -> Self {
        self.handlers.text.get_or_insert_default().clipboard =
            Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the input method commits text while the node or
    /// one of its descendants holds the keyboard focus.
    ///
    /// A commit can arrive with no key event at all, because composing text
    /// with an input method ends in a commit rather than a key press, so an
    /// editor that takes text needs this handler. The commit goes to the
    /// deepest handler in the focused chain and does not bubble past it.
    /// While a focus trap is active and the focus is outside it, the commit
    /// starts at the trap instead, as a key does. The handler runs inside
    /// the node's owner, so it can write the signals the element's bindings
    /// read.
    pub fn on_ime_commit(mut self, handler: impl FnMut(&str) + 'static) -> Self {
        self.handlers.text.get_or_insert_default().commit =
            Some(Box::new(crate::hot::wrap1_ref_mut(handler)));
        self
    }

    /// Runs `handler` when the input method changes its composing text while
    /// the node or one of its descendants holds the keyboard focus.
    ///
    /// The handler receives the composing text and the byte range of the
    /// cursor inside it, or `None` when the input method shows no cursor. Both
    /// ends of the range lie in the text and between its characters. An
    /// empty text means the composition was canceled or committed, and the
    /// preedit must go. An editor draws the composing text itself, usually
    /// underlined, and does not write it into its value until the commit
    /// arrives. Like [`Element::on_ime_commit`], the event goes to the
    /// deepest handler in the focused chain and does not bubble past it, and
    /// the handler runs inside the node's owner.
    pub fn on_ime_preedit(
        mut self,
        handler: impl FnMut(&str, Option<(usize, usize)>) + 'static,
    ) -> Self {
        self.handlers.text.get_or_insert_default().preedit =
            Some(Box::new(crate::hot::wrap2_ref_mut(handler)));
        self
    }

    /// Marks the node as holding a value the app rejects, or clears the
    /// mark, as a form field whose text does not parse is.
    ///
    /// An invalid node takes on its [`invalid_style`](Self::invalid_style),
    /// and a screen reader hears it as invalid. Give the reason with
    /// [`accessible_description`](Self::accessible_description), which a
    /// reader speaks after the node's name and value, and show the same text
    /// in a label near it. The node otherwise behaves as before: it still
    /// takes presses and the focus. This can be bound to a signal, like the
    /// style builders.
    pub fn invalid(mut self, invalid: impl Into<Value<bool>>) -> Self {
        self.replace_binding(Prop::Invalid);
        match invalid.into() {
            Value::Static(invalid) => self.invalid = Some(invalid),
            Value::Dynamic(get) => self.bindings.push(Binding::invalid(get)),
        }
        self
    }

    /// Supplies an invalid state if the element has no invalid value or binding.
    ///
    /// An explicit [`invalid`](Self::invalid) always takes precedence, even
    /// when it reads `false`. If called more than once, the first default wins.
    pub fn default_invalid(self, invalid: impl Into<Value<bool>>) -> Self {
        if self.invalid.is_some()
            || self
                .bindings
                .iter()
                .any(|binding| binding.key == Some(Key::Style(Prop::Invalid)))
        {
            self
        } else {
            self.invalid(invalid)
        }
    }

    /// Disables the node, which takes it out of hit testing, or enables it
    /// again.
    ///
    /// A disabled node cannot be the target of new pointer events. Its
    /// enabled children still take part in hit testing. If the node was
    /// hovered, it leaves the chain when no press holds the pointer. This
    /// can be bound to a signal, like the style builders.
    pub fn disabled(mut self, disabled: impl Into<Value<bool>>) -> Self {
        self.replace_binding(Prop::Disabled);
        match disabled.into() {
            Value::Static(disabled) => self.disabled = disabled,
            Value::Dynamic(get) => self.bindings.push(Binding::disabled(get)),
        }
        self
    }

    /// Sets the cursor the pointer shows while it is over the node, or over
    /// a descendant that sets none of its own.
    ///
    /// The window shows the cursor of the deepest enabled node under the
    /// pointer that sets one, so a nested setter wins over an ancestor's.
    /// Setting a cursor does not make the node a target: a press over a node
    /// that sets only a cursor still lands on the nearest ancestor that
    /// responds, and so does hover. This takes a [`Cursor`], or an
    /// `Option<Cursor>` where `None` leaves the choice to the ancestors, and
    /// it can be bound to a signal, like the style builders: a binding that
    /// returns `None` hands the choice back to the ancestors.
    ///
    /// [`Cursor`]: crate::window::Cursor
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::widget::panel;
    /// use smudge_core::window::Cursor;
    ///
    /// let link = panel()
    ///     .width(smudge_core::style::px(80.0))
    ///     .height(smudge_core::style::px(24.0))
    ///     .background(Color::rgb(40, 40, 48))
    ///     .cursor(Cursor::Pointer);
    /// ```
    pub fn cursor(mut self, cursor: impl Into<Value<Option<crate::window::Cursor>>>) -> Self {
        self.replace_binding(Prop::Cursor);
        match cursor.into() {
            Value::Static(cursor) => self.cursor = cursor,
            Value::Dynamic(get) => self.bindings.push(Binding::cursor(get)),
        }
        self
    }

    /// Moves the node's background, border color, text color, corner radius,
    /// opacity, transform and filter under `spring` whenever their values change, from a hover or
    /// another state, a binding or a theme switch, instead of switching at
    /// once.
    ///
    /// Colors move in linear sRGB with premultiplied alpha, so a fade never
    /// passes through a color darker or lighter than its ends. A new value
    /// mid-motion continues from where the motion is, at the speed it has.
    /// A background or border that appears or goes away fades in or out. A
    /// text color that becomes set or unset switches at once. Inheriting
    /// descendants follow this node's color through every frame of its spring.
    /// The node's first paint shows its values as they are. The window keeps
    /// drawing frames while anything moves and stops once everything has
    /// arrived, and an app with reduced motion shows every new value at
    /// once, as [`App::set_reduced_motion`](crate::app::App::set_reduced_motion)
    /// describes. Layout props never move.
    ///
    /// ```
    /// use smudge_core::animation::Spring;
    /// use smudge_core::theme::ColorToken;
    /// use smudge_core::widget::panel;
    ///
    /// let card = panel()
    ///     .background(ColorToken::SURFACE)
    ///     .hover(|style| style.background(ColorToken::SURFACE_HOVER))
    ///     .transition(Spring::SNAPPY);
    /// ```
    pub fn transition(mut self, spring: Spring) -> Self {
        self.inline_fields.insert(StyleField::Transition);
        self.style.paint.transition = Some(spring);
        self
    }

    /// Fades the node and its subtree in under `spring` when it mounts, as
    /// a [`show`] or [`for_each`] child or anywhere else, from nothing to the
    /// opacity it draws at.
    ///
    /// The fade goes through the node's group opacity, so the subtree fades
    /// as one. An app with reduced motion shows the node at once.
    ///
    /// ```
    /// use smudge_core::animation::Spring;
    /// use smudge_core::element::show;
    /// use smudge_core::reactive::{self, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let (open, _set_open) = reactive::signal_local(true);
    /// let toast = show(
    ///     move || open.get(),
    ///     || panel().enter(Spring::SMOOTH).exit(Spring::SNAPPY),
    /// );
    /// ```
    pub fn enter(mut self, spring: Spring) -> Self {
        self.enter = Some(spring);
        self
    }

    /// Fades the node and its subtree out under `spring` when [`show`] or
    /// [`for_each`] removes it, and removes it once the fade ends.
    ///
    /// While it fades, the node keeps its place in the layout, so nothing
    /// moves into it or overlaps it, and the nodes after it close the gap
    /// once it is gone. Its subtree is out of the interface as a hidden one
    /// is: it takes no pointer or keyboard input, the focus leaves it, a held
    /// press inside it ends, a focus trap inside it hands the focus back, and
    /// it leaves the accessibility projection at once. A key or a condition
    /// that comes back while the node fades brings this node back, fading in
    /// again from where it is, rather than mounting another. An app with
    /// reduced motion removes the node at once.
    pub fn exit(mut self, spring: Spring) -> Self {
        self.exit = Some(spring);
        self
    }

    /// Sets the role the accessibility projection reports for the node.
    ///
    /// A widget that reports no role of its own stays out of the projection
    /// and its children attach to the nearest projected ancestor, so this
    /// builder places a plain container on the accessibility tree. The role
    /// is fixed for the node's lifetime, and it overrides the role the
    /// widget itself reports.
    pub fn role(mut self, role: Role) -> Self {
        self.a11y_role = Some(role);
        self
    }

    /// Sets the accessible name a screen reader announces for the node.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the name the widget itself reports.
    pub fn accessible_label(mut self, label: impl Into<Value<String>>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    /// Supplies an accessible name when the control does not report one. A
    /// field that is named by its placeholder takes this name instead, and
    /// reports the placeholder beside it.
    ///
    /// An explicit [`accessible_label`](Self::accessible_label) always takes
    /// precedence. If called more than once, the first default wins.
    pub fn default_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.default_a11y_label
            .get_or_insert_with(|| Value::Static(label.into()));
        self
    }

    /// The same as [`default_accessible_label`](Self::default_accessible_label)
    /// for a text that a widget brings itself, which follows the language.
    #[doc(hidden)]
    pub fn default_accessible_text(mut self, text: WidgetText) -> Self {
        self.default_a11y_label
            .get_or_insert_with(|| Value::from(move || text.get()));
        self
    }

    /// Sets whether the node, a checkbox or a switch, is checked, which a
    /// screen reader announces with the node's role.
    ///
    /// This can be bound to a signal, with a closure that returns a
    /// [`Checked`]. It overrides the state the widget itself reports. A
    /// screen reader toggles the node by pressing it, so the node's
    /// [`on_press`](Element::on_press) handler is what flips the state.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::semantics::{Checked, Role};
    /// use smudge_core::widget::panel;
    ///
    /// let on = RwSignal::new(false);
    /// let flip = on.clone();
    /// let read = on.clone();
    /// let switch = panel()
    ///     .role(Role::Switch)
    ///     .accessible_label("Wi-Fi")
    ///     .accessible_checked(move || Checked::from(read.get()))
    ///     .on_press(move || flip.update(|on| *on = !*on));
    /// ```
    pub fn accessible_checked(mut self, checked: impl Into<Value<Checked>>) -> Self {
        self.a11y_checked = Some(checked.into());
        self
    }

    /// Sets a longer description of the node than its name, such as the
    /// text of its tooltip, which a screen reader announces after the name
    /// and the role.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the description the widget itself reports, except while it is empty,
    /// when the widget's own description, if any, shows instead. An empty
    /// description is none, so a binding clears it by writing an empty
    /// string.
    pub fn accessible_description(mut self, description: impl Into<Value<String>>) -> Self {
        self.a11y_description = Some(description.into());
        self
    }

    /// Supplies an accessible description when the control does not report one.
    ///
    /// An explicit [`accessible_description`](Self::accessible_description)
    /// always takes precedence, even when empty. The default may be bound to
    /// signals, and an empty default adds no description. If called more than
    /// once, the first default wins.
    pub fn default_accessible_description(mut self, description: impl Into<Value<String>>) -> Self {
        self.default_a11y_description
            .get_or_insert_with(|| description.into());
        self
    }

    /// Sets whether what the node opens, such as a menu, a list or a
    /// collapsed section, is open, which a screen reader announces with the
    /// node's role.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the state the widget itself reports.
    ///
    /// A screen reader can also open and close it, which presses the node. One
    /// whose press does something else needs [`on_expand`](Self::on_expand).
    pub fn accessible_expanded(mut self, expanded: impl Into<Value<bool>>) -> Self {
        self.a11y_expanded = Some(expanded.into());
        self
    }

    /// Runs `handler` when a screen reader opens (`true`) or closes (`false`)
    /// what the node opens, in the place of
    /// [`on_press`](Self::on_press).
    ///
    /// It runs only for a node with
    /// [`accessible_expanded`](Self::accessible_expanded), and only for the
    /// state that the node is not in.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let open = RwSignal::new(false);
    /// let (shown, set) = (open.clone(), open.clone());
    /// let folder = panel()
    ///     .on_press(|| println!("picked"))
    ///     .accessible_expanded(move || shown.get())
    ///     .on_expand(move |open| set.set(open));
    /// ```
    pub fn on_expand(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.expand = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Sets the value a screen reader announces for the node, such as the
    /// choice a combo box shows.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the value the widget itself reports.
    pub fn accessible_value(mut self, value: impl Into<Value<String>>) -> Self {
        self.a11y_value = Some(value.into());
        self
    }

    /// Sets whether the node is the picked choice of the set around it, such
    /// as the option a list box shows as chosen, which a screen reader
    /// announces with the node's role.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the state the widget itself reports.
    pub fn accessible_selected(mut self, selected: impl Into<Value<bool>>) -> Self {
        self.a11y_selected = Some(selected.into());
        self
    }

    /// Marks the node as the one that the keys act on while the keyboard focus
    /// stays on another node, as the highlighted option under a text field
    /// that filters a list. A screen reader announces it as if it had the
    /// focus, and [`App::active_descendant`](crate::app::App::active_descendant)
    /// returns it.
    ///
    /// The last node of a window that turns `true` counts, whatever node has
    /// the focus. So read `true` only while the focus is on the field that
    /// moves the highlight. This changes nothing about the look.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::semantics::Role;
    /// use smudge_core::widget::panel;
    ///
    /// let (typing, highlighted) = (RwSignal::new(true), RwSignal::new(0));
    /// let option = panel()
    ///     .role(Role::ListBoxOption)
    ///     .accessible_active(move || typing.get() && highlighted.get() == 0);
    /// ```
    pub fn accessible_active(mut self, active: impl Into<Value<bool>>) -> Self {
        let active = active.into();
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    let active = match &active {
                        Value::Static(active) => *active,
                        Value::Dynamic(read) => read(),
                    };
                    queue.push(Box::new(move |tree| tree.set_a11y_active(id, active)));
                })
            }),
        });
        self
    }

    /// Sets the number the node shows and the range it moves in, such as a
    /// progress bar's progress, which a screen reader announces with the
    /// node's role.
    ///
    /// This can be bound to a signal, with a closure that returns a
    /// [`ValueRange`]. It overrides the range the widget itself reports.
    pub fn accessible_range(mut self, range: impl Into<Value<ValueRange>>) -> Self {
        self.a11y_range = Some(range.into());
        self
    }

    /// Sets the node's place from zero among the items of the set around it,
    /// such as a row of a list. A screen reader announces it with the size
    /// [`accessible_set_size`](Element::accessible_set_size) gives the set,
    /// so place 39 in a set of 3,000 is announced as "item 40 of 3,000".
    ///
    /// This can be bound to a signal, with a closure that returns the place,
    /// for an item that moves as items before it come and go. It overrides
    /// the place the widget itself reports. The virtual lists set it on every
    /// row they mount.
    pub fn accessible_position(mut self, position: impl Into<Value<usize>>) -> Self {
        self.a11y_position = Some(position.into());
        self
    }

    /// Sets how many items the set the node holds has, the ones not on screen
    /// included, such as the rows of a list, which a screen reader announces
    /// with the place of an item inside it.
    ///
    /// This can be bound to a signal, with a closure that returns the size,
    /// so it follows the set as it grows. It overrides the size the widget
    /// itself reports. The virtual lists set it on the list.
    pub fn accessible_set_size(mut self, size: impl Into<Value<usize>>) -> Self {
        self.a11y_set_size = Some(size.into());
        self
    }

    /// Sets the level of a heading, from 1 for the top level down, which a
    /// screen reader announces with the heading and uses to move between
    /// headings. Give the node [`Role::Heading`] too.
    ///
    /// This can be bound to a signal, with a closure that returns the level.
    /// It overrides the level the widget itself reports. The markdown view
    /// sets it on every heading.
    pub fn accessible_level(mut self, level: impl Into<Value<usize>>) -> Self {
        self.a11y_level = Some(level.into());
        self
    }

    /// Sets the way the column the node names sorts its column, which a
    /// screen reader announces as the sort of the column header. A header
    /// that sorts in no direction reports none, which `None` sets.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the state the widget itself reports, and `None` clears it. Without
    /// this builder the widget's own direction stays. A sortable table header
    /// sets it.
    pub fn accessible_sort_direction(
        mut self,
        sort: impl Into<Value<Option<SortDirection>>>,
    ) -> Self {
        self.a11y_sort_direction = Some(sort.into());
        self
    }

    /// Sets the row's place from zero in the table it belongs to, which a
    /// screen reader announces with the row's role and the table's row
    /// count.
    ///
    /// This can be bound to a signal, like the style builders. It overrides
    /// the state the widget itself reports. The table sets it on every row
    /// it mounts.
    pub fn accessible_row_index(mut self, index: impl Into<Value<usize>>) -> Self {
        self.a11y_row_index = Some(index.into());
        self
    }

    /// Sets the cell's column from zero in the table it belongs to, which a
    /// screen reader announces with the cell's role.
    ///
    /// This can be bound to a signal, like the style builders. The table
    /// sets it on every cell it mounts.
    pub fn accessible_column_index(mut self, index: impl Into<Value<usize>>) -> Self {
        self.a11y_column_index = Some(index.into());
        self
    }

    /// Sets how many rows the table the node holds has, the ones not on
    /// screen included, which a screen reader announces with the row
    /// indexes of the rows it walks.
    ///
    /// This can be bound to a signal, with a closure that returns the
    /// count, so it follows the rows as they come and go. The table sets it.
    pub fn accessible_row_count(mut self, count: impl Into<Value<usize>>) -> Self {
        self.a11y_row_count = Some(count.into());
        self
    }

    /// Sets how many columns the table the node holds has.
    ///
    /// This can be bound to a signal, like the style builders. The table
    /// sets it.
    pub fn accessible_column_count(mut self, count: impl Into<Value<usize>>) -> Self {
        self.a11y_column_count = Some(count.into());
        self
    }

    /// Has a screen reader speak what `announcer` announces, while this node
    /// is mounted and not hidden.
    ///
    /// The app offers messages of one politeness in posting order across
    /// announcers and drops messages from hidden or fading-out nodes.
    /// Attach an announcer to one element. A second one takes the messages
    /// the first would have offered.
    pub fn announcer(mut self, announcer: &Announcer) -> Self {
        self.bindings.push(Binding::announcer(announcer.clone()));
        self
    }

    /// Makes the node able to take the keyboard focus, by a press on it or by
    /// Tab navigation.
    ///
    /// While a node holds the focus, key events reach it before they bubble to
    /// its ancestors, which is what [`Element::on_key`] hears.
    /// [`Element::on_key`] implies this, so a key handler never needs a
    /// separate `focusable` call.
    pub fn focusable(mut self) -> Self {
        self.focusable = true;
        self
    }

    /// Makes a press on the node leave the keyboard focus where it is,
    /// rather than move it to the node or clear it, as a scrollbar or a
    /// toolbar button that acts on the focused field does.
    ///
    /// A press on a node normally takes the focus when the node can hold it,
    /// and clears the focus when it cannot. A node built with this hears the
    /// press as usual, and the focus stays on whatever held it, so typing
    /// goes on where it was. A disabled node built with it leaves the focus
    /// alone too.
    ///
    /// It counts on the node a press lands on, the deepest one under the
    /// pointer that takes a press through a handler, its focus or a style
    /// patch, so a container built with it does not cover a button inside
    /// it, and a node that takes no press has nothing for it to change.
    pub fn keeps_focus(mut self) -> Self {
        self.keeps_focus = true;
        self
    }

    /// Takes the keyboard focus on the first frame the node is laid out
    /// after it mounts.
    ///
    /// The request resolves after the layout pass that lays the node out, so
    /// the focus is set before the frame paints and a node a [`show`] mounts
    /// takes the focus in the frame it appears in. The request runs once per
    /// mount: when the focus moves away later, the node does not ask again,
    /// and a node unmounted and mounted again by a fresh [`show`] run does.
    /// A node that is hidden, or sits under a hidden ancestor, keeps its
    /// request until it is first laid out visible, so a dialog that mounts
    /// hidden and shows later takes the focus in the frame it shows in. A
    /// request whose node is disabled when it resolves is dropped and never
    /// asked again. When several nodes show in one frame, the node painted
    /// last wins.
    ///
    /// While a focus trap is mounted, only a node inside the trap can take
    /// the focus this way; a request for a node outside it is dropped, like
    /// any other request that cannot take the focus.
    ///
    /// This makes the node focusable, like [`Element::on_key`] does.
    ///
    /// ```
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::widget::panel;
    ///
    /// let focused = Rc::new(Cell::new(false));
    /// let count = Rc::clone(&focused);
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 100.0,
    ///             height: 60.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     move || panel().autofocus().on_focus(move |on| count.set(on)),
    /// );
    /// app.frame();
    ///
    /// assert!(focused.get(), "the node took the focus on its first frame");
    /// ```
    pub fn autofocus(mut self) -> Self {
        self.focusable = true;
        self.autofocus = true;
        self
    }

    /// Gives the keyboard focus to the first node inside this one that can
    /// take it, in Tab order, on the first frame the node is laid out
    /// visible, unless the focus is already inside it, as a dialog does as
    /// it opens.
    ///
    /// The [`autofocus`](Self::autofocus) requests of the frame resolve
    /// first, so a node inside that asks for the focus itself keeps it. The
    /// request runs once per mount.
    pub fn autofocus_first(mut self) -> Self {
        self.autofocus_first = true;
        self
    }

    /// Makes this node focusable and the fallback focus target for primary
    /// presses on nonfocusable descendants. The nearest enclosing fallback
    /// wins. A press on a focusable descendant still focuses that descendant,
    /// and [`Self::keeps_focus`] on the press target still leaves focus alone.
    pub fn focus_on_descendant_press(mut self) -> Self {
        self.focusable = true;
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.focus_on_descendant_press = true;
        self
    }

    /// Gives the node of `target` the focus when a press lands on this one,
    /// as a press on that node does. This suits an area that takes the
    /// presses for a node too small to hit.
    #[doc(hidden)]
    pub fn focus_on_press(mut self, target: &FocusTarget) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.press_focus = Some(target.clone());
        self
    }

    /// Requests the keyboard focus for this node whenever `when` reads
    /// `true`, and again whenever it turns from `false` to `true`, the way
    /// a tree moves the focus from a row to its first child on Right.
    /// A node that already holds the focus keeps it.
    ///
    /// The closure reading `false` asks for nothing: the focus leaves the
    /// node by the means that always move it, such as Tab, the arrows or a
    /// press on another node. This takes part in the keyboard only when the
    /// node is focusable, so pair it with [`Element::focusable`].
    pub fn focus_when(mut self, when: impl Fn() -> bool + 'static) -> Self {
        let when = Rc::new(crate::hot::wrap(when));
        self.bindings.push(Binding::focus_when(when));
        self
    }

    /// Requests the keyboard focus once for this node when `wanted` turns
    /// `true`, if the request still stands when the frame can deliver it.
    ///
    /// `claim` runs after the frame has applied its mounts and removals. It
    /// spends the request and returns whether it still stands. A node that is
    /// removed or fading out by then does not run it, so a new mount of the
    /// same content can ask again. A request for a node outside the active
    /// focus trap is spent without moving the focus. Pair this with
    /// [`Element::focusable`], and see
    /// [`RwSignal::written_since_focus_move`] for a request that ends when
    /// the user moves the focus first.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let request = RwSignal::new(true);
    /// let pending = request.clone();
    /// let row = panel()
    ///     .focusable()
    ///     .focus_on_request(move || pending.get(), move || {
    ///         let stands = request.get() && request.written_since_focus_move();
    ///         request.set(false);
    ///         stands
    ///     });
    /// ```
    pub fn focus_on_request(
        mut self,
        wanted: impl Fn() -> bool + 'static,
        claim: impl Fn() -> bool + 'static,
    ) -> Self {
        self.bindings.push(Binding::focus_on_request(
            Rc::new(crate::hot::wrap(wanted)),
            Rc::new(crate::hot::wrap(claim)),
        ));
        self
    }

    /// Attaches a destination for later requests from [`FocusTarget::request_focus`].
    /// The destination remembers which node last held focus inside its subtree.
    /// Attaching it does not add a Tab stop or change focus by itself.
    pub fn focus_target(mut self, target: &FocusTarget) -> Self {
        let target = target.clone();
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |id, queue| {
                if let Some(owner) = Owner::current() {
                    target.mount(id, queue, &owner);
                }
                let queue = queue.clone();
                RenderEffect::new_unwrapped(move || {
                    queue.push(Box::new(move |tree| tree.register_focus_target(id)));
                })
            }),
        });
        self
    }

    /// Keeps Tab and Shift+Tab cycling among the focusable nodes inside the
    /// node's subtree, for as long as the node is mounted and not hidden.
    ///
    /// A node the user Tabs to inside the trap never lands outside it: the
    /// cycle wraps within the subtree, and a Tab pressed with nothing
    /// focused enters the trap at its first focusable node. While the trap
    /// holds no focusable node, a Tab press leaves the focus where it is. A
    /// pointer press that lands on no node that can respond, or on a node
    /// outside the trap, leaves the focus where it is, and a press on a node
    /// inside the trap moves the focus as usual: to that node when it can
    /// take the focus, and away when it cannot. This is how a modal dialog
    /// keeps the keyboard inside itself instead of wandering into the view
    /// behind it.
    ///
    /// While the trap is active, a key that would start outside it, because
    /// the focus is outside the trap or nothing holds the focus, starts at
    /// the trap node and bubbles from there to the root, so the trap's own
    /// key handlers hear it and a control behind it does not.
    ///
    /// When several traps are mounted, the last one wins, and a nested trap
    /// therefore takes over from the one around it. Removing a trap, which
    /// is what unmounting a [`show`] child does, restores the trap mounted
    /// before it, and returns the focus, when it was inside the trap, to the
    /// node that opened the overlay the trap sits in, when there is one that
    /// can take it, and otherwise to the node that held the focus when the
    /// trap became active, when that node is still mounted and can take it.
    /// A trap becomes active when it mounts visible or shows again. A trap
    /// that cannot hold the focus, because it became disabled or hidden or
    /// sits under a hidden ancestor, yields to an earlier one while it stays
    /// mounted, and a trap that hides gives the focus back the way removing
    /// it does, when the focus was inside it or nowhere. A hidden or
    /// disabled state counts once a layout pass has run, which every frame
    /// that changes the hidden state does.
    pub fn trap_focus(mut self) -> Self {
        self.trap_focus = true;
        self
    }

    /// Pins the node's scroll offset to the end of its flowing content while
    /// `signal` reads `true`.
    ///
    /// Every layout pass that runs while the signal reads `true` ends with
    /// the node's offset at the furthest its flowing content reaches, minus
    /// the height of its content box, floored at zero. The pin uses the
    /// rectangles that pass just computed, so a frame that grows the content
    /// shows the end in view in the same frame. A signal that reads `false`
    /// leaves the offset where it is, and a write of `true` from anywhere
    /// pins the node in the next frame.
    ///
    /// What turns the signal is the caller's decision, not the core's: the
    /// scroll view widget pairs this builder with its wheel handling, so a
    /// step that leaves the end releases the pin and a step back to it
    /// engages it again.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::widget::Panel;
    ///
    /// let following = RwSignal::new(true);
    /// let view = Element::new(Panel).follow(following);
    /// ```
    pub fn follow(mut self, signal: RwSignal<bool>) -> Self {
        self.bindings.push(Binding::follow(signal.clone()));
        self.follow_end = Some(signal);
        self
    }

    /// Moves the focus among the focusable nodes inside this one with the
    /// arrow keys along `axis`, as a menu, a list or a tab bar does.
    ///
    /// While the focus is inside the node, or a key starts at it because it
    /// is the focus trap that holds the keyboard, Down and Up step through a
    /// [`Direction::Column`], Right and Left through a [`Direction::Row`],
    /// wrapping at both ends. In a right-to-left row, Left goes to the next
    /// node and Right to the one before it. Home and End go to the first and
    /// the last, and a letter goes to the next node whose accessible name
    /// starts with it. In a column inside a scroll view, or one that is a
    /// scroll view, Page Up and Page Down go as far as the view shows at once.
    /// Disabled and hidden nodes are passed over. Only the nearest such node
    /// around the focus moves it, so a nested one keeps its keys and the one
    /// around it never steps into it. Inside an overlay the node takes these
    /// keys before they bubble past it, so an open menu keeps them from the
    /// shortcuts around its opener. Elsewhere it takes only the keys that no
    /// handler, up to the root, took.
    ///
    /// Tab stops once inside the node: at the node that holds the focus
    /// there, or else the one marked selected with
    /// [`accessible_selected`](Element::accessible_selected), or else the
    /// first that is not scrolled out of sight, and the next Tab leaves it.
    /// With a [`focus_target`](Element::focus_target) on this node, the one
    /// that had the focus last goes before the first.
    ///
    /// ```
    /// use smudge_core::style::{Direction, px};
    /// use smudge_core::widget::panel;
    ///
    /// let list = panel()
    ///     .column()
    ///     .navigate_with_arrows(Direction::Column)
    ///     .child(panel().height(px(20.0)).focusable().accessible_label("Apple"))
    ///     .child(panel().height(px(20.0)).focusable().accessible_label("Banana"));
    /// ```
    pub fn navigate_with_arrows(mut self, axis: Direction) -> Self {
        self.handlers.arrows = Some(crate::tree::interaction::ArrowNav::Axis(axis));
        self
    }

    /// Moves the focus among the focusable nodes inside this one with every
    /// arrow key, as a radio group does.
    ///
    /// The arrows all walk the same order, wrapping at both ends: Down and
    /// Right go to the next node, and Up and Left to the one before it.
    /// Right and Left swap in a right-to-left group. Home and End go to the
    /// first and the last. Disabled and hidden nodes
    /// are passed over, and a letter goes to the next node whose accessible
    /// name starts with it, exactly as
    /// [`navigate_with_arrows`](Self::navigate_with_arrows) walks them along
    /// one axis. Tab also stops once inside the node, at the node that
    /// holds the focus there, or else the one marked selected with
    /// [`accessible_selected`](Element::accessible_selected), or else the
    /// first. Only the nearest such node around the focus moves it, and a
    /// nested one keeps its keys, as
    /// [`navigate_with_arrows`](Self::navigate_with_arrows) does.
    ///
    /// ```
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let group = panel()
    ///     .column()
    ///     .navigate_with_all_arrows()
    ///     .child(panel().height(px(20.0)).focusable().accessible_label("Day"))
    ///     .child(panel().height(px(20.0)).focusable().accessible_label("Night"));
    /// ```
    pub fn navigate_with_all_arrows(mut self) -> Self {
        self.handlers.arrows = Some(crate::tree::interaction::ArrowNav::Linear);
        self
    }

    /// Reports that the arrows of a container around this node just chose
    /// this one to land the focus on.
    ///
    /// Pairs with [`navigate_with_arrows`](Self::navigate_with_arrows) or
    /// [`navigate_with_all_arrows`](Self::navigate_with_all_arrows) on a
    /// container around this node: when a key of theirs resolves to this
    /// node, the handler runs before the focus moves, and even when this
    /// node already holds the focus, so an arrow whose landing is where the
    /// focus already is still reports it. What the handler does stays in
    /// the node's own hands, so a radio choice that lands chooses itself by
    /// the value it was built with.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let picked = RwSignal::new(0_usize);
    /// let (day, night) = (picked.clone(), picked.clone());
    /// let list = panel()
    ///     .column()
    ///     .navigate_with_all_arrows()
    ///     .child(
    ///         panel().height(px(20.0)).focusable().accessible_label("Day")
    ///             .on_arrow_focus(move || day.set(0)),
    ///     )
    ///     .child(
    ///         panel().height(px(20.0)).focusable().accessible_label("Night")
    ///             .on_arrow_focus(move || night.set(1)),
    ///     );
    /// ```
    pub fn on_arrow_focus(mut self, handler: impl FnMut() + 'static) -> Self {
        self.handlers.on_arrow_focus = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Opens the element `build` returns over the whole window while `open`
    /// reads `true`, placed against this node by `placement`, as a popup,
    /// a menu or a tooltip opens. The placement can be bound to a signal, as
    /// a context menu follows the point it was asked for at.
    ///
    /// The overlay escapes every clip around this node and draws over the
    /// window in the popups' [`Layer`], the last opened on top, and a press
    /// over it reaches the overlay and never the window under it. Placed
    /// beside the node, it flips to the other side where the window has no
    /// room, shifts to stay inside the window, and follows the node as a
    /// scroll moves it, and its size comes from its content alone. Placed
    /// with [`Placement::Cover`] it takes the window's size, and with
    /// [`Placement::BottomRight`] or another corner it sits in that corner
    /// of the window.
    ///
    /// Where the window system has popups, as
    /// [`Capability::Popup`](crate::window::Capability::Popup) tells, a popup or
    /// a tooltip beside the node that does not fit into the window shows in a
    /// surface of its own, which can reach over the edge of the window. That is
    /// decided when it opens, and again only when the window becomes smaller.
    /// One that is open there stays there when the window grows, so it never
    /// jumps. It is measured at the scale of the window and drawn at that of
    /// its own surface. Everything else about it stays the same.
    ///
    /// Escape, a press outside the overlay and the window losing the input
    /// focus write `false` to `open`, which closes it. A press on this node
    /// itself is not outside an overlay placed against it, so a button that
    /// toggles `open` closes the overlay with its own press. `build` runs
    /// each time the overlay opens, under a child owner that sees this node's
    /// context. Reads in the builder can subscribe an enclosing effect and
    /// leave the open and placement binding's dependencies unchanged. Keys
    /// inside the overlay bubble on to this node and its ancestors, though never
    /// past a dialog. An overlay that takes the keyboard traps the focus
    /// with [`trap_focus`](Self::trap_focus), which gives it back to this
    /// node when the overlay closes, or where it was when this node cannot
    /// take it.
    ///
    /// An overlay placed beside the node is sized by its content with no
    /// box around it, so a percentage size of its top node resolves to
    /// nothing. Give it sizes and limits in pixels.
    ///
    /// ```
    /// use smudge_core::element::Placement;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let open = RwSignal::new(false);
    /// let toggle = open.clone();
    /// let button = panel()
    ///     .width(px(24.0))
    ///     .height(px(24.0))
    ///     .on_press(move || toggle.update(|open| *open = !*open))
    ///     .overlay(open, Placement::Below, || {
    ///         panel().width(px(160.0)).height(px(120.0))
    ///     });
    /// ```
    pub fn overlay<E: IntoElement>(
        self,
        open: RwSignal<bool>,
        placement: impl Into<Value<Placement>>,
        build: impl Fn() -> E + 'static,
    ) -> Self {
        self.overlay_in(Layer::Popup, open, placement, build)
    }

    /// Opens an overlay as [`overlay`](Self::overlay) does, in `layer`
    /// rather than the popups' layer, which decides what it draws above and
    /// below as [`Layer`] describes.
    ///
    /// A dialog takes [`Layer::Dialog`] with [`Placement::Cover`], so what
    /// opens from inside it draws above it, and toasts take
    /// [`Layer::Toast`], which draws on top of everything and which a press
    /// outside, Escape and the window losing the input focus never close.
    ///
    /// ```
    /// use smudge_core::element::{Layer, Placement};
    /// use smudge_core::geometry::Color;
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::widget::panel;
    ///
    /// let open = RwSignal::new(true);
    /// let host = panel().overlay_in(Layer::Dialog, open, Placement::Cover, || {
    ///     panel().background(Color::rgba(0, 0, 0, 120))
    /// });
    /// ```
    pub fn overlay_in<E: IntoElement>(
        self,
        layer: Layer,
        open: RwSignal<bool>,
        placement: impl Into<Value<Placement>>,
        build: impl Fn() -> E + 'static,
    ) -> Self {
        let build = crate::hot::wrap(build);
        self.with_overlay(
            open,
            placement.into(),
            Rc::new(move || build().into_any()),
            [false, false],
            layer,
        )
    }

    /// Hangs the element `build` returns below `rect` while `open` is `true`,
    /// as the handle under a selection. `rect` is relative to the top left of
    /// the node.
    ///
    /// Only a finger takes hold of it, and every other pointer reaches what
    /// lies under it. The node and the views around it hear a drag that begins
    /// on it. It draws right above the overlay the node lies in, stays in part
    /// above the bottom of the window and hides while the rectangle is
    /// scrolled out of the views around the node.
    #[doc(hidden)]
    pub fn touch_handle<E: IntoElement>(
        self,
        open: RwSignal<bool>,
        rect: impl Fn() -> Rect + 'static,
        build: impl Fn() -> E + 'static,
    ) -> Self {
        self.with_overlay(
            open,
            Value::Dynamic(Rc::new(move || Placement::BelowRect(rect()))),
            Rc::new(move || build().into_any()),
            [false, true],
            Layer::Floating,
        )
    }

    /// Shows the element `build` returns below this node once the pointer
    /// has rested on the node for [`TOOLTIP_DELAY`], as a tooltip, and hides
    /// it when the pointer leaves, on a press of the node, and on Escape.
    ///
    /// The tooltip is an overlay, so it escapes every clip around the node,
    /// and the pointer passes through it to whatever lies under it. Give the
    /// node an [`accessible_description`](Self::accessible_description) of
    /// the same text, which is what a screen reader announces.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let save = panel()
    ///     .width(px(24.0))
    ///     .height(px(24.0))
    ///     .accessible_description("Save the map")
    ///     .tooltip(|| panel().width(px(80.0)).height(px(20.0)).background(Color::BLACK));
    /// ```
    pub fn tooltip<E: IntoElement>(self, build: impl Fn() -> E + 'static) -> Self {
        self.tooltip_placed(Value::Static(Placement::Below), build)
    }

    /// Shows a tooltip as [`tooltip`](Self::tooltip) does, with the same
    /// delay and the same ways to hide it, but below the rectangle `anchor`
    /// returns when it opens, in logical pixels relative to the top left of
    /// the node's rectangle, flipping above it where the window has no room
    /// below. Where `anchor` returns `None` the tooltip goes below the whole
    /// node. A paragraph uses it to show a tooltip under the word the
    /// pointer rests on.
    ///
    /// `anchor` runs inside a reactive effect, so a signal it reads moves
    /// the open tooltip when it changes.
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Rect};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let line = panel()
    ///     .width(px(200.0))
    ///     .height(px(60.0))
    ///     .tooltip_at(
    ///         || Some(Rect::new(40.0, 0.0, 90.0, 20.0)),
    ///         || panel().width(px(80.0)).height(px(20.0)).background(Color::BLACK),
    ///     );
    /// ```
    pub fn tooltip_at<E: IntoElement>(
        self,
        anchor: impl Fn() -> Option<Rect> + 'static,
        build: impl Fn() -> E + 'static,
    ) -> Self {
        let anchor = crate::hot::wrap(anchor);
        self.tooltip_placed(
            Value::Dynamic(Rc::new(move || {
                anchor().map_or(Placement::Below, Placement::BelowRect)
            })),
            build,
        )
    }

    /// Sets how long the pointer rests on this node before its
    /// [`tooltip`](Self::tooltip) shows, in place of the delay that
    /// [`App::set_tooltip_delay`](crate::app::App::set_tooltip_delay) sets for
    /// the whole app. It can come before or after the tooltip.
    ///
    /// With a delay of zero the tooltip shows in the next frame.
    ///
    /// ```
    /// use std::time::Duration;
    /// use smudge_core::widget::panel;
    ///
    /// let save = panel()
    ///     .tooltip(panel)
    ///     .tooltip_delay(Duration::from_millis(150));
    /// ```
    pub fn tooltip_delay(mut self, delay: std::time::Duration) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_default();
        let own = watchers.tooltips.get_or_insert_default();
        own.delay.set(Some(delay));
        self
    }

    /// Shows the [`tooltip`](Self::tooltip) of this node also while it has the
    /// keyboard focus, for a text that helps to decide whether to press it.
    ///
    /// It shows at once when the keyboard moves the focus here and goes when
    /// the focus does, unless the pointer still rests on the node. A focus that
    /// a press brought shows nothing. This can come before or after the tooltip.
    ///
    /// ```
    /// use smudge_core::widget::panel;
    ///
    /// let save = panel().focusable().tooltip(panel).tooltip_on_focus();
    /// ```
    pub fn tooltip_on_focus(mut self) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_default();
        let own = watchers.tooltips.get_or_insert_default();
        own.on_focus.set(true);
        self
    }

    /// Adds the hover and press watchers of a tooltip and the overlay that
    /// shows it at `placement`, for [`tooltip`](Self::tooltip) and
    /// [`tooltip_at`](Self::tooltip_at).
    fn tooltip_placed<E: IntoElement>(
        mut self,
        placement: Value<Placement>,
        build: impl Fn() -> E + 'static,
    ) -> Self {
        let open = RwSignal::new(false);
        // Each enter, leave and press starts a new wait, so a timer an
        // earlier one set opens nothing.
        let wait = Rc::new(std::cell::Cell::new(0u64));
        let (shows, hover_wait) = (open.clone(), Rc::clone(&wait));
        let watchers = self.handlers.watchers.get_or_insert_default();
        let rules = Rc::clone(watchers.tooltips.get_or_insert_default());
        let [hovered, focused] = std::array::from_fn(|_| Rc::new(std::cell::Cell::new(false)));
        let (rests, holds) = (Rc::clone(&hovered), Rc::clone(&focused));
        let (keeps, focus_rules) = (open.clone(), Rc::clone(&rules));
        watchers.keyboard_focus.push(Box::new(move |on| {
            let on = on && focus_rules.on_focus.get();
            if holds.replace(on) != on && (on || !rests.get()) && keeps.get() != on {
                keeps.set(on);
            }
        }));
        watchers.hover.push(Box::new(move |inside| {
            hover_wait.set(hover_wait.get() + 1);
            hovered.set(inside);
            if !inside {
                if shows.get() && !focused.get() {
                    shows.set(false);
                }
                return;
            }
            let (expected, current, opens) =
                (hover_wait.get(), Rc::clone(&hover_wait), shows.clone());
            let delay = rules.delay.get();
            let delay = delay.unwrap_or_else(crate::timer::tooltip_delay);
            crate::timer::after(delay, move || {
                if current.get() == expected {
                    opens.set(true);
                }
            });
        }));
        let hides = open.clone();
        watchers.press.push(Box::new(move || {
            wait.set(wait.get() + 1);
            if hides.get() {
                hides.set(false);
            }
        }));
        let build = crate::hot::wrap(build);
        self.with_overlay(
            open,
            placement,
            Rc::new(move || build().into_any()),
            [true, false],
            Layer::Tooltip,
        )
    }

    /// Adds the overlays that `add` gives a stand-in for this node, once `when`
    /// first returns `true`. Until then they cost the node a single binding.
    ///
    /// Everything but the overlays of the stand-in is dropped. `add` runs
    /// inside the node's owner. `when` runs inside a binding, and not again
    /// after it returned `true`.
    #[doc(hidden)]
    pub fn late_overlays(
        mut self,
        when: impl Fn() -> bool + 'static,
        add: impl FnOnce(Element<Slot>) -> Element<Slot> + 'static,
    ) -> Self {
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                let mut add = Some(add);
                RenderEffect::new_unwrapped(move || {
                    let Some(add) = add.take_if(|_| when()) else {
                        return;
                    };
                    queue.push_mount(id, move |tree, child_queue| {
                        if let Some(owner) = tree.owner(id) {
                            owner.with(|| {
                                for binding in add(Element::new(Slot)).bindings {
                                    (binding.install)(id, child_queue);
                                }
                            });
                        }
                    });
                })
            }),
        });
        self
    }

    /// Adds the binding that mounts the overlay `build` builds while `open`
    /// reads `true`, as [`overlay`](Self::overlay) and
    /// [`tooltip`](Self::tooltip) describe.
    fn with_overlay(
        mut self,
        open: RwSignal<bool>,
        placement: Value<Placement>,
        build: Rc<dyn Fn() -> AnyElement>,
        [passes_pointer, marks]: [bool; 2],
        layer: Layer,
    ) -> Self {
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |id, queue| {
                let queue = queue.clone();
                let mounted: Rc<RefCell<Option<(WidgetId, Owner)>>> = Rc::new(RefCell::new(None));
                let exiting: Rc<RefCell<Option<WidgetId>>> = Rc::new(RefCell::new(None));
                let placement = placement.clone();
                RenderEffect::new_unwrapped(move || {
                    let visible = open.get();
                    let placement = match &placement {
                        Value::Static(placement) => *placement,
                        Value::Dynamic(get) => get(),
                    };
                    let (mounted, exiting) = (Rc::clone(&mounted), Rc::clone(&exiting));
                    let (build, open) = (Rc::clone(&build), open.clone());
                    queue.push_mount(id, move |tree, child_queue| {
                        let mut mounted = mounted.borrow_mut();
                        let mut exiting = exiting.borrow_mut();
                        match (visible, mounted.take()) {
                            (true, None) => {
                                let back = bring_back(exiting.take(), tree);
                                if let Ok((top, _)) = &back {
                                    tree.reopen_overlay(*top);
                                    tree.set_overlay_placement(*top, placement);
                                }
                                *mounted = or_mount(back, tree, |tree| {
                                    let opening = Opening {
                                        placement,
                                        open,
                                        passes_pointer,
                                        marks,
                                        layer,
                                    };
                                    mount_overlay(id, tree, child_queue, opening, || build())
                                });
                            }
                            (false, Some((top, owner))) => match tree.begin_exit(top, owner) {
                                Ok(()) => *exiting = Some(top),
                                Err(owner) => unmount_child(top, &owner, tree),
                            },
                            (true, Some((top, owner))) => {
                                tree.set_overlay_placement(top, placement);
                                *mounted = Some((top, owner));
                            }
                            (false, None) => {}
                        }
                    });
                })
            }),
        });
        self
    }

    /// Runs `handler` with `true` when the keyboard focus enters this node or
    /// a node inside it from outside, and with `false` when it leaves them
    /// all, as a form field that checks its text when the user moves on
    /// does.
    ///
    /// Nodes inside an overlay this node opened count as inside it. Moving
    /// the focus among the nodes inside runs nothing.
    ///
    /// ```
    /// use smudge_core::widget::panel;
    ///
    /// let field = panel().on_focus_within(|inside| {
    ///     if !inside {
    ///         // Check what was typed.
    ///     }
    /// });
    /// ```
    pub fn on_focus_within(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        self.handlers.on_focus_within = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs after a primary press resolves keyboard focus if this node or a
    /// descendant held focus before the press. It also runs when the focus
    /// stays on the same node.
    ///
    /// A press on a target with [`Self::keeps_focus`] or outside the active
    /// focus trap does not run the handler. The handler does not affect hit testing.
    pub fn on_pointer_focus_gesture(mut self, handler: impl FnMut() + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.pointer_focus_gesture = Some(Box::new(crate::hot::wrap_mut(handler)));
        self
    }

    /// Locks the pointer to the window while `locked` reads `true`, for a
    /// view that flies a camera or drags a value past the window's edge.
    ///
    /// While the node holds the lock, the windowing layer hides the pointer
    /// and keeps it where it was, and the pointer's raw motion reaches the
    /// node's [`on_pointer_motion`](Self::on_pointer_motion), not clamped to
    /// the window. Escape and the window losing the input focus end the
    /// lock and write `false` to `locked`, so the app hears it, and Escape
    /// then reaches no key handler. A disabled or hidden node holds no lock
    /// while it stays so. When several nodes ask, the one mounted last
    /// holds it.
    ///
    /// `true` is what the app wants, and the system decides when the pointer
    /// is locked. A Wayland compositor can take the lock away and give it back,
    /// while `locked` stays `true`. The pointer then shows, and no motion arrives
    /// until the compositor holds it again.
    ///
    /// Where the window system cannot keep the pointer in place, it keeps it
    /// inside the window, hidden, and the raw motion still arrives. A Wayland
    /// compositor without locks has no such substitute, and the pointer stays free
    /// there. On the
    /// web the browser grants the lock only during a user gesture, so turn
    /// the signal on from a press handler.
    ///
    /// ```
    /// use smudge_core::input::{Handled, PointerButton};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let flying = RwSignal::new(false);
    /// let (start, stop) = (flying.clone(), flying.clone());
    /// let view = panel()
    ///     .lock_pointer(flying)
    ///     .on_button_down(move |event| {
    ///         if event.button != PointerButton::Secondary {
    ///             return Handled::No;
    ///         }
    ///         start.set(true);
    ///         Handled::Yes
    ///     })
    ///     .on_button_up(move |_| stop.set(false))
    ///     .on_pointer_motion(|delta| {
    ///         let _ = (delta.x, delta.y);
    ///     });
    /// ```
    pub fn lock_pointer(mut self, locked: RwSignal<bool>) -> Self {
        self.pointer_lock = Some(locked);
        self
    }

    /// Runs `handler` with the pointer's raw motion while the node holds the
    /// pointer lock that [`lock_pointer`](Self::lock_pointer) asks for, in
    /// the device's own units, about a pixel each on most platforms, so a
    /// view scales it to the sensitivity it wants.
    pub fn on_pointer_motion(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        self.handlers.on_pointer_motion = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when a key event reaches the node while the node or one
    /// of its descendants holds the keyboard focus.
    ///
    /// The event walks up from the focused node, and the first handler that
    /// returns [`Handled::Yes`] stops it, so a handler that takes a key hides
    /// it from its ancestors. Tab moves the focus away only when no handler
    /// took the Tab key. This makes the node focusable, so a press on it or a
    /// Tab puts the focus on it.
    ///
    /// The handler runs inside the node's owner, so it can write the signals
    /// the element's bindings read.
    ///
    /// ```
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::input::{Handled, InputEvent, Key, KeyEvent};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let enters = Rc::new(Cell::new(0u32));
    /// let counted = Rc::clone(&enters);
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 100.0,
    ///             height: 60.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     move || {
    ///         panel().child(
    ///             panel()
    ///                 .width(px(40.0))
    ///                 .height(px(20.0))
    ///                 .on_key(move |event: &KeyEvent| {
    ///                     if event.pressed && event.key == Key::Enter {
    ///                         counted.set(counted.get() + 1);
    ///                         Handled::Yes
    ///                     } else {
    ///                         Handled::No
    ///                     }
    ///                 }),
    ///         )
    ///     },
    /// );
    /// app.frame();
    ///
    /// // Tab moves the focus to the panel, which then hears the Enter key.
    /// app.handle_event(InputEvent::Key(KeyEvent {
    ///     key: Key::Tab,
    ///     pressed: true,
    ///     repeat: false,
    ///     modifiers: Default::default(),
    ///     text: None,
    /// }));
    /// app.handle_event(InputEvent::Key(KeyEvent {
    ///     key: Key::Enter,
    ///     pressed: true,
    ///     repeat: false,
    ///     modifiers: Default::default(),
    ///     text: None,
    /// }));
    /// assert_eq!(enters.get(), 1);
    /// ```
    pub fn on_key(mut self, handler: impl FnMut(&KeyEvent) -> Handled + 'static) -> Self {
        let mut handler = crate::hot::wrap1_ref_mut(handler);
        self.handlers.on_key = Some(Box::new(move |event, _| handler(event)));
        self.focusable = true;
        self
    }

    /// Receives keys like [`on_key`](Self::on_key), with the resolved writing
    /// direction of this node. A key bubbling from a descendant uses this
    /// node's direction, even if the descendant has a different override.
    /// The event itself is unchanged.
    ///
    /// This makes the node focusable and replaces any previous key handler
    /// set on it.
    ///
    /// ```
    /// use smudge_core::input::{Handled, Key};
    /// use smudge_core::style::WritingDirection;
    /// use smudge_core::widget::panel;
    ///
    /// let control = panel().on_key_with_direction(|event, direction| {
    ///     let forward = match direction {
    ///         WritingDirection::LeftToRight => Key::ArrowRight,
    ///         WritingDirection::RightToLeft => Key::ArrowLeft,
    ///     };
    ///     if event.pressed && event.key == forward {
    ///         Handled::Yes
    ///     } else {
    ///         Handled::No
    ///     }
    /// });
    /// ```
    pub fn on_key_with_direction(
        mut self,
        handler: impl FnMut(&KeyEvent, WritingDirection) -> Handled + 'static,
    ) -> Self {
        self.handlers.on_key = Some(Box::new(crate::hot::wrap2_ref_mut(handler)));
        self.focusable = true;
        self
    }

    /// Runs `handler` for a pressed key left unhandled by ordinary key
    /// handlers while this node or a descendant holds focus. The nearest
    /// fallback runs first. Fallbacks do not cross from an overlay into its
    /// host, and unlike [`on_key`](Self::on_key), this adds no Tab stop.
    /// Taking the key turns on keyboard navigation mode.
    pub fn on_unhandled_key(mut self, handler: impl FnMut(&KeyEvent) -> Handled + 'static) -> Self {
        self.handlers
            .watchers
            .get_or_insert_default()
            .on_unhandled_key = Some(Box::new(crate::hot::wrap1_ref_mut(handler)));
        self
    }

    /// Runs `handler` for a key before the focused node hears it, while
    /// this node or a descendant holds the focus, or while nothing holds it
    /// and this node is the root.
    ///
    /// Every key travels in two phases. In the capture phase it goes from
    /// the top of the focused chain down to the focused node, and each node
    /// with a capture handler hears it, the outermost first. In the bubbling
    /// phase it goes from the focused node up through the
    /// [`on_key`](Self::on_key) handlers. A capture handler that returns
    /// [`Handled::Yes`] takes the key: nothing below it and no `on_key`
    /// hears it. Use this for shortcuts that must win over whatever holds
    /// the focus, such as a command palette at the window's root, which
    /// would otherwise lose Ctrl+K to a focused text field. An unhandled Tab
    /// still moves the focus after both phases.
    ///
    /// While a focus trap is active, capture starts at the trap, so the
    /// window behind a dialog does not take the dialog's keys. Inside an
    /// overlay, capture starts where bubbling ends: at the root for a popup,
    /// whose keys bubble out into its host, and at the dialog itself for a
    /// dialog. While the focused widget holds an open input-method
    /// composition, as [`Widget::composing`]
    /// reports, no capture handler runs and the key goes straight to the
    /// focused node, so an Escape that cancels the composition or an Enter
    /// that confirms it never reaches a shortcut. The handler hears presses,
    /// releases and repeats, runs inside
    /// the node's owner, and unlike `on_key` adds no Tab stop. A node keeps
    /// one capture handler, and a later call replaces it.
    ///
    /// ```
    /// use smudge_core::input::{Handled, Key};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let palette_open = RwSignal::new(false);
    /// let root = panel().on_key_capture(move |event| {
    ///     let ctrl_k = event.modifiers.control && event.key == Key::Character("k".into());
    ///     if event.pressed && ctrl_k {
    ///         palette_open.set(true);
    ///         Handled::Yes
    ///     } else {
    ///         Handled::No
    ///     }
    /// });
    /// ```
    pub fn on_key_capture(mut self, handler: impl FnMut(&KeyEvent) -> Handled + 'static) -> Self {
        self.handlers
            .watchers
            .get_or_insert_default()
            .on_key_capture = Some(Box::new(crate::hot::wrap1_ref_mut(handler)));
        self
    }

    /// Runs the handler set with [`Element::on_press`] when the node holds
    /// the keyboard focus and a fresh press of Enter or Space arrives.
    ///
    /// This is how a button fires from the keyboard with the same handler its
    /// pointer press uses. The activation runs before any
    /// [`Element::on_key`] handler on the same node, and a key repeat fires
    /// nothing. A press handler that ran takes the key, so it does not reach
    /// an ancestor; without a press handler the key bubbles as usual.
    ///
    /// This makes the node focusable, like [`Element::on_key`] does.
    pub fn activate_on_keys(mut self) -> Self {
        self.handlers.activate_on_keys = true;
        self.focusable = true;
        self
    }

    /// Runs `handler` when the node gains (`true`) or loses (`false`) the
    /// keyboard focus.
    ///
    /// The handler does not make the node focusable; pair it with
    /// [`Element::focusable`] for that. It runs inside the node's owner, so it
    /// can write the signals the element's bindings read. A node that is
    /// removed while focused clears the focus without hearing `on_focus` again,
    /// because its handlers are being torn down with it.
    ///
    /// The handler hears only real moves of the keyboard focus. The window
    /// losing or regaining the operating system's input focus leaves the
    /// focus where it is and runs no handler, and code that should react to
    /// it reads [`window::focused`](crate::window::focused).
    pub fn on_focus(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        self.handlers.on_focus = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Lets the tree scroll the node to bring the focused node into view,
    /// and runs `handler` with the node's new scroll offset each time it
    /// does.
    ///
    /// When Tab, autofocus, a remount that restores the focus, a focus trap
    /// that hides or goes away and hands the focus back, or
    /// [`App::request_focus`](crate::app::App::request_focus) moves the
    /// focus, the next layout scrolls every ancestor of the focused node that
    /// set this handler, deepest first. An ancestor whose child on the way to
    /// the focused node is absolutely positioned does not scroll, because its
    /// offset never moves that child. Each one moves its offset on each axis
    /// by the least that brings the focused node inside its content box, or
    /// aligns the node's top or horizontal reading start with the content
    /// box's when the node is taller or wider than it. Each coordinate stays
    /// between zero and the furthest its flowing content reaches on that
    /// axis. The handler receives the physical scroll offset, which is
    /// negative on the horizontal axis in a right-to-left container. An
    /// ancestor further up reveals the part of the node that the one inside
    /// it shows, so nested views each scroll. A node already in view moves
    /// nothing, and the handler then does not run. A pointer press that
    /// focuses a node does not scroll, because the node is under the
    /// pointer.
    ///
    /// The tree sets the offset itself, in the frame the focus moved, so the
    /// handler is where a node whose offset is bound to a signal writes the
    /// new offset back, and the binding then applies the offset already in
    /// place. A node that also follows the end of its content with
    /// [`Element::follow`] is pinned again by the next layout pass unless
    /// the handler releases the follow signal. The handler runs inside the
    /// node's owner.
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::element::Element;
    /// use smudge_core::geometry::{Color, Point, Size};
    /// use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::{Overflow, px};
    /// use smudge_core::widget::{Panel, panel};
    ///
    /// let offset = RwSignal::new(0.0);
    /// let view = {
    ///     let read = offset.clone();
    ///     let write = offset.clone();
    ///     move || {
    ///         Element::new(Panel)
    ///             .column()
    ///             .height(px(100.0))
    ///             .overflow(Overflow::Scroll)
    ///             .scroll_offset(move || Point { x: 0.0, y: read.get() })
    ///             .on_reveal(move |revealed| write.set(revealed.y))
    ///             .child(panel().height(px(300.0)).shrink(0.0))
    ///             .child(panel().height(px(20.0)).shrink(0.0).focusable())
    ///     }
    /// };
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 100.0,
    ///             height: 100.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     view,
    /// );
    /// app.frame();
    ///
    /// app.handle_event(InputEvent::Key(KeyEvent {
    ///     key: Key::Tab,
    ///     pressed: true,
    ///     repeat: false,
    ///     modifiers: Modifiers::default(),
    ///     text: None,
    /// }));
    /// app.frame();
    ///
    /// // The focused panel spans 300 to 320, so the view shows its bottom edge.
    /// assert_eq!(offset.read(|value| *value), 220.0);
    /// ```
    pub fn on_reveal(mut self, handler: impl FnMut(Point) + 'static) -> Self {
        self.handlers.on_reveal = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Runs `handler` when the person asks the system to go back, while this
    /// node is mounted and shows.
    ///
    /// The action goes to what was added last: an open popup or dialog, which it
    /// closes, or a handler of a mounted element or of
    /// [`window::on_back`](crate::window::on_back). A hidden element and one that
    /// fades out are passed over. While anything takes the action, the system does
    /// nothing of its own.
    ///
    /// ```
    /// use smudge_core::element::show;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::widget::panel;
    ///
    /// let details = RwSignal::new(true);
    /// let (open, close) = (details.clone(), details);
    /// let page = show(
    ///     move || open.get(),
    ///     move || {
    ///         let close = close.clone();
    ///         panel().on_back(move || close.set(false))
    ///     },
    /// );
    /// ```
    pub fn on_back(mut self, handler: impl FnMut() + 'static) -> Self {
        let handler = crate::hot::wrap_mut(handler);
        self.bindings.push(Binding {
            key: None,
            install: Box::new(move |id, _| {
                crate::back::add(Some(id), handler);
                RenderEffect::new_unwrapped(|| {})
            }),
        });
        self
    }

    /// Runs `handler` with the node's rectangle after a layout pass that
    /// moved or resized it, as a minimap or a scroll marker that places
    /// itself by its content does.
    ///
    /// The rectangle leaves out the scroll offsets of the views around the
    /// node, so scrolling runs nothing, and two nodes inside the same scroll
    /// view measure their distance in its content, also from one row of a
    /// virtual list to another. Outside such rows these are the paint
    /// coordinates. The handler runs inside the node's owner after its geometry
    /// changes in a layout round. A signal it writes settles in the same frame
    /// and may cause another layout round, under the frame's round limit. A
    /// hidden node lays out empty, so hiding a node runs the handler with
    /// an empty rectangle, and a node that first lays out empty hears
    /// nothing until it gets a rectangle.
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Rect, Size};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let laid_out = RwSignal::new(Rect::default());
    /// let view = {
    ///     let laid_out = laid_out.clone();
    ///     move || {
    ///         let laid_out = laid_out.clone();
    ///         panel()
    ///             .column()
    ///             .child(panel().height(px(30.0)).shrink(0.0))
    ///             .child(
    ///                 panel()
    ///                     .height(px(20.0))
    ///                     .shrink(0.0)
    ///                     .on_layout(move |rect| laid_out.set(rect)),
    ///             )
    ///     }
    /// };
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 100.0,
    ///             height: 100.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     view,
    /// );
    /// app.frame();
    ///
    /// assert_eq!(laid_out.get(), Rect::new(0.0, 30.0, 100.0, 50.0));
    /// ```
    pub fn on_layout(mut self, handler: impl FnMut(Rect) + 'static) -> Self {
        let watchers = self.handlers.watchers.get_or_insert_with(Default::default);
        watchers.on_layout = Some(Box::new(crate::hot::wrap1_mut(handler)));
        self
    }

    /// Binds one property of the element's own widget.
    ///
    /// The first argument names the property: pass a value of a marker type, usually a
    /// unit struct, that stands for it and for nothing else. The last call
    /// for a key wins, fixed or bound, the way it does for the style
    /// builders: a later call drops the binding an earlier call with a key
    /// of the same type recorded. Bindings with different key types all
    /// stay, and they apply in the order they were made.
    ///
    /// `apply` writes the value into the widget and returns how much of the
    /// node the write invalidated. A write that changes what the widget
    /// measures returns [`Dirty::Layout`], and the node is laid out and painted
    /// again. A paint-only write returns [`Dirty::Paint`]. If the write adds
    /// or removes the widget's role, the accessibility tree also updates the
    /// parent of its exposed children. An explicit [`Element::role`] keeps
    /// the widget in the accessibility tree throughout.
    ///
    /// ```
    /// use smudge_core::element::Element;
    /// use smudge_core::paint::PaintOp;
    /// use smudge_core::tree::Dirty;
    /// use smudge_core::widget::{PaintCx, Widget};
    ///
    /// struct Dot(f32);
    ///
    /// impl Widget for Dot {
    ///     fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    /// }
    ///
    /// /// The key of the dot's radius.
    /// struct Radius;
    ///
    /// let element = Element::new(Dot(0.0)).bind(Radius, 3.0, |dot, value| {
    ///     dot.0 = value;
    ///     Dirty::Paint
    /// });
    /// ```
    pub fn bind<K: 'static, T: 'static>(
        mut self,
        _key: K,
        value: impl Into<Value<T>>,
        apply: fn(&mut W, T) -> Dirty,
    ) -> Self {
        let key = Key::Widget(TypeId::of::<K>());
        self.drop_bindings(key);
        match value.into() {
            Value::Static(value) => {
                apply(&mut self.widget, value);
            }
            Value::Dynamic(get) => self.bindings.push(Binding::widget(key, get, apply, false)),
        }
        self
    }

    /// Binds a property of the element's own widget that is worked out from
    /// the frame, such as the scroll that brings a caret into view.
    ///
    /// It is [`Element::bind`], but `apply` runs in a frame alone, after the
    /// bindings that are not late.
    /// [`App::apply_updates`](crate::app::App::apply_updates), which brings
    /// the widgets up to date between two frames, leaves it out, so what it
    /// costs is paid once a frame however often the value changes before it.
    pub fn bind_late<K: 'static, T: 'static>(
        mut self,
        _key: K,
        value: impl Fn() -> T + 'static,
        apply: fn(&mut W, T) -> Dirty,
    ) -> Self {
        let key = Key::Widget(TypeId::of::<K>());
        self.drop_bindings(key);
        self.bindings
            .push(Binding::widget(key, Rc::new(value), apply, true));
        self
    }
}

/// An element with its widget type erased, so that a parent can hold children
/// of different widget types.
///
/// Build one with [`IntoElement::into_any`]. Its contents are private: only
/// mounting reads them.
pub struct AnyElement {
    /// The node's widget.
    widget: Box<dyn Widget>,
    /// The style the node starts with.
    style: Style,
    /// Fields explicitly authored on the element.
    inline_fields: PropSet,
    style_tags: Option<Box<StyleTags>>,
    /// Bindings installed when the node mounts.
    bindings: Vec<Binding>,
    /// The style patches per interaction state, when a variant builder ran.
    variants: Option<Variants>,
    /// The input handlers the node will own.
    handlers: Handlers,
    /// Whether the node starts disabled.
    disabled: bool,
    /// Whether the node starts invalid.
    invalid: Option<bool>,
    /// The cursor the node sets for the pointer over it, when its element
    /// set a static one.
    cursor: Option<crate::window::Cursor>,
    /// A fixed direction for this subtree, when the element sets one.
    writing_direction: Option<WritingDirection>,
    /// Whether the node can take the keyboard focus.
    focusable: bool,
    /// Whether a press on the node leaves the keyboard focus where it is.
    keeps_focus: bool,
    /// Whether the node requests the focus on the first frame after it is
    /// laid out.
    autofocus: bool,
    /// Whether the node gives the focus to the first focusable node inside
    /// it once it is laid out visible.
    autofocus_first: bool,
    /// Whether the node keeps Tab movement inside its subtree while it is
    /// mounted.
    trap_focus: bool,
    /// The signal that pins the node's scroll offset to the end of its
    /// content while it reads `true`.
    follow_end: Option<RwSignal<bool>>,
    /// The signal that locks the pointer to the node while it reads `true`.
    pointer_lock: Option<RwSignal<bool>>,
    /// The spring the node fades in under when it mounts, when the element
    /// asked for one.
    enter: Option<Spring>,
    /// The spring the node fades out under when a parent removes it, when
    /// the element asked for one.
    exit: Option<Spring>,
    /// The role the accessibility projection reports, when an element set
    /// one.
    a11y_role: Option<Role>,
    /// The accessible label an element set, when it set one.
    a11y_label: Option<Value<String>>,
    /// The accessible name used only when the control supplies none.
    default_a11y_label: Option<Value<String>>,
    /// The checked state an element set, when it set one.
    a11y_checked: Option<Value<Checked>>,
    /// The accessible description the element sets, when it sets one.
    a11y_description: Option<Value<String>>,
    /// The accessible description used only when the control supplies none.
    default_a11y_description: Option<Value<String>>,
    /// The accessible value the element sets, when it sets one.
    a11y_value: Option<Value<String>>,
    /// Whether the element sets the node as the picked choice, when it does.
    a11y_selected: Option<Value<bool>>,
    /// Whether the element sets what the node opens as open, when it does.
    a11y_expanded: Option<Value<bool>>,
    /// The value and range an element set, when it set one.
    a11y_range: Option<Value<ValueRange>>,
    /// The place in a set an element set, when it set one.
    a11y_position: Option<Value<usize>>,
    /// The size of the set an element holds, when it set one.
    a11y_set_size: Option<Value<usize>>,
    /// The heading level an element set, when it set one.
    a11y_level: Option<Value<usize>>,
    /// The row index an element set, when it set one.
    a11y_row_index: Option<Value<usize>>,
    /// The column index an element set, when it set one.
    a11y_column_index: Option<Value<usize>>,
    /// The row count an element set, when it set one.
    a11y_row_count: Option<Value<usize>>,
    /// The column count an element set, when it set one.
    a11y_column_count: Option<Value<usize>>,
    /// The sort direction an element set, when it set one.
    a11y_sort_direction: Option<Value<Option<SortDirection>>>,
    /// The scroll offset written to the node when it mounts.
    scroll_offset: Point,
    /// The children, in paint order.
    children: Vec<AnyElement>,
    /// Where the element was created, for the devtools.
    #[cfg(feature = "devtools")]
    created_at: &'static std::panic::Location<'static>,
}

impl AnyElement {
    fn apply_child_style(&mut self, style: &dyn Fn(&Style, PatchBuilder) -> PatchBuilder) {
        let patch = style(&self.style, PatchBuilder::default()).patch();
        patch.apply(&mut self.style);
        self.inline_fields.union(patch.fields());
    }

    /// Erases the widget type of `element`.
    fn new<W: Widget>(element: Element<W>) -> AnyElement {
        AnyElement {
            widget: Box::new(element.widget),
            style: element.style,
            inline_fields: element.inline_fields,
            style_tags: element.style_tags,
            bindings: element.bindings,
            variants: element.variants,
            handlers: element.handlers,
            disabled: element.disabled,
            invalid: element.invalid,
            cursor: element.cursor,
            writing_direction: element.writing_direction,
            focusable: element.focusable,
            keeps_focus: element.keeps_focus,
            autofocus: element.autofocus,
            autofocus_first: element.autofocus_first,
            trap_focus: element.trap_focus,
            follow_end: element.follow_end,
            pointer_lock: element.pointer_lock,
            enter: element.enter,
            exit: element.exit,
            a11y_role: element.a11y_role,
            a11y_label: element.a11y_label,
            default_a11y_label: element.default_a11y_label,
            a11y_checked: element.a11y_checked,
            a11y_description: element.a11y_description,
            default_a11y_description: element.default_a11y_description,
            a11y_value: element.a11y_value,
            a11y_selected: element.a11y_selected,
            a11y_expanded: element.a11y_expanded,
            a11y_range: element.a11y_range,
            a11y_position: element.a11y_position,
            a11y_set_size: element.a11y_set_size,
            a11y_level: element.a11y_level,
            a11y_sort_direction: element.a11y_sort_direction,
            a11y_row_index: element.a11y_row_index,
            a11y_column_index: element.a11y_column_index,
            a11y_row_count: element.a11y_row_count,
            a11y_column_count: element.a11y_column_count,
            scroll_offset: element.scroll_offset,
            children: element.children,
            #[cfg(feature = "devtools")]
            created_at: element.created_at,
        }
    }
}

/// Converts an element into the erased form a parent stores.
///
/// Return `impl IntoElement` when callers only need to place a helper's
/// result. This keeps the concrete widget type out of the return signature.
///
/// ```
/// use smudge_core::element::IntoElement;
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
///
/// fn section() -> impl IntoElement {
///     panel().padding(px(12.0)).child(panel().height(px(32.0)))
/// }
///
/// let view = panel().child(section());
/// ```
///
/// Return [`Element<W>`](Element) instead if callers need its builder methods.
pub trait IntoElement {
    /// Erases the widget type of this element.
    fn into_any(self) -> AnyElement;
}

impl<W: Widget> IntoElement for Element<W> {
    fn into_any(self) -> AnyElement {
        AnyElement::new(self)
    }
}

impl IntoElement for AnyElement {
    fn into_any(self) -> AnyElement {
        self
    }
}

/// Builds and mounts an app root under the same explicit parent on every build.
pub(crate) fn mount_app_root<E: IntoElement>(
    build: impl FnOnce() -> E,
    tree: &mut WidgetTree,
    queue: &UpdateQueue,
    owner: &Owner,
) {
    owner.with(|| {
        mount_named(
            build().into_any(),
            tree,
            queue,
            Attach::Child(None),
            None,
            Some(owner),
        )
    });
}

/// Mounts `element` as a child of `parent`, or as the root when `parent` is
/// `None`, and returns the id of the node it created.
///
/// The node starts at [`Dirty::Layout`]. Bindings are installed inside the
/// node's owner and run once immediately, so the updates they queue are applied
/// before the first layout.
pub(crate) fn mount(
    element: AnyElement,
    tree: &mut WidgetTree,
    queue: &UpdateQueue,
    parent: Option<WidgetId>,
) -> WidgetId {
    mount_named(element, tree, queue, Attach::Child(parent), None, None)
}

/// How long the pointer rests on a node before its
/// [`tooltip`](Element::tooltip) shows, unless
/// [`App::set_tooltip_delay`](crate::app::App::set_tooltip_delay) or
/// [`Element::tooltip_delay`] sets another time.
pub const TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_millis(600);

/// Where a mounted element's node goes.
enum Attach {
    /// Last among the children of the parent, or as the root without one.
    Child(Option<WidgetId>),
    /// As the top node of an overlay that `host` opened.
    Overlay {
        /// The node that opened the overlay.
        host: WidgetId,
        /// How the overlay opens.
        opening: Opening,
    },
}

/// How a list row's owners stand in the key of a value carried across a
/// remount.
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
use crate::reactive::carry::RowKey;

/// How a list row's owners stand in the key of a value carried across a
/// remount, which only hot reload knows of: no other build names a row.
#[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
type RowKey = std::convert::Infallible;

/// Gives the owners of the mounted row `child`, the one its build ran in
/// and the one of its node, the names `row` stands for.
fn name_row(tree: &WidgetTree, child: WidgetId, owner: &Owner, row: Option<&RowKey>) {
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    if let Some(row) = row {
        crate::reactive::carry::name_owner(owner.data(), row, false);
        if let Some(node_owner) = tree.owner(child) {
            crate::reactive::carry::name_owner(node_owner.data(), row, true);
        }
    }
    #[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
    let _ = (tree, child, owner, row);
}

/// Mounts `element` like [`mount`], and gives the owner of its node the
/// name of the list row it is, before anything under the node creates a
/// value.
fn mount_named(
    element: AnyElement,
    tree: &mut WidgetTree,
    queue: &UpdateQueue,
    attach: Attach,
    row: Option<RowKey>,
    owner: Option<&Owner>,
) -> WidgetId {
    let AnyElement {
        widget,
        style,
        inline_fields,
        style_tags,
        mut bindings,
        variants,
        handlers,
        disabled,
        invalid,
        cursor,
        writing_direction,
        focusable,
        keeps_focus,
        autofocus,
        autofocus_first,
        trap_focus,
        follow_end,
        pointer_lock,
        enter,
        exit,
        a11y_role,
        a11y_label,
        default_a11y_label,
        a11y_checked,
        a11y_description,
        default_a11y_description,
        a11y_value,
        a11y_selected,
        a11y_expanded,
        a11y_range,
        a11y_position,
        a11y_set_size,
        a11y_level,
        a11y_sort_direction,
        a11y_row_index,
        a11y_column_index,
        a11y_row_count,
        a11y_column_count,
        scroll_offset,
        mut children,
        #[cfg(feature = "devtools")]
        created_at,
    } = element;
    let id = match attach {
        Attach::Child(parent) => tree.insert_owned(parent, owner, widget, style),
        Attach::Overlay { host, opening } => {
            tree.insert_overlay(host, owner, widget, style, opening)
        }
    };
    #[cfg(feature = "devtools")]
    tree.set_created_at(id, created_at);
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    if let Some(row) = &row
        && let Some(owner) = tree.owner(id)
    {
        crate::reactive::carry::name_owner(owner.data(), row, true);
    }
    #[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
    let _ = row;
    tree.set_inline_fields(id, inline_fields);
    tree.set_variants(id, variants.map(Rc::new));
    tree.set_disabled(id, disabled);
    tree.set_invalid(id, invalid.unwrap_or(false));
    tree.set_cursor(id, cursor);
    if let Some(direction) = writing_direction {
        tree.set_node_writing_direction(id, direction);
    }
    tree.set_focusable(id, focusable);
    tree.set_keeps_focus(id, keeps_focus);
    if autofocus {
        tree.queue_autofocus(id);
    }
    if autofocus_first {
        tree.queue_focus_first(id);
    }
    if trap_focus {
        tree.push_focus_trap(id);
    }
    if let Some(signal) = follow_end {
        tree.set_follow(id, signal);
    }
    if let Some(signal) = pointer_lock {
        tree.add_pointer_lock(id, signal);
    }
    tree.set_a11y_role(id, a11y_role);
    tree.set_handlers(id, handlers);
    let mut bindings = match a11y_label {
        Some(Value::Static(text)) => {
            tree.set_a11y_label(id, Some(text));
            bindings
        }
        Some(Value::Dynamic(get)) => {
            bindings.push(Binding::a11y_label(get, false));
            bindings
        }
        None => {
            match default_a11y_label {
                Some(Value::Static(label)) => tree.set_default_a11y_label(id, label),
                Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_label(get, true)),
                None => {}
            }
            bindings
        }
    };
    match a11y_checked {
        Some(Value::Static(checked)) => tree.set_a11y_checked(id, Some(checked)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_checked(get)),
        None => {}
    }
    let description_is_default = a11y_description.is_none();
    match a11y_description.or(default_a11y_description) {
        Some(Value::Static(text)) => tree.set_a11y_description(id, text, description_is_default),
        Some(Value::Dynamic(get)) => {
            bindings.push(Binding::a11y_description(get, description_is_default));
        }
        None => {}
    }
    match a11y_value {
        Some(Value::Static(text)) => tree.set_a11y_value(id, Some(text)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_value(get)),
        None => {}
    }
    match a11y_selected {
        Some(Value::Static(selected)) => tree.set_a11y_selected(id, Some(selected)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_selected(get)),
        None => {}
    }
    match a11y_expanded {
        Some(Value::Static(expanded)) => tree.set_a11y_expanded(id, Some(expanded)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_expanded(get)),
        None => {}
    }
    match a11y_range {
        Some(Value::Static(range)) => tree.set_a11y_range(id, Some(range)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_range(get)),
        None => {}
    }
    match a11y_position {
        Some(Value::Static(position)) => tree.set_a11y_position(id, Some(position)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_position(get)),
        None => {}
    }
    match a11y_set_size {
        Some(Value::Static(size)) => tree.set_a11y_set_size(id, Some(size)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_set_size(get)),
        None => {}
    }
    match a11y_level {
        Some(Value::Static(level)) => tree.set_a11y_level(id, Some(level)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_level(get)),
        None => {}
    }
    match a11y_sort_direction {
        Some(Value::Static(sort)) => tree.set_a11y_sort_direction(id, sort),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_sort_direction(get)),
        None => {}
    }
    match a11y_row_index {
        Some(Value::Static(index)) => tree.set_a11y_row_index(id, Some(index)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_row_index(get)),
        None => {}
    }
    match a11y_column_index {
        Some(Value::Static(index)) => tree.set_a11y_column_index(id, Some(index)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_column_index(get)),
        None => {}
    }
    match a11y_row_count {
        Some(Value::Static(count)) => tree.set_a11y_row_count(id, Some(count)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_row_count(get)),
        None => {}
    }
    match a11y_column_count {
        Some(Value::Static(count)) => tree.set_a11y_column_count(id, Some(count)),
        Some(Value::Dynamic(get)) => bindings.push(Binding::a11y_column_count(get)),
        None => {}
    }
    if scroll_offset != Point::default() {
        tree.set_scroll_offset(id, scroll_offset);
    }
    let defaults_changed = style_tags.is_some_and(|tags| (tags.install)(tree, id, *tags));
    tree.match_mounted_node(id, defaults_changed);
    let enter = enter.or_else(|| tree.styled_fade(id));
    if enter.is_some() || exit.is_some() {
        tree.set_presence(id, enter, exit);
    }
    let owner = tree.owner(id).expect("the node was just inserted").clone();
    for binding in bindings {
        owner.with(|| (binding.install)(id, queue));
    }
    children.reverse();
    while let Some(child) = children.pop() {
        mount(child, tree, queue, Some(id));
    }
    id
}

/// A node that paints nothing and leaves its children to a binding.
///
/// [`show`] mounts its child under a slot, and [`for_each`] keeps one child
/// per key of a list under one.
pub struct Slot;

impl Widget for Slot {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// Returns an element that paints nothing and writes its node to `place` when it
/// mounts.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn placeholder(place: &Rc<Cell<Option<WidgetId>>>) -> AnyElement {
    let place = Rc::clone(place);
    let mut element = Element::new(Slot);
    element.bindings.push(Binding {
        key: None,
        install: Box::new(move |id, _| {
            place.set(Some(id));
            RenderEffect::new_unwrapped(|| {})
        }),
    });
    element.into_any()
}

/// Mounts the element that `build` returns as a child of `slot`, inside an
/// owner of its own.
///
/// The owner keeps the values the build creates alive for as long as the
/// child stays mounted, and [`unmount_child`] disposes them. Returns `None`
/// when `slot` is a stale id, which happens when the slot was removed while
/// an update that mounts into it was still queued.
fn mount_under_slot(
    slot: WidgetId,
    tree: &mut WidgetTree,
    queue: &UpdateQueue,
    name: Option<RowKey>,
    build: impl FnOnce() -> AnyElement,
) -> Option<(WidgetId, Owner)> {
    let slot_owner = tree.owner(slot)?;
    // The row's owner sits under the slot's own owner, and the nodes the row
    // mounts sit under the row's owner.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    let _mounting = crate::reactive::carry::Mounting::enter(slot_owner.data());
    let owner = slot_owner.child();
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    if let Some(name) = &name {
        crate::reactive::carry::name_owner(owner.data(), name, false);
    }
    let element = owner.with(build);
    // The child's nodes hang under the owner its build ran in, so what the
    // build provided as context reaches what the subtree builds later, such
    // as the rows of a list inside it.
    let child = mount_named(
        element,
        tree,
        queue,
        Attach::Child(Some(slot)),
        name,
        Some(&owner),
    );
    Some((child, owner))
}

/// Mounts the element that `build` returns as the top node of an overlay
/// that `host` opened, inside an owner of its own under the host's, as
/// [`mount_under_slot`] mounts a child. Returns `None` when `host` is a
/// stale id.
fn mount_overlay(
    host: WidgetId,
    tree: &mut WidgetTree,
    queue: &UpdateQueue,
    opening: Opening,
    build: impl FnOnce() -> AnyElement,
) -> Option<(WidgetId, Owner)> {
    let host_owner = tree.owner(host)?;
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    let _mounting = crate::reactive::carry::Mounting::enter(host_owner.data());
    let owner = host_owner.child();
    let element = owner.with(build);
    let overlay = Attach::Overlay { host, opening };
    let top = mount_named(element, tree, queue, overlay, None, Some(&owner));
    Some((top, owner))
}

/// Brings back `child`, which fades out, with the owner its build ran in, or
/// tells from which share of its opacity a new one goes on.
fn bring_back(
    child: Option<WidgetId>,
    tree: &mut WidgetTree,
) -> Result<(WidgetId, Owner), Option<f32>> {
    let child = child.ok_or(None)?;
    let owner = tree.cancel_exit(child).map_err(Some)?;
    Ok((child, owner))
}

/// Returns the child that came `back`, or the one `mount` mounts in its place.
fn or_mount(
    back: Result<(WidgetId, Owner), Option<f32>>,
    tree: &mut WidgetTree,
    mount: impl FnOnce(&mut WidgetTree) -> Option<(WidgetId, Owner)>,
) -> Option<(WidgetId, Owner)> {
    let share = match back {
        Ok(back) => return Some(back),
        Err(share) => share,
    };
    let mounted = mount(tree)?;
    if let Some(share) = share {
        tree.fade_in_from(mounted.0, share);
    }
    Some(mounted)
}

/// Removes a child that [`mount_under_slot`] mounted and disposes the owner
/// its build ran in.
///
/// The tree removal runs first, so the child's bindings stop before the
/// values the build created are disposed.
fn unmount_child(child: WidgetId, owner: &Owner, tree: &mut WidgetTree) {
    tree.remove(child);
    owner.cleanup();
}

/// Mounts the element `build` returns while `when` is true, and removes it
/// while `when` is false.
///
/// Only `when` runs inside a binding, so only the signals it reads make the
/// slot check again. `build` runs once each time the child mounts, under
/// an owner of its own. Its reads can subscribe an enclosing effect.
/// Signals that `build` creates therefore live
/// exactly as long as the child: they survive every check that leaves the
/// child mounted, and they are disposed when the child is removed, after the
/// child's bindings have stopped.
///
/// ```
/// use smudge_core::element::show;
/// use smudge_core::reactive::{self, prelude::*};
/// use smudge_core::widget::panel;
///
/// let (visible, _set_visible) = reactive::signal_local(true);
/// let root = show(move || visible.get(), panel);
/// ```
#[cfg_attr(feature = "devtools", track_caller)]
pub fn show<E: IntoElement>(
    when: impl Fn() -> bool + 'static,
    build: impl Fn() -> E + 'static,
) -> Element<Slot> {
    let when = crate::hot::wrap(when);
    let build = crate::hot::wrap(build);
    let build: Rc<dyn Fn() -> AnyElement> = Rc::new(move || build().into_any());
    let mut element = Element::new(Slot);
    element.bindings.push(Binding {
        key: None,
        install: Box::new(move |id, queue| {
            let queue = queue.clone();
            let mounted: Rc<RefCell<Option<(WidgetId, Owner)>>> = Rc::new(RefCell::new(None));
            // The child fading out after the condition turned false, which
            // comes back if the condition turns true before its fade ends.
            let exiting: Rc<RefCell<Option<WidgetId>>> = Rc::new(RefCell::new(None));
            RenderEffect::new_unwrapped(move || {
                let visible = when();
                let mounted = Rc::clone(&mounted);
                let exiting = Rc::clone(&exiting);
                let build = Rc::clone(&build);
                queue.push_mount(id, move |tree, child_queue| {
                    let mut mounted = mounted.borrow_mut();
                    let mut exiting = exiting.borrow_mut();
                    match (visible, mounted.take()) {
                        (true, None) => {
                            let back = bring_back(exiting.take(), tree);
                            *mounted = or_mount(back, tree, |tree| {
                                mount_under_slot(id, tree, child_queue, None, || build())
                            });
                        }
                        (false, Some((child, owner))) => match tree.begin_exit(child, owner) {
                            Ok(()) => *exiting = Some(child),
                            Err(owner) => unmount_child(child, &owner, tree),
                        },
                        (_, unchanged) => *mounted = unchanged,
                    }
                });
            })
        }),
    });
    element
}

/// The hash counts of the keys a keyed loop shows, which decide whether a
/// row goes by the hash of its key.
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
type RowNames = HashMap<u64, usize>;

/// Nothing, since rows go by no name without hot reload.
#[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
type RowNames = ();

/// The names of the rows `keys` appends to `shown`, or `None` unless `keys`
/// is `shown` followed by new keys that the mounted rows, the fading rows and
/// each other leave unique.
///
/// The keys `shown` already has are compared in order and never hashed, so
/// an append costs in proportion to `shown` in comparisons and to the new
/// keys in hashing. On success, `names` counts the new keys.
fn appended_rows<K: Eq + Hash + Clone + 'static>(
    keys: &[K],
    shown: &[K],
    exiting: &[(K, WidgetId)],
    mounted: &HashMap<K, (WidgetId, Owner)>,
    names: &mut RowNames,
) -> Option<Vec<Option<RowKey>>> {
    if keys.len() <= shown.len() || !exiting.is_empty() || keys[..shown.len()] != *shown {
        return None;
    }
    let added = &keys[shown.len()..];
    let mut fresh: HashSet<&K> = HashSet::with_capacity(added.len());
    if !added
        .iter()
        .all(|key| !mounted.contains_key(key) && fresh.insert(key))
    {
        return None;
    }
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    {
        let hashes: Vec<u64> = added.iter().map(crate::reactive::carry::name_of).collect();
        let mut seen: HashSet<u64> = HashSet::with_capacity(hashes.len());
        if !hashes
            .iter()
            .all(|hash| !names.contains_key(hash) && seen.insert(*hash))
        {
            return None;
        }
        Some(
            added
                .iter()
                .zip(hashes)
                .map(|(key, hash)| {
                    names.insert(hash, 1);
                    Some(RowKey::Hashed(
                        hash,
                        crate::reactive::carry::RowIdentity::of(key),
                    ))
                })
                .collect(),
        )
    }
    #[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
    {
        let () = names;
        Some(vec![None; added.len()])
    }
}

/// Mounts one child per key of the list that `items` returns, keeping the
/// children that survive a change mounted and in place.
///
/// The returned element is a slot whose children follow the list. A key the
/// list gains mounts a new child, a key it loses removes that child's whole
/// tree, and a key that moves keeps its child, which is reordered rather than
/// rebuilt. A child keeps its reactive state across a reorder, and the frame
/// repaints only what changed position or stacking.
///
/// A row is built once per key, by `row`, the first time the key appears in
/// the list. Content that changes while a row stays mounted must come from
/// the signals that row reads: a new value for a key the list already had
/// reaches no mounted child.
///
/// The keys of a list must be unique. In a debug build a duplicate key trips
/// a debug assertion. In a release build the last duplicate wins: the row
/// mounted for that key takes the position of its last occurrence, and the
/// earlier occurrences contribute nothing.
///
/// `items` runs inside a binding, so only the signals it reads make the slot
/// diff the list again. `key` should depend on its item alone, because a key
/// that changes makes the slot remove one child and mount another. `row` runs
/// once per new key inside an owner of its own, so the signals a row creates
/// live exactly as long as the row.
///
/// The slot manages its own children; do not add children to the returned
/// element beside it. It lays them out side by side, whatever its parent does,
/// until [`direction`](Element::direction) puts them below each other.
///
/// ```
/// use smudge_core::element::for_each;
/// use smudge_core::reactive::{self, prelude::*};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
///
/// let (items, _set_items) = reactive::signal_local(vec![1u32, 2, 3]);
/// let list = for_each(
///     move || items.get(),
///     |item| *item,
///     |item| panel().width(px(40.0)).height(px(10.0)),
/// );
/// ```
#[cfg_attr(feature = "devtools", track_caller)]
pub fn for_each<T, K, E>(
    items: impl Fn() -> Vec<T> + 'static,
    key: impl Fn(&T) -> K + 'static,
    row: impl Fn(T) -> E + 'static,
) -> Element<Slot>
where
    T: 'static,
    K: Eq + Hash + Clone + 'static,
    E: IntoElement,
{
    let items = Rc::new(crate::hot::wrap(items));
    let key = Rc::new(crate::hot::wrap1_ref(key));
    let row = crate::hot::wrap1(row);
    let row: Rc<dyn Fn(T) -> AnyElement> = Rc::new(move |item| row(item).into_any());
    let mut element = Element::new(Slot);
    element.bindings.push(Binding {
        key: None,
        install: Box::new(move |slot, queue| {
            let queue = queue.clone();
            let mounted: Rc<RefCell<HashMap<K, (WidgetId, Owner)>>> =
                Rc::new(RefCell::new(HashMap::new()));
            // The rows fading out after their keys left the list, in the
            // order they began. They are no live child of the reconcile, so
            // new rows never take their places, and a key that comes back
            // before its row's fade ends brings the row back.
            let exiting: Rc<RefCell<Vec<(K, WidgetId)>>> = Rc::new(RefCell::new(Vec::new()));
            let shown: Rc<RefCell<Vec<WidgetId>>> = Rc::new(RefCell::new(Vec::new()));
            let shown_keys: Rc<RefCell<Vec<K>>> = Rc::new(RefCell::new(Vec::new()));
            let shown_names: Rc<RefCell<RowNames>> = Rc::default();
            RenderEffect::new_unwrapped(move || {
                let items = items();
                let keys: Vec<K> = items.iter().map(|item| key(item)).collect();
                let mounted = Rc::clone(&mounted);
                let exiting = Rc::clone(&exiting);
                let shown = Rc::clone(&shown);
                let shown_keys = Rc::clone(&shown_keys);
                let shown_names = Rc::clone(&shown_names);
                let row = Rc::clone(&row);
                queue.push_mount(slot, move |tree, child_queue| {
                    let mut mounted = mounted.borrow_mut();
                    let mut exiting = exiting.borrow_mut();
                    let mut shown = shown.borrow_mut();
                    let mut shown_keys = shown_keys.borrow_mut();
                    let mut shown_names = shown_names.borrow_mut();

                    exiting.retain(|(_, child)| tree.contains(*child));
                    let appended =
                        appended_rows(&keys, &shown_keys, &exiting, &mounted, &mut shown_names);
                    if let Some(names) = appended {
                        let from = shown_keys.len();
                        for ((item, item_key), name) in
                            items.into_iter().zip(keys).skip(from).zip(names)
                        {
                            let row = Rc::clone(&row);
                            if let Some((child, owner)) =
                                mount_under_slot(slot, tree, child_queue, name, move || row(item))
                            {
                                mounted.insert(item_key.clone(), (child, owner));
                                shown.push(child);
                                shown_keys.push(item_key);
                            }
                        }
                        return;
                    }

                    let mut last: HashMap<K, usize> = HashMap::with_capacity(keys.len());
                    for (at, item_key) in keys.iter().enumerate() {
                        last.insert(item_key.clone(), at);
                    }
                    debug_assert!(
                        last.len() == keys.len(),
                        "for_each found a duplicate key, but the keys of a list must be unique"
                    );
                    mounted.retain(|key, (child, owner)| {
                        let kept = last.contains_key(key);
                        if !kept {
                            match tree.begin_exit(*child, owner.clone()) {
                                Ok(()) => exiting.push((key.clone(), *child)),
                                Err(_) => unmount_child(*child, owner, tree),
                            }
                        }
                        kept
                    });

                    // A row goes by the hash of its key only while no other
                    // key of the list hashes alike, since two rows of one
                    // name could take each other's carried values.
                    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
                    let names: &HashMap<u64, usize> = {
                        shown_names.clear();
                        for item_key in &keys {
                            *shown_names
                                .entry(crate::reactive::carry::name_of(item_key))
                                .or_default() += 1;
                        }
                        &shown_names
                    };
                    let mut children = Vec::with_capacity(last.len() + exiting.len());
                    let mut rebuilt = false;
                    for (at, (item, item_key)) in items.into_iter().zip(keys.iter()).enumerate() {
                        if last[item_key] != at {
                            continue;
                        }
                        // A row's owners go by its key, so a carried value
                        // finds its row wherever the rows moved.
                        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
                        let name = {
                            let hash = crate::reactive::carry::name_of(item_key);
                            Some(if names[&hash] == 1 {
                                RowKey::Hashed(
                                    hash,
                                    crate::reactive::carry::RowIdentity::of(item_key),
                                )
                            } else {
                                RowKey::Ambiguous
                            })
                        };
                        #[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
                        let name = None;
                        let child = match mounted.get(item_key) {
                            Some((child, owner)) => {
                                // A key another key of the list came to hash
                                // like leaves the row it names unkeyed too.
                                name_row(tree, *child, owner, name.as_ref());
                                *child
                            }
                            None => {
                                let faded = exiting
                                    .iter()
                                    .position(|(key, _)| key == item_key)
                                    .map(|at| exiting.remove(at).1);
                                let back = bring_back(faded, tree);
                                if let Ok((child, owner)) = &back {
                                    name_row(tree, *child, owner, name.as_ref());
                                }
                                let mounted_now = or_mount(back, tree, |tree| {
                                    let row = Rc::clone(&row);
                                    mount_under_slot(slot, tree, child_queue, name, move || {
                                        row(item)
                                    })
                                });
                                let Some((child, owner)) = mounted_now else {
                                    continue;
                                };
                                mounted.insert(item_key.clone(), (child, owner));
                                if let Some(faded) = faded.filter(|faded| *faded != child)
                                    && let Some(place) = shown.iter_mut().find(|id| **id == faded)
                                {
                                    *place = child;
                                    rebuilt = true;
                                }
                                child
                            }
                        };
                        children.push(child);
                    }
                    // A row fading out keeps its place among the rows until
                    // its fade ends: right after the row that came before it
                    // last time and is still in the list, or first when none
                    // is.
                    if !exiting.is_empty() {
                        let fading: HashSet<WidgetId> =
                            exiting.iter().map(|(_, child)| *child).collect();
                        let live: HashSet<WidgetId> = children.iter().copied().collect();
                        let mut after: HashMap<Option<WidgetId>, Vec<WidgetId>> = HashMap::new();
                        let mut anchor = None;
                        for id in shown.iter() {
                            if fading.contains(id) {
                                after.entry(anchor).or_default().push(*id);
                            } else if live.contains(id) {
                                anchor = Some(*id);
                            }
                        }
                        let mut placed = after.remove(&None).unwrap_or_default();
                        placed.reserve(children.len() + fading.len());
                        for child in children {
                            placed.push(child);
                            if let Some(rows) = after.remove(&Some(child)) {
                                placed.extend(rows);
                            }
                        }
                        children = placed;
                    }

                    if rebuilt || *shown != children {
                        tree.set_children(slot, children.clone());
                        *shown = children;
                    }
                    *shown_keys = keys;
                });
            })
        }),
    });
    element
}

#[cfg(test)]
#[path = "element_tests.rs"]
mod tests;
