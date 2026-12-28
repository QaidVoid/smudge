//! The signal core: one thread-local runtime holding every reactive node.
//!
//! This module is crate-private. The public types in the parent module are
//! thin handles over what is defined here. A node in the arena holds only
//! bookkeeping, and the typed value of a signal or a memo lives in the handle
//! that names it, so a steady write and flush allocates nothing once the
//! arena and its lists have grown.
//!
//! The runtime detaches user values before calling or releasing them. No
//! runtime borrow spans user code, including a destructor. Cleanup attempts
//! each independent release in order and returns the first panic.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::{Rc, Weak};

use slotmap::{SlotMap, new_key_type};

use crate::reactive::Owner;

#[cfg(feature = "devtools")]
#[path = "trace.rs"]
mod trace;

#[cfg(debug_assertions)]
#[path = "loops.rs"]
pub(crate) mod loops;

new_key_type! {
    /// Identifies one node of the arena: a signal, a memo or an effect.
    ///
    /// The key is generational, so an id whose node was disposed never names
    /// another node. Every access checks liveness first.
    pub(crate) struct NodeId;
}

/// How many times one effect may run in one flush before it counts as a cycle.
const MAX_RUNS_PER_FLUSH: u32 = 16;

/// The wake callback of one root owner tree.
///
/// Every effect records the scope it was created under, so a write wakes the
/// redraw request of the app whose tree it belongs to and not another app's.
pub(crate) struct Scope {
    /// The live app root shared by this owner tree. Looking it up through
    /// the scope keeps a window read constant-time at every widget depth.
    pub(crate) app_root: RefCell<Weak<OwnerData>>,
    /// The callback that the first wake between flushes runs.
    pub(crate) wake: RefCell<Option<Rc<dyn Fn()>>>,
    /// Whether the tree already requested the redraw that will serve its effects.
    ///
    /// Kept per scope, so one app's pending redraw never hides another app's
    /// wake.
    woken: Cell<bool>,
    /// Whether wakes go unreported, because the app this scope belongs to is
    /// running a frame that flushes until no effect is left.
    pub(crate) quiet: Cell<bool>,
    /// The root of the app this tree's app inspects.
    #[cfg(feature = "devtools")]
    pub(crate) inspected: RefCell<Weak<OwnerData>>,
    /// The gesture that last moved the keyboard focus in the app.
    pub(crate) focus_moved: Cell<u64>,
}

impl Scope {
    /// Creates an empty scope.
    pub(crate) fn new() -> Scope {
        Scope {
            app_root: RefCell::new(Weak::new()),
            wake: RefCell::new(None),
            woken: Cell::new(false),
            quiet: Cell::new(false),
            #[cfg(feature = "devtools")]
            inspected: RefCell::new(Weak::new()),
            focus_moved: Cell::new(0),
        }
    }
}

/// The fewest links an owner holds before it sweeps, so an owner with a few
/// children never sweeps.
const MIN_SWEEP: usize = 8;

/// What an owner holds.
#[derive(Default)]
pub(crate) struct OwnerState {
    /// The owners created under this one.
    pub(crate) children: Vec<Weak<OwnerData>>,
    /// The functions registered to run at cleanup.
    pub(crate) cleanups: Vec<Cleanup>,
    /// The nodes created under this owner, disposed at cleanup.
    pub(crate) nodes: Vec<NodeId>,
    /// The context values, one per type.
    pub(crate) contexts: Vec<(TypeId, Rc<dyn Any>)>,
    /// The signals created under this owner whose values a remount can
    /// carry into the next build.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) carried: Vec<super::carry::Carried>,
    /// How many carried signals this owner made per source file and type,
    /// which numbers the next one.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) ordinals: Vec<((&'static str, TypeId), u32)>,
}

/// An owner's cleanup callbacks keep their registration order when a channel retires.
pub(crate) struct Cleanup {
    id: u64,
    run: Box<dyn FnOnce()>,
}

impl OwnerState {
    /// Registers a callback and returns its key in this owner's ordered list.
    pub(crate) fn add_cleanup(&mut self, run: Box<dyn FnOnce()>) -> u64 {
        let id = self.cleanups.last().map_or(0, |entry| entry.id + 1);
        self.cleanups.push(Cleanup { id, run });
        id
    }

    /// Detaches a completed channel's callback for release outside the state borrow.
    pub(crate) fn remove_cleanup(&mut self, id: u64) -> Option<Box<dyn FnOnce()>> {
        let index = self
            .cleanups
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        Some(self.cleanups.remove(index).run)
    }
}

/// The data of one owner: its parent, its scope and everything it holds.
pub(crate) struct OwnerData {
    /// The owner this one was created under, if any.
    pub(crate) parent: Option<Weak<OwnerData>>,
    /// The root scope this owner tree belongs to.
    pub(crate) scope: Rc<Scope>,
    /// Whether [`cleanup`](OwnerData::cleanup) already ran.
    pub(crate) cleaned: Cell<bool>,
    /// Whether the thread's cleanup queue holds a reference to this owner.
    pub(super) cleanup_queued: Cell<bool>,
    /// What the owner holds, taken out while cleanup runs user code.
    pub(crate) state: RefCell<OwnerState>,
    /// How many children were freed since the last sweep, which is at least
    /// the number of dead links in `state.children`. A child counts itself
    /// here when it is freed, so the count is a cell that needs no borrow of
    /// `state`. It can run ahead of the dead links, for a child freed after
    /// a cleanup took the list, which only makes a sweep come early.
    pub(crate) dead_children: Cell<usize>,
    /// The timer book of the app this owner tree belongs to, set on the root
    /// owner when the app is created. A timer registers into the book of the
    /// root its owner chain leads to.
    pub(crate) timer_book: RefCell<Option<Weak<RefCell<crate::timer::TimerBook>>>>,
    /// The clipboard of the app this owner tree belongs to, set on the root
    /// owner when the app installs one. A handler reaches the clipboard of
    /// the root its owner chain leads to.
    pub(crate) clipboard: RefCell<Option<crate::clipboard::WeakSlot>>,
    /// The channel book of the app this owner tree belongs to, set on the
    /// root owner when the app is created. A channel registers into the book
    /// of the root its owner chain leads to.
    pub(crate) channel_book: RefCell<Option<Weak<RefCell<crate::channel::ChannelBook>>>>,
    /// The window book of the app this owner tree belongs to, set on the
    /// root owner when the app is created. A window command queues into the
    /// book of the root its owner chain leads to.
    pub(crate) window_book: RefCell<Option<Weak<RefCell<crate::window::WindowBook>>>>,
    /// The update queue of the app this owner tree belongs to, set on the
    /// root owner when the app is created. A focus clear queues into the
    /// queue of the root its owner chain leads to.
    pub(crate) update_queue: RefCell<Option<crate::element::WeakUpdateQueue>>,
    /// The hot patch hook book of the app this owner tree belongs to, set on
    /// the root owner when the app is created. A hook registers into the
    /// book of the root its owner chain leads to.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) hot_patch_book: RefCell<Option<Weak<RefCell<crate::hot::HotPatchBook>>>>,
    /// The name a list gives the owners of one of its rows, from the hash
    /// of the row's key, which stands for the owner in a carried signal's
    /// key in place of its position among its siblings.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) name: Cell<Option<super::carry::OwnerName>>,
    /// The key of the list row this owner belongs to, which a carried
    /// value's row must equal, since two keys can hash alike.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) row: RefCell<Option<Rc<super::carry::RowIdentity>>>,
    /// How many live children without a name this owner has, which numbers
    /// the next one.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) unnamed_children: Cell<u32>,
    /// This owner's place among its parent's live children without a name
    /// when it was created, which stands for it in a carried signal's key.
    /// Taken at creation, it reads the same when the old build is taken and
    /// when the new build makes the owner again.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) place: Cell<u32>,
    /// Whether the parent counts this owner among its live children
    /// without a name.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) counted: Cell<bool>,
}

/// Runs code of the app. The closest [`catch_error`](crate::element::catch_error)
/// around the owner that `owner` returns takes a panic of it, and the result
/// is the default one then.
#[cfg(panic = "unwind")]
pub(crate) fn guarded<R: Default>(
    owner: impl FnOnce() -> Option<Rc<OwnerData>>,
    run: impl FnOnce() -> R,
) -> R {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|payload| {
        crate::element::report(owner(), payload);
        R::default()
    })
}

/// Runs code of the app, whose panic ends the program.
#[cfg(not(panic = "unwind"))]
#[inline(always)]
pub(crate) fn guarded<R: Default>(
    _owner: impl FnOnce() -> Option<Rc<OwnerData>>,
    run: impl FnOnce() -> R,
) -> R {
    run()
}

pub(crate) fn attempt(action: impl FnOnce()) -> std::thread::Result<()> {
    catch_unwind(AssertUnwindSafe(action))
}

/// Collect ordinary release failures while finishing a batch. During an
/// existing unwind, leave the destructor to Rust's usual drop semantics.
fn release<T>(value: T) -> std::thread::Result<()> {
    if std::thread::panicking() {
        drop(value);
        Ok(())
    } else {
        attempt(|| drop(value))
    }
}

