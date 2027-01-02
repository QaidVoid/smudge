//! The reactive runtime: signals, memos, effects and owners driven by the frame.
//!
//! The core is a small signal engine written for Smudge. It is single-threaded
//! and stores everything in one arena per thread. A signal write marks the
//! effects it reaches and queues them. An application frame runs the queued
//! effects in the order they were woken, except those of a separate inspector,
//! which wait for the inspector's own frame. A call to [`flush`] outside a
//! running flush drains every queued effect on the thread. Writes made by an
//! effect are picked up by the same flush when it may run what they wake.
//! Nothing runs between flushes.
//!
//! Every thread owns its own runtime, so effects on two threads never share
//! state. There is no executor to install and nothing to poll: call [`init`]
//! if you want the runtime to exist before the first signal, but creating a
//! signal does it too.
//!
//! A wake is reported to the callback set by [`set_wake_callback`], which is
//! how the platform learns that the next frame has work to do. The callback
//! belongs to the owner tree it was set under, so two apps on one thread each
//! get their own redraw requests. One wake stays outstanding until a flush
//! serving that tree ends, including by unwinding. A write inside a flush
//! that wakes a tree the flush already serves asks for nothing, and one that
//! wakes another tree asks that tree for a redraw. While an app runs the
//! part of its frame that flushes until no effect is left, its tree asks for
//! nothing either, because the frame runs what the write woke. A wake is reported on the
//! thread that writes the signal, so write signals only on the thread that
//! runs their effects.
//!
//! ## Semantics
//!
//! - An effect runs once synchronously when it is created, and again from a
//!   flush after a source it read changed.
//! - An effect re-tracks its sources on every run, so conditional reads work.
//! - A memo recomputes when read after a source changed, and stops
//!   propagation when its new value compares equal. Memos are therefore
//!   glitch-free: a reader never sees a memo that disagrees with its sources.
//! - Effects are not glitch-free across effect-to-effect writes: an effect
//!   that reads what another effect writes sees whichever value the wake
//!   order gives it. Put a memo in between when that matters.
//! - An effect that would run more than 16 times in one flush is a cycle.
//!   Debug builds panic. Release builds drop the extra run and continue the
//!   flush. [`App::frame`](crate::App::frame) limits its own rounds separately.
//! - A panic that unwinds through [`flush`] leaves effects subscribed to the
//!   tracked inputs they reached. Correct the inputs before flushing again.
//! - Cleaning up an owner stops its effects and disposes its signals, children
//!   first. Dropping the last handle to an owner cleans it up too, so mount
//!   and unmount cycles return all of their memory.
//!
//! The reactive API is defined here, so a widget imports it from one place.
//! Types are at the module root and the traits that give them their methods
//! are in [`prelude`].
//!
//! ```
//! use smudge_core::reactive::{self, Owner, RenderEffect, prelude::*};
//! use std::cell::Cell;
//! use std::rc::Rc;
//!
//! reactive::init();
//! let owner = Owner::new();
//! owner.set();
//!
//! let (count, set_count) = reactive::signal_local(0u32);
//! let seen = Rc::new(Cell::new(0u32));
//! let recorder = Rc::clone(&seen);
//! let _effect = RenderEffect::new(move || recorder.set(count.get()));
//!
//! set_count.set(1);
//! assert_eq!(seen.get(), 0, "the write waits for the frame");
//!
//! reactive::flush();
//! assert_eq!(seen.get(), 1);
//! ```
//!
//! ## Value trait implementations
//!
//! Memo computations must be pure. They may read signals and other memos.
//! Memo computations, a signal or memo value's [`PartialEq`], [`Clone`] or
//! [`Drop`] implementation, a drag payload's [`Clone`] implementation, and
//! caller-provided conversions such as [`Into`] and [`AsRef`] passed to library
//! APIs must not write signals, flush, select another owner, or clean up
//! owners, directly or through cleanup they trigger. Violating this rule
//! is a logic error. Results are unspecified and may include stale values,
//! missed updates, leaks or a panic. Memory safety is preserved. Effect bodies
//! and cleanup callbacks can reenter the runtime under their documented rules.

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

pub(crate) mod runtime;

#[cfg(all(feature = "hot-reload", target_os = "linux"))]
pub(crate) mod carry;

use runtime::{ContextGuard, EffectCell, MemoData, NodeId, OwnerData, OwnerState, SignalData};

/// Installs the runtime on the calling thread.
///
/// Creating a signal, memo, effect or owner does this implicitly, so calling
/// `init` is never required. It exists so a thread can state that it runs the
/// reactive runtime, and so older call sites keep working. Calling it again
/// does nothing.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive;
///
/// reactive::init();
/// assert!(!reactive::flush(), "nothing was woken");
/// ```
pub fn init() {
    runtime::init();
}

