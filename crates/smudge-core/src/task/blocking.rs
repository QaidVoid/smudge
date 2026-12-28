//! Work on other threads that a task waits for.

use std::collections::VecDeque;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

/// How many threads the pool has at most, on a machine with as many cores.
const MAX_THREADS: usize = 4;

/// How long a thread waits for the next job before it exits.
const IDLE: Duration = Duration::from_secs(60);

/// Why a poisoned lock is an invariant break: the closures of the jobs run and
/// drop outside of it.
const POISONED: &str = "a lock of the blocking jobs is poisoned, although it \
     is never held while user code runs";

/// The threads that every app of the process shares.
static POOL: Pool = Pool::new(IDLE);

/// Runs `work` on another thread and returns a future of what it returns.
///
/// Use it for what would hold up the window: files, processes, long
/// computations and libraries that block. The work is handed over at once, not
/// at the first poll, and runs on a small pool that all apps of the process
/// share. The pool has at most four threads, and no more than the machine has
/// cores. Jobs beyond that wait in the order they came. Work that blocks for
/// as long as the app runs, such as reading from a socket in a loop, would keep
/// a thread from everybody else, image loading included, so give it a thread
/// of its own and a [`channel`](crate::channel::channel).
///
/// The first job starts the first thread, and a thread without work for a
/// minute exits. A process that ends does not wait for its jobs.
///
/// Dropping the future takes back work that has not started, which then never
/// runs. Work that has started cannot be stopped: it runs to its end, and what
/// it returns is dropped. A task that is cancelled drops the future it waits
/// for, so the same holds for it. Use [`Blocking::detach`] for work that has to
/// run in any case.
///
/// # Panics
///
/// Awaiting the future panics with the panic of `work`. When the system
/// refuses to start the first thread, `work` runs on the calling one.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::task::{spawn, spawn_blocking};
/// use smudge_core::widget::panel;
///
/// let build = |sum: RwSignal<u64>| {
///     spawn(async move {
///         sum.set(spawn_blocking(|| (0..10_000_000u64).sum()).await);
///     })
///     .detach();
///     panel()
/// };
/// # let _ = build;
/// ```
pub fn spawn_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Blocking<T> {
    run_on(shared_pool(), work)
}

/// The code of an app reaches the pool only through this call, so that a hot
/// patch finds the running one.
#[inline(never)]
fn shared_pool() -> &'static Pool {
    &POOL
}

fn run_on<T: Send + 'static>(
    pool: &'static Pool,
    work: impl FnOnce() -> T + Send + 'static,
) -> Blocking<T> {
    let state = Mutex::new(State::Queued(Box::new(work), None));
    let job = Arc::new(Job { pool, state });
    pool.submit(Arc::clone(&job) as Arc<dyn Run>);
    Blocking(Some(job))
}

/// The result of work that [`spawn_blocking`] runs on another thread, as a
/// future.
///
/// Dropping it takes back work that has not started.
#[must_use = "work that has not started is taken back when its future is \
              dropped, so await it or detach it"]
pub struct Blocking<T: Send + 'static>(Option<Arc<Job<T>>>);

impl<T: Send + 'static> Blocking<T> {
    /// Takes the work back if it has not started, and it never runs.
    ///
    /// # Errors
    ///
    /// Gives the future back when the work has started, so that the caller can
    /// wait for its end.
    pub fn try_cancel(mut self) -> Result<(), Blocking<T>> {
        if self.take_back() { Ok(()) } else { Err(self) }
    }

    /// Lets the work run whether or not anyone waits for its result.
    pub fn detach(mut self) {
        self.0 = None;
    }

    fn take_back(&mut self) -> bool {
        let Some(job) = &self.0 else {
            return true;
        };
        let work = {
            let mut state = job.lock();
            match std::mem::replace(&mut *state, State::Over) {
                State::Queued(work, _) => work,
                other => {
                    *state = other;
                    return false;
                }
            }
        };
        drop(work);
        job.pool.remove(&(Arc::clone(job) as Arc<dyn Run>));
        self.0 = None;
        true
    }
}

impl<T: Send + 'static> Drop for Blocking<T> {
    fn drop(&mut self) {
        self.take_back();
    }
}

impl<T: Send + 'static> std::fmt::Debug for Blocking<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad("Blocking")
    }
}

