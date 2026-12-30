//! Timers that run between frames, on the clock their [`App`](crate::App)
//! keeps.
//!
//! [`after`] runs a closure once, [`every`] runs it repeatedly until the
//! returned [`TimerHandle`] is dropped or the owner the timer was created
//! under is cleaned up. Both read the app's clock, not the system clock, so a
//! test that runs the app on a [`VirtualClock`] advances time by hand and
//! observes the exact timers it expects, without sleeping.
//!
//! Timers and clock reads follow [`Owner::app_scope`](crate::reactive::Owner::app_scope).
//! A timer ends with its selected owner. Calls outside a live app create no timer.
//!
//! ```
//! use std::time::Duration;
//!
//! use smudge_core::app::{App, AppConfig, RepaintMode};
//! use smudge_core::geometry::{Color, Size};
//! use smudge_core::reactive::{prelude::*, signal_local};
//! use smudge_core::timer::{self, VirtualClock};
//! use smudge_core::widget::panel;
//! use web_time::Instant;
//!
//! let clock = VirtualClock::new(Instant::now());
//! let (fired, set_fired) = signal_local(false);
//! let mut app = App::with_clock(
//!     AppConfig {
//!         viewport: Size {
//!             width: 100.0,
//!             height: 60.0,
//!         },
//!         scale: 1.0,
//!         clear_color: Color::WHITE.into(),
//!         repaint: RepaintMode::Damage,
//!     },
//!     clock.clone().into(),
//!     || {
//!         timer::after(Duration::from_millis(40), move || set_fired.set(true));
//!         panel()
//!     },
//! );
//!
//! // The timer has not run yet: only the passage of time runs it.
//! clock.advance(Duration::from_millis(39));
//! app.frame();
//! assert!(!fired.get(), "the timer is not due yet");
//!
//! clock.advance(Duration::from_millis(1));
//! app.frame();
//! assert!(fired.get(), "the timer ran when its time was up");
//! ```

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use web_time::Instant;

use crate::reactive::runtime::{self, ContextGuard, OwnerData};

/// The clock an [`App`](crate::App) and its timers read the time from.
///
/// [`App::new`](crate::App::new) runs on [`Clock::system`]. A test creates a
/// [`VirtualClock`], hands it to [`App::with_clock`](crate::App::with_clock)
/// and advances its own copy, so timers fire at exact moments without the
/// test sleeping.
#[derive(Clone, Debug)]
pub struct Clock(ClockKind);

/// Where a clock reads its time from.
#[derive(Clone, Debug)]
enum ClockKind {
    /// The operating system's monotonic time.
    System,
    /// A time that moves only when the virtual clock is advanced.
    Virtual(VirtualClock),
}

impl Clock {
    /// Creates a clock that reads the operating system's time.
    pub fn system() -> Clock {
        Clock(ClockKind::System)
    }

    /// Returns the current time of this clock.
    pub fn now(&self) -> Instant {
        match &self.0 {
            ClockKind::System => Instant::now(),
            ClockKind::Virtual(clock) => clock.now(),
        }
    }
}

impl From<VirtualClock> for Clock {
    fn from(clock: VirtualClock) -> Clock {
        Clock(ClockKind::Virtual(clock))
    }
}

/// A clock whose time moves only when it is advanced.
///
/// Clones share one time, so a test keeps a clone after handing the clock to
/// an app and advances the app's time through it.
///
/// ```
/// use std::time::Duration;
///
/// use smudge_core::timer::VirtualClock;
/// use web_time::Instant;
///
/// let start = Instant::now();
/// let clock = VirtualClock::new(start);
/// let shared = clock.clone();
/// clock.advance(Duration::from_millis(16));
/// assert_eq!(shared.now(), start + Duration::from_millis(16));
/// ```
#[derive(Clone, Debug)]
pub struct VirtualClock(Rc<Cell<Instant>>);

impl VirtualClock {
    /// Creates a virtual clock that starts at `start`.
    pub fn new(start: Instant) -> VirtualClock {
        VirtualClock(Rc::new(Cell::new(start)))
    }

    /// Returns the current time of this clock.
    pub fn now(&self) -> Instant {
        self.0.get()
    }

    /// Moves the time of this clock and of every clone forward by `by`.
    pub fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }
}

