//! What assistive technology reads of the windows.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use accesskit::{Rect, TreeUpdate};

use super::X11Window;
use super::window::Shown;
use crate::reader::Reader;

/// What the windows of an app are to assistive technology.
#[derive(Default)]
pub(super) struct Read {
    reader: Option<Reader>,
    /// The corner, the size and the frame that it knows.
    place: Option<Place>,
}

/// The corner, the size and the frame of a window.
type Place = ((i32, i32), (u32, u32), [u32; 4]);

impl Shown {
    /// Tells assistive technology where the window is, if it moved.
    pub(super) fn tell_place(&self) {
        let read = &mut *self.read.borrow_mut();
        let Some(reader) = &mut read.reader else {
            return;
        };
        let place = (self.corner.get(), self.size(), self.frame.get());
        if read.place.replace(place) == Some(place) {
            return;
        }
        let ((x, y), (width, height), frame) = place;
        let (x, y) = (f64::from(x), f64::from(y));
        let (right, bottom) = (x + f64::from(width), y + f64::from(height));
        let [before, after, above, below] = frame.map(f64::from);
        let outer = Rect::new(x - before, y - above, right + after, bottom + below);
        reader.tell_place(outer, Rect::new(x, y, right, bottom));
    }
}

impl X11Window {
    /// Lets assistive technology read the window while it `shows` something. Returns the
    /// count of the readers from now on if that changed anything.
    pub(crate) fn follow_readers(&self, shows: bool) -> Option<Arc<AtomicUsize>> {
        let mut read = self.0.read.borrow_mut();
        if shows == read.reader.is_some() {
            return None;
        }
        *read = Read::default();
        if !shows {
            return Some(Arc::default());
        }
        let (reader, readers) = Reader::new(&self.0.shell.waker, self.focused());
        read.reader = Some(reader);
        drop(read);
        self.0.tell_place();
        Some(readers)
    }

    /// Hands `update` to the assistive technology that reads the window, if any does.
    pub(crate) fn tell_readers(&self, update: impl FnOnce() -> TreeUpdate) {
        if let Some(reader) = &mut self.0.read.borrow_mut().reader {
            reader.tell(update);
        }
    }

    /// Tells assistive technology whether the window has the input focus.
    pub(crate) fn tell_focus(&self, focused: bool) {
        if let Some(reader) = &mut self.0.read.borrow_mut().reader {
            reader.tell_focus(focused);
        }
    }
}