impl<T: Send + 'static> Future for Blocking<T> {
    type Output = T;

    /// # Panics
    ///
    /// Panics with the panic of the work, and when it is polled again after it
    /// returned its result.
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let this = self.get_mut();
        let job = this
            .0
            .as_ref()
            .expect("a future is not polled again after it returned its result");
        let done = {
            let mut state = job.lock();
            match &mut *state {
                State::Queued(_, waker) | State::Running(waker) => {
                    *waker = Some(context.waker().clone());
                    return Poll::Pending;
                }
                State::Done(_) | State::Over => std::mem::replace(&mut *state, State::Over),
            }
        };
        this.0 = None;
        match done {
            State::Done(Ok(value)) => Poll::Ready(value),
            State::Done(Err(panic)) => resume_unwind(panic),
            _ => unreachable!("a job that is over has no future left"),
        }
    }
}

/// A job whose type of result the pool does not know.
trait Run: Send + Sync {
    /// Runs the work, unless it was taken back.
    fn run(&self);
}

/// Work and what became of it. Whoever takes it out of the queued state first
/// has it, so it either runs once or never.
struct Job<T> {
    pool: &'static Pool,
    state: Mutex<State<T>>,
}

enum State<T> {
    Queued(Box<dyn FnOnce() -> T + Send>, Option<Waker>),
    Running(Option<Waker>),
    Done(thread::Result<T>),
    /// It was taken back, or its result was.
    Over,
}

impl<T> Job<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().expect(POISONED)
    }
}

impl<T: Send> Run for Job<T> {
    fn run(&self) {
        let work = {
            let mut state = self.lock();
            match std::mem::replace(&mut *state, State::Over) {
                State::Queued(work, waker) => {
                    *state = State::Running(waker);
                    work
                }
                _ => return,
            }
        };
        let done = catch_unwind(AssertUnwindSafe(work));
        let before = std::mem::replace(&mut *self.lock(), State::Done(done));
        if let State::Running(Some(waker)) = before {
            waker.wake();
        }
    }
}

struct Pool {
    state: Mutex<PoolState>,
    /// Tells a waiting thread of a new job.
    added: Condvar,
    idle: Duration,
}

struct PoolState {
    queue: VecDeque<Arc<dyn Run>>,
    threads: usize,
    /// How many of the threads wait for a job.
    waiting: usize,
}

impl Pool {
    const fn new(idle: Duration) -> Pool {
        Pool {
            state: Mutex::new(PoolState {
                queue: VecDeque::new(),
                threads: 0,
                waiting: 0,
            }),
            added: Condvar::new(),
            idle,
        }
    }

    fn lock(&self) -> MutexGuard<'_, PoolState> {
        self.state.lock().expect(POISONED)
    }

    /// Queues `job`, and starts a thread for it when none waits and there may
    /// be one more.
    fn submit(&'static self, job: Arc<dyn Run>) {
        let mut state = self.lock();
        state.queue.push_back(job);
        if state.queue.len() <= state.waiting {
            drop(state);
            self.added.notify_one();
            return;
        }
        if state.threads == max_threads() {
            return;
        }
        state.threads += 1;
        drop(state);
        let started = thread::Builder::new()
            .name("smudge-blocking".into())
            .spawn(|| self.work());
        if started.is_err() {
            let mut state = self.lock();
            state.threads -= 1;
            if state.threads == 0 {
                while let Some(job) = state.queue.pop_front() {
                    drop(state);
                    job.run();
                    state = self.lock();
                }
            }
        }
    }

    /// Lets go of a job that was taken back.
    fn remove(&self, job: &Arc<dyn Run>) {
        let mut state = self.lock();
        if let Some(at) = state.queue.iter().position(|other| Arc::ptr_eq(other, job)) {
            state.queue.remove(at);
        }
    }

    /// Runs jobs until none came for as long as a thread waits.
    fn work(&self) {
        let mut state = self.lock();
        loop {
            while let Some(job) = state.queue.pop_front() {
                drop(state);
                let _ = catch_unwind(AssertUnwindSafe(move || {
                    job.run();
                    drop(job);
                }));
                state = self.lock();
            }
            state.waiting += 1;
            let (woken, waited) = self
                .added
                .wait_timeout_while(state, self.idle, |state| state.queue.is_empty())
                .expect(POISONED);
            state = woken;
            state.waiting -= 1;
            if waited.timed_out() && state.queue.is_empty() {
                state.threads -= 1;
                return;
            }
        }
    }
}

fn max_threads() -> usize {
    static MAX: OnceLock<usize> = OnceLock::new();
    *MAX.get_or_init(|| {
        thread::available_parallelism().map_or(1, |cores| cores.get().min(MAX_THREADS))
    })
}

#[cfg(test)]
#[path = "blocking_tests.rs"]
mod tests;