/// One registered timer, shared by the book that fires it and the handles
/// that cancel it.
struct TimerEntry {
    /// The period of a repeating timer, or `None` for a one-shot.
    period: Option<Duration>,
    /// Whether the timer only wakes a task.
    wakes: bool,
    /// Whether the period starts over after a frame that took longer than it.
    rests: bool,
    /// Whether the frame that shows the last run is still to come.
    unshown: Cell<bool>,
    /// The time the timer fires at next.
    next: Cell<Instant>,
    /// The closure to run. Taken out while it runs, so a callback that drops
    /// its own handle cannot leave the entry borrowed.
    run: RefCell<Option<Box<dyn FnMut()>>>,
    /// Whether the timer still fires. A handle drop or the fire loop clears
    /// this.
    active: Cell<bool>,
    /// The owner the timer was created under. A cleaned up owner stops its
    /// timers, even when a handle is still held elsewhere.
    ///
    /// The owner is checked rather than told: a cleanup hook per timer would
    /// keep every timer an owner ever made alive until the owner goes, and an
    /// input restarts its blink timer on every keystroke.
    owner: Weak<OwnerData>,
}

impl TimerEntry {
    /// Returns whether the timer can still fire: it was not canceled and its
    /// owner was not cleaned up.
    fn is_live(&self) -> bool {
        self.active.get()
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| !owner.cleaned.get())
    }
}

/// A handle that cancels its timer when it is dropped.
///
/// Dropping the handle cancels the timer, and so does cleaning up the owner
/// the timer was created under, whichever happens first. A repeating timer
/// that should outlive the scope it was created in keeps its handle alive for
/// as long as it should run.
#[must_use = "a timer runs until its handle is dropped, so an unused handle \
              cancels it at once"]
pub struct TimerHandle {
    /// The timer, or `None` once [`detach`](Self::detach) released it, so a
    /// dropped handle of a detached timer cancels nothing.
    entry: Option<Rc<TimerEntry>>,
}

impl Drop for TimerHandle {
    fn drop(&mut self) {
        if let Some(entry) = self.entry.take() {
            entry.active.set(false);
        }
    }
}

impl TimerHandle {
    /// Keeps the timer running after the handle is gone.
    ///
    /// The handle stops holding the timer, so dropping it cancels nothing,
    /// and the timer stops only when its owner is cleaned up. A timer
    /// created under the app's root owner, for example in the configure
    /// step of the window, runs for as long as the app lives and keeps its
    /// state across a remount.
    pub fn detach(mut self) {
        self.entry = None;
    }
}

/// The timers of one app.
///
/// The app owns the book and fires due timers at the start of every frame.
/// No borrow of the book is held while a callback runs, so a callback can
/// register and cancel timers freely.
pub(crate) struct TimerBook {
    /// The clock every timer reads.
    pub(crate) clock: Clock,
    /// The timers, in no particular order. Canceled timers are pruned after
    /// each round of firing.
    timers: Vec<Rc<TimerEntry>>,
    /// Whether a frame ran since the timers last ran between two frames.
    pub(crate) framed: bool,
    /// How long the pointer rests before a tooltip shows.
    pub(crate) tooltip_delay: Duration,
}

impl TimerBook {
    /// Creates a book that reads `clock`.
    pub(crate) fn new(clock: Clock) -> TimerBook {
        TimerBook {
            clock,
            timers: Vec::new(),
            framed: false,
            tooltip_delay: crate::element::TOOLTIP_DELAY,
        }
    }

    /// Returns the earliest time a live timer fires at, or `None` when the
    /// book holds none.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.timers
            .iter()
            .filter(|entry| entry.is_live())
            .map(|entry| entry.next.get())
            .min()
    }

    /// Gives every timer that rests its whole period from now on, when it came
    /// due again while the frame that shows its last run was still being made.
    fn rest(&mut self) {
        if !std::mem::take(&mut self.framed) {
            return;
        }
        let now = self.clock.now();
        for entry in self.timers.iter().filter(|entry| entry.rests) {
            if entry.unshown.replace(false)
                && entry.next.get() <= now
                && let Some(next) = now.checked_add(entry.period.unwrap_or_default())
            {
                entry.next.set(next);
            }
        }
    }
}

/// Registers a timer that fires after `delay` and, when `period` is given,
/// again every period after that.
///
/// Returns the entry, or `None` when the running code belongs to no owner,
/// its owner has already been cleaned up, no app holds a timer book above
/// the owner, or `delay` reaches past what the clock can count.
fn register(
    period: Option<Duration>,
    delay: Duration,
    wakes: bool,
    rests: bool,
    run: Box<dyn FnMut()>,
) -> Option<Rc<TimerEntry>> {
    let (owner, book) = runtime::app_service(|root| &root.timer_book)?;
    let next = book.borrow().clock.now().checked_add(delay)?;
    let entry = Rc::new(TimerEntry {
        period,
        wakes,
        rests,
        unshown: Cell::new(true),
        next: Cell::new(next),
        run: RefCell::new(Some(run)),
        active: Cell::new(true),
        owner: Rc::downgrade(&owner),
    });
    book.borrow_mut().timers.push(Rc::clone(&entry));
    Some(entry)
}

