//! Asking the person for a permission, such as the camera.
//!
//! The app names the permission, and `Cargo.toml` puts it into the manifest.
//! `smudge::permissions` holds the same functions for every system.
//!
//! Java knows only what Android says at the moment. What that means, and which
//! request comes next, is decided here.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::{Rc, Weak};

use smudge_core::reactive::{
    Owner, Read, ReadSignal, RenderEffect, Set, WeakOwner, WriteSignal, provide_context,
    signal_local,
};
use smudge_core::window::{self, Activity};
use smudge_platform::permissions::{Permission, PermissionState};

use crate::bridge::{Bridge, Reply, bridge};

/// What an event of Java tells: how things stand, what became of a dialog, or
/// that the request is over without an answer.
const LOOKED: u8 = 0;
const ANSWERED: u8 = 1;
const ENDED: u8 = 2;

const GRANTED: u8 = 1;
/// The manifest has the permission.
const DECLARED: u8 = 2;
/// Whoever manages the device forbids it.
const POLICY: u8 = 4;
/// Android advises to explain the request, which it does after a no that is
/// not the last one.
const EXPLAIN: u8 = 8;
/// There is no dialog for it, and only the settings change it.
const SETTINGS: u8 = 16;
/// The person cannot dismiss the dialog of this Android version.
const STAYS: u8 = 32;
/// Android advised to explain the request once, and the app has not had the
/// permission since. So the person said no at least once.
const NOTED: u8 = 64;

/// Returns what the person has said about `permission`, as a signal that
/// follows it.
///
/// It is read again each time the app comes to the front, because the person
/// can change it in the system's settings, and because a permission that was
/// given only for this time ends by itself. Android ends the process of an app
/// that loses a permission, so then the next start reads it.
///
/// The first call for a permission returns
/// `Denied { can_ask_again: true }` until Android has answered, which is right
/// after the event that the app handles now. So it is while no app runs.
///
/// Android does not say that a denial is final. `can_ask_again` turns `false`
/// when a request was refused for good, and `true` again when the app returns
/// from the background, because the person may have changed it there. The next
/// request then finds out without a dialog.
///
/// A permission that the manifest lacks is always
/// `Denied { can_ask_again: false }`, and Android's log says which line
/// `Cargo.toml` needs.
pub fn state(permission: Permission) -> ReadSignal<PermissionState> {
    let Some((permissions, _)) = Permissions::here() else {
        return signal_local(UNKNOWN).0;
    };
    let names = permission.android_names();
    if let Some((state, _)) = permissions.states.borrow().get(names) {
        return state.clone();
    }
    let signals = permissions.at_root(|| signal_local(UNKNOWN));
    let (state, write) = signals.unwrap_or_else(|| signal_local(UNKNOWN));
    let mut states = permissions.states.borrow_mut();
    states.insert(String::from(names), (state.clone(), write));
    drop(states);
    permissions.call("look", 0, names, |_| {});
    state
}

/// Asks the person for `permission`, and calls `on_result` once with the answer.
///
/// `on_result` runs later in the scope that asked, and goes away with it. The
/// dialog can outlive that, and [`state`] then follows the answer. While no app
/// runs on this thread there is no scope and no window to ask in, so
/// `on_result` gets [`PermissionState::Cancelled`] before this returns.
///
/// - When the app has the permission already, or can never get it, the answer
///   comes at once and without a dialog.
/// - Android shows one dialog at a time, so other requests wait for theirs.
///   Requests for the same permission share one dialog, and each gets the
///   answer.
/// - A dialog that the person dismisses gives [`PermissionState::Cancelled`],
///   and so does a window that goes away. A window that Android makes anew keeps
///   the dialog, and the answer arrives.
/// - After a denial that is the last one, a request gives
///   `Denied { can_ask_again: false }` without a dialog. Offer
///   [`open_settings`] then.
/// - A permission that the manifest lacks gives the same, and Android's log says
///   which line `Cargo.toml` needs. A debug build says so at each request.
///
/// # Limits
///
/// Android answers a dialog that was dismissed and a request that it refused
/// without a dialog in the same way. Smudge tells them apart by a note that the
/// person said no before, which it keeps on the phone and outside of backups.
/// One case stays wrong. When a person refused for good, chooses to be asked
/// every time in the settings, and then dismisses the dialog, the answer is
/// `Denied { can_ask_again: false }`, although a dialog can come again. So an app
/// may ask again whenever the person presses the button for it.
pub fn request(permission: Permission, on_result: impl FnOnce(PermissionState) + 'static) {
    let Some((permissions, owner)) = Permissions::here() else {
        return on_result(PermissionState::Cancelled);
    };
    let number = permissions.last.get().wrapping_add(1).max(1);
    permissions.last.set(number);
    let weak = Rc::downgrade(&permissions);
    let scope = owner.child();
    scope.with(|| Owner::on_cleanup(move || Permissions::forget(&weak, number)));
    let mut asks = permissions.asks.borrow_mut();
    asks.push_back(Ask {
        number,
        names: String::from(permission.android_names()),
        before: 0,
        owner: owner.downgrade(),
        done: Some(Box::new(on_result)),
        _scope: scope,
    });
    let first = asks.len() == 1;
    drop(asks);
    if first {
        permissions.begin();
    }
}

