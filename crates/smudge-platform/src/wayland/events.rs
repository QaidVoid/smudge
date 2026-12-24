//! What an app needs for event queues of its own on the connection.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use smudge_core::hot;
use smudge_core::reactive::{Owner, WeakOwner};
use wayland_client::Connection;

use super::Shell;

thread_local! {
    /// What the app of this thread runs on, held weakly so that it goes with
    /// the run.
    static RUNNING: RefCell<Weak<Shell>> = const { RefCell::new(Weak::new()) };
}

/// The app's code to run when events may have come, which can change while it
/// runs.
pub(super) type Listeners = Rc<Vec<Rc<Listener>>>;

/// Code of the app, which lives until its scope ends. A round that calls it
/// holds on to it as well, so it may end its own scope.
pub(super) struct Listener {
    /// The scope that asked.
    owner: WeakOwner,
    /// Borrowed only while it runs, and no round starts within another.
    run: RefCell<Box<dyn FnMut()>>,
}

/// Records that the app of this thread runs on `shell`.
pub(super) fn running(shell: &Rc<Shell>) {
    RUNNING.set(Rc::downgrade(shell));
}

/// Returns what the app of this thread runs on.
pub(super) fn shell() -> Option<Rc<Shell>> {
    RUNNING.with_borrow(Weak::upgrade)
}

/// Returns the connection that the app of this thread runs on.
///
/// The code that builds the first view can use it already. A new event queue
/// takes no event from Smudge or from another queue.
///
/// Dispatch every queue on the thread of the app. A read on another thread
/// takes in the events of all queues, and [`on_events`] tells of those only
/// once something else wakes the app.
///
/// Returns `None` for an app whose first window is not a layer surface, on
/// other threads, and before and after the run.
pub fn connection() -> Option<Connection> {
    Some(shell()?.connection.clone())
}

/// Calls `run` when events may have come, so that it dispatches an event queue
/// of its own with [`dispatch_pending`].
///
/// Smudge reads the events of all queues while the app sleeps, and sends their
/// requests before it does. It calls `run` whenever it woke, which is often for
/// another reason, so `run` writes a signal only when something changed. An
/// error of the connection ends the app without the help of `run`.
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
    Rc::make_mut(&mut *open.listeners.borrow_mut()).push(listener);
    Owner::on_cleanup(move || {
        let (Some(shell), Some(gone)) = (shell.upgrade(), gone.upgrade()) else {
            return;
        };
        let mut listeners = shell.listeners.borrow_mut();
        Rc::make_mut(&mut *listeners).retain(|listener| !Rc::ptr_eq(listener, &gone));
    });
}

/// Calls every listener once.
pub(super) fn tell(shell: &Shell) {
    let listeners = shell.listeners.borrow().clone();
    for listener in &*listeners {
        listener.owner.with(|| (listener.run.borrow_mut())());
    }
}