/// Runs every timer that was registered when the round began and whose time
/// has come, once per timer.
///
/// Callbacks run inside the owner they were created under, and one that
/// registers a timer due right now waits for the next round, so a callback
/// that schedules work cannot loop inside one round. A timer that fell more
/// than a period behind fires once and reschedules from the current time, so
/// a slow frame never fires a timer many times to catch up.
///
/// Retirement releases callbacks held only by the book in registration
/// order, outside the book borrow. One compaction then removes dead
/// entries, including earlier timers invalidated by those releases.
///
/// Returns whether any timer was due.
pub(crate) fn fire_due(book: &RefCell<TimerBook>) -> bool {
    let round = book.borrow().timers.clone();
    fire_round(book, round)
}

/// Runs the due timers as [`fire_due`] does, between two frames.
pub(crate) fn fire_between(book: &RefCell<TimerBook>) -> bool {
    book.borrow_mut().rest();
    fire_due(book)
}

/// Fires only the due timers that wake a task.
pub(crate) fn wake_due(book: &RefCell<TimerBook>) {
    let round: Vec<_> = {
        let book = book.borrow();
        let sleeps = || book.timers.iter().filter(|entry| entry.wakes);
        if sleeps().next().is_none() {
            return;
        }
        let now = book.clock.now();
        let due = |entry: &&Rc<TimerEntry>| entry.is_live() && entry.next.get() <= now;
        sleeps().filter(due).cloned().collect()
    };
    if !round.is_empty() {
        fire_round(book, round);
    }
}

fn fire_round(book: &RefCell<TimerBook>, mut round: Vec<Rc<TimerEntry>>) -> bool {
    let mut fired = Vec::new();
    while fired.len() < round.len() {
        let now = book.borrow().clock.now();
        let Some(entry) = due_entry(&round, now, &fired) else {
            break;
        };
        fired.push(entry);
        if !run_entry(entry) {
            entry.active.set(false);
        } else if let Some(period) = entry.period {
            entry.unshown.set(true);
            match entry.next.get().max(now).checked_add(period) {
                Some(next) => entry.next.set(next),
                None => entry.active.set(false),
            }
        }
    }
    let ran = !fired.is_empty();
    drop(fired);
    round.clear();
    let range = {
        let book = book.borrow();
        let Some(first) = book.timers.iter().position(|entry| !entry.is_live()) else {
            return ran;
        };
        first..book.timers.len()
    };
    for index in range {
        let callback = {
            let book = book.borrow();
            let Some(entry) = book.timers.get(index) else {
                break;
            };
            if entry.is_live() {
                continue;
            }
            if Rc::strong_count(entry) == 1 {
                entry.run.take()
            } else {
                None
            }
        };
        drop(callback);
    }

    round.extend(
        book.borrow_mut()
            .timers
            .extract_if(.., |entry| !entry.is_live()),
    );
    ran
}

/// Returns the timer of `timers` that fires at or before `now`, is active and
/// is not in `skip`, picking the one that is due first, or `None` when none
/// is due.
fn due_entry<'a>(
    timers: &'a [Rc<TimerEntry>],
    now: Instant,
    skip: &[&TimerEntry],
) -> Option<&'a TimerEntry> {
    let mut best: Option<&TimerEntry> = None;
    for entry in timers {
        if !entry.active.get() || skip.iter().any(|seen| std::ptr::eq(*seen, entry.as_ref())) {
            continue;
        }
        let next = entry.next.get();
        if next <= now && best.as_ref().is_none_or(|best| next < best.next.get()) {
            best = Some(entry);
        }
    }
    best
}

/// Runs the callback of `entry` inside its owner, and returns whether the
/// timer may fire again.
///
/// A timer whose owner is gone or cleaned up stops, and so does one whose
/// callback is somehow already running, or that another callback of the round
/// canceled.
fn run_entry(entry: &TimerEntry) -> bool {
    let Some(context) = ContextGuard::enter_live(&entry.owner) else {
        return false;
    };
    let Some(mut callback) = entry.run.take() else {
        return false;
    };
    let _context = context;
    runtime::guarded(|| entry.owner.upgrade(), &mut callback);
    entry.run.replace(Some(callback));
    entry.period.is_some() && entry.active.get()
}