/// Shows the app's page in Android's settings, where the person can change each
/// answer. The app learns the change through [`state`] when it is back.
pub fn open_settings() {
    if let Some((permissions, _)) = Permissions::here() {
        permissions.refused.borrow_mut().clear();
        permissions.call("settings", 0, "", |_| {});
    }
}

/// How things stand before Android has said anything.
const UNKNOWN: PermissionState = PermissionState::Denied {
    can_ask_again: true,
};

const FOR_GOOD: PermissionState = PermissionState::Denied {
    can_ask_again: false,
};

/// A request that has no answer yet.
struct Ask {
    number: i32,
    names: String,
    /// What Android knew before the dialog.
    before: u8,
    owner: WeakOwner,
    /// None once the scope that asked is gone.
    done: Option<Box<dyn FnOnce(PermissionState)>>,
    /// Ends with the scope that asked or with the request, and then forgets it.
    _scope: Owner,
}

type Signals = (ReadSignal<PermissionState>, WriteSignal<PermissionState>);

/// The permissions of the app that runs, which its root scope owns.
struct Permissions {
    bridge: Bridge,
    root: WeakOwner,
    /// By the names that Android gives.
    states: RefCell<BTreeMap<String, Signals>>,
    /// The first one is with Android. It always ends: with an answer, with a
    /// call that fails, or with the activity that asked.
    asks: RefCell<VecDeque<Ask>>,
    /// What Android refused for good since the app was in the background last.
    refused: RefCell<BTreeSet<String>>,
    last: Cell<i32>,
}

impl Permissions {
    /// Returns those of the current app and the scope that asks, and starts to
    /// follow Android at the first use.
    fn here() -> Option<(Rc<Permissions>, Owner)> {
        let (owner, root) = Owner::app_scope()?;
        if let Some(permissions) = root.local_context::<Rc<Permissions>>() {
            return Some((permissions, owner));
        }
        let permissions = root.with(|| {
            let permissions = Rc::new(Permissions {
                bridge: bridge("dev.smudge.Permissions"),
                root: root.downgrade(),
                states: RefCell::default(),
                asks: RefCell::default(),
                refused: RefCell::default(),
                last: Cell::new(0),
            });
            provide_context(Rc::clone(&permissions));
            let heard = Rc::downgrade(&permissions);
            permissions.bridge.on_event(move |event| {
                if let Some(permissions) = heard.upgrade() {
                    permissions.hear(event);
                }
            });
            let followed = Rc::downgrade(&permissions);
            RenderEffect::new(move || {
                let Some(permissions) = followed.upgrade() else {
                    return;
                };
                match window::activity() {
                    Activity::Active => permissions.look(),
                    Activity::Stopped => permissions.refused.borrow_mut().clear(),
                    _ => {}
                }
            });
            permissions
        });
        Some((permissions, owner))
    }

    fn at_root<T>(&self, run: impl FnOnce() -> T) -> Option<T> {
        self.root.with(run)
    }

    /// Reads every permission again that the app follows.
    fn look(&self) {
        for names in self.states.borrow().keys() {
            self.call("look", 0, names, |_| {});
        }
    }

    /// Calls Java from the root scope, because a request goes on when the scope
    /// that made it is gone.
    fn call(&self, method: &str, number: i32, names: &str, on_reply: impl FnOnce(Reply) + 'static) {
        let message = [&number.to_be_bytes(), names.as_bytes()].concat();
        self.at_root(|| self.bridge.call(method, &message, on_reply));
    }