/// Release a superseded panic payload. If its own destructor panics,
/// relinquish that final payload instead of starting another unwind.
pub(crate) fn discard_failure(failure: std::thread::Result<()>) {
    if let Err(payload) = failure {
        std::mem::forget(release(payload));
    }
}

fn first_panic(
    first: std::thread::Result<()>,
    next: std::thread::Result<()>,
) -> std::thread::Result<()> {
    if first.is_err() {
        discard_failure(next);
        first
    } else {
        next
    }
}

/// Publish after releasing the mutable value borrow, including when the
/// update unwinds after changing the value. Preserve the mutation's panic
/// if wake delivery also fails.
pub(super) fn publish_update<T>(result: std::thread::Result<T>, notify: impl FnOnce()) -> T {
    match result {
        Ok(output) => {
            notify();
            output
        }
        Err(payload) => {
            discard_failure(attempt(notify));
            resume_unwind(payload);
        }
    }
}

/// Resumes the first panic after the runtime finishes its bookkeeping.
pub(super) fn finish_cleanup(result: std::thread::Result<()>) {
    if let Err(payload) = result {
        resume_unwind(payload);
    }
}

impl OwnerData {
    /// Links `child` under this owner, so cleaning this owner up cleans the
    /// child up first.
    ///
    /// Dead links keep their owner's allocation alive, so the list is swept
    /// of them, but only once the dead count reaches half its length. A sweep
    /// then walks at most twice as many links as children died since the
    /// last one, and every child dies once, so adopting costs constant time
    /// on average, where sweeping on
    /// every adopt made mounting many children under one owner quadratic.
    /// The list holds at most about twice as many links as live children,
    /// plus a few, however many children came and went before.
    pub(crate) fn adopt(&self, child: &Rc<OwnerData>) {
        let mut state = self.state.borrow_mut();
        let links = state.children.len();
        if links >= MIN_SWEEP && self.dead_children.get() * 2 >= links {
            state.children.retain(|child| child.strong_count() > 0);
            self.dead_children.set(0);
        }
        state.children.push(Rc::downgrade(child));
    }

    /// Requests one complete subtree teardown. Only the outermost caller
    /// drains the thread's requests, including ones made while releasing a
    /// queued owner's last reference.
    #[inline(never)]
    pub(super) fn cleanup(self: &Rc<Self>) -> std::thread::Result<()> {
        if self.cleaned.get() {
            return Ok(());
        }
        CLEANUPS.with(|pending| {
            {
                let mut slot = pending.borrow_mut();
                if let Some(queue) = slot.as_mut() {
                    if !self.cleanup_queued.replace(true) {
                        queue.push_back(Rc::clone(self));
                    }
                    return Ok(());
                }
                **slot = Some(VecDeque::new());
            }
            let mut result = self.cleanup_tree();
            loop {
                let next = pending.borrow_mut().as_mut().and_then(VecDeque::pop_front);
                let Some(owner) = next else {
                    pending.borrow_mut().take();
                    return result;
                };
                owner.cleanup_queued.set(false);
                result = first_panic(result, owner.cleanup_tree());
                result = first_panic(result, release(owner));
            }
        })
    }

    /// A failed callback must not strand a sibling's nodes or skip a
    /// later cancellation. Each callback runs once on detached state.
    /// Dropping a body or context can itself start another owner's cleanup.
    fn cleanup_tree(&self) -> std::thread::Result<()> {
        if self.cleaned.replace(true) {
            return Ok(());
        }
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        self.uncount();
        let state = self.state.take();
        self.dead_children.set(0);
        let mut result = Ok(());
        for child in &state.children {
            if let Some(child) = child.upgrade() {
                result = first_panic(result, child.cleanup_tree());
                result = first_panic(result, release(child));
            }
        }
        result = first_panic(result, dispose_nodes(&state.nodes));
        for cleanup in state.cleanups {
            result = first_panic(result, attempt(cleanup.run));
        }
        for (_, value) in state.contexts {
            result = first_panic(result, release(value));
        }
        result
    }

    /// Creates an owner under this one and returns it as a handle.
    ///
    /// The child inherits this owner's root scope, so its effects wake the
    /// same redraw requests.
    pub(crate) fn child(self: &Rc<Self>) -> Owner {
        let inner = Rc::new(OwnerData {
            parent: Some(Rc::downgrade(self)),
            scope: Rc::clone(&self.scope),
            cleaned: Cell::new(false),
            cleanup_queued: Cell::new(false),
            state: RefCell::new(OwnerState::default()),
            dead_children: Cell::new(0),
            timer_book: RefCell::new(None),
            clipboard: RefCell::new(None),
            channel_book: RefCell::new(None),
            window_book: RefCell::new(None),
            update_queue: RefCell::new(None),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            hot_patch_book: RefCell::new(None),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            name: Cell::new(None),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            row: RefCell::new(None),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            unnamed_children: Cell::new(0),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            place: Cell::new(self.count_unnamed_child()),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            counted: Cell::new(true),
        });
        self.adopt(&inner);
        Owner { inner }
    }
}

impl OwnerData {
    /// Counts a new child without a name, and answers its place among the
    /// live ones.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) fn count_unnamed_child(&self) -> u32 {
        let place = self.unnamed_children.get();
        self.unnamed_children.set(place + 1);
        place
    }

    /// Stops the parent counting this owner among its live children without
    /// a name, once it is named, cleaned up or dropped.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) fn uncount(&self) {
        if self.counted.replace(false)
            && let Some(parent) = self.parent.as_ref().and_then(Weak::upgrade)
        {
            parent
                .unnamed_children
                .set(parent.unnamed_children.get().saturating_sub(1));
        }
    }
}

impl Drop for OwnerData {
    /// Counts this owner as a dead link on its parent, so the parent's next
    /// adopt knows when sweeping its links pays off.
    fn drop(&mut self) {
        if let Some(parent) = self.parent.as_ref().and_then(Weak::upgrade) {
            parent.dead_children.set(parent.dead_children.get() + 1);
        }
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        self.uncount();
    }
}

/// The typed value of one signal, shared by every handle that names it.
pub(crate) struct SignalData<T> {
    /// The current value.
    pub(crate) value: RefCell<T>,
    /// The node that carries the version and the subscribers.
    pub(crate) node: Cell<NodeId>,
}

/// The typed value of one memo, shared by every handle that names it.
pub(crate) struct MemoData<T> {
    /// The computed value, `None` until the first computation ran.
    pub(crate) value: RefCell<Option<Rc<T>>>,
    /// The node that carries the version and the subscribers.
    pub(crate) node: Cell<NodeId>,
}

/// The body of one effect, shared between the arena node and the handle.
pub(crate) struct EffectCell {
    /// The user's body. Never borrowed while it runs, so the body can enter
    /// the runtime freely.
    pub(crate) run: RefCell<Option<Box<dyn FnMut()>>>,
    /// A nested flush popped this effect during its initial run.
    pub(crate) deferred: Cell<bool>,
    /// A tracked read unwound and its effect body has yet to finish normally.
    pub(crate) incomplete: Cell<bool>,
}

/// One node of the arena.
pub(crate) enum Node {
    /// A value that notifies its subscribers when it changes.
    Signal {
        /// The memos and effects that read this signal.
        subscribers: Vec<NodeId>,
        /// Bumped on every write, so subscribers compare versions.
        version: u32,
        /// The latest gesture when the signal was last written.
        gesture: u64,
        published_by: Trigger,
    },
    /// A value computed from other nodes and recomputed when a read needs it.
    Memo {
        /// Computes the value into the typed handle and notifies on change.
        run: Option<Rc<dyn Fn()>>,
        /// The memos and effects that read this memo.
        subscribers: Vec<NodeId>,
        /// The nodes read at the last computation, with the versions seen.
        sources: Vec<(NodeId, u32)>,
        /// How far behind the value is.
        state: MemoState,
        triggers: TriggerSet,
        /// Causes still pending from an interrupted flush. Their next
        /// write must propagate again after the scope's wake is reset.
        pending: TriggerSet,
        /// Bumped when a recomputation changes the value.
        version: u32,
        published_by: Trigger,
        /// The creation owner used for app services during recomputation.
        owner: Option<Weak<OwnerData>>,
    },
    /// A function that reruns when a source it read changes.
    Effect {
        /// The body, shared with the handle.
        cell: Rc<EffectCell>,
        /// The nodes read at the last run, with the versions seen.
        sources: Vec<(NodeId, u32)>,
        /// Whether the effect waits in the flush queue.
        queued: TriggerSet,
        /// A failed check or body makes the next run external.
        interrupted: bool,
        /// Whether the effect evaluates a mounted widget property.
        widget_binding: bool,
        /// How many times the effect ran in the flush `generation`.
        runs: u32,
        /// The flush the run counter belongs to.
        generation: u64,
        /// The root scope a wake of this effect reports to.
        scope: Rc<Scope>,
        /// The creation owner used for app services during the effect's run.
        owner: Option<Weak<OwnerData>>,
    },
}