/// Returns the current time of the clock of the app that owns the code
/// running right now, or the system time when no app does.
///
/// Code that runs with no current owner, such as an effect's rerun, belongs
/// to the effect's owner, as it does when it creates a timer.
///
/// Handlers run inside the owner of their node, so input handlers read the
/// app's time this way, which makes double click detection and other timing
/// testable with a virtual clock.
pub fn now() -> Instant {
    runtime::app_service(|root| &root.timer_book)
        .map_or_else(Instant::now, |(_, book)| book.borrow().clock.now())
}

/// Returns how long the pointer rests before a tooltip of the app that owns
/// the running code shows.
pub(crate) fn tooltip_delay() -> Duration {
    runtime::app_service(|root| &root.timer_book)
        .map_or(crate::element::TOOLTIP_DELAY, |(_, book)| {
            book.borrow().tooltip_delay
        })
}

/// Runs `fun` once, after `duration` has passed on the app's clock.
///
/// The timer is created under the owner the calling code belongs to, as the
/// [module documentation](self) describes, and stops when that owner is
/// cleaned up or when `fun` has run, whichever comes first. The closure runs
/// at the start of a frame, inside the owner it was created under, so it can
/// write the signals that owner's bindings read. Code that belongs to no
/// owner, or has no app above it, creates no timer and drops `fun`.
///
/// A duration of zero fires at the start of the next frame, and one too long
/// for the clock to count, such as [`Duration::MAX`], never fires.
pub fn after(duration: Duration, fun: impl FnMut() + 'static) {
    register(
        None,
        duration,
        false,
        false,
        Box::new(crate::hot::wrap_mut(fun)),
    );
}

/// Wakes a task through `wake` once `duration` has passed, unless the handle
/// drops before.
pub(crate) fn wake_after(duration: Duration, wake: impl FnMut() + 'static) -> TimerHandle {
    TimerHandle {
        entry: register(None, duration, true, false, Box::new(wake)),
    }
}

/// Runs `fun` once on the app's clock, unless the returned handle is dropped.
///
/// The timing and owner lifetime are the same as for [`after`]. Drop the
/// handle to cancel the callback before it runs, or keep it while the
/// callback should remain scheduled.
pub fn after_cancellable(duration: Duration, fun: impl FnMut() + 'static) -> TimerHandle {
    let entry = register(
        None,
        duration,
        false,
        false,
        Box::new(crate::hot::wrap_mut(fun)),
    );
    TimerHandle {
        entry: Some(entry.unwrap_or_else(|| inactive_entry(duration))),
    }
}

/// Runs `fun` every `period` on the app's clock, until the returned handle is
/// dropped or the creating owner is cleaned up.
///
/// The first run comes one period after the timer was created. A timer that
/// falls behind fires once per frame and reschedules from the current time,
/// so a zero period behaves as a request to run once per frame, and every
/// frame with a due timer keeps the app awake. Keep the handle alive for as
/// long as the timer should run; see [`TimerHandle`]. When no timer can be
/// created, the handle that comes back is inert and cancels nothing.
pub fn every(period: Duration, fun: impl FnMut() + 'static) -> TimerHandle {
    repeat(period, period, false, fun)
}

/// Runs `fun` as [`every`] does, but the first time after `delay`, and rests
/// between two runs.
///
/// A frame that takes longer than `period` would find a timer of [`every`] due
/// again, so the app would draw without a pause. This one then waits a whole
/// `period` after the frame, which suits a blink that runs while the app is
/// idle.
#[doc(hidden)]
pub fn every_after(delay: Duration, period: Duration, fun: impl FnMut() + 'static) -> TimerHandle {
    repeat(delay, period, true, fun)
}

fn repeat(
    delay: Duration,
    period: Duration,
    rests: bool,
    fun: impl FnMut() + 'static,
) -> TimerHandle {
    let run = Box::new(crate::hot::wrap_mut(fun));
    let entry = register(Some(period), delay, false, rests, run);
    TimerHandle {
        entry: Some(entry.unwrap_or_else(|| inactive_entry(delay))),
    }
}

/// Builds the entry a handle holds when its timer was never registered.
///
/// The entry is inactive and has a dead owner, so the handle costs nothing
/// and dropping it changes nothing.
fn inactive_entry(period: Duration) -> Rc<TimerEntry> {
    Rc::new(TimerEntry {
        period: Some(period),
        wakes: false,
        rests: false,
        unshown: Cell::new(false),
        next: Cell::new(Instant::now()),
        run: RefCell::new(None),
        active: Cell::new(false),
        owner: Weak::default(),
    })
}

#[cfg(test)]
#[path = "timer_tests.rs"]
mod tests;
