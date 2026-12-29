//! The lock that keeps the pointer in place while an app follows how the mouse moves.

use smudge_core::diagnostics::warn;
use x11rb::protocol::xinput::{self, ConnectionExt as _, Device, XIEventMask};
use x11rb::protocol::xproto::{ConnectionExt as _, EventMask, GrabMode, GrabStatus, Window};

use super::Shell;

/// The window that wants to keep the pointer.
#[derive(Default)]
pub(super) struct PointerLock {
    window: Option<Window>,
    /// Whether the server keeps the pointer in the window now.
    holds: bool,
}

impl Shell {
    /// Returns the window that keeps the pointer now.
    pub(super) fn keeps_pointer(&self) -> Option<Window> {
        let lock = self.lock.borrow();
        lock.window.filter(|_| lock.holds)
    }

    /// Notes whether `window` wants to keep the pointer, which it does while it has the
    /// keyboard.
    pub(super) fn lock_pointer(&self, window: Window, locked: bool) {
        let mut lock = self.lock.borrow_mut();
        if locked {
            lock.window = Some(window);
        } else if lock.window != Some(window) {
            return;
        }
        drop(lock);
        if locked {
            return self.follow_lock();
        }
        self.free_pointer();
        self.lock.borrow_mut().window = None;
    }

    /// Takes the pointer for the window that wants it and has the keyboard, and lets go
    /// of it otherwise.
    pub(super) fn follow_lock(&self) {
        let (window, holds) = {
            let lock = self.lock.borrow();
            (lock.window, lock.holds)
        };
        let Some(window) = window else {
            return;
        };
        if self.keyboard.borrow().over != Some(window) {
            return self.free_pointer();
        }
        if holds {
            return;
        }
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let mode = GrabMode::ASYNC;
        let cursor = self.cursor(None).unwrap_or(x11rb::NONE);
        let grab = self.connection.grab_pointer(
            true,
            window,
            mask,
            mode,
            mode,
            window,
            cursor,
            x11rb::CURRENT_TIME,
        );
        let answer = grab.ok().and_then(|grab| grab.reply().ok());
        if answer.is_none_or(|answer| answer.status != GrabStatus::SUCCESS) {
            return warn("the server does not lock the pointer now");
        }
        self.lock.borrow_mut().holds = true;
        self.hear_raw_motions(true);
        self.show_cursor(window);
    }

    /// Lets the pointer go where it wants.
    fn free_pointer(&self) {
        if !std::mem::take(&mut self.lock.borrow_mut().holds) {
            return;
        }
        let _ = self.connection.ungrab_pointer(x11rb::CURRENT_TIME);
        self.hear_raw_motions(false);
        if let Some(window) = self.lock.borrow().window {
            self.show_cursor(window);
        }
    }

    /// Asks the server to tell how the mice move themselves, or not to.
    fn hear_raw_motions(&self, wanted: bool) {
        let mask = if wanted {
            XIEventMask::RAW_MOTION
        } else {
            XIEventMask::default()
        };
        let mask = xinput::EventMask {
            deviceid: Device::ALL_MASTER.into(),
            mask: vec![mask],
        };
        let _ = self.connection.xinput_xi_select_events(self.root, &[mask]);
    }

    /// Shows the cursor of `window` as it is to be now.
    fn show_cursor(&self, window: Window) {
        if let Some(window) = self.window(window) {
            window.change_cursor();
        }
    }

    /// Forgets that `window` wants to keep the pointer.
    pub(super) fn forget_lock(&self, window: Window) {
        if self.lock.borrow().window == Some(window) {
            self.free_pointer();
            self.lock.borrow_mut().window = None;
        }
    }

    /// Puts the pointer that the window keeps back into its middle, so that no edge ends
    /// a motion.
    pub(super) fn hold_pointer(&self, window: Window, size: (u32, u32), at: (f64, f64)) {
        let (width, height) = (size.0 as i16, size.1 as i16);
        let middle = (width / 2, height / 2);
        let off = |at: f64, middle: i16, length: i16| {
            (at - f64::from(middle)).abs() > f64::from(length) / 4.0
        };
        if off(at.0, middle.0, width) || off(at.1, middle.1, height) {
            let _ =
                self.connection
                    .warp_pointer(x11rb::NONE, window, 0, 0, 0, 0, middle.0, middle.1);
        }
    }
}