impl Node {
    /// The subscriber list of a node that others can subscribe to.
    fn subscribers_mut(&mut self) -> Option<&mut Vec<NodeId>> {
        match self {
            Node::Signal { subscribers, .. } | Node::Memo { subscribers, .. } => Some(subscribers),
            Node::Effect { .. } => None,
        }
    }

    /// The subscriber list of a node that others can subscribe to.
    fn subscribers(&self) -> Option<&Vec<NodeId>> {
        match self {
            Node::Signal { subscribers, .. } | Node::Memo { subscribers, .. } => Some(subscribers),
            Node::Effect { .. } => None,
        }
    }

    /// The source list of a node that reads others.
    fn sources_mut(&mut self) -> Option<&mut Vec<(NodeId, u32)>> {
        match self {
            Node::Memo { sources, .. } | Node::Effect { sources, .. } => Some(sources),
            Node::Signal { .. } => None,
        }
    }

    /// The source list of a node that reads others.
    fn sources(&self) -> Option<&Vec<(NodeId, u32)>> {
        match self {
            Node::Memo { sources, .. } | Node::Effect { sources, .. } => Some(sources),
            Node::Signal { .. } => None,
        }
    }

    /// The version of a node that others compare against.
    fn version(&self) -> Option<u32> {
        match self {
            Node::Signal { version, .. } | Node::Memo { version, .. } => Some(*version),
            Node::Effect { .. } => None,
        }
    }

    /// Removes one subscriber, keeping the list's allocation.
    fn remove_subscriber(&mut self, id: NodeId) {
        if let Some(subscribers) = self.subscribers_mut()
            && let Some(position) = subscribers.iter().position(|sub| *sub == id)
        {
            subscribers.swap_remove(position);
        }
    }
}

/// How far behind a memo's value is.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum MemoState {
    /// The value is current.
    Clean,
    /// A source changed directly, so the memo must recompute.
    Dirty,
    /// A source may have changed, so the memo must check before it reads.
    Check,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Trigger {
    HoverResting,
    HoverFeedback,
    External,
    HoverEligibility,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TriggerSet(u8);

impl TriggerSet {
    /// A memo keeps this flag beside its pending causes so recovery
    /// does not enlarge every arena node. Only a computation consumes it.
    const INTERRUPTED: u8 = 1 << 7;

    fn insert(&mut self, trigger: Trigger) -> bool {
        let bit = 1 << trigger as u8;
        let new = self.0 & bit == 0;
        self.0 |= bit;
        new
    }

    fn one(trigger: Trigger) -> Self {
        let mut triggers = Self::default();
        triggers.insert(trigger);
        triggers
    }

    fn contains(self, trigger: Trigger) -> bool {
        self.0 & (1 << trigger as u8) != 0
    }

    /// A failed reader may have detached inputs or consumed a change
    /// without publishing. External keeps hover feedback from masking it.
    fn for_run(self, interrupted: bool) -> Self {
        if interrupted {
            Self::one(Trigger::External)
        } else {
            self
        }
    }

    fn mixed(self) -> bool {
        self.0.count_ones() > 1
    }

    fn initial(self) -> Trigger {
        if self.contains(Trigger::HoverResting) {
            Trigger::HoverResting
        } else if self.contains(Trigger::HoverFeedback) {
            Trigger::HoverFeedback
        } else if self.contains(Trigger::External) || self.0 == 0 {
            Trigger::External
        } else {
            Trigger::HoverEligibility
        }
    }
}

struct ReadCauses {
    reader: NodeId,
    previous: Vec<(NodeId, u32)>,
}

/// The per-thread runtime: the arena, the flush queue and the current owner.
pub(crate) struct Runtime {
    /// Every node of this thread.
    pub(crate) arena: SlotMap<NodeId, Node>,
    /// The effects woken since the last flush started draining.
    queue: VecDeque<NodeId>,
    /// The oldest pending effects, already identified as inspector work.
    #[cfg(feature = "devtools")]
    deferred: VecDeque<NodeId>,
    /// The inspector that owned these generational IDs when they were queued.
    #[cfg(feature = "devtools")]
    deferred_scope: Weak<Scope>,
    /// A wake that is still outstanding because the last flush skipped its tree.
    #[cfg(feature = "devtools")]
    deferred_wake: Weak<Scope>,
    /// Whether a flush is draining the queue.
    flushing: bool,
    trigger: Trigger,
    read_causes: Option<ReadCauses>,
    prior_causes: HashMap<NodeId, [Option<u32>; 4]>,
    /// Whether any effect ran in the current flush.
    ran: bool,
    /// The scopes woken since the last flush ended, cleared when it ends.
    woken: Vec<Rc<Scope>>,
    /// Undelivered redraw requests. A nested flush can reset the wake flags
    /// while the write that set them is still delivering its requests.
    pending_wakes: Vec<Option<Rc<Scope>>>,
    /// How many flushes this thread has started.
    generation: u64,
    /// The latest gesture this thread numbered.
    gestures: u64,
    context: ExecutionContext,
    /// The scope of nodes and owners created with no current owner.
    default_scope: Rc<Scope>,
    /// What the devtools record of the graph.
    #[cfg(feature = "devtools")]
    trace: trace::Trace,
}

/// Compacts retired IDs before growing either flush queue. After a sweep,
/// leave room for at least half a buffer of arrivals before the next sweep.
fn push_effect(queue: &mut VecDeque<NodeId>, arena: &SlotMap<NodeId, Node>, id: NodeId) {
    let capacity = queue.capacity();
    if queue.len() == capacity {
        queue.retain(|key| arena.contains_key(*key));
        if queue.len() > capacity / 2 {
            queue.reserve(capacity);
        }
    }
    queue.push_back(id);
}

fn has_live_effect(queue: &mut VecDeque<NodeId>, arena: &SlotMap<NodeId, Node>) -> bool {
    while let Some(&id) = queue.front() {
        if arena.contains_key(id) {
            return true;
        }
        queue.pop_front();
    }
    false
}

thread_local! {
    /// Empty between outermost cleanups. The slot has no TLS destructor,
    /// so owners released by other thread-local destructors can still queue
    /// cleanup. The outermost caller frees the drained queue.
    static CLEANUPS: RefCell<std::mem::ManuallyDrop<Option<VecDeque<Rc<OwnerData>>>>> =
        const { RefCell::new(std::mem::ManuallyDrop::new(None)) };
    /// The runtime of this thread.
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::new());
    /// A channel batch checks its receiver again after an unscoped owner selection.
    static OWNER_SELECTED: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the thread's runtime.
///
/// This is private to the module on purpose. The rest of the crate reaches
/// the runtime through the functions below it and the other `pub(crate)`
/// functions of this module, which are neither generic nor inlined. Generic
/// code compiled in an application crate therefore reaches the runtime by
/// calling into this crate, and never addresses the runtime's thread-locals
/// itself. A hot patch is built from the application's crates, and a patch
/// that addressed a thread-local would carry a fresh, empty copy of it
/// instead of the running runtime. `tests/consumers/runtime-entry` checks the
/// rule on the IR of an application crate.
///
/// Inside this module the accessor inlines, so the flush loop makes no calls
/// to reach the runtime. A variant that sent every access through one
/// non-inlined function made writing 10,000 signals and flushing their
/// effects about twice as slow in the `reactive` benchmark. The entry points
/// cost about 4 percent more instructions per write and flush.
fn with_runtime<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RUNTIME.with_borrow_mut(f)
}

impl<T> super::RwSignal<T> {
    /// Returns this signal's write revision without subscribing the caller.
    /// Every published write advances the revision, including an equal value.
    /// The counter wraps after `u32::MAX`. A disposed signal returns `None`.
    pub fn write_revision(&self) -> Option<u32> {
        write_revision(self.data.node.get())
    }

    /// Returns whether this signal was last written after the user last moved
    /// the keyboard focus in the current app, without subscribing the caller.
    ///
    /// A press that decides the focus, Tab, an arrow that moves the focus, an
    /// accessibility action and [`clear_focus`](crate::element::clear_focus)
    /// count as moves. Autofocus and a focus restored by the app do not. A
    /// widget that keeps a focus request in a signal uses this to drop one
    /// the user has overtaken. Outside an app a live signal returns `true`.
    pub fn written_since_focus_move(&self) -> bool {
        written_since_focus_move(self.data.node.get())
    }
}

/// Numbers a gesture, after every write so far and before the ones to come.
#[inline(never)]
pub(crate) fn next_gesture() -> u64 {
    with_runtime(|runtime| {
        runtime.gestures = runtime
            .gestures
            .checked_add(1)
            .expect("reveal order exhausted");
        runtime.gestures
    })
}

#[inline(never)]
fn written_since_focus_move(id: NodeId) -> bool {
    let moved = app_scope().map_or(0, |(_, root)| root.scope.focus_moved.get());
    with_runtime(|runtime| match runtime.node(id) {
        Some(Node::Signal { gesture, .. }) => *gesture >= moved,
        _ => false,
    })
}

