//! Futures that run on the application's thread and belong to the view.
//!
//! [`spawn`] hands a future to the app. The app polls it between two frames,
//! inside the owner that spawned it, so it reads and writes signals like a
//! handler does. The task ends with its future, when its [`TaskHandle`] drops,
//! or when its owner is cleaned up, whichever comes first.
//!
//! The futures come from anywhere: [`sleep`], [`next_frame`] and
//! [`yield_now`] here, `spawn_blocking` for work that would hold up the
//! window, or a crate that needs no runtime of its own, such as one with async
//! channels. In a browser a task awaits a promise through the `JsFuture` of
//! the `wasm-bindgen-futures` crate. An app that spawns nothing allocates
//! nothing for tasks and starts no thread.
//!
//! # Turns
//!
//! The app polls the tasks that something woke once per turn of the event
//! loop, in the order they were woken, whether or not a window shows it. It
//! stops after 64 polls or a quarter of the time between two frames, and goes
//! on in the next turn where it stopped, after it handled the input that came
//! meanwhile. A task woken by a poll waits for the next turn, and one that
//! wakes itself runs about once per frame. An app whose tasks all wait
//! sleeps.
//!
//! # Examples
//!
//! ```
//! use std::time::Duration;
//!
//! use smudge_core::reactive::{RwSignal, prelude::*};
//! use smudge_core::task;
//! use smudge_core::widget::panel;
//! use smudge_test::Harness;
//!
//! let status = RwSignal::new("Saving");
//! let shown = status.clone();
//! let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
//!     task::spawn(async move {
//!         task::sleep(Duration::from_secs(2)).await;
//!         shown.set("Saved");
//!     })
//!     .detach();
//!     panel()
//! });
//! harness.frame();
//!
//! harness.advance(Duration::from_secs(1));
//! assert_eq!(status.get(), "Saving");
//! harness.advance(Duration::from_secs(1));
//! assert_eq!(status.get(), "Saved");
//! ```

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::ThreadId;
use std::time::Duration;

use slotmap::{SlotMap, new_key_type};
use web_time::Instant;

use crate::channel::{ChannelBook, RemoteWaker};
use crate::reactive::Owner;
use crate::reactive::runtime::{self, ContextGuard, OwnerData, Scope};
use crate::timer::{self, TimerBook};

#[cfg(not(target_arch = "wasm32"))]
mod blocking;
mod resource;

#[cfg(not(target_arch = "wasm32"))]
pub use blocking::{Blocking, spawn_blocking};
pub use resource::{Latest, Resource, ResourceState, latest, loading, resource};

/// How many tasks one step polls at most.
const MAX_POLLS: u32 = 64;

/// The part of the time between two frames after which a step polls no
/// further task.
const BUDGET_PART: u32 = 4;

/// Why a poisoned lock is an invariant break: it is held only to queue, take
/// and count tasks, and none of those runs user code.
const READY_POISONED: &str = "the lock of the ready tasks is poisoned, \
     although it is never held while user code runs";

new_key_type! {
    /// Names one task of an app. The key of a task that ended never names
    /// another one.
    pub(crate) struct TaskId;
}

type TaskFuture = Pin<Box<dyn Future<Output = ()>>>;

/// Runs `future` on the application's thread, under the owner the calling code
/// belongs to.
///
/// The app polls it for the first time in its next turn, not before `spawn`
/// returns. Dropping the handle that comes back cancels the task, so call
/// [`TaskHandle::detach`] on it, or keep it for as long as the task should
/// run. Cleaning up the owner cancels the task as well, for example when
/// `show` takes away the element whose code spawned it. A cancelled future is
/// dropped at the await it waits at.
///
/// A panic in the future ends the task and reaches the event loop, as one in
/// an event handler does.
///
/// # Panics
///
/// Debug builds panic when no application is above the running code, because
/// nothing would ever poll the future. Release builds drop it and return the
/// handle of a task that is finished.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::task::{spawn, spawn_blocking};
/// use smudge_core::widget::panel;
///
/// let build = |lines: RwSignal<usize>| {
///     panel().on_press(move || {
///         let lines = lines.clone();
///         spawn(async move {
///             let text = spawn_blocking(|| std::fs::read_to_string("notes.txt")).await;
///             lines.set(text.map_or(0, |text| text.lines().count()));
///         })
///         .detach();
///     })
/// };
/// # let _ = build;
/// ```
pub fn spawn(future: impl Future<Output = ()> + 'static) -> TaskHandle {
    spawn_boxed(Box::pin(future))
}