/// Runs every effect woken since the last call, in the order they were woken,
/// and returns whether any effect ran.
///
/// Call this once per frame, before reading the updates that effects
/// produced. A write made while the flush runs has its effect run in the same
/// call, so the return value covers everything that write set off.
///
/// Does nothing and returns `false` when called from inside a running flush,
/// leaving the running flush in control of delivery. If that flush is an
/// application frame that skips the inspector, the inspector stays pending.
///
/// # Panics
///
/// A panic in a memo or effect escapes the flush. Writes and other side
/// effects stand. If checking an effect's sources panics, the check moves
/// behind the remaining queue for the next flush. A body that already
/// started keeps its subscriptions and any new wakes. See [`RenderEffect`].
///
/// On builds that unwind, catch outside the flush and correct the invalid
/// input or disable the branch before continuing. Otherwise the next read
/// or flush can panic again. A write to a tracked input can request a new
/// frame, even through nested memos. Recovery assumes pure, acyclic
/// memos and wake callbacks that just request a frame.
///
/// After a memo or effect unwinds during a run or source check, its
/// next run treats the update as external, whatever woke it. This skips
/// special handling for hover feedback once so a geometry change stays
/// visible. An unchanged check does not consume that run.
///
/// In debug builds, an effect that would run more than 16 times in one flush
/// also panics. Release builds drop the extra run and continue the flush.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{self, Owner, RenderEffect, prelude::*};
///
/// let owner = Owner::new();
/// owner.set();
/// let (count, set_count) = reactive::signal_local(0u32);
/// let _effect = RenderEffect::new(move || count.get());
///
/// assert!(!reactive::flush(), "the creation run is not a flush");
/// set_count.set(1);
/// assert!(reactive::flush(), "the write woke the effect");
/// assert!(!reactive::flush(), "nothing was woken since");
/// ```
pub fn flush() -> bool {
    runtime::flush()
}

/// Sets the callback that a wake between flushes runs to request a redraw.
///
/// The callback is stored on the root scope of the current owner tree, which
/// is the app whose owner is current. When no owner is current it is stored on
/// the thread's default scope. Replaces any previous callback of that scope.
///
/// The callback runs on the first wake of its tree after a flush and not
/// again until a flush serving the tree ends, including by unwinding. An application frame
/// that defers its inspector keeps that inspector's wake outstanding.
/// A frame that writes many signals requests one redraw. A wake that arrives during a flush asks for nothing
/// when the tree already has an effect in that flush, because the flush
/// applies the write itself.
///
/// A wake is reported on the thread that writes the signal, so write signals
/// only on the thread that runs their effects.
///
/// # Panics
///
/// Releasing the previous callback can propagate a panic from a capture.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{self, Owner, RenderEffect, prelude::*};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let owner = Owner::new();
/// owner.set();
/// let redraws = Rc::new(Cell::new(0u32));
/// let counter = Rc::clone(&redraws);
/// reactive::set_wake_callback(move || counter.set(counter.get() + 1));
///
/// let (count, set_count) = reactive::signal_local(0u32);
/// let _effect = RenderEffect::new(move || count.get());
/// reactive::flush();
///
/// set_count.set(1);
/// assert_eq!(redraws.get(), 1);
/// ```
pub fn set_wake_callback(callback: impl Fn() + 'static) {
    let scope = runtime::current_scope();
    drop(scope.wake.replace(Some(Rc::new(callback))));
}

/// The traits and constructors that signals, memos and owners need.
///
/// Import this module with a glob to call `.get()`, `.set()` and `.update()`
/// on reactive values, to read them with or without tracking, and to create
/// signals and provide context.
pub mod prelude {
    pub use super::{Get, Read, Set, Update, With, provide_context, signal_local, use_context};
}

/// Applies a closure to a reactive value, tracking it as a source.
pub trait With<T: ?Sized + 'static> {
    /// Applies `fun` to the current value and returns its result.
    ///
    /// When an effect or a memo is running, the value becomes one of its
    /// sources and a later change wakes it.
    fn with<U>(&self, fun: impl FnOnce(&T) -> U) -> U;
}

/// Applies a closure to a reactive value without tracking it.
pub trait Read<T: ?Sized + 'static> {
    /// Applies `fun` to the current value and returns its result.
    ///
    /// No source is recorded, so a later change wakes nothing through this
    /// read.
    fn read<U>(&self, fun: impl FnOnce(&T) -> U) -> U;
}

/// Clones the value of a reactive value, tracking it as a source.
pub trait Get<T: Clone + 'static>: With<T> {
    /// Returns a clone of the current value.
    #[cfg_attr(debug_assertions, track_caller)]
    fn get(&self) -> T {
        self.with(T::clone)
    }
}

impl<S, T> Get<T> for S
where
    S: With<T> + ?Sized,
    T: Clone + 'static,
{
}

/// Updates the value of a reactive value in place and notifies subscribers.
pub trait Update<T: 'static> {
    /// Applies `fun` to the value and notifies subscribers that it changed,
    /// whether or not `fun` changed anything. Once the callback starts,
    /// its updates are published even if it unwinds partway through.
    ///
    /// # Panics
    ///
    /// Panics if the value is already borrowed or if `fun` reads or updates
    /// the same signal while holding the mutable value. Panics in the update or wake callback
    /// propagate to the caller.
    fn update<U>(&self, fun: impl FnOnce(&mut T) -> U) -> U;
}

/// Replaces the value of a reactive value and notifies subscribers.
pub trait Set<T: 'static>: Update<T> {
    /// Replaces the value and notifies subscribers, whether or not the new
    /// value compares equal to the old one. The write is published before
    /// the old value is released.
    ///
    /// # Panics
    ///
    /// Propagates a panic from the update, a wake callback, or the old
    /// value's destructor.
    #[cfg_attr(any(feature = "devtools", debug_assertions), track_caller)]
    fn set(&self, value: T) {
        drop(self.update(|slot| std::mem::replace(slot, value)));
    }
}

impl<S, T> Set<T> for S
where
    S: Update<T> + ?Sized,
    T: 'static,
{
}

/// A signal that can be read and written.
///
/// Created with [`RwSignal::new`], or split into a [`ReadSignal`] and a
/// [`WriteSignal`] by [`signal_local`]. Cloning the handle is cheap, and
/// every clone names the same signal.
///
/// Stored values follow the [value trait rules](index.html#value-trait-implementations).
pub struct RwSignal<T> {
    /// The value and the node that carries the subscribers.
    data: Rc<SignalData<T>>,
}