#[inline(never)]
fn write_revision(id: NodeId) -> Option<u32> {
    with_runtime(|runtime| runtime.version_of(id))
}

/// Creates the thread's runtime, when it does not exist yet.
#[inline(never)]
pub(crate) fn init() {
    with_runtime(|_| {});
}

/// Returns the current owner, when one is set and still alive.
#[inline(never)]
pub(crate) fn current_owner() -> Option<Rc<OwnerData>> {
    with_runtime(|runtime| runtime.current_owner())
}

/// Makes `owner` the current one, until another replaces it.
#[inline(never)]
pub(crate) fn set_current(owner: &Rc<OwnerData>) {
    with_runtime(|runtime| {
        runtime.context.current = Rc::downgrade(owner);
        runtime.context.service_reader = None;
    });
    OWNER_SELECTED.set(true);
}

/// Returns the scope new nodes and owners belong to: the current owner's
/// scope, or the default one when no owner is current.
#[inline(never)]
pub(crate) fn current_scope() -> Rc<Scope> {
    with_runtime(|runtime| runtime.current_scope())
}

/// Returns the scope a new owner under `parent` belongs to, or a fresh root
/// scope when `parent` is `None`.
#[inline(never)]
pub(crate) fn owner_scope(parent: Option<&OwnerData>) -> Rc<Scope> {
    with_runtime(|runtime| runtime.owner_scope(parent))
}

/// Creates a signal node under the current owner.
#[inline(never)]
pub(crate) fn new_signal() -> NodeId {
    with_runtime(Runtime::new_signal)
}

/// Creates a memo node that computes with `run`, under the current owner.
#[inline(never)]
pub(crate) fn new_memo(run: Rc<dyn Fn()>) -> NodeId {
    with_runtime(|runtime| runtime.new_memo(run))
}

/// Creates an effect node that runs `cell` and wakes `scope`, under the
/// current owner.
#[inline(never)]
pub(crate) fn new_effect(cell: Rc<EffectCell>, scope: Rc<Scope>, widget_binding: bool) -> NodeId {
    with_runtime(|runtime| runtime.new_effect(cell, scope, widget_binding))
}

/// Marks the node `id` as changed, wakes its subscribers and runs the wake
/// callbacks of the scopes that were asleep.
#[inline(never)]
pub(crate) fn notify(id: NodeId) {
    let wakes = with_runtime(|runtime| runtime.notify(id));
    fire_wakes(wakes);
}

/// Records that `id` was created at `at`, for the devtools.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn trace_defined(id: NodeId, at: &'static std::panic::Location<'static>) {
    with_runtime(|runtime| runtime.trace.define(id, at));
}

/// Marks the node `id` as changed by the write at `at`, like [`notify`],
/// and records the write against every effect it wakes, for the devtools.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn notify_written(id: NodeId, at: &'static std::panic::Location<'static>) {
    fire_wakes(mark_written(id, at));
}

/// Invalidates readers and records the write site for devtools. The caller
/// delivers the returned wakes after releasing any borrowed state.
#[inline(never)]
pub(super) fn mark_written(
    id: NodeId,
    #[cfg(feature = "devtools")] at: &'static std::panic::Location<'static>,
) -> Wakes {
    with_runtime(|runtime| {
        #[cfg(feature = "devtools")]
        {
            runtime.trace.writing = Some(trace::Wake {
                source: id,
                written_at: at,
            });
            runtime.trace.last_write = Some(at);
        }
        let wakes = runtime.notify(id);
        #[cfg(feature = "devtools")]
        {
            runtime.trace.writing = None;
        }
        wakes
    })
}

/// Returns what the inspector shows of each effect `owner` holds.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn bindings_of(owner: &Owner) -> Vec<crate::inspect::BindingInfo> {
    with_runtime(|runtime| runtime.bindings_of(owner.data()))
}

/// Returns the `limit` effects of `root`'s scope that ran most.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn busiest(root: &Owner, limit: usize) -> Vec<crate::inspect::EffectRuns> {
    with_runtime(|runtime| runtime.busiest(&root.data().scope, limit))
}

/// Records that a frame of `root` stopped at its round cap.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn trace_round_cycle(root: &Owner) {
    with_runtime(|runtime| runtime.trace_round_cycle(Rc::clone(&root.data().scope)));
}

/// Returns the cycles of `root`'s scope a flush cut short.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn cycles(root: &Owner) -> Vec<crate::inspect::CycleInfo> {
    with_runtime(|runtime| runtime.cycles(&root.data().scope))
}

/// Calls `visit` with `root` and every owner under it.
#[cfg(feature = "devtools")]
#[inline(never)]
pub(crate) fn visit_owners(root: &Owner, visit: &mut dyn FnMut(crate::inspect::OwnerEntry)) {
    let mut owners = Vec::new();
    with_runtime(|runtime| runtime.visit_owners(root.data(), 0, &mut |owner| owners.push(owner)));
    for owner in owners {
        visit(owner);
    }
}

impl Runtime {
    fn new() -> Runtime {
        Runtime {
            arena: SlotMap::with_key(),
            queue: VecDeque::new(),
            #[cfg(feature = "devtools")]
            deferred: VecDeque::new(),
            #[cfg(feature = "devtools")]
            deferred_scope: Weak::new(),
            #[cfg(feature = "devtools")]
            deferred_wake: Weak::new(),
            flushing: false,
            trigger: Trigger::External,
            read_causes: None,
            prior_causes: HashMap::new(),
            ran: false,
            woken: Vec::new(),
            pending_wakes: Vec::new(),
            generation: 0,
            gestures: 0,
            context: ExecutionContext::default(),
            default_scope: Rc::new(Scope::new()),
            #[cfg(feature = "devtools")]
            trace: trace::Trace::default(),
        }
    }

