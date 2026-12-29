//! When the server lets a window draw its next frame.

use std::cell::Cell;
use std::cmp::Ordering;
use std::time::Duration;

use web_time::Instant;

use crate::rhythm::Rhythm;

/// How long a window waits for the server. One that shows nowhere can get its answers a
/// second apart.
pub(super) const PATIENCE: Duration = Duration::from_millis(1500);

/// The question that the server has not answered yet.
#[derive(Clone, Copy)]
struct Asked {
    /// The refresh that it is about.
    refresh: u64,
    at: Instant,
}

/// Asks the server for one refresh after the other, and keeps the frames apart by the
/// own clock as well.
#[derive(Default)]
pub(super) struct Pace {
    pub(super) rhythm: Rhythm,
    asked: Cell<Option<Asked>>,
    /// The refresh that the server told of last.
    last: Cell<Option<u64>>,
    /// Whether it tells of a refresh when the one before starts, as Xwayland does.
    is_ahead: Cell<bool>,
    /// Whether it answers too late to wait for it.
    is_slow: Cell<bool>,
}

impl Pace {
    /// Returns the refresh to ask the server for at `now`, unless it still owes an
    /// answer. The first question is about whichever comes next.
    pub(super) fn ask(&self, now: Instant) -> Option<u64> {
        if self.asked.get().is_some() {
            return None;
        }
        let after = 1 + u64::from(self.is_ahead.get());
        let refresh = self.last.get().map_or(0, |last| last.saturating_add(after));
        self.asked.set(Some(Asked { refresh, at: now }));
        Some(refresh)
    }

    /// Notes that the server told at `now` that `refresh` is there.
    pub(super) fn hear(&self, refresh: u64, now: Instant) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        self.last.set(Some(refresh));
        self.is_slow.set(now >= asked.at + PATIENCE);
        match refresh.cmp(&asked.refresh) {
            Ordering::Less => self.is_ahead.set(true),
            Ordering::Equal => self.is_ahead.set(false),
            Ordering::Greater => {}
        }
    }

    /// Returns whether the next frame would come too early at `now`.
    pub(super) fn is_early(&self, now: Instant) -> bool {
        if self.waits_until().is_some_and(|until| now >= until) {
            self.is_slow.set(true);
        }
        self.waits_until().is_some() || self.rhythm.is_early(now)
    }

    /// Returns when the next frame can start at the latest, which can have passed.
    pub(super) fn due(&self) -> Option<Instant> {
        self.waits_until().max(self.rhythm.due())
    }

    /// Returns until when the window waits for the answer of the server, if it does.
    fn waits_until(&self) -> Option<Instant> {
        let asked = self.asked.get().filter(|_| !self.is_slow.get());
        asked.map(|asked| asked.at + PATIENCE)
    }

    /// Forgets all of a window that is gone.
    pub(super) fn reset(&self) {
        self.asked.take();
        self.last.take();
        self.is_slow.take();
        self.rhythm.reset();
    }
}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