impl<T: 'static> RwSignal<T> {
    /// Creates a signal holding `value`, under the current owner.
    ///
    /// The signal is disposed when that owner is cleaned up. Handles that
    /// outlive it keep the value readable but notify nothing. With no current
    /// owner nothing disposes it, and its entry in the runtime stays until the
    /// thread ends.
    ///
    /// With the `hot-reload` feature on Linux, a remount after a hot patch
    /// hands the new signal the value of the signal the previous build
    /// created at the same place, as [`App::remount`](crate::app::App::remount)
    /// describes.
    #[cfg_attr(
        any(all(feature = "hot-reload", target_os = "linux"), feature = "devtools"),
        track_caller
    )]
    pub fn new(value: T) -> RwSignal<T> {
        let node = runtime::new_signal();
        #[cfg(feature = "devtools")]
        runtime::trace_defined(node, std::panic::Location::caller());
        let data = Rc::new(SignalData {
            value: RefCell::new(value),
            node: Cell::new(node),
        });
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        let data = carry::register(std::panic::Location::caller().file(), data);
        RwSignal { data }
    }
}

impl<T: 'static> Clone for RwSignal<T> {
    fn clone(&self) -> RwSignal<T> {
        RwSignal {
            data: Rc::clone(&self.data),
        }
    }
}

impl<T: 'static> Clone for ReadSignal<T> {
    fn clone(&self) -> ReadSignal<T> {
        ReadSignal {
            data: Rc::clone(&self.data),
        }
    }
}

impl<T: 'static> Clone for WriteSignal<T> {
    fn clone(&self) -> WriteSignal<T> {
        WriteSignal {
            data: Rc::clone(&self.data),
        }
    }
}

impl<T: 'static> Clone for Memo<T> {
    fn clone(&self) -> Memo<T> {
        Memo {
            data: Rc::clone(&self.data),
        }
    }
}

impl<T: 'static> With<T> for RwSignal<T> {
    #[cfg_attr(debug_assertions, track_caller)]
    fn with<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        self.data.with_tracked_value(fun)
    }
}

impl<T: 'static> Read<T> for RwSignal<T> {
    fn read<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        fun(&self.data.value.borrow())
    }
}

/// Stores related settings and invalidates their readers immediately. Widget
/// notifications can pull fresh memos before redraw callbacks run. Only writes
/// through this batch defer their wakes, including when dispatch unwinds.
pub(crate) struct DeferredWakes(Option<runtime::Wakes>);

impl DeferredWakes {
    /// Delivers wakes from the batch after the update returns or unwinds.
    pub(crate) fn run(update: impl FnOnce(&mut Self)) {
        let mut batch = Self(None);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| update(&mut batch)));
        runtime::publish_update(result, || {
            if let Some(wakes) = batch.0 {
                runtime::fire_wakes(wakes);
            }
        });
    }

    /// Stores a changed value and invalidates readers immediately, leaving
    /// their redraw callbacks for the end of the batch.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub(crate) fn set<T: PartialEq>(&mut self, signal: &RwSignal<T>, value: T) {
        let mut stored = signal.data.value.borrow_mut();
        if *stored != value {
            *stored = value;
            drop(stored);
            let wakes = runtime::mark_written(
                signal.data.node.get(),
                #[cfg(feature = "devtools")]
                std::panic::Location::caller(),
            );
            self.0.get_or_insert(wakes);
        }
    }
}

impl<T: 'static> SignalData<T> {
    #[cfg_attr(debug_assertions, track_caller)]
    fn with_tracked_value<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        let read = runtime::read_signal(self.node.get());
        #[cfg(debug_assertions)]
        runtime::loops::read(self.node.get(), std::panic::Location::caller());
        let output = fun(&self.value.borrow());
        std::mem::forget(read);
        output
    }

    #[cfg_attr(any(feature = "devtools", debug_assertions), track_caller)]
    fn update<U>(&self, fun: impl FnOnce(&mut T) -> U) -> U {
        let mut value = self.value.borrow_mut();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fun(&mut value)));
        drop(value);
        #[cfg(any(feature = "devtools", debug_assertions))]
        let site = std::panic::Location::caller();
        #[cfg(debug_assertions)]
        runtime::loops::written(self.node.get(), site);
        runtime::publish_update(result, || {
            #[cfg(feature = "devtools")]
            runtime::notify_written(self.node.get(), site);
            #[cfg(not(feature = "devtools"))]
            runtime::notify(self.node.get());
        })
    }
}

impl<T: 'static> Update<T> for RwSignal<T> {
    #[cfg_attr(any(feature = "devtools", debug_assertions), track_caller)]
    fn update<U>(&self, fun: impl FnOnce(&mut T) -> U) -> U {
        self.data.update(fun)
    }
}

/// The read half of a signal. Cloning the handle is cheap, and every clone
/// names the same value.
///
/// Stored values follow the [value trait rules](index.html#value-trait-implementations).
pub struct ReadSignal<T> {
    /// The value and the node that carries the subscribers.
    data: Rc<SignalData<T>>,
}

impl<T: 'static> With<T> for ReadSignal<T> {
    #[cfg_attr(debug_assertions, track_caller)]
    fn with<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        self.data.with_tracked_value(fun)
    }
}

impl<T: 'static> Read<T> for ReadSignal<T> {
    fn read<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        fun(&self.data.value.borrow())
    }
}

/// The write half of a signal. Cloning the handle is cheap, and every clone
/// writes the same value.
///
/// Stored values follow the [value trait rules](index.html#value-trait-implementations).
pub struct WriteSignal<T> {
    /// The value and the node that carries the subscribers.
    data: Rc<SignalData<T>>,
}

