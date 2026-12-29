//! The lock that keeps the pointer of each seat in place while an app follows how
//! the mouse moves.

use std::cell::Cell;

use smudge_core::diagnostics::warn;
use smudge_core::input::InputEvent;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_locked_pointer_v1::{
    self, ZwpLockedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::{
    Lifetime, ZwpPointerConstraintsV1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{
    self, ZwpRelativePointerV1,
};

use super::State;
use super::pointer::{Seats, point};
use super::window::Shown;

/// What locks pointers, as far as the compositor can.
pub(super) struct PointerLocks {
    constraints: Option<ZwpPointerConstraintsV1>,
    motions: Option<ZwpRelativePointerManagerV1>,
    /// Whether the app heard what is missing.
    told: Cell<bool>,
}

/// The lock of a pointer on a window, which the compositor grants, takes away and
/// gives back as it likes.
pub(super) struct PointerLock {
    /// The window that the pointer stays on.
    pub(super) window: u64,
    object: ZwpLockedPointerV1,
    motion: Option<ZwpRelativePointerV1>,
    /// Whether the compositor keeps the pointer in place now.
    pub(super) holds: bool,
}

impl Drop for PointerLock {
    fn drop(&mut self) {
        self.object.destroy();
        if let Some(motion) = &self.motion {
            motion.destroy();
        }
    }
}

impl PointerLocks {
    /// Binds what the compositor offers of it.
    pub(super) fn new(globals: &GlobalList, queue: &QueueHandle<State>) -> PointerLocks {
        PointerLocks {
            constraints: globals.bind(queue, 1..=1, ()).ok(),
            motions: globals.bind(queue, 1..=1, ()).ok(),
            told: Cell::new(false),
        }
    }

    /// Asks the compositor to lock `pointer`, which belongs to the seat `global`, on
    /// `window`, which events call `key`.
    fn lock(
        &self,
        pointer: &WlPointer,
        window: &Shown,
        key: u64,
        global: u32,
    ) -> Option<PointerLock> {
        let missing = match (&self.constraints, &self.motions) {
            (None, _) => Some("the compositor cannot lock the pointer"),
            (_, None) => Some("the compositor does not tell how a locked pointer moves"),
            _ => None,
        };
        if let Some(missing) = missing.filter(|_| !self.told.replace(true)) {
            warn(missing);
        }
        let surface = window.surface()?;
        let queue = &window.shell.queue;
        let lifetime = Lifetime::Persistent;
        let object = self
            .constraints
            .as_ref()?
            .lock_pointer(&surface, pointer, None, lifetime, queue, global);
        let motions = self.motions.as_ref();
        Some(PointerLock {
            window: key,
            object,
            motion: motions.map(|all| all.get_relative_pointer(pointer, queue, global)),
            holds: false,
        })
    }
}

impl Seats {
    /// Locks every pointer over `window`, which events call `key`, if the window
    /// wants that, and lets go of the ones that are locked on it otherwise.
    pub(super) fn follow_pointer_lock(&mut self, key: u64, window: &Shown) {
        let mut is_free = false;
        for seat in &mut self.seats {
            let Some(mouse) = &mut seat.mouse else {
                continue;
            };
            let locked = mouse.lock.as_ref().is_some_and(|lock| lock.window == key);
            let over = mouse.over == Some(key);
            if window.locks_pointer.get() {
                if over && !locked {
                    let locks = &window.shell.pointer_locks;
                    mouse.lock = None;
                    mouse.lock = locks.lock(&mouse.pointer, window, key, seat.global);
                }
            } else if locked {
                mouse.lock = None;
                is_free |= over;
            }
        }
        if is_free {
            (window.shell.show_cursor)(self, key, window);
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, u32> for State {
    fn event(
        state: &mut Self,
        object: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let holds = matches!(event, zwp_locked_pointer_v1::Event::Locked);
        let mut seats = state.0.seats.borrow_mut();
        let Some(mouse) = seats.mouse(*global) else {
            return;
        };
        let lock = mouse.lock.as_mut();
        let Some(lock) = lock.filter(|lock| lock.object == *object) else {
            return;
        };
        lock.holds = holds;
        let window = Some(lock.window).filter(|key| mouse.over == Some(*key));
        if let Some((key, window)) = window.and_then(|key| Some((key, state.0.window(key)?))) {
            (state.0.show_cursor)(&mut seats, key, &window);
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, u32> for State {
    fn event(
        state: &mut Self,
        object: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwp_relative_pointer_v1::Event::RelativeMotion {
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        else {
            return;
        };
        let mut seats = state.0.seats.borrow_mut();
        let lock = seats.mouse(*global).and_then(|mouse| mouse.lock.as_ref());
        let lock = lock.filter(|lock| lock.holds && lock.motion.as_ref() == Some(object));
        if let Some(window) = lock.map(|lock| lock.window) {
            let delta = point(dx_unaccel, dy_unaccel);
            seats.hear(window, InputEvent::PointerMotion { delta });
        }
    }
}
