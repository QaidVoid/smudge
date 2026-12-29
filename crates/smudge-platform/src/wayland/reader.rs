//! What assistive technology reads of the windows.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use accesskit::TreeUpdate;

use super::LayerWindow;
use super::window::Shown;
use crate::driver::Driver;
use crate::reader::Reader;

impl Shown {
    /// Returns whether assistive technology may read the window. While the session
    /// is locked only what covers a monitor can be read, because everybody in front
    /// of the machine hears a screen reader.
    fn may_be_read(&self) -> bool {
        self.guard.is_some() || !self.shell.is_locked()
    }
}

impl LayerWindow {
    /// Lets assistive technology read the window, which `shows` something, and
    /// takes it away from there when it may not be read. Returns the count of the
    /// readers from now on if that changed anything. What a reader asked for before
    /// that comes with the old count and reaches no window.
    pub(crate) fn follow_readers(&self, shows: bool) -> Option<Arc<AtomicUsize>> {
        let mut reader = self.0.reader.borrow_mut();
        let is_read = shows && self.0.may_be_read();
        if is_read == reader.is_some() {
            return None;
        }
        if !is_read {
            *reader = None;
            return Some(Arc::default());
        }
        let (own, readers) = Reader::new(&self.0.shell.waker, self.0.has_keyboard());
        *reader = Some(own);
        Some(readers)
    }

    /// Hands `update` to the assistive technology that reads the window, if any does.
    pub(crate) fn tell_readers(&self, update: impl FnOnce() -> TreeUpdate) {
        if let Some(reader) = &mut *self.0.reader.borrow_mut() {
            reader.tell(update);
        }
    }

    /// Tells assistive technology whether the window has the input focus.
    pub(crate) fn tell_focus(&self, focused: bool) {
        if let Some(reader) = &mut *self.0.reader.borrow_mut() {
            reader.tell_focus(focused);
        }
    }
}

/// Lets assistive technology read the windows of `driver` that may be read now, and
/// no others.
pub(super) fn follow(driver: &mut Driver) {
    driver.each(|pane, app| pane.follow_readers(app));
}