impl<T: 'static> Update<T> for WriteSignal<T> {
    #[cfg_attr(any(feature = "devtools", debug_assertions), track_caller)]
    fn update<U>(&self, fun: impl FnOnce(&mut T) -> U) -> U {
        self.data.update(fun)
    }
}

/// Runs `write`, which writes a signal of this library that the running effect
/// read before, such as a request that it takes. Debug builds do not warn about
/// that one.
///
/// Reads inside of `write` are not tracked.
#[doc(hidden)]
pub fn write_back<T>(write: impl FnOnce() -> T) -> T {
    #[cfg(debug_assertions)]
    let _untracked = ContextGuard::untracked();
    write()
}

/// Creates a signal and returns its read and write halves.
///
/// The signal is disposed when the current owner is cleaned up. Handles that
/// outlive it keep the value readable but notify nothing. With no current
/// owner nothing disposes it, and its entry in the runtime stays until the
/// thread ends.
///
/// With the `hot-reload` feature on Linux, a remount after a hot patch hands
/// the new signal the value of the signal the previous build created at the
/// same place, as [`App::remount`](crate::app::App::remount) describes.
///
/// ```
/// use smudge_core::reactive::{self, Owner, RenderEffect, prelude::*};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let owner = Owner::new();
/// owner.set();
/// let (count, set_count) = signal_local(3u32);
/// let seen = Rc::new(Cell::new(0u32));
/// let recorder = Rc::clone(&seen);
/// let _effect = RenderEffect::new(move || recorder.set(count.get()));
/// reactive::flush();
///
/// set_count.update(|value| *value += 1);
/// reactive::flush();
/// assert_eq!(seen.get(), 4);
/// ```
#[cfg_attr(
    any(all(feature = "hot-reload", target_os = "linux"), feature = "devtools"),
    track_caller
)]
pub fn signal_local<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>) {
    let node = runtime::new_signal();
    #[cfg(feature = "devtools")]
    runtime::trace_defined(node, std::panic::Location::caller());
    let data = Rc::new(SignalData {
        value: RefCell::new(value),
        node: Cell::new(node),
    });
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    let data = carry::register(std::panic::Location::caller().file(), data);
    (
        ReadSignal {
            data: Rc::clone(&data),
        },
        WriteSignal { data },
    )
}

/// Creates a signal that takes a new value from `initial` whenever `source`
/// changes, and keeps what the app writes to it in between.
///
/// Use it for a choice that belongs to other data, such as the selected row of
/// a list that can be loaded again. `source` runs in an effect under the
/// current owner, so the signal resets with the flush that follows a write to
/// a signal it reads, also when the write left the value the same. Read a
/// [`Memo`] in `source` to reset only for a different value. The signals that
/// `initial` reads reset nothing.
///
/// Without a current owner, the signal never resets.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{self, Owner, RwSignal, linked_signal, prelude::*};
///
/// let owner = Owner::new();
/// owner.set();
/// let names = RwSignal::new(vec!["Ada", "Grace"]);
/// let list = names.clone();
/// let selected = linked_signal(move || list.get(), |names| names.first().copied());
/// selected.set(Some("Grace"));
/// reactive::flush();
/// assert_eq!(selected.get(), Some("Grace"));
///
/// names.set(vec!["Edsger", "Barbara"]);
/// reactive::flush();
/// assert_eq!(selected.get(), Some("Edsger"));
/// ```
#[cfg_attr(
    any(all(feature = "hot-reload", target_os = "linux"), feature = "devtools"),
    track_caller
)]
pub fn linked_signal<S: 'static, T: 'static>(
    source: impl Fn() -> S + 'static,
    initial: impl Fn(&S) -> T + 'static,
) -> RwSignal<T> {
    let first = Rc::new(RefCell::new(None));
    let linked = Rc::new(RefCell::new(None::<RwSignal<T>>));
    let (built, target) = (Rc::clone(&first), Rc::clone(&linked));
    RenderEffect::new(move || {
        let source = source();
        let value = {
            let _untracked = ContextGuard::untracked();
            initial(&source)
        };
        match &*target.borrow() {
            Some(signal) => signal.set(value),
            None => drop(built.replace(Some(value))),
        }
    });
    let value = first
        .take()
        .expect("an effect runs once when it is created, so it left the first value");
    let signal = RwSignal::new(value);
    linked.replace(Some(signal.clone()));
    signal
}

/// A value computed from signals, recomputed when a read needs it.
///
/// A memo recomputes when it is read after one of its sources changed, and it
/// stops propagation when the new value compares equal to the old one, so
/// effects that already received that value do not rerun.
///
/// Its computation must be pure. It may read signals and other memos.
/// Writing signals, flushing, or cleaning up owners, directly or through
/// cleanup the computation triggers, is a logic error with unspecified
/// results. Memory safety is preserved.
///
/// The memo is disposed when the current owner is cleaned up. Handles that
/// outlive it keep the last value readable. With no current owner nothing
/// disposes it, so its computation stays in the runtime until the thread
/// ends. Cloning the handle is cheap, and every clone names the same memo.
///
/// # Panics
///
/// A panic in the computation propagates to the caller. If it unwinds
/// through [`flush`], the live memo stays dirty. Its next read retries the
/// computation, even if the inputs are still invalid. A write to an input
/// tracked before the panic can wake its readers again. An interrupted
/// tracked read still subscribes to the memo. [`Read::read`] stays untracked.
/// After the computation or its source check unwinds, the next computation
/// treats the update as external even if hover feedback woke it.
///
/// Stored values follow the [value trait rules](index.html#value-trait-implementations).
pub struct Memo<T> {
    /// The value and the node that carries the subscribers.
    data: Rc<MemoData<T>>,
}