    /// Goes one step on with the first request. It ends without a choice when
    /// there is no activity to ask in.
    fn step(self: &Rc<Self>, method: &str) {
        let asks = self.asks.borrow();
        let Some(Ask { number, names, .. }) = asks.front() else {
            return;
        };
        let (weak, number, names) = (Rc::downgrade(self), *number, names.clone());
        drop(asks);
        self.call(method, number, &names, move |reply| {
            if let Some(permissions) = weak.upgrade()
                && !matches!(reply, Reply::Ok(_))
                && permissions.is_first(number)
            {
                permissions.finish(PermissionState::Cancelled);
            }
        });
    }

    /// Looks first, because a request can need no dialog.
    fn begin(self: &Rc<Self>) {
        self.step("look");
    }

    fn is_first(&self, number: i32) -> bool {
        let asks = self.asks.borrow();
        asks.front().is_some_and(|ask| ask.number == number)
    }

    fn hear(self: &Rc<Self>, event: &[u8]) {
        let Some((&[a, b, c, d, kind, facts], names)) = event.split_first_chunk() else {
            return;
        };
        let names = String::from_utf8_lossy(names);
        let is_first = self.is_first(i32::from_be_bytes([a, b, c, d]));
        let answer = match (kind, settled(facts)) {
            (_, Some(state)) => Some(state),
            (LOOKED, None) => None,
            (ANSWERED, None) if is_first => Some(self.chosen(facts)),
            (ANSWERED | ENDED, None) => Some(PermissionState::Cancelled),
            _ => return,
        };
        if answer == Some(FOR_GOOD) {
            let mut refused = self.refused.borrow_mut();
            refused.insert(String::from(first_name(&names)));
        }
        self.write(&names, facts);
        match answer {
            _ if !is_first => {}
            Some(state) => self.finish(state),
            None => {
                if let Some(ask) = self.asks.borrow_mut().front_mut() {
                    ask.before = facts;
                }
                self.step("ask");
            }
        }
    }

    /// Returns what the person chose in the dialog of the first request, or that
    /// there was none. Android's advice is what changes with a no.
    fn chosen(&self, facts: u8) -> PermissionState {
        let before = self.asks.borrow().front().map_or(0, |ask| ask.before);
        match (before & EXPLAIN != 0, facts & EXPLAIN != 0) {
            (true, false) => FOR_GOOD,
            (false, true) => UNKNOWN,
            (true, true) if facts & STAYS != 0 => UNKNOWN,
            (false, false) if facts & (STAYS | NOTED) != 0 => FOR_GOOD,
            _ => PermissionState::Cancelled,
        }
    }

    fn write(&self, names: &str, facts: u8) {
        let state = settled(facts).unwrap_or_else(|| PermissionState::Denied {
            can_ask_again: facts & EXPLAIN != 0
                || !self.refused.borrow().contains(first_name(names)),
        });
        let signals = self.states.borrow().get(names).cloned();
        if let Some((read, write)) = signals
            && read.read(|old| *old != state)
        {
            write.set(state);
        }
    }

    /// Answers the first request and all others for the same permission, and
    /// goes on with the next one.
    fn finish(self: &Rc<Self>, state: PermissionState) {
        let mut asks = self.asks.borrow_mut();
        let Some(first) = asks.pop_front() else {
            return;
        };
        let name = first_name(&first.names);
        let (same, others): (VecDeque<Ask>, _) = asks
            .drain(..)
            .partition(|ask| first_name(&ask.names) == name);
        *asks = others;
        drop(asks);
        self.begin();
        for ask in std::iter::once(first).chain(same) {
            if let Some(done) = ask.done {
                ask.owner.with(|| done(state));
            }
        }
    }

    /// Lets go of a request whose scope is gone. The first one keeps its place,
    /// because Android still answers it.
    fn forget(permissions: &Weak<Permissions>, number: i32) {
        let gone = permissions.upgrade().and_then(|permissions| {
            let mut asks = permissions.asks.borrow_mut();
            let place = asks.iter().position(|ask| ask.number == number)?;
            if place == 0 {
                Some((asks[0].done.take(), None))
            } else {
                Some((None, asks.remove(place)))
            }
        });
        drop(gone);
    }
}

/// Returns the name that the manifest needs and that tells permissions apart.
fn first_name(names: &str) -> &str {
    names.split('\0').next().unwrap_or(names)
}

/// Returns the state that no dialog can change, if it is one.
fn settled(facts: u8) -> Option<PermissionState> {
    if facts & DECLARED == 0 {
        Some(FOR_GOOD)
    } else if facts & GRANTED != 0 {
        Some(PermissionState::Granted)
    } else if facts & POLICY != 0 {
        Some(PermissionState::Restricted)
    } else if facts & SETTINGS != 0 {
        Some(FOR_GOOD)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "permissions_tests.rs"]
mod tests;