    /// Returns the node, or `None` when the id was disposed.
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.arena.get(id)
    }

    /// Returns the node's version, or `None` when it was disposed.
    fn version_of(&self, id: NodeId) -> Option<u32> {
        self.node(id).and_then(Node::version)
    }

    /// Returns whether the node is a memo.
    fn is_memo(&self, id: NodeId) -> bool {
        matches!(self.node(id), Some(Node::Memo { .. }))
    }

    /// Returns the current owner, when one is set and still alive.
    pub(crate) fn current_owner(&self) -> Option<Rc<OwnerData>> {
        self.context
            .current
            .upgrade()
            .filter(|owner| !owner.cleaned.get())
    }

    /// Returns the scope new nodes and owners belong to: the current owner's
    /// scope, or the default one when no owner is current.
    pub(crate) fn current_scope(&self) -> Rc<Scope> {
        self.current_owner().map_or_else(
            || Rc::clone(&self.default_scope),
            |owner| Rc::clone(&owner.scope),
        )
    }

    /// Returns the scope a new owner belongs to: its parent's, or a fresh
    /// root scope with its own wake callback when it starts a new tree.
    pub(crate) fn owner_scope(&self, parent: Option<&OwnerData>) -> Rc<Scope> {
        match parent {
            Some(parent) => Rc::clone(&parent.scope),
            None => Rc::new(Scope::new()),
        }
    }

    /// Registers a fresh node under the current owner, if there is one.
    fn register_node(&mut self, id: NodeId) {
        let Some(owner) = self.current_owner() else {
            return;
        };
        owner.state.borrow_mut().nodes.push(id);
    }

    /// Creates a signal node and returns its id.
    pub(crate) fn new_signal(&mut self) -> NodeId {
        let id = self.arena.insert(Node::Signal {
            subscribers: Vec::new(),
            version: 0,
            gesture: self.gestures,
            published_by: self.trigger,
        });
        self.register_node(id);
        id
    }

    /// Creates a memo node and returns its id.
    pub(crate) fn new_memo(&mut self, run: Rc<dyn Fn()>) -> NodeId {
        let id = self.arena.insert(Node::Memo {
            run: Some(run),
            subscribers: Vec::new(),
            sources: Vec::new(),
            state: MemoState::Dirty,
            triggers: TriggerSet::one(self.trigger),
            pending: TriggerSet::default(),
            version: 0,
            published_by: self.trigger,
            owner: self.current_owner().as_ref().map(Rc::downgrade),
        });
        self.register_node(id);
        id
    }

    /// Creates an effect node and returns its id.
    pub(crate) fn new_effect(
        &mut self,
        cell: Rc<EffectCell>,
        scope: Rc<Scope>,
        widget_binding: bool,
    ) -> NodeId {
        let owner = self.current_owner().as_ref().map(Rc::downgrade);
        let id = self.arena.insert(Node::Effect {
            cell,
            sources: Vec::new(),
            queued: TriggerSet::default(),
            interrupted: false,
            widget_binding,
            runs: 0,
            generation: u64::MAX,
            scope,
            owner,
        });
        self.register_node(id);
        id
    }

    /// Removes a node and unlinks its edges, returning the node. A stale id
    /// does nothing.
    ///
    /// Call it through [`dispose`], which drops the node after the runtime is
    /// released.
    fn dispose_node(&mut self, id: NodeId) -> Option<Node> {
        #[cfg(feature = "devtools")]
        self.trace.forget(id);
        let count = self.node(id).and_then(Node::sources).map_or(0, Vec::len);
        for index in 0..count {
            let Some(source) = self
                .node(id)
                .and_then(Node::sources)
                .and_then(|sources| sources.get(index))
                .map(|entry| entry.0)
            else {
                break;
            };
            if let Some(node) = self.arena.get_mut(source) {
                node.remove_subscriber(id);
            }
        }
        self.prior_causes.remove(&id);
        self.arena.remove(id)
    }

    /// Bumps the version of a signal or memo and marks its subscribers.
    ///
    /// Returns where the scopes this write woke start in the woken list, for
    /// [`fire_wakes`] to run their callbacks once the runtime is released.
    pub(crate) fn notify(&mut self, id: NodeId) -> Wakes {
        let wakes = Wakes(self.pending_wakes.len());
        let count = {
            let Some(node) = self.arena.get_mut(id) else {
                return wakes;
            };
            if let Node::Signal { gesture, .. } = node {
                *gesture = self.gestures;
            }
            match node {
                Node::Signal {
                    version,
                    published_by,
                    ..
                }
                | Node::Memo {
                    version,
                    published_by,
                    ..
                } => {
                    if *published_by != self.trigger {
                        self.prior_causes.entry(id).or_default()[*published_by as usize] =
                            Some(*version);
                    }
                    *version = version.wrapping_add(1);
                    *published_by = self.trigger;
                    if *version == 0
                        && let Some(prior) = self.prior_causes.get_mut(&id)
                    {
                        for stamp in prior {
                            if stamp.is_some_and(|stamp| stamp < u32::MAX / 2) {
                                *stamp = None;
                            }
                        }
                    }
                    node.subscribers().map_or(0, Vec::len)
                }
                Node::Effect { .. } => return wakes,
            }
        };
        for index in 0..count {
            let subscriber = {
                let Some(subscribers) = self.node(id).and_then(Node::subscribers) else {
                    break;
                };
                match subscribers.get(index) {
                    Some(subscriber) => *subscriber,
                    None => break,
                }
            };
            self.mark(subscriber, MemoState::Dirty, self.trigger);
        }
        wakes
    }

    /// A direct change requires computation. An indirect change only
    /// asks a clean memo to check its sources. Until an interrupted memo
    /// actually runs, its readers can receive an external publication,
    /// even if an earlier check found all its inputs equal.
    fn mark(&mut self, id: NodeId, change: MemoState, cause: Trigger) {
        match self.arena.get_mut(id) {
            Some(Node::Memo {
                state,
                triggers,
                pending,
                ..
            }) => {
                let cause = if pending.0 & TriggerSet::INTERRUPTED != 0 {
                    Trigger::External
                } else {
                    cause
                };
                if *state == MemoState::Clean {
                    *state = change;
                    *triggers = TriggerSet::one(cause);
                } else {
                    if change == MemoState::Dirty {
                        *state = change;
                    }
                    if !triggers.insert(cause) {
                        return;
                    }
                }
                self.mark_subscribers(id, cause);
            }
            Some(Node::Effect { .. }) => self.queue_effect(id, TriggerSet::one(cause)),
            _ => {}
        }
    }

    /// Marks every subscriber of `id` as maybe changed.
    fn mark_subscribers(&mut self, id: NodeId, cause: Trigger) {
        let count = self
            .node(id)
            .and_then(Node::subscribers)
            .map_or(0, Vec::len);
        for index in 0..count {
            let subscriber = {
                let Some(subscribers) = self.node(id).and_then(Node::subscribers) else {
                    break;
                };
                match subscribers.get(index) {
                    Some(subscriber) => *subscriber,
                    None => break,
                }
            };
            self.mark(subscriber, MemoState::Check, cause);
        }
    }

    /// Queues an effect once and reports its scope's first outstanding wake.
    ///
    /// Every effect a flush runs woke its scope when it was queued, so a write
    /// made inside a flush stays silent for the scopes that flush already
    /// serves and still wakes a scope it does not, whose app needs a frame to
    /// apply what the effect produced.
    fn queue_effect(&mut self, id: NodeId, causes: TriggerSet) {
        let Some(Node::Effect { queued, scope, .. }) = self.arena.get_mut(id) else {
            return;
        };
        // An effect that an unwound flush left queued has a scope whose wake
        // was cleared, so the wake is checked even when the effect is queued.
        // A quiet scope leaves its wake state alone, so the first write after
        // its frame still asks for a redraw.
        let first_wake =
            (!scope.quiet.get() && !scope.woken.replace(true)).then(|| Rc::clone(scope));
        let was_empty = queued.0 == 0;
        queued.0 |= causes.0;
        if was_empty {
            push_effect(&mut self.queue, &self.arena, id);
        }
        #[cfg(feature = "devtools")]
        self.trace.woken(id);
        if let Some(scope) = first_wake {
            self.pending_wakes.push(Some(Rc::clone(&scope)));
            self.woken.push(scope);
        }
    }

    /// Returns how far behind the memo is.
    fn memo_state(&self, id: NodeId) -> MemoState {
        match self.node(id) {
            Some(Node::Memo { state, .. }) => *state,
            _ => MemoState::Clean,
        }
    }

    /// Returns the reader's source count.
    fn source_count(&self, id: NodeId) -> usize {
        self.node(id).and_then(Node::sources).map_or(0, Vec::len)
    }

    /// Returns the reader's source at `index`, with the version last seen.
    fn source_at(&self, id: NodeId, index: usize) -> Option<(NodeId, u32)> {
        let sources = self.node(id).and_then(Node::sources)?;
        sources.get(index).copied()
    }

    /// An unchanged memo has consumed the check and all its pending causes.
    fn memo_set_clean(&mut self, id: NodeId) {
        if let Some(Node::Memo { state, pending, .. }) = self.arena.get_mut(id) {
            *state = MemoState::Clean;
            pending.0 &= TriggerSet::INTERRUPTED;
        }
    }

    /// Marks the memo clean while running so a write can invalidate it again.
    fn begin_memo(&mut self, id: NodeId) -> Option<(Rc<dyn Fn()>, TriggerSet)> {
        let Node::Memo {
            run: Some(run),
            state,
            triggers,
            pending,
            ..
        } = self.arena.get_mut(id)?
        else {
            return None;
        };
        *state = MemoState::Clean;
        let causes = TriggerSet(triggers.0 | std::mem::take(pending).0);
        Some((
            run.clone(),
            causes.for_run(causes.0 & TriggerSet::INTERRUPTED != 0),
        ))
    }

    /// Counts one effect run against this flush's limit. Returns whether the
    /// effect may run.
    ///
    /// The effect stays marked as queued while it pulls its memos up to date,
    /// so a memo that changes during the pull does not queue it a second
    /// time. [`Runtime::checked_effect`] clears the mark before the body runs.
    fn begin_effect(&mut self, id: NodeId) -> bool {
        let runs = {
            let Some(Node::Effect {
                queued,
                cell,
                runs,
                generation,
                ..
            }) = self.arena.get_mut(id)
            else {
                return false;
            };
            if cell.run.borrow().is_none() {
                cell.deferred.set(true);
                return false;
            }
            if queued.0 == 0 {
                return false;
            }
            if *generation != self.generation {
                *generation = self.generation;
                *runs = 1;
            } else {
                *runs += 1;
            }
            *runs
        };
        if runs > MAX_RUNS_PER_FLUSH {
            if let Some(Node::Effect { queued, .. }) = self.arena.get_mut(id) {
                *queued = TriggerSet::default();
            }
            #[cfg(feature = "devtools")]
            if let Some(Node::Effect { scope, .. }) = self.arena.get(id) {
                let scope = Rc::clone(scope);
                self.trace_cycle(id, scope);
            }
            debug_assert!(
                false,
                "a binding ran {runs} times in one flush, so it is part of a \
                 cycle: it writes a signal that wakes it again, directly or \
                 through another binding"
            );
            return false;
        }
        true
    }

    /// A body interrupted during a tracked read has yet to receive even
    /// an equal result. A completed body only needs a changed source.
    fn checked_effect(
        &mut self,
        id: NodeId,
        changed: bool,
    ) -> Option<(Rc<EffectCell>, TriggerSet)> {
        let Node::Effect {
            queued,
            cell,
            interrupted,
            ..
        } = self.arena.get_mut(id)?
        else {
            return None;
        };
        let triggers = std::mem::take(queued);
        (cell.incomplete.replace(false) || changed).then(|| {
            (
                Rc::clone(cell),
                triggers.for_run(std::mem::take(interrupted)),
            )
        })
    }

    /// Returns the live owner that was current when the memo or effect `id`
    /// was created.
    fn creation_owner(&self, id: NodeId) -> Option<Rc<OwnerData>> {
        match self.node(id) {
            Some(Node::Effect { owner, .. } | Node::Memo { owner, .. }) => owner
                .as_ref()
                .and_then(Weak::upgrade)
                .filter(|owner| !owner.cleaned.get()),
            _ => None,
        }
    }

    fn detach_sources(&mut self, id: NodeId, keep_versions: bool) -> Vec<(NodeId, u32)> {
        let mut previous = self
            .arena
            .get_mut(id)
            .and_then(Node::sources_mut)
            .map_or_else(Vec::new, std::mem::take);
        for &(source, _) in &previous {
            if let Some(node) = self.arena.get_mut(source) {
                node.remove_subscriber(id);
            }
        }
        if keep_versions {
            previous
        } else {
            previous.clear();
            if let Some(sources) = self.arena.get_mut(id).and_then(Node::sources_mut) {
                *sources = previous;
            }
            Vec::new()
        }
    }

    /// Records that `reader` read `source` at `version`, linking the two nodes
    /// when they are not linked yet.
    pub(crate) fn track(&mut self, reader: NodeId, source: NodeId, version: u32) {
        if let Some(seen) =
            self.read_causes
                .as_ref()
                .filter(|trace| trace.reader == reader)
                .and_then(|trace| {
                    trace.previous.iter().find_map(|&(prior, seen)| {
                        (prior == source && seen != version).then_some(seen)
                    })
                })
            && let Some(Node::Signal { published_by, .. } | Node::Memo { published_by, .. }) =
                self.node(source)
        {
            let mut cause = *published_by;
            if let Some(prior) = self.prior_causes.get(&source) {
                let span = version.wrapping_sub(seen);
                for earlier in [Trigger::External, Trigger::HoverEligibility] {
                    if prior[earlier as usize]
                        .is_some_and(|stamp| version.wrapping_sub(stamp) < span)
                    {
                        cause = cause.max(earlier);
                    }
                }
            }
            self.trigger = self.trigger.max(cause);
        }
        let already = match self.node(reader) {
            Some(node) => node
                .sources()
                .is_some_and(|sources| sources.iter().any(|(seen, _)| *seen == source)),
            None => return,
        };
        if already {
            return;
        }
        if let Some(node) = self.arena.get_mut(source)
            && let Some(subscribers) = node.subscribers_mut()
        {
            subscribers.push(reader);
        }
        if let Some(node) = self.arena.get_mut(reader)
            && let Some(sources) = node.sources_mut()
        {
            sources.push((source, version));
        }
    }

    /// Returns whether the reader's source at `index` moved since it was read.
    ///
    /// A disposed source never counts as moved.
    fn source_changed(&self, id: NodeId, index: usize) -> bool {
        self.source_at(id, index).is_some_and(|(source, seen)| {
            self.version_of(source)
                .is_some_and(|version| version != seen)
        })
    }

    /// Pops the next effect to run, if the queue holds one.
    fn pop_effect(&mut self) -> Option<NodeId> {
        #[cfg(feature = "devtools")]
        if let Some(id) = self.deferred.pop_front() {
            return Some(id);
        }
        self.queue.pop_front()
    }

    #[cfg(feature = "devtools")]
    fn effect_scope(&self, id: NodeId) -> Option<&Rc<Scope>> {
        match self.arena.get(id) {
            Some(Node::Effect { scope, .. }) => Some(scope),
            _ => None,
        }
    }

    /// Finds the segment whose front is the oldest eligible effect. A
    /// different inspector can serve the deferred prefix in place.
    #[cfg(feature = "devtools")]
    fn eligible_queue(&mut self, excluded: &Rc<Scope>) -> Option<&mut VecDeque<NodeId>> {
        if self.deferred_scope.as_ptr() != Rc::as_ptr(excluded) {
            if has_live_effect(&mut self.deferred, &self.arena) {
                return Some(&mut self.deferred);
            }
            self.deferred_scope = Rc::downgrade(excluded);
        }
        while let Some(&id) = self.queue.front() {
            if let Some(scope) = self.effect_scope(id) {
                if !Rc::ptr_eq(scope, excluded) {
                    return Some(&mut self.queue);
                }
                push_effect(&mut self.deferred, &self.arena, id);
            }
            self.queue.pop_front();
        }
        None
    }

    /// Reports that an effect was processed by the current flush.
    fn set_ran(&mut self) {
        self.ran = true;
    }

    /// Starts a flush, unless one is already running.
    fn begin_flush(&mut self) -> bool {
        if self.flushing {
            return false;
        }
        self.flushing = true;
        self.ran = false;
        self.generation += 1;
        true
    }

    /// Returns whether any effect ran in the current flush.
    fn flush_ran(&self) -> bool {
        self.ran
    }

    /// Ends a flush, or cleans up after one that unwound.
    ///
    /// The wake state is cleared, so the next write between frames requests a
    /// redraw. A flush that unwound leaves the effects it did not reach in the
    /// queue, so they still run, in the next flush.
    fn end_flush(&mut self) -> Vec<Rc<Scope>> {
        self.flushing = false;
        #[cfg(feature = "devtools")]
        if let Some(scope) = std::mem::take(&mut self.deferred_wake).upgrade() {
            scope.woken.set(false);
        }
        for scope in &self.woken {
            scope.woken.set(false);
        }
        std::mem::take(&mut self.woken)
    }
}

