//! The windows of other apps, by the protocol
//! `wlr-foreign-toplevel-management-unstable-v1`.

use std::cell::RefCell;
use std::rc::Rc;

use smudge::prelude::*;
use smudge::window::wayland::{self, wayland_client};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};

/// The windows of all apps with their titles, and the seat that activates them.
pub struct Taskbar {
    pub windows: RwSignal<Vec<(Handle, String)>>,
    pub seat: WlSeat,
}

/// Follows the windows until the scope of the calling code ends. Returns `None`
/// where the compositor does not tell them.
pub fn follow_windows() -> Option<Taskbar> {
    let connection = wayland::connection()?;
    let (globals, queue) = registry_queue_init::<Windows>(&connection).ok()?;
    let manager: Manager = globals.bind(&queue.handle(), 1..=3, ()).ok()?;
    let seat: WlSeat = globals.bind(&queue.handle(), 5..=9, ()).ok()?;
    let windows = RwSignal::new(Vec::new());
    let taskbar = Taskbar {
        windows: windows.clone(),
        seat: seat.clone(),
    };
    let state = Rc::new(RefCell::new((queue, Windows::default())));
    let events = Rc::clone(&state);
    wayland::on_events(move || {
        let (queue, open) = &mut *events.borrow_mut();
        if queue.dispatch_pending(open).is_ok_and(|events| events > 0) {
            windows.set(open.told());
        }
    });
    Owner::on_cleanup(move || {
        let (queue, open) = &mut *state.borrow_mut();
        manager.stop();
        // Windows may still come until the compositor has heard of it.
        let _ = queue.roundtrip(open);
        for window in &open.0 {
            window.handle.destroy();
        }
        seat.release();
        let _ = queue.flush();
    });
    Some(taskbar)
}

/// A window, whose title counts once the compositor said that this was all.
struct Window {
    handle: Handle,
    title: String,
    told: Option<String>,
}

#[derive(Default)]
struct Windows(Vec<Window>);

impl Windows {
    fn told(&self) -> Vec<(Handle, String)> {
        let each = self.0.iter();
        each.filter_map(|window| Some((window.handle.clone(), window.told.clone()?)))
            .collect()
    }
}

impl Dispatch<Manager, ()> for Windows {
    fn event(
        windows: &mut Self,
        _: &Manager,
        event: manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            windows.0.push(Window {
                handle: toplevel,
                title: String::new(),
                told: None,
            });
        }
    }

    event_created_child!(Windows, Manager, [
        manager::EVT_TOPLEVEL_OPCODE => (Handle, ()),
    ]);
}

impl Dispatch<Handle, ()> for Windows {
    fn event(
        windows: &mut Self,
        handle: &Handle,
        event: handle::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut each = windows.0.iter_mut();
        let Some(window) = each.find(|window| window.handle == *handle) else {
            return;
        };
        match event {
            handle::Event::Title { title } => window.title = title,
            handle::Event::Done => window.told = Some(window.title.clone()),
            handle::Event::Closed => {
                windows.0.retain(|window| window.handle != *handle);
                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Windows {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Windows: ignore WlSeat);