#[inline(never)]
fn spawn_boxed(future: TaskFuture) -> TaskHandle {
    let Some((owner, book)) = book_here() else {
        debug_assert!(
            false,
            "spawn() ran where no application owner is current, so nothing \
             will ever poll its future. Spawn inside an application, for \
             example in a build closure or a handler"
        );
        return TaskHandle(None);
    };
    let ready = Arc::clone(&book.ready);
    let task = Rc::downgrade(&book);
    let id = book.tasks.borrow_mut().insert_with_key(|id| {
        let cancel = task.clone();
        let cleanup = owner.state.borrow_mut().add_cleanup(Box::new(move || {
            if let Some(book) = cancel.upgrade() {
                book.end(id);
            }
        }));
        Task {
            future: Some(future),
            waker: Arc::new(TaskWaker {
                id,
                queued: AtomicBool::new(false),
                ready,
            }),
            owner: Rc::downgrade(&owner),
            cleanup,
        }
    });
    let waker = Arc::clone(&book.tasks.borrow()[id].waker);
    waker.wake();
    TaskHandle(Some((task, id)))
}

/// Returns the owner of the running code and the tasks of its app, which
/// exist from the first call on.
fn book_here() -> Option<(Rc<OwnerData>, Rc<TaskBook>)> {
    let (owner, channels) = runtime::app_service(|root| &root.channel_book)?;
    let mut channels = channels.borrow_mut();
    let remote = channels.waker.clone();
    let tasks = channels
        .tasks
        .get_or_insert_with(|| Rc::new(TaskBook::new(remote)));
    let book = Rc::clone(tasks) as Rc<dyn Any>;
    let book = book.downcast().expect("an app has one kind of tasks");
    Some((owner, book))
}

/// Cancels its task when it is dropped.
///
/// Keep it where the task's result is wanted, so that replacing it with the
/// handle of a newer task cancels the older one, or let go of it with
/// [`detach`](Self::detach).
#[must_use = "a task is cancelled when its handle is dropped, so an unused \
              handle cancels it at once"]
pub struct TaskHandle(Option<(Weak<TaskBook>, TaskId)>);

impl TaskHandle {
    /// Lets the task run until it ends or its owner is cleaned up.
    pub fn detach(mut self) {
        self.0 = None;
    }

    /// Returns whether the task ended, because its future did, its owner was
    /// cleaned up or it panicked.
    pub fn is_finished(&self) -> bool {
        self.0.as_ref().is_none_or(|(book, id)| {
            book.upgrade()
                .is_none_or(|book| !book.tasks.borrow().contains_key(*id))
        })
    }
}

impl Drop for TaskHandle {
    fn drop(&mut self) {
        if let Some((book, id)) = self.0.take()
            && let Some(book) = book.upgrade()
        {
            book.end(id);
        }
    }
}

impl std::fmt::Debug for TaskHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad("TaskHandle")
    }
}

/// Waits until `duration` has passed on the app's clock.
///
/// The time counts from the first poll, which is the `await`. The app sleeps
/// until then if nothing else is due. A duration too long for the clock to
/// count, such as [`Duration::MAX`], never ends, and neither does a wait
/// outside an application.
pub async fn sleep(duration: Duration) {
    let notice = Rc::new(Notice::default());
    let over = Rc::clone(&notice);
    let _timer = timer::wake_after(duration, move || over.give());
    notice.wait().await;
}

/// Asks for a frame of the window whose code runs the task, and waits until
/// that frame has run.
///
/// Its layout is done then, so the code after it can read sizes and positions
/// that follow from the signals it wrote before. A loop around it draws one
/// frame after the other, like a tick callback. While the window is hidden or
/// has not opened no frame runs, so the task waits until it shows, and the app
/// sleeps meanwhile. Outside an application the wait never ends.
pub async fn next_frame() {
    let notice = Rc::new(Notice::default());
    if let Some((owner, book)) = book_here() {
        let mut frames = book.frames.borrow_mut();
        frames.retain(|(_, notice)| notice.strong_count() > 0);
        frames.push((Rc::clone(&owner.scope), Rc::downgrade(&notice)));
        drop(frames);
        Owner::wake_scope(&owner.scope);
    }
    notice.wait().await;
}