/// The scoped construction owner, tracked reader and reader supplying app services.
#[derive(Default)]
struct ExecutionContext {
    current: Weak<OwnerData>,
    reader: Option<NodeId>,
    service_reader: Option<NodeId>,
}

/// Restores all three selections together on return or unwind.
pub(crate) struct ContextGuard(ExecutionContext);

impl ContextGuard {
    /// Tracks direct reads in this reader and selects its services for the run.
    fn reader(reader: NodeId) -> Self {
        with_runtime(|runtime| {
            let next = ExecutionContext {
                current: runtime.context.current.clone(),
                reader: Some(reader),
                service_reader: Some(reader),
            };
            Self(std::mem::replace(&mut runtime.context, next))
        })
    }

    /// Hides the reader from direct reads and keeps its owner and services.
    pub(super) fn untracked() -> Self {
        with_runtime(|runtime| {
            let next = ExecutionContext {
                current: runtime.context.current.clone(),
                reader: None,
                service_reader: runtime.context.service_reader,
            };
            Self(std::mem::replace(&mut runtime.context, next))
        })
    }

    /// Selects an explicit owner while direct reads keep tracking the caller.
    #[inline(never)]
    pub(crate) fn owner(owner: &Rc<OwnerData>) -> Self {
        with_runtime(|runtime| {
            let next = ExecutionContext {
                current: Rc::downgrade(owner),
                reader: runtime.context.reader,
                service_reader: None,
            };
            Self(std::mem::replace(&mut runtime.context, next))
        })
    }

    /// Enters a live callback owner without retaining it through the callback.
    #[inline(never)]
    pub(crate) fn enter_live(owner: &Weak<OwnerData>) -> Option<Self> {
        let owner = owner.upgrade()?;
        (!owner.cleaned.get()).then(|| Self::owner(&owner))
    }
}

impl Drop for ContextGuard {
    #[inline(never)]
    fn drop(&mut self) {
        with_runtime(|runtime| std::mem::swap(&mut self.0, &mut runtime.context));
    }
}

/// An interrupted flush rearms the trees it served, including readers
/// behind the failed check. Rearm propagation without losing pending
/// causes. A waiting reader can detach before pulling a recovering memo,
/// so include its possible external publication in the usual mixed check.
struct FlushGuard<'a>(&'a dyn Fn(&mut Runtime) -> Vec<Rc<Scope>>);

impl Drop for FlushGuard<'_> {
    #[cold]
    fn drop(&mut self) {
        let woken = with_runtime(|runtime| {
            for node in runtime.arena.values_mut() {
                match node {
                    Node::Memo {
                        triggers,
                        pending,
                        state,
                        ..
                    } if *state != MemoState::Clean => {
                        pending.0 |= std::mem::take(triggers).0;
                        pending.insert(Trigger::External);
                    }
                    Node::Effect { queued, .. } if queued.0 != 0 => {
                        queued.insert(Trigger::External);
                    }
                    _ => {}
                }
            }
            (self.0)(runtime)
        });
        finish_cleanup(release_wakes(woken));
    }
}

/// A source check still owns the popped queue entry. Once a body starts,
/// any queued mark belongs to a new write and must survive on its own.
struct ReaderUnwind {
    id: NodeId,
    checking: bool,
}

impl Drop for ReaderUnwind {
    #[cold]
    fn drop(&mut self) {
        with_runtime(|runtime| match runtime.arena.get_mut(self.id) {
            Some(Node::Memo { state, pending, .. }) => {
                pending.0 |= TriggerSet::INTERRUPTED;
                if !self.checking {
                    *state = MemoState::Dirty;
                }
            }
            Some(Node::Effect { interrupted, .. }) => {
                *interrupted = true;
                if self.checking {
                    push_effect(&mut runtime.queue, &runtime.arena, self.id);
                }
            }
            _ => {}
        });
    }
}

