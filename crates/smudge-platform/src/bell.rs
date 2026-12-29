//! What ends the sleep of a run loop of this crate.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Weak};
use std::task::Wake;

use rustix::event::{EventfdFlags, eventfd};

use crate::backend::{PlatformEvent, Waker};

/// A descriptor that a loop polls, which becomes readable when somebody rings.
pub(crate) struct Bell(Arc<OwnedFd>);

impl Bell {
    /// Creates a bell that is silent.
    ///
    /// # Errors
    ///
    /// Returns the error of the system when it gives no descriptor.
    pub(crate) fn new() -> io::Result<Bell> {
        let bell = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?;
        Ok(Bell(Arc::new(bell)))
    }

    /// Returns what rings the bell from any thread.
    pub(crate) fn ringer(&self) -> Arc<Ringer> {
        Arc::new(Ringer(Arc::downgrade(&self.0)))
    }

    /// Returns what posts to the loop and rings the bell for it, and where the loop
    /// takes the posted events.
    pub(crate) fn waker(&self) -> (Waker, Receiver<PlatformEvent>) {
        let ringer = self.ringer();
        let (post, posted) = channel();
        let waker = Waker::new(move |event| {
            if post.send(event).is_ok() {
                ringer.ring();
            }
        });
        (waker, posted)
    }

    /// Makes the bell silent until the next ring.
    pub(crate) fn silence(&self) {
        let _ = rustix::io::read(&self.0, &mut [0; 8]);
    }
}

impl AsFd for Bell {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// Rings a [`Bell`] from any thread, as long as there is one.
pub(crate) struct Ringer(Weak<OwnedFd>);

impl Ringer {
    /// Ends the sleep of the loop, or the next one if it does not sleep.
    pub(crate) fn ring(&self) {
        if let Some(bell) = self.0.upgrade() {
            // It fails only once so many rings wait that the loop wakes.
            let _ = rustix::io::write(&bell, &1_u64.to_ne_bytes());
        }
    }
}

impl Wake for Ringer {
    fn wake(self: Arc<Self>) {
        self.ring();
    }
}