impl<T: 'static> Memo<T> {
    /// Creates a memo that computes its value with `compute`.
    ///
    /// `compute` may read signals and memos but must not write signals, flush,
    /// or clean up owners, even indirectly.
    ///
    /// The first computation runs synchronously and records its inputs as
    /// dependencies of the new memo. An enclosing effect or memo subscribes
    /// to the new memo when it makes a tracked read of it.
    ///
    /// The value type needs [`PartialEq`] so the memo can recognize an
    /// unchanged value and stop propagation.
    ///
    /// # Panics
    ///
    /// A panic in the initial computation propagates to the caller.
    /// Unwinding disposes the unfinished memo and its subscriptions.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new(compute: impl Fn() -> T + 'static) -> Memo<T>
    where
        T: PartialEq,
    {
        let compute = crate::hot::wrap(compute);
        let data = Rc::new(MemoData {
            value: RefCell::new(None),
            node: Cell::new(NodeId::default()),
        });
        let stored = Rc::clone(&data);
        let run: Rc<dyn Fn()> = Rc::new(move || {
            let mut value = compute();
            let previous = stored.value.borrow().clone();
            if previous.as_deref().is_some_and(|old| old == &value) {
                return;
            }
            drop(previous);
            let mut slot = stored.value.borrow_mut();
            if let Some(unique) = slot.as_mut().and_then(Rc::get_mut) {
                std::mem::swap(unique, &mut value);
                drop(slot);
                runtime::notify(stored.node.get());
            } else {
                let previous = slot.replace(Rc::new(value));
                drop(slot);
                runtime::notify(stored.node.get());
                drop(previous);
            }
        });
        let node = runtime::new_memo(run);
        #[cfg(feature = "devtools")]
        runtime::trace_defined(node, std::panic::Location::caller());
        data.node.set(node);
        let mut guard = runtime::DisposeOnUnwind { node, armed: true };
        runtime::compute_new_memo(node);
        guard.armed = false;
        Memo { data }
    }
}

impl<T: 'static> MemoData<T> {
    fn snapshot(&self) -> Rc<T> {
        self.value.borrow().as_ref().expect(
            "a memo holds a value once its first computation finished, so a read sees one unless the memo reads itself",
        ).clone()
    }
}

impl<T: 'static> With<T> for Memo<T> {
    fn with<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        let read = runtime::read_memo(self.data.node.get());
        let output = fun(&self.data.snapshot());
        std::mem::forget(read);
        output
    }
}

impl<T: 'static> Read<T> for Memo<T> {
    fn read<U>(&self, fun: impl FnOnce(&T) -> U) -> U {
        runtime::update_memo(self.data.node.get());
        fun(&self.data.snapshot())
    }
}

/// A function that reruns when a signal or memo it read changes.
///
/// The first run happens when the effect is created, with tracking, so the
/// sources it reaches are the ones that wake it later. Every run re-tracks
/// from scratch, which makes conditional reads work.
///
/// A live current owner keeps the effect running even if you drop the
/// effect handle. Cleanup stops the effect. A body already running keeps
/// its captures until it returns or unwinds.
///
/// With no live current owner, including inside a cleaned owner's
/// [`Owner::with`] block, the returned handle owns the effect. Dropping
/// it unsubscribes the effect and releases its closure. A disposed effect
/// has no pending work. Repeatedly queuing and disposing effects before a
/// flush keeps queue storage bounded and preserves the wake order of the
/// surviving effects.
///
/// Keep the handle on the creating thread. Dropping an unowned effect
/// removes its node from that thread's runtime.
///
/// ```compile_fail,E0277
/// use smudge_core::reactive::RenderEffect;
///
/// let effect = RenderEffect::new(|| ());
/// std::thread::spawn(move || drop(effect));
/// ```
///
/// A write inside an effect body queues the effect again, and a body that
/// keeps waking itself is stopped at a fixed number of runs per flush.
///
/// # Panics
///
/// A panic in the body propagates to the caller. If a rerun unwinds
/// through [`flush`], the effect stays subscribed to the tracked inputs it
/// reached. The panic alone does not schedule another run. If a tracked
/// memo read never returned, the next wake can rerun the body even when
/// the memo recovers to its previous value. Completed reads keep the usual
/// equality and branch checks. After the body or a source check unwinds,
/// the next body run treats its updates as external, whatever woke it.
///
/// Exceeding the run limit panics in debug builds. Release builds skip
/// the effect for the rest of that flush.
pub struct RenderEffect {
    /// The node that carries the sources, the queue state and the body.
    node: NodeId,
    /// Whether an owner took responsibility for disposing the node.
    owned: bool,
    /// Node ids identify entries only within the creating thread's arena.
    thread: PhantomData<Rc<()>>,
}

