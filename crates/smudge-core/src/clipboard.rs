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

use crate::channel::{self, UiSender};
use crate::reactive::runtime;

/// The clipboard text is copied and pasted through.
///
/// A clipboard holds at most one piece of text. Putting text on it replaces
/// what it held; reading it leaves the text there.
pub trait Clipboard {
    /// Returns the text on the clipboard, or `None` when it holds none or
    /// cannot be read.
    fn get(&mut self) -> Option<String>;

    /// Starts to read the text on the clipboard, as [`read`] does for the
    /// widgets of an app.
    ///
    /// A clipboard that has to wait for another program returns
    /// [`Reading::Waits`], so the app goes on meanwhile. The default reads the
    /// text at once with [`get`](Self::get).
    fn read(&mut self) -> Reading {
        Reading::Done(self.get())
    }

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

    /// Returns the clipboard that holds what was selected last, which a middle
    /// click pastes, on a system that has one.
    ///
    /// It takes a text without a copy. The default has none, and a middle click
    /// pastes nothing then.
    fn selection(&mut self) -> Option<&mut dyn Clipboard> {
        None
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

/// What a clipboard answers to [`Clipboard::read`].
pub enum Reading {
    /// The text, or `None` when there is none.
    Done(Option<String>),
    /// The text comes later. The function starts to wait for it and returns at
    /// once. It sends one answer, which is `None` when no text comes.
    Waits(Box<dyn FnOnce(UiSender<Option<String>>)>),
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(match self {
            Reading::Done(_) => "Done",
            Reading::Waits(_) => "Waits",
        })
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

/// Reads the text on the clipboard of the app without waiting for the program
/// that copied it, and hands it to `done`.
///
/// `done` gets `None` when there is no text, or when it does not come in time. On
/// Wayland a program has ten seconds for the whole text, and one second from each
/// part to the next.
/// It runs before this function returns if the text is there already. Else it
/// runs in a later frame, in the owner that calls this function, such as the
/// element whose handler runs. When that owner goes first, `done` never runs.
///
/// Two reads can end in another order than they began, because each one waits for
/// its own program.
///
/// # Examples
///
/// ```no_run
/// use smudge_core::clipboard;
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::reactive::prelude::*;
/// use smudge_core::widget::panel;
///
/// let shown = RwSignal::new(String::new());
/// panel().on_press(move || {
///     let shown = shown.clone();
///     clipboard::read(move |text| shown.set(text.unwrap_or_default()));
/// });
/// ```
pub fn read(done: impl FnOnce(Option<String>) + 'static) {
    finish(with(|clipboard| clipboard.read()), done);
}

/// Reads the text that was selected last, as [`read`] does that of the
/// clipboard. `done` gets `None` on a system without such a
/// [selection](Clipboard::selection).
pub fn read_selection(done: impl FnOnce(Option<String>) + 'static) {
    let reading = with(|clipboard| Some(clipboard.selection()?.read()));
    finish(reading.flatten(), done);
}

/// Hands the text of `reading` to `done`, now or once it is there.
fn finish(reading: Option<Reading>, done: impl FnOnce(Option<String>) + 'static) {
    match reading {
        None => done(None),
        Some(Reading::Done(text)) => done(text),
        Some(Reading::Waits(start)) => {
            let mut done = Some(done);
            start(channel::channel(move |text| {
                if let Some(done) = done.take() {
                    done(text);
                }
            }));
        }
    }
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
