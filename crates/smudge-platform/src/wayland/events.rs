//! What an app has for protocols of its own: a connection that no window of
//! Smudge is on, and what runs when events may have come.

use std::cell::RefCell;
use std::io::ErrorKind;
use std::os::fd::BorrowedFd;
use std::rc::{Rc, Weak};

use rustix::event::PollFlags;
use smudge_core::reactive::{Owner, WeakOwner};
use smudge_core::{diagnostics, hot};
use wayland_client::Connection;
use wayland_client::backend::{ReadEventsGuard, WaylandError};

use super::Shell;

thread_local! {
    /// What the app of this thread runs on, held weakly so that it goes with
    /// the run.
    static RUNNING: RefCell<Weak<Shell>> = const { RefCell::new(Weak::new()) };
}

/// The app's code to run when events may have come, which can change while it
/// runs.
type Listeners = Rc<Vec<Rc<Listener>>>;

/// Code of the app, which lives until its scope ends. A round that calls it
/// holds on to it as well, so it may end its own scope.
struct Listener {
    /// The scope that asked.
    owner: WeakOwner,
    /// Borrowed only while it runs, and no round starts within another.
    run: RefCell<Box<dyn FnMut()>>,
}

/// What the app has for protocols of its own.
#[derive(Default)]
pub(super) struct Own {
    /// Opens when the app asks for it, and is given up once it ended.
    connection: RefCell<Option<Connection>>,
    listeners: RefCell<Listeners>,
}

impl Drop for Own {
    /// Sends what the app asked for while it ended.
    fn drop(&mut self) {
        if let Some(connection) = self.connection.get_mut() {
            let _ = connection.flush();
        }
    }
}

/// What the event loop finds on the connection of the app before it sleeps.
pub(super) enum Look {
    /// The app has none.
    Unused,
    /// There are events that no queue has yet, so the loop goes round once more.
    Unread,
    /// The loop can sleep until there is something to read.
    Ready(Reading),
}

/// The right to read the socket of the app.
pub(super) struct Reading {
    guard: ReadEventsGuard,
    /// Whether requests wait until the compositor takes more.
    is_full: bool,
}

impl Reading {
    /// Returns the socket, and what to wait for on it.
    pub(super) fn watched(&self) -> (BorrowedFd<'_>, PollFlags) {
        let mut news = PollFlags::IN;
        news.set(PollFlags::OUT, self.is_full);
        (self.guard.connection_fd(), news)
    }
}

impl Own {
    fn connection(&self) -> Option<Connection> {
        let ended = |connection: &Connection| connection.backend().last_error().is_some();
        let mut connection = self.connection.borrow_mut();
        if connection.as_ref().is_none_or(ended) {
            *connection = Connection::connect_to_env().ok();
        }
        connection.clone()
    }

    /// Returns whether code of the app runs when events may have come.
    pub(super) fn listens(&self) -> bool {
        !self.listeners.borrow().is_empty()
    }

    /// Sends the requests of the app and gets ready to read the answers.
    pub(super) fn look(&self) -> Look {
        let connection = self.connection.borrow().clone();
        let Some(connection) = connection else {
            return Look::Unused;
        };
        let is_full = matches!(connection.flush(), Err(error) if is_blocked(&error));
        if let Some(guard) = connection.prepare_read() {
            return Look::Ready(Reading { guard, is_full });
        }
        self.settle(connection.backend().dispatch_inner_queue());
        Look::Unread
    }

    /// Sorts what came into the queues of the app.
    pub(super) fn read(&self, reading: Reading) {
        self.settle(reading.guard.read());
    }

    /// Gives the connection up if it ended, so that the loop watches it no more.
    fn settle(&self, read: Result<usize, WaylandError>) {
        if let Err(error) = read
            && !is_blocked(&error)
        {
            diagnostics::warn(&format!(
                "the Wayland connection for the app's own protocols ended: {error}"
            ));
            self.connection.take();
        }
    }
}