/// Disposes a fresh node when creation unwinds, so an effect whose first run
/// panics with no owner around leaves nothing behind.
pub(crate) struct DisposeOnUnwind {
    /// The node to dispose.
    pub(crate) node: NodeId,
    /// Whether the node still needs disposing.
    pub(crate) armed: bool,
}

impl Drop for DisposeOnUnwind {
    #[inline(never)]
    fn drop(&mut self) {
        if self.armed {
            let owner = with_runtime(|runtime| {
                runtime.queue.retain(|&id| id != self.node);
                #[cfg(feature = "devtools")]
                runtime.deferred.retain(|&id| id != self.node);
                runtime.creation_owner(self.node)
            });
            if let Some(owner) = owner {
                owner.state.borrow_mut().nodes.retain(|&id| id != self.node);
            }
            dispose(self.node);
        }
    }
}

/// Removes a node and unlinks its edges. A stale id does nothing.
///
/// The node is dropped after the runtime is released, because dropping a memo
/// or an effect drops the user's closure, and what it captured may enter the
/// runtime as it drops, as an effect handle or an owner does. At thread
/// exit the arena itself may already be dropping those handles.
#[inline(never)]
pub(crate) fn dispose(id: NodeId) {
    finish_cleanup(dispose_nodes(std::slice::from_ref(&id)));
}

/// Disconnects the entire group before any capture can reenter the graph.
/// A single node needs no temporary collection.
fn dispose_nodes(ids: &[NodeId]) -> std::thread::Result<()> {
    enum Detached {
        Memo(Rc<dyn Fn()>),
        Effect(Rc<EffectCell>, Rc<Scope>),
    }

    if ids.is_empty() {
        return Ok(());
    }
    let Ok((first, others)) = RUNTIME.try_with(|cell| {
        let mut runtime = cell.borrow_mut();
        let mut bodies = ids
            .iter()
            .filter_map(|&id| match runtime.dispose_node(id)? {
                Node::Memo { run, .. } => run.map(Detached::Memo),
                Node::Effect { cell, scope, .. } => Some(Detached::Effect(cell, scope)),
                Node::Signal { .. } => None,
            });
        (bodies.next(), bodies.collect::<Vec<_>>())
    }) else {
        return Ok(());
    };
    let mut result = Ok(());
    for body in first.into_iter().chain(others) {
        let released = match body {
            Detached::Effect(cell, scope) => first_panic(release(cell), release(scope)),
            Detached::Memo(run) => release(run),
        };
        result = first_panic(result, released);
    }
    result
}

/// Records a tracked read of `source` into the running observer.
///
/// The read is silently untracked when no effect or memo runs, or when the
/// source was disposed.
#[inline(never)]
pub(crate) fn track_read(source: NodeId) {
    with_runtime(|runtime| {
        if let Some(reader) = runtime.context.reader
            && let Some(version) = runtime.version_of(source)
        {
            runtime.track(reader, source, version);
        }
    });
}

/// Returns the widget binding owner when its reader supplies app services.
#[inline(never)]
pub(crate) fn widget_binding_owner() -> Option<Rc<OwnerData>> {
    with_runtime(|runtime| {
        let observer = runtime.context.service_reader?;
        if matches!(
            runtime.node(observer),
            Some(Node::Effect {
                widget_binding: true,
                ..
            })
        ) {
            runtime.creation_owner(observer)
        } else {
            None
        }
    })
}

/// Resolves every app service from the innermost reader or owner scope.
/// A reader uses its live creation owner or falls back to the current owner.
/// Cleanup of an intermediate owner leaves later siblings live until visited.
/// Once the root starts cleanup or the app releases its services, lookup ends.
#[inline(never)]
pub(crate) fn app_scope() -> Option<(Rc<OwnerData>, Rc<OwnerData>)> {
    let owner = with_runtime(|runtime| {
        runtime
            .context
            .service_reader
            .and_then(|id| runtime.creation_owner(id))
            .or_else(|| runtime.current_owner())
    })?;
    let root = owner.scope.app_root.borrow().upgrade()?;
    (!root.cleaned.get()).then_some((owner, root))
}

/// Opens a service installed on the resolved app root together with its request owner.
pub(crate) fn app_service<T>(
    slot: fn(&OwnerData) -> &RefCell<Option<Weak<T>>>,
) -> Option<(Rc<OwnerData>, Rc<T>)> {
    let (owner, root) = app_scope()?;
    let service = slot(&root).borrow().as_ref()?.upgrade()?;
    Some((owner, service))
}

/// Keeps a receiver's weak owner current across a bounded batch of messages.
pub(crate) struct ChannelOwner<'a> {
    owner: &'a Weak<OwnerData>,
    selected: &'a Cell<bool>,
    previous: bool,
}

impl ChannelOwner<'_> {
    /// Enters the live receiver once and restores the caller before unwind
    /// cleanup can discard queued values.
    #[inline(never)]
    pub(crate) fn with_batch(owner: &Weak<OwnerData>, run: &mut dyn FnMut(&ChannelOwner<'_>)) {
        let Some(_scope) = ContextGuard::enter_live(owner) else {
            return;
        };
        OWNER_SELECTED.with(|selected| {
            run(&ChannelOwner {
                owner,
                selected,
                previous: selected.replace(false),
            });
        });
    }

    /// Nested scopes restore themselves. Only an explicit owner selection can
    /// leave another owner current when the preceding handler returns.
    #[inline]
    pub(crate) fn restore(&self) {
        if self.selected.get() {
            self.restore_selected();
        }
    }

    #[cold]
    #[inline(never)]
    fn restore_selected(&self) {
        with_runtime(|runtime| {
            if !Weak::ptr_eq(&runtime.context.current, self.owner) {
                runtime.context.current.clone_from(self.owner);
            }
        });
        self.selected.set(false);
    }
}

impl Drop for ChannelOwner<'_> {
    fn drop(&mut self) {
        self.selected.set(self.previous);
    }
}

struct TriggerGuard(Option<Trigger>);

impl TriggerGuard {
    fn enter(trigger: Trigger) -> Self {
        Self(with_runtime(|runtime| {
            (runtime.trigger != trigger).then(|| std::mem::replace(&mut runtime.trigger, trigger))
        }))
    }
}

impl Drop for TriggerGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            with_runtime(|runtime| runtime.trigger = previous);
        }
    }
}

struct ReaderRun {
    previous_trigger: Trigger,
    previous_causes: Option<Option<ReadCauses>>,
}

impl ReaderRun {
    fn enter(reader: NodeId, triggers: TriggerSet) -> Self {
        with_runtime(|runtime| {
            let mixed = triggers.mixed();
            let previous = runtime.detach_sources(reader, mixed);
            let previous_causes =
                mixed.then(|| runtime.read_causes.replace(ReadCauses { reader, previous }));
            let previous_trigger = std::mem::replace(&mut runtime.trigger, triggers.initial());
            Self {
                previous_trigger,
                previous_causes,
            }
        })
    }
}

impl Drop for ReaderRun {
    fn drop(&mut self) {
        with_runtime(|runtime| {
            runtime.trigger = self.previous_trigger;
            if let Some(previous) = self.previous_causes.take() {
                runtime.read_causes = previous;
            }
        });
    }
}

pub(crate) fn with_trigger(trigger: Trigger, f: impl FnOnce()) {
    let _trigger = TriggerGuard::enter(trigger);
    f();
}

pub(crate) fn current_trigger() -> Trigger {
    with_runtime(|runtime| runtime.trigger)
}

/// Whether a new flush could run effects left by layout or an update.
pub(crate) fn has_pending_effects() -> bool {
    with_runtime(|runtime| {
        if runtime.flushing {
            return false;
        }
        #[cfg(feature = "devtools")]
        if has_live_effect(&mut runtime.deferred, &runtime.arena) {
            return true;
        }
        has_live_effect(&mut runtime.queue, &runtime.arena)
    })
}

/// Whether the application frame can still run an effect outside the inspector.
#[cfg(feature = "devtools")]
pub(crate) fn has_pending_except(excluded: &Rc<Scope>) -> bool {
    with_runtime(|runtime| !runtime.flushing && runtime.eligible_queue(excluded).is_some())
}

/// Whether an effect waits that belongs to no inspector, whichever app it
/// inspects.
#[cfg(feature = "devtools")]
pub(crate) fn has_pending_uninspecting() -> bool {
    let inspects = |scope: &Scope| scope.inspected.borrow().strong_count() > 0;
    with_runtime(|runtime| {
        let mut waiting = runtime.queue.iter();
        !runtime.flushing
            && waiting.any(|&id| {
                matches!(runtime.arena.get(id), Some(Node::Effect { scope, .. }) if !inspects(scope))
            })
    })
}

