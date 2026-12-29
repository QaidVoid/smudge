//! When a window may start its next frame, by the clock of this machine.

use std::cell::Cell;
use std::time::Duration;

use web_time::Instant;

use crate::driver::DEFAULT_PERIOD;

/// How much of a refresh lies between two frames at least. The clock of a monitor is
/// not exactly that of this machine, and must not fall behind it.
const SHARE: f64 = 0.99;

/// The refresh rates that a monitor can have, in thousandths of a hertz.
const RATES: std::ops::RangeInclusive<u32> = 10_000..=1_000_000;

/// Keeps the frames of a window a refresh of its monitor apart, also where the window
/// system asks for the next one at once.
///
/// The frames keep to a grid, so that one after a late one comes on time again. After a
/// rest the grid starts anew.
#[derive(Default)]
pub(crate) struct Rhythm {
    /// When the frame started that is drawn now.
    started: Cell<Option<Instant>>,
    /// Before when the next one does not start.
    due: Cell<Option<Instant>>,
}

impl Rhythm {
    /// Notes that a frame starts at `now`.
    pub(crate) fn begin(&self, now: Instant) {
        self.started.set(Some(now));
    }

    /// Counts the frame that was drawn until `now` for a monitor with `rate` refreshes
    /// in 1,000 seconds, if that is known.
    pub(crate) fn follow(&self, rate: Option<u32>, now: Instant) {
        let step = period(rate).mul_f64(SHARE);
        let started = self.started.take().unwrap_or(now);
        let from = match self.due.get() {
            Some(due) if started < due + step * 2 => due.clamp(started - step, started),
            _ => started,
        };
        self.due.set(Some(from + step));
    }

    /// Returns when the next frame can start, which can have passed.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.due.get()
    }

    /// Forgets the frames until now.
    pub(crate) fn reset(&self) {
        self.started.take();
        self.due.take();
    }

    /// Returns whether the next frame would come too early at `now`.
    pub(crate) fn is_early(&self, now: Instant) -> bool {
        self.due.get().is_some_and(|due| now < due)
    }
}

/// Returns the time from one refresh to the next at `rate`.
fn period(rate: Option<u32>) -> Duration {
    let rate = rate.filter(|rate| RATES.contains(rate));
    rate.map_or(DEFAULT_PERIOD, |rate| {
        Duration::from_secs_f64(1_000.0 / f64::from(rate))
    })
}

#[cfg(test)]
#[path = "rhythm_tests.rs"]
mod tests;