/// Lets the app handle its input and draw before the task goes on.
///
/// Put it between the steps of a computation that takes longer than a frame
/// and has to run on the application's thread. The task goes on in the next
/// turn, which comes about a frame later when nothing else happens. Work that
/// can run on another thread is better off with `spawn_blocking`.
pub async fn yield_now() {
    let mut yielded = false;
    poll_fn(|context| {
        if std::mem::replace(&mut yielded, true) {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

/// Something a task on the same thread waits for that happens once.
#[derive(Default)]
struct Notice {
    given: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Notice {
    fn give(&self) {
        self.given.set(true);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }

    async fn wait(&self) {
        poll_fn(|context| {
            if self.given.get() {
                return Poll::Ready(());
            }
            self.waker.replace(Some(context.waker().clone()));
            Poll::Pending
        })
        .await;
    }
}

/// One task that has not ended.
struct Task {
    /// The future, taken out while it is polled, so that it can spawn and
    /// cancel tasks, itself included.
    future: Option<TaskFuture>,
    waker: Arc<TaskWaker>,
    owner: Weak<OwnerData>,
    /// The key of the cancellation in the owner's cleanup list.
    cleanup: u64,
}

/// Queues a task from any thread.
struct TaskWaker {
    id: TaskId,
    /// Whether the task is in the queue. It stays set once the task ended, so
    /// that a late wake does nothing.
    queued: AtomicBool,
    ready: Arc<Mutex<Ready>>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        let remote = {
            let mut ready = lock(&self.ready);
            ready.queue.push_back(self.id);
            let step = ready
                .step
                .filter(|(thread, _)| *thread == std::thread::current().id());
            if step.is_some_and(|(_, polled)| polled == self.id) || ready.urgent {
                return;
            }
            ready.urgent = true;
            if step.is_some() {
                return;
            }
            ready.remote.clone()
        };
        if let Some(remote) = remote {
            remote();
        }
    }
}

/// The tasks something woke, which any thread adds to.
struct Ready {
    /// The tasks to poll, in the order they were woken.
    queue: VecDeque<TaskId>,
    /// Asks the event loop for a turn.
    remote: Option<RemoteWaker>,
    /// The thread that runs a step, and the task it polls, if it does yet.
    step: Option<(ThreadId, TaskId)>,
    /// Whether the next turn is due at once, which the event loop knows
    /// already. A task that woke itself waits for the time of a frame instead.
    urgent: bool,
}

fn lock(ready: &Mutex<Ready>) -> MutexGuard<'_, Ready> {
    ready.lock().expect(READY_POISONED)
}

/// The tasks of an app as the app sees them, so that a program that never
/// spawns links none of what runs them.
pub(crate) trait Tasks: Any {
    /// Replaces what asks the event loop for a turn.
    fn set_remote_waker(&self, waker: RemoteWaker);

    /// Returns when the next step is due, for an app that draws a frame every
    /// `interval`, or `None` while no task is ready.
    fn next_step(&self, now: Instant, interval: Duration) -> Option<Instant>;

    /// Tells the tasks that wait for a frame of the surface `scope` belongs to
    /// that it ran.
    fn frame_ran(&self, scope: &Rc<Scope>);

    /// Wakes the tasks whose sleep of `timers` is over and polls the ones that
    /// are ready now, each once, until the step is over its limits.
    fn step(&self, timers: &RefCell<TimerBook>, interval: Duration) -> Step;
}

/// The tasks of one app.
struct TaskBook {
    tasks: RefCell<SlotMap<TaskId, Task>>,
    ready: Arc<Mutex<Ready>>,
    /// Who waits for the next frame of a surface, named by its scope.
    frames: RefCell<Vec<(Rc<Scope>, Weak<Notice>)>>,
    /// When the last step began.
    stepped: Cell<Option<Instant>>,
}

/// What a step did.
#[derive(Default)]
pub(crate) struct Step {
    /// How many tasks it polled.
    pub(crate) polled: u32,
    /// How many ready tasks it left to the next one.
    pub(crate) deferred: u32,
}

impl TaskBook {
    fn new(remote: Option<RemoteWaker>) -> TaskBook {
        TaskBook {
            tasks: RefCell::default(),
            ready: Arc::new(Mutex::new(Ready {
                queue: VecDeque::new(),
                remote,
                step: None,
                urgent: false,
            })),
            frames: RefCell::default(),
            stepped: Cell::new(None),
        }
    }
}

impl Tasks for TaskBook {
    fn set_remote_waker(&self, waker: RemoteWaker) {
        lock(&self.ready).remote = Some(waker);
    }

    fn next_step(&self, now: Instant, interval: Duration) -> Option<Instant> {
        let ready = lock(&self.ready);
        if ready.queue.is_empty() {
            return None;
        }
        match self.stepped.get() {
            Some(stepped) if !ready.urgent => Some(stepped + interval),
            _ => Some(now),
        }
    }

    fn frame_ran(&self, scope: &Rc<Scope>) {
        let mut at = 0;
        loop {
            let notice = {
                let mut frames = self.frames.borrow_mut();
                let Some((waited, _)) = frames.get(at) else {
                    return;
                };
                if !Rc::ptr_eq(waited, scope) {
                    at += 1;
                    continue;
                }
                frames.remove(at).1
            };
            if let Some(notice) = notice.upgrade() {
                notice.give();
            }
        }
    }

    fn step(&self, timers: &RefCell<TimerBook>, interval: Duration) -> Step {
        let thread = std::thread::current().id();
        {
            let mut ready = lock(&self.ready);
            if ready.step.is_some() {
                return Step::default();
            }
            ready.step = Some((thread, TaskId::default()));
        }
        let _over = StepOver(&self.ready);
        timer::wake_due(timers);
        let mut left = {
            let mut ready = lock(&self.ready);
            if ready.queue.is_empty() {
                return Step::default();
            }
            ready.urgent = false;
            ready.queue.len()
        };
        let clock = timers.borrow().clock.clone();
        let started = clock.now();
        self.stepped.set(Some(started));
        let mut polled = 0;
        while left > 0
            && polled < MAX_POLLS
            && (polled == 0 || clock.now() < started + interval / BUDGET_PART)
        {
            let id = {
                let mut ready = lock(&self.ready);
                let Some(id) = ready.queue.pop_front() else {
                    break;
                };
                ready.step = Some((thread, id));
                id
            };
            left -= 1;
            polled += u32::from(self.poll(id));
        }
        if left > 0 {
            lock(&self.ready).urgent = true;
        }
        Step {
            polled,
            deferred: left as u32,
        }
    }
}

impl TaskBook {
    /// Polls the task `id` under its owner, and returns whether there still
    /// was one.
    fn poll(&self, id: TaskId) -> bool {
        let (mut future, waker, owner) = {
            let mut tasks = self.tasks.borrow_mut();
            let Some(task) = tasks.get_mut(id) else {
                return false;
            };
            let Some(future) = task.future.take() else {
                return false;
            };
            (future, Arc::clone(&task.waker), task.owner.clone())
        };
        let ended = EndTask { book: self, id };
        waker.queued.store(false, Ordering::Release);
        let Some(_owner) = ContextGuard::enter_live(&owner) else {
            return false;
        };
        let waker = Waker::from(waker);
        let pending = runtime::guarded(
            || owner.upgrade(),
            || {
                let mut context = Context::from_waker(&waker);
                future.as_mut().poll(&mut context).is_pending()
            },
        );
        if pending && let Some(task) = self.tasks.borrow_mut().get_mut(id) {
            task.future = Some(future);
            std::mem::forget(ended);
        }
        true
    }

    /// Ends the task `id` and drops its future, or leaves that to the poll
    /// that runs it.
    fn end(&self, id: TaskId) {
        let Some(task) = self.tasks.borrow_mut().remove(id) else {
            return;
        };
        task.waker.queued.store(true, Ordering::Release);
        if let Some(owner) = task.owner.upgrade() {
            let cleanup = owner.state.borrow_mut().remove_cleanup(task.cleanup);
            drop(cleanup);
        }
    }
}

/// Ends a step, also one that unwinds.
struct StepOver<'a>(&'a Mutex<Ready>);

impl Drop for StepOver<'_> {
    fn drop(&mut self) {
        lock(self.0).step = None;
    }
}

/// Ends a task whose poll returned that it is done, or unwound.
struct EndTask<'a> {
    book: &'a TaskBook,
    id: TaskId,
}

impl Drop for EndTask<'_> {
    fn drop(&mut self) {
        self.book.end(self.id);
    }
}

/// Returns the tasks of the app whose channels these are, once it spawned
/// one.
pub(crate) fn book_of(channels: &RefCell<ChannelBook>) -> Option<Rc<dyn Tasks>> {
    channels.borrow().tasks.clone()
}
