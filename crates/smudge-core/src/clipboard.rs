//! The clipboard an application's widgets copy text through.
//!
//! An [`App`](crate::App) holds one clipboard, installed with
//! [`App::set_clipboard`](crate::App::set_clipboard). The windowing layer
//! installs one that reaches the system clipboard; a test installs a
//! [`MemoryClipboard`], which keeps its text in memory and shares it through
//! [`MemoryClipboard::clone`]. Widget code reaches whichever one is installed
//! with [`with`], which finds the clipboard of the app the running code
//! belongs to, the same way timers find their clock.
//!
//! ```
//! use smudge_core::clipboard::{Clipboard, MemoryClipboard};
//!
//! let mut clipboard = MemoryClipboard::default();
//! clipboard.set(String::from("copied"));
//! assert_eq!(clipboard.get().as_deref(), Some("copied"));
//! ```

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::reactive::runtime;

/// The clipboard text is copied and pasted through.
///
/// A clipboard holds at most one piece of text. Putting text on it replaces
/// what it held; reading it leaves the text there.
pub trait Clipboard {
    /// Returns the text on the clipboard, or `None` when it holds none or
    /// cannot be read.
    fn get(&mut self) -> Option<String>;

    /// Puts `text` on the clipboard, replacing what it held.
    ///
    /// Implementations may drop the text when the operating system refuses
    /// the write, for example while another application holds the clipboard.
    fn set(&mut self, text: String);

    /// Writes `text`, returning `false` if the clipboard rejects the write.
    ///
    /// Implementations that can report failure should override this method.
    /// The default calls [`set`](Self::set) and assumes the write succeeded.
    fn try_set(&mut self, text: String) -> bool {
        self.set(text);
        true
    }

    /// Writes `text` before the caller removes it from its source.
    ///
    /// Returns `true` only when the clipboard accepts the transfer now. A
    /// deferred write that can still fail is not enough. The default calls
    /// [`try_set`](Self::try_set), as for a synchronous clipboard. Backends
    /// with deferred writes must override this method.
    fn try_set_for_cut(&mut self, text: String) -> bool {
        self.try_set(text)
    }

    /// Writes `text` like [`try_set`](Self::try_set) and marks it as a secret,
    /// such as a password.
    ///
    /// The mark asks the system, and tools that keep a history of the
    /// clipboard, not to show or keep the text. It is a request that they can
    /// ignore, and every app that may paste still gets the text. The default
    /// writes the text without the mark, as for a system that has none.
    fn try_set_sensitive(&mut self, text: String) -> bool {
        self.try_set(text)
    }

    /// Writes `text` like [`try_set_for_cut`](Self::try_set_for_cut) and marks
    /// it as a secret like [`try_set_sensitive`](Self::try_set_sensitive).
    ///
    /// The default writes the text without the mark.
    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.try_set_for_cut(text)
    }

    /// Returns whether there is text to paste.
    ///
    /// A system that tells the person about each read answers this without
    /// one. The default reads the whole text to find out, which can wait for
    /// the app that copied it, so call it when something needs the answer and
    /// not for every frame.
    fn has_text(&mut self) -> bool {
        self.get().is_some()
    }
}

/// A clipboard that keeps its text in memory.
///
/// A test installs one through
/// [`App::set_clipboard`](crate::App::set_clipboard) and keeps a clone, which
/// shares the same text, so the test can seed the clipboard before a paste or
/// read it back after a copy. This is also the clipboard of a platform with
/// no system clipboard to reach.
///
/// # Examples
///
/// ```
/// use smudge_core::clipboard::{Clipboard, MemoryClipboard};
///
/// let mut clipboard = MemoryClipboard::default();
/// let mut clone = clipboard.clone();
///
/// clipboard.set(String::from("text"));
/// assert_eq!(clone.get().as_deref(), Some("text"));
/// ```
#[derive(Clone, Default)]
pub struct MemoryClipboard {
    /// The text the clipboard holds, shared with every clone.
    text: Rc<RefCell<Option<String>>>,
}

impl Clipboard for MemoryClipboard {
    fn get(&mut self) -> Option<String> {
        self.text.borrow().clone()
    }

    fn set(&mut self, text: String) {
        *self.text.borrow_mut() = Some(text);
    }
}

/// Runs `f` with the clipboard of the app that owns the code running now.
///
/// Handlers run inside the owner of their node, so an input's copy and paste
/// keys reach the app's clipboard this way. Returns `None` when the running
/// code belongs to no app, when the app has no clipboard installed, or when
/// an outer `with` call holds the clipboard already. The caller should then
/// do nothing.
pub fn with<R>(f: impl FnOnce(&mut dyn Clipboard) -> R) -> Option<R> {
    let (_, slot) = runtime::app_service(|root| &root.clipboard)?;
    let mut slot = slot.try_borrow_mut().ok()?;
    Some(f(&mut **slot))
}

/// The shared slot one app's clipboard lives in, held strongly by the app and
/// weakly by every owner of its tree.
pub(crate) type Slot = Rc<RefCell<Box<dyn Clipboard>>>;

/// A weak view of a clipboard slot, as an owner holds it.
pub(crate) type WeakSlot = Weak<RefCell<Box<dyn Clipboard>>>;

/// Prepares `clipboard` for the root owners of an app's surfaces.
///
/// The app keeps the strong reference, so the clipboard lives as long as the
/// app does; owners hold only weak references.
pub(crate) fn install(clipboard: Box<dyn Clipboard>) -> Slot {
    Rc::new(RefCell::new(clipboard))
}
#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