impl RenderEffect {
    /// Creates an effect and runs its body once, with tracking.
    ///
    /// The effect is owned by the current owner, when there is one. See the
    /// type's documentation for the lifetime rules. The body's return value
    /// is ignored. The body goes through the hot reload wrapper, so a patch
    /// of the application replaces it.
    ///
    /// # Panics
    ///
    /// A panic in the initial body disposes the unfinished effect and propagates to the caller.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new<T>(run: impl FnMut() -> T + 'static) -> RenderEffect {
        let effect = Self::new_unwrapped(crate::hot::wrap_mut(run));
        #[cfg(feature = "devtools")]
        runtime::trace_defined(effect.node, std::panic::Location::caller());
        effect
    }

    /// Creates an effect whose body is the closure as it is, with no hot
    /// lookup.
    ///
    /// This is for Smudge's own effects, whose closures are compiled into
    /// this crate and never patched, so a lookup would add work per run and
    /// change nothing.
    pub(crate) fn new_unwrapped<T>(run: impl FnMut() -> T + 'static) -> RenderEffect {
        Self::create(run, false)
    }

    pub(crate) fn new_widget_binding<T>(run: impl FnMut() -> T + 'static) -> RenderEffect {
        Self::create(run, true)
    }

    fn create<T>(mut run: impl FnMut() -> T + 'static, widget_binding: bool) -> RenderEffect {
        let owned = runtime::current_owner().is_some();
        let scope = runtime::current_scope();
        let cell = Rc::new(EffectCell {
            deferred: Cell::new(false),
            incomplete: Cell::new(false),
            run: RefCell::new(Some(Box::new(move || {
                run();
            }))),
        });
        let node = runtime::new_effect(Rc::clone(&cell), scope, widget_binding);
        let mut guard = runtime::DisposeOnUnwind { node, armed: true };
        runtime::run_body(&cell, node);
        guard.armed = false;
        RenderEffect {
            node,
            owned,
            thread: PhantomData,
        }
    }
}

impl Drop for RenderEffect {
    fn drop(&mut self) {
        if !self.owned {
            runtime::dispose(self.node);
        }
    }
}

/// The owner of the reactive values and effects created while it is current.
///
/// Owners form a tree. [`Owner::new`] attaches to the current owner when there
/// is one, [`Owner::child`] attaches to an owner directly, and [`Owner::set`]
/// and [`Owner::with`] make one current, which is where new values and effects
/// are registered. [`Owner::cleanup`] stops the owner's effects and disposes
/// its values, children first; dropping the last handle to an owner does the
/// same, so nothing has to be cleaned up by hand.
///
/// Channel handlers, timer callbacks and hot patch hooks enter their owner
/// without keeping it alive. On entry, this owner supplies application
/// services even when an effect in another application triggered dispatch.
/// Each invocation enters its registered owner anew. Changing the current
/// owner during one message does not redirect the next message.
/// If a callback unwinds, dispatch restores the caller before releasing
/// its closure and closing a channel left open by the handler. Owner
/// cleanup closes its channels in the context where that cleanup runs,
/// including cleanup triggered by a handler's locals as they unwind.
/// Dropping the owner's last handle inside a callback
/// requests cleanup at that point. The running callback can finish. Once
/// cleanup starts, the owner is no longer current. Closing its channels
/// discards undelivered messages, and its timers and patch hooks skip later
/// calls. A timer or patch callback that loses its owner after its turn
/// in a retirement sweep can hold captures until a later sweep or app
/// teardown. A [`TimerHandle`](crate::timer::TimerHandle) that is still
/// held retains its callback and captures past both, until it is dropped
/// or detached. Cleanup requested during another cleanup follows the
/// ordinary [queueing rules](Owner::cleanup).
///
/// Context values are provided on an owner with [`provide_context`] and read
/// by the owner and its descendants with [`use_context`].
#[derive(Clone)]
pub struct Owner {
    /// The parent, scope and contents of the owner.
    inner: Rc<OwnerData>,
}

impl Default for Owner {
    fn default() -> Owner {
        Owner::new()
    }
}

impl Owner {
    /// Returns the current owner, or `None` if none is set or its cleanup
    /// has started. This also applies inside a running [`Owner::with`] block.
    ///
    /// Code that keeps it to run work later in the same place, as a widget
    /// runs a callback under the owner that built it, keeps what the work
    /// creates alive for as long as that owner lives.
    pub fn current() -> Option<Owner> {
        runtime::current_owner().map(|inner| Owner { inner })
    }