/// Returns whether `error` only says to try again later.
fn is_blocked(error: &WaylandError) -> bool {
    matches!(error, WaylandError::Io(error) if error.kind() == ErrorKind::WouldBlock)
}

/// Records that the app of this thread runs on `shell`.
pub(super) fn running(shell: &Rc<Shell>) {
    RUNNING.set(Rc::downgrade(shell));
}

/// Returns what the app of this thread runs on.
pub(super) fn shell() -> Option<Rc<Shell>> {
    RUNNING.with_borrow(Weak::upgrade)
}

/// Returns a connection for the app's own protocols.
///
/// The first call opens it, and later ones return the same one. The code that
/// builds the first view can use it already. Smudge's windows are on another one,
/// so no event here names a window of Smudge, the serials of their input are not
/// valid here, and what only the program with the focus gets does not come.
///
/// When it ends, for example because a request broke a protocol, the windows go
/// on. The code of [`on_events`] runs once more, where [`flush`] returns the
/// error, and the next call opens another connection.
///
/// Dispatch every queue on the thread of the app. A read on another thread
/// takes in the events of all queues, and [`on_events`] tells of those only
/// once something else wakes the app.
///
/// Returns `None` for an app whose first window is not a layer surface, on
/// other threads, and before and after the run. It does so too where the
/// compositor that `WAYLAND_DISPLAY` names cannot be reached. A program that was
/// started with `WAYLAND_SOCKET` alone got a socket that is already connected and
/// serves only one connection, which Smudge's windows need.
///
/// [`flush`]: wayland_client::Connection::flush
pub fn connection() -> Option<Connection> {
    shell()?.own.connection()
}

/// Calls `run` when events may have come, so that it dispatches an event queue
/// of its own with [`dispatch_pending`].
///
/// Smudge reads the events of all queues while the app sleeps, and sends their
/// requests before it does. It calls `run` whenever it woke, which is often for
/// another reason, so `run` writes a signal only when something changed.
///
/// When the [`connection`] ended, it calls `run` once more. `dispatch_pending`
/// does not say so, but [`flush`] returns the error from then on.
///
/// `run` belongs to the owner of the calling code, is called inside of it, and
/// is dropped with it. Code that belongs to no owner, and an app without a
/// [`connection`], drop it at once.
///
/// A [`roundtrip`] waits for the compositor and blocks the app, so use it to
/// start with, as [`registry_queue_init`] does, and not inside of `run`. It also
/// reads the events of other queues, for which `run` is called before the app
/// sleeps again.
///
/// [`dispatch_pending`]: wayland_client::EventQueue::dispatch_pending
/// [`flush`]: wayland_client::EventQueue::flush
/// [`roundtrip`]: wayland_client::EventQueue::roundtrip
/// [`registry_queue_init`]: wayland_client::globals::registry_queue_init
pub fn on_events(run: impl FnMut() + 'static) {
    listen(Box::new(hot::wrap_mut(run)));
}

fn listen(run: Box<dyn FnMut()>) {
    let shell = RUNNING.with_borrow(Clone::clone);
    let (Some(owner), Some(open)) = (Owner::current(), shell.upgrade()) else {
        return;
    };
    let listener = Rc::new(Listener {
        owner: owner.downgrade(),
        run: RefCell::new(run),
    });
    let gone = Rc::downgrade(&listener);
    Rc::make_mut(&mut *open.own.listeners.borrow_mut()).push(listener);
    Owner::on_cleanup(move || {
        let (Some(shell), Some(gone)) = (shell.upgrade(), gone.upgrade()) else {
            return;
        };
        let mut listeners = shell.own.listeners.borrow_mut();
        Rc::make_mut(&mut *listeners).retain(|listener| !Rc::ptr_eq(listener, &gone));
    });
}

/// Calls every listener once.
pub(super) fn tell(shell: &Shell) {
    let listeners = shell.own.listeners.borrow().clone();
    for listener in &*listeners {
        listener.owner.with(|| (listener.run.borrow_mut())());
    }
}