/// Drains other effects in wake order, leaving the inspector's for its frame.
#[cfg(feature = "devtools")]
pub(crate) fn flush_except(excluded: &Rc<Scope>) -> bool {
    drain(
        |runtime| {
            runtime
                .eligible_queue(excluded)
                .and_then(VecDeque::pop_front)
        },
        |runtime| {
            let outstanding = excluded.woken.get();
            let woken = runtime.end_flush();
            if outstanding {
                excluded.woken.set(true);
                runtime.deferred_wake = Rc::downgrade(excluded);
            }
            woken
        },
    )
}

/// Runs the flush loop and returns whether any effect ran.
///
/// Effects queued by writes made while the loop drains run in the same call.
/// A call from inside a running flush does nothing and returns `false`.
#[inline(never)]
pub(crate) fn flush() -> bool {
    drain(Runtime::pop_effect, Runtime::end_flush)
}

fn drain(
    mut next: impl FnMut(&mut Runtime) -> Option<NodeId>,
    finish: impl Fn(&mut Runtime) -> Vec<Rc<Scope>>,
) -> bool {
    if !with_runtime(|runtime| runtime.begin_flush()) {
        return false;
    }
    let guard = FlushGuard(&finish);
    let mut failed = None;
    while let Some(id) = with_runtime(&mut next) {
        guarded(
            || {
                let owner = with_runtime(|runtime| runtime.creation_owner(id));
                owner.inspect(|_| failed = Some(id))
            },
            || run_effect(id),
        );
        if let Some(id) = failed.take() {
            discard_failure(attempt(|| dispose(id)));
        }
    }
    std::mem::forget(guard);
    let (ran, woken) = with_runtime(|runtime| (runtime.flush_ran(), finish(runtime)));
    if let Err(payload) = release_wakes(woken) {
        resume_unwind(payload);
    }
    ran
}

/// A wake callback's captures can flush again as they drop. Finish wake
/// accounting before release and preserve work queued by that nested flush.
fn release_wakes(mut woken: Vec<Rc<Scope>>) -> std::thread::Result<()> {
    let mut result = Ok(());
    for scope in woken.drain(..) {
        result = first_panic(result, release(scope));
    }
    if woken.capacity() != 0 {
        with_runtime(|runtime| {
            if runtime.woken.is_empty() && runtime.woken.capacity() < woken.capacity() {
                std::mem::swap(&mut runtime.woken, &mut woken);
            }
        });
    }
    result
}

/// Runs one queued effect: it verifies its sources, pulling memos up to date,
/// and skips its body when nothing changed.
///
/// The sources are checked in the order the last run read them, and the
/// check stops at the first one that moved. The body then runs and reads
/// what it needs, so a memo that only a branch no longer taken reads is not
/// computed.
fn run_effect(id: NodeId) {
    if !with_runtime(|runtime| runtime.begin_effect(id)) {
        return;
    }
    let check = ReaderUnwind { id, checking: true };
    let changed = effect_sources_changed(id);
    std::mem::forget(check);
    let Some((cell, triggers)) = with_runtime(|runtime| runtime.checked_effect(id, changed)) else {
        return;
    };
    with_runtime(Runtime::set_ran);
    let _run = ReaderRun::enter(id, triggers);
    run_body(&cell, id);
}

/// Runs an effect body under tracking, as a flush step or the first run at
/// creation does.
#[inline(never)]
pub(crate) fn run_body(cell: &EffectCell, node: NodeId) {
    #[cfg(feature = "devtools")]
    with_runtime(|runtime| runtime.trace.ran(node));
    let Some(mut run) = cell.run.take() else {
        return;
    };
    let mut result = catch_unwind(AssertUnwindSafe(|| {
        let _observer = ContextGuard::reader(node);
        #[cfg(debug_assertions)]
        let _reads = loops::Run::enter();
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        let _paused = super::carry::Paused::enter();
        let guard = ReaderUnwind {
            id: node,
            checking: false,
        };
        run();
        cell.incomplete.set(false);
        std::mem::forget(guard);
    }));
    cell.run.replace(Some(run));
    if cell.deferred.replace(false) && result.is_ok() {
        let wakes = with_runtime(|runtime| {
            let wakes = Wakes(runtime.pending_wakes.len());
            if let Some(Node::Effect { queued, .. }) = runtime.arena.get_mut(node) {
                let causes = std::mem::take(queued);
                runtime.queue_effect(node, causes);
            }
            wakes
        });
        result = first_panic(result, attempt(|| fire_wakes(wakes)));
    }
    finish_cleanup(result);
}

/// A nested flush cannot reenter an effect check, so its source list
/// stays fixed. Looking up every edge again after the pull took 467
/// microseconds per 10,000 direct updates against a baseline of 442.
/// A memo check can be reentered and must compare the live edge.
fn effect_sources_changed(id: NodeId) -> bool {
    let mut index = 0;
    while let Some((source, seen)) = with_runtime(|runtime| runtime.source_at(id, index)) {
        update_memo(source);
        if with_runtime(|runtime| {
            runtime
                .version_of(source)
                .is_some_and(|version| version != seen)
        }) {
            return true;
        }
        index += 1;
    }
    false
}

/// Pulls the reader's sources up to date in the order it read them, and
/// returns whether one of them moved, stopping at the first that did.
fn sources_changed(id: NodeId) -> bool {
    let count = with_runtime(|runtime| runtime.source_count(id));
    for index in 0..count {
        let Some((source, _)) = with_runtime(|runtime| runtime.source_at(id, index)) else {
            break;
        };
        update_source(source);
        if with_runtime(|runtime| runtime.source_changed(id, index)) {
            return true;
        }
    }
    false
}

/// Brings a source up to date before its version is compared.
fn update_source(source: NodeId) {
    if with_runtime(|runtime| runtime.is_memo(source)) {
        update_memo(source);
    }
}

/// A normal read subscribes after recomputing so it sees the published
/// version. On unwind the restored observer still needs that subscription.
pub(super) struct TrackedRead(NodeId);

impl Drop for TrackedRead {
    #[inline(never)]
    fn drop(&mut self) {
        with_runtime(|runtime| {
            let Some(reader) = runtime.context.reader else {
                return;
            };
            if let Some(version) = runtime.version_of(self.0) {
                runtime.track(reader, self.0, version);
            }
            if let Some(Node::Effect { cell, .. }) = runtime.node(reader) {
                cell.incomplete.set(true);
            }
        });
    }
}

/// Keeps delivery of a tracked signal read incomplete until its caller returns.
#[inline(never)]
pub(super) fn read_signal(id: NodeId) -> TrackedRead {
    track_read(id);
    TrackedRead(id)
}

/// Brings a memo up to date for a tracked read.
#[inline(never)]
pub(super) fn read_memo(id: NodeId) -> TrackedRead {
    let read = TrackedRead(id);
    update_memo(id);
    track_read(id);
    read
}

/// Recomputes a memo when its value is behind its sources.
///
/// A dirty memo recomputes at once. A memo whose source may have changed
/// brings its sources up to date in the order it read them, and recomputes
/// as soon as one of them moved, without computing the ones after it.
#[inline(never)]
pub(crate) fn update_memo(id: NodeId) {
    match with_runtime(|runtime| runtime.memo_state(id)) {
        MemoState::Clean => {}
        MemoState::Dirty => recompute_memo(id),
        MemoState::Check => {
            let guard = ReaderUnwind { id, checking: true };
            let changed = sources_changed(id);
            std::mem::forget(guard);
            if changed {
                recompute_memo(id);
            } else {
                with_runtime(|runtime| runtime.memo_set_clean(id));
            }
        }
    }
}

/// Recomputes a memo: it unsubscribes from its old sources and runs its
/// computation, which compares and stores the value and notifies on change.
fn recompute_memo(id: NodeId) {
    let Some((run, triggers)) = with_runtime(|runtime| runtime.begin_memo(id)) else {
        return;
    };
    {
        let guard = ReaderUnwind {
            id,
            checking: false,
        };
        let _run = ReaderRun::enter(id, triggers);
        let _observer = ContextGuard::reader(id);
        run();
        std::mem::forget(guard);
    }
}

/// Runs the first computation with the new memo as the observer.
#[inline(never)]
pub(crate) fn compute_new_memo(id: NodeId) {
    recompute_memo(id);
}

/// Where the scopes one write woke start in the runtime's woken list.
#[must_use = "the wakes must be fired once the runtime is released"]
pub(crate) struct Wakes(usize);

/// Runs the wake callbacks of the scopes a write woke, outside any runtime
/// borrow.
///
/// A callback may write signals and wake more scopes, which land after the
/// ones this call fires and are fired by the write that woke them.
pub(super) fn fire_wakes(wakes: Wakes) {
    let end = with_runtime(|runtime| runtime.pending_wakes.len());
    let mut result = Ok(());
    for index in wakes.0..end {
        let scope = with_runtime(|runtime| runtime.pending_wakes[index].take());
        if let Some(scope) = scope {
            let callback = scope.wake.borrow().clone();
            if let Some(callback) = callback {
                result = first_panic(result, attempt(move || callback()));
            }
            result = first_panic(result, release(scope));
        }
    }
    with_runtime(|runtime| runtime.pending_wakes.truncate(wakes.0));
    finish_cleanup(result);
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