    /// Returns whether `other` is this same owner.
    pub(crate) fn is(&self, other: &Owner) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }

    /// Returns the live owner of a mounted widget property binding.
    ///
    /// A dynamic value passed to [`Element::bind`](crate::element::Element::bind)
    /// sees its widget's owner on the first read and later reads. Use it to
    /// scope work to the widget's lifetime. A nested [`Owner::with`] block
    /// hides the binding owner until it returns. Event handlers, ordinary
    /// effects and memo computations also return `None` here.
    pub fn widget_binding() -> Option<Owner> {
        runtime::widget_binding_owner().map(|inner| Owner { inner })
    }

    /// Returns the root owner of the application running this code.
    ///
    /// This also works during a binding rerun, using the binding's owner.
    /// Returns `None` outside an application. The root can hold context and
    /// schedule work that needs to survive a remount. Keeping this handle
    /// does not extend the application's lifetime. Dropping the application
    /// requests [cleanup](Owner::cleanup) even with saved handles.
    pub fn app_root() -> Option<Owner> {
        Self::app_scope().map(|(_, root)| root)
    }

    /// Returns the root owner of the app that the application running this code
    /// inspects, as [`App::set_frame_inspector`](crate::App::set_frame_inspector)
    /// connected them. Returns `None` without a live inspected app.
    #[cfg(feature = "devtools")]
    pub fn inspected_root() -> Option<Owner> {
        let (_, root) = runtime::app_scope()?;
        let inner = root.scope.inspected.borrow().upgrade()?;
        Some(Owner { inner })
    }

    /// Returns the owner supplying app services and its root. A reader uses its
    /// live creation owner or falls back to the current owner. A nested
    /// [`Owner::with`] selects its own owner.
    ///
    /// Attach requests to the first owner and shared state to the root.
    /// A live subtree keeps access during cleanup of an earlier sibling.
    /// Returns `None` outside a live app or once its root starts cleanup.
    pub fn app_scope() -> Option<(Owner, Owner)> {
        let (owner, root) = runtime::app_scope()?;
        Some((Owner { inner: owner }, Owner { inner: root }))
    }

    /// Returns the root owners of the surface that the running code belongs to, of the
    /// surface whose code opened that one, and so on up to the first surface of the app.
    pub(crate) fn surface_roots() -> Vec<Owner> {
        let mut roots = Vec::new();
        let mut next = runtime::app_scope().map(|(_, root)| root);
        while let Some(inner) = next {
            let opener = inner.parent.as_ref().and_then(Weak::upgrade);
            next = opener.and_then(|opener| opener.scope.app_root.borrow().upgrade());
            roots.push(Owner { inner });
        }
        roots
    }

    /// Clones the context of type `T` provided directly on this owner.
    ///
    /// Unlike [`use_context`], this does not look at parent owners. Use it
    /// for state that belongs to a specific owner and must not be inherited.
    ///
    /// # Panics
    ///
    /// A panic from the value's clone reaches the caller. If cloning
    /// replaces the context, releasing the original value can also panic.
    pub fn local_context<T: Clone + 'static>(&self) -> Option<T> {
        clone_local_context(&self.inner)
    }

    /// Creates an owner under the current owner, when there is one.
    ///
    /// With no current owner the new owner starts a new root scope, which
    /// carries its own wake callback.
    pub fn new() -> Owner {
        Owner::under(runtime::current_owner())
    }

    /// Creates an owner with no parent and a root scope of its own, even
    /// while another owner is current.
    ///
    /// Values created under it live until it is cleaned up or its last
    /// handle drops, whatever happens to the owner that was current when it
    /// was made. Use it for state a thread keeps for as long as it runs. A
    /// write to such a value still wakes the effects that read it in their
    /// own trees, because a wake follows the reading effect's scope.
    ///
    /// ```
    /// use smudge_core::reactive::{Owner, RwSignal, prelude::*};
    ///
    /// let app = Owner::new();
    /// let root = Owner::root();
    /// let kept = app.with(|| root.with(|| RwSignal::new(1u32)));
    /// app.cleanup();
    /// kept.set(2);
    /// assert_eq!(kept.get(), 2);
    /// ```
    pub fn root() -> Owner {
        Owner::under(None)
    }

    /// Creates an owner under `parent`, or a root owner when it is `None`.
    fn under(parent: Option<Rc<OwnerData>>) -> Owner {
        let scope = runtime::owner_scope(parent.as_deref());
        Owner::with_scope(parent, scope)
    }

    /// Creates the root owner of a surface under this owner.
    ///
    /// Contexts reach it and cleaning this owner up cleans it up too, but its
    /// scope is its own, so its effects wake its own window.
    pub(crate) fn surface(&self) -> Owner {
        let parent = (!self.inner.cleaned.get()).then(|| Rc::clone(&self.inner));
        Owner::with_scope(parent, runtime::owner_scope(None))
    }

    fn with_scope(parent: Option<Rc<OwnerData>>, scope: Rc<runtime::Scope>) -> Owner {
        let inner = Rc::new(OwnerData {
            parent: parent.as_ref().map(Rc::downgrade),
            scope,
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
            place: Cell::new(
                parent
                    .as_ref()
                    .map_or(0, |parent| parent.count_unnamed_child()),
            ),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            counted: Cell::new(parent.is_some()),
        });
        if let Some(parent) = parent {
            parent.adopt(&inner);
        }
        Owner { inner }
    }

    /// Creates an owner under this one.
    ///
    /// The child inherits this owner's root scope, so its effects wake the
    /// same redraw requests. Once cleanup starts, a new child starts
    /// its own root scope instead.
    pub fn child(&self) -> Owner {
        if self.inner.cleaned.get() {
            return Owner::root();
        }
        self.inner.child()
    }

    /// Selects this owner for construction and app services. An enclosing
    /// reader run or [`Owner::with`] restores its caller's selections on
    /// return or unwind. Setting a cleaned owner clears the current owner.
    pub fn set(&self) {
        runtime::set_current(&self.inner);
    }

    /// Runs `fun` with this owner current, restoring the previous scope even
    /// on unwind. Direct calls use this owner for app services, and signal
    /// reads keep tracking the caller. An effect or memo run inside `fun`
    /// uses its live creation owner for services until that run returns.
    ///
    /// If cleanup has started, `fun` still runs with no current owner.
    /// The outer owner stays hidden until the block ends.
    pub fn with<T>(&self, fun: impl FnOnce() -> T) -> T {
        let _guard = ContextGuard::owner(&self.inner);
        fun()
    }

    /// Runs a handler of the app like [`with`](Self::with). A panic reaches
    /// the caller only when no [`catch_error`](crate::element::catch_error)
    /// surrounds the owner, and makes the result the default one otherwise.
    pub(crate) fn call<R: Default>(&self, handler: impl FnOnce() -> R) -> R {
        runtime::guarded(|| Some(Rc::clone(&self.inner)), || self.with(handler))
    }

    /// Returns a handle that does not keep the owner alive, for work that
    /// comes back to it later.
    pub fn downgrade(&self) -> WeakOwner {
        WeakOwner(Rc::downgrade(&self.inner))
    }

    /// Cleans each child before its parent. Registration closes as each
    /// owner's teardown begins.
    /// Each owner disposes its signals, memos and effects before running
    /// its own [`Owner::on_cleanup`] callbacks in registration order.
    /// A callback can flush other live effects. It cannot restart local ones.
    ///
    /// Dropping the last owner handle also requests cleanup. While a cleanup
    /// is running on this thread, further requests queue and return immediately.
    /// The outermost call finishes its subtree and processes queued requests
    /// in order before returning. Repeated requests for a pending owner keep
    /// its first position. An owner already cleaned is skipped.
    ///
    /// # Panics
    ///
    /// On builds that unwind, cleanup continues through the remaining
    /// callbacks, capture and context releases, and owners. The first panic
    /// from a callback or release then reaches the caller. The runtime holds
    /// no borrow while it runs user code or releases user values. If a user
    /// destructor panics during an existing unwind, Rust aborts the process.
    /// A panic from a user destructor or clone that follows the [value trait
    /// rules](index.html#value-trait-implementations) leaves the runtime consistent.
    /// The value and other values released by the same step may leak.
    pub fn cleanup(&self) {
        runtime::finish_cleanup(self.inner.cleanup());
    }

    /// Sets the callback that a wake in this owner's tree runs to request a
    /// redraw.
    ///
    /// Every effect created under this owner reports its wake here, so two
    /// owners on one thread each get their own redraw requests. See
    /// [`set_wake_callback`] for when the callback runs.
    ///
    /// # Panics
    ///
    /// Releasing the previous callback can propagate a panic from a capture.
    pub fn set_wake_callback(&self, callback: impl Fn() + 'static) {
        drop(self.inner.scope.wake.replace(Some(Rc::new(callback))));
    }

    /// Registers `fun` to run when the current owner is cleaned up.
    ///
    /// With no current owner, `fun` is dropped.
    ///
    /// # Panics
    ///
    /// Discarding the callback can propagate a panic from a capture.
    pub fn on_cleanup(fun: impl FnOnce() + 'static) {
        let Some(owner) = runtime::current_owner() else {
            return;
        };
        owner.state.borrow_mut().add_cleanup(Box::new(fun));
    }

    /// Runs the wake callback of this owner's tree, when one is set.
    ///
    /// The callback runs outside the runtime, so it may write signals.
    pub(crate) fn wake(&self) {
        Self::wake_scope(&self.inner.scope);
    }

    /// Runs the wake callback of `scope`, when one is set.
    pub(crate) fn wake_scope(scope: &runtime::Scope) {
        let callback = scope.wake.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    /// Returns the owner's data, for the crate's own wiring such as the
    /// timer book an app installs on its root owner.
    pub(crate) fn data(&self) -> &Rc<OwnerData> {
        &self.inner
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if Rc::strong_count(&self.inner) == 1 {
            runtime::finish_cleanup(self.inner.cleanup());
        }
    }
}

/// An [`Owner`] that this handle does not keep alive.
///
/// Code that hands a callback to the system keeps one next to it, and runs the
/// callback in the scope that asked, or not at all once that scope is gone.
#[derive(Clone)]
pub struct WeakOwner(Weak<OwnerData>);

impl WeakOwner {
    /// Runs `fun` with the owner current, like [`Owner::with`]. Returns `None`
    /// without a call once the owner's cleanup has started.
    ///
    /// The owner stays alive until `fun` has returned, also when `fun` drops
    /// the last handle to it.
    pub fn with<T>(&self, fun: impl FnOnce() -> T) -> Option<T> {
        let inner = self.0.upgrade().filter(|owner| !owner.cleaned.get())?;
        Some(Owner { inner }.with(fun))
    }
}

/// Stores `value` on the current owner for [`use_context`] to read.
///
/// The value is visible to the owner it was provided on and to everything
/// created under it, and invisible to its siblings and ancestors. A second
/// value of the same type replaces the first. The replacement is visible
/// when the old value drops, even if dropping it starts another cleanup.
///
/// With no current owner, `value` is dropped.
///
/// # Panics
///
/// Releasing the replaced or discarded value can propagate a panic from
/// its destructor or from automatic owner cleanup.
pub fn provide_context<T: 'static>(value: T) {
    let Some(owner) = Owner::current() else {
        return;
    };
    let key = TypeId::of::<T>();
    let value: Rc<dyn std::any::Any> = Rc::new(value);
    let mut state = owner.inner.state.borrow_mut();
    match state
        .contexts
        .iter_mut()
        .find(|(existing, _)| *existing == key)
    {
        Some((_, slot)) => {
            let old = std::mem::replace(slot, value);
            drop(state);
            drop(old);
        }
        None => state.contexts.push((key, value)),
    }
}

/// Returns a clone of the context value of type `T`, provided on the current
/// owner or the closest ancestor that provided one.
///
/// Returns `None` when neither has one.
///
/// # Panics
///
/// Cloning the context or releasing the lookup's last owner handle can
/// panic. A cleanup panic after cloning succeeds reaches the caller before
/// the lookup returns.
pub fn use_context<T: Clone + 'static>() -> Option<T> {
    let mut current = Owner::current();
    while let Some(owner) = current {
        if let Some(value) = owner.local_context() {
            return Some(value);
        }
        current = owner
            .inner
            .parent
            .as_ref()
            .and_then(|link| link.upgrade())
            .map(|inner| Owner { inner });
    }
    None
}

pub(crate) fn clone_local_context<T: Clone + 'static>(owner: &OwnerData) -> Option<T> {
    let key = TypeId::of::<T>();
    let value = owner
        .state
        .borrow()
        .contexts
        .iter()
        .find(|(existing, _)| *existing == key)
        .map(|(_, value)| Rc::clone(value))?;
    let value = value.downcast::<T>().ok()?;
    Some(T::clone(&value))
}
