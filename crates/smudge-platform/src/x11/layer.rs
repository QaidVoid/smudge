//! The surfaces of a desktop shell, such as a bar.
//!
//! The window manager keeps the lower layers in order by the type of each window, and
//! leaves the space that a property names free. No window manager handles an overlay.
//! The backend works out the place of each surface, and works it out again when a
//! monitor or the space that others reserve changes.

use std::time::Duration;

use dpi::{PhysicalPosition, PhysicalSize};
use smudge_core::diagnostics::warn;
use smudge_core::geometry::Size;
use smudge_core::style::Edges;
use smudge_core::window::{
    ExclusiveZone, KeyboardInteractivity, LayerAttributes, OutputId, ShellLayer, SurfaceRole,
};
use web_time::Instant;
use x11rb::NONE;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, DeviceType, GrabOwner};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConfigureWindowAux, ConnectionExt as _, GrabMode, GrabStatus, InputFocus,
    PropMode, Window,
};
use x11rb::wrapper::ConnectionExt as _;

use super::popup::Put;
use super::{Shell, Shown, input};
use crate::backend::monitors::Monitor;

/// How long to wait before the keyboard is asked for again, which another program has.
const AGAIN: Duration = Duration::from_millis(50);

/// How long another program can have the keyboard, as one does that started this one by a
/// shortcut, before the surface only takes the focus.
const PATIENCE: Duration = Duration::from_secs(1);

/// The longest side of a window.
const LONGEST: i32 = 32767;

/// Stands for all virtual desktops.
const EVERYWHERE: u32 = u32::MAX;

/// A part of the desktop in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

impl Area {
    fn of(monitor: &Monitor) -> Area {
        let (corner, size) = (monitor.corner, monitor.size);
        let far = |from: i32, length: u32| from.saturating_add_unsigned(length);
        Area {
            left: corner.x,
            top: corner.y,
            right: far(corner.x, size.width),
            bottom: far(corner.y, size.height),
        }
    }

    /// Returns what this area and `other` share, if they do.
    fn shared(self, other: Area) -> Option<Area> {
        let shared = Area {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (shared.left < shared.right && shared.top < shared.bottom).then_some(shared)
    }
}

/// An edge of a monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// Returns `length` logical pixels in physical ones.
fn whole(length: f32, scale: f32) -> i32 {
    (length * scale).round() as i32
}

/// Returns where a surface of the logical `size` sits in the `room` of its monitor.
pub(super) fn seat(layer: &LayerAttributes, size: Size, room: Area, scale: f32) -> Area {
    let along = |start: i32, end: i32, sticks: (bool, bool), margin: (f32, f32), own: f32| {
        let own = whole(own, scale).clamp(1, LONGEST);
        let from = start.saturating_add(whole(margin.0, scale));
        let to = end.saturating_sub(whole(margin.1, scale));
        match sticks {
            (true, true) => {
                let length = to.saturating_sub(from).clamp(1, LONGEST);
                (from, from.saturating_add(length))
            }
            (true, false) => (from, from.saturating_add(own)),
            (false, true) => (to.saturating_sub(own), to),
            (false, false) => {
                let from =
                    start.saturating_add((end.saturating_sub(start).saturating_sub(own)) / 2);
                (from, from.saturating_add(own))
            }
        }
    };
    let Edges {
        top,
        right,
        bottom,
        left,
    } = layer.anchor;
    let margin = layer.margin;
    let (across, down) = (
        along(
            room.left,
            room.right,
            (left, right),
            (margin.left, margin.right),
            size.width,
        ),
        along(
            room.top,
            room.bottom,
            (top, bottom),
            (margin.top, margin.bottom),
            size.height,
        ),
    );
    Area {
        left: across.0,
        top: down.0,
        right: across.1,
        bottom: down.1,
    }
}

/// Returns the edge that `layer` reserves space at, and how deep that space is when the
/// surface has this `seat`. A surface reserves some only at the one edge it is docked to.
pub(super) fn reserved(layer: &LayerAttributes, seat: Area, scale: f32) -> Option<(Edge, i32)> {
    let Edges {
        top,
        right,
        bottom,
        left,
    } = layer.anchor;
    let (edge, thick, margin) = if top != bottom && left == right {
        let thick = seat.bottom - seat.top;
        if top {
            (Edge::Top, thick, layer.margin.top)
        } else {
            (Edge::Bottom, thick, layer.margin.bottom)
        }
    } else if left != right && top == bottom {
        let thick = seat.right - seat.left;
        if left {
            (Edge::Left, thick, layer.margin.left)
        } else {
            (Edge::Right, thick, layer.margin.right)
        }
    } else {
        return None;
    };
    let length = match layer.exclusive_zone {
        ExclusiveZone::Auto => thick,
        ExclusiveZone::Pixels(length) => whole(length as f32, scale),
        _ => return None,
    };
    let depth = length.saturating_add(whole(margin, scale));
    (length > 0 && depth > 0).then_some((edge, depth))
}

/// Returns what tells the window manager to leave `depth` pixels at `edge` of `monitor`
/// free, on a desktop of `size` pixels.
///
/// Such a space counts from the edge of the whole desktop. Where that would take room
/// from one of the `others`, there is no way to say it.
pub(super) fn strut(
    (edge, depth): (Edge, i32),
    monitor: Area,
    others: impl IntoIterator<Item = Area>,
    size: (i32, i32),
) -> Option<[u32; 12]> {
    let mut band = monitor;
    let (number, length, from, to) = match edge {
        Edge::Left => {
            (band.left, band.right) = (0, monitor.left.saturating_add(depth));
            (0, band.right, monitor.top, monitor.bottom)
        }
        Edge::Right => {
            (band.left, band.right) = (monitor.right.saturating_sub(depth), size.0);
            (1, size.0 - band.left, monitor.top, monitor.bottom)
        }
        Edge::Top => {
            (band.top, band.bottom) = (0, monitor.top.saturating_add(depth));
            (2, band.bottom, monitor.left, monitor.right)
        }
        Edge::Bottom => {
            (band.top, band.bottom) = (monitor.bottom.saturating_sub(depth), size.1);
            (3, size.1 - band.top, monitor.left, monitor.right)
        }
    };
    let mut others = others.into_iter();
    if length <= 0 || others.any(|other| band.shared(other).is_some()) {
        return None;
    }
    let mut numbers = [0; 12];
    numbers[number] = length.cast_unsigned();
    numbers[4 + 2 * number] = from.max(0).cast_unsigned();
    numbers[5 + 2 * number] = (to - 1).max(0).cast_unsigned();
    Some(numbers)
}

/// The keyboard, while a surface takes it from every window.
#[derive(Default)]
pub(super) struct Keys {
    /// The window that takes it, and since when it tries to.
    wanted: Option<(Window, Instant)>,
    /// The keyboard that it has.
    held: Option<u16>,
    /// When to ask again.
    next: Option<Instant>,
}

impl Shown {
    /// Returns how the window sits on its monitor, if it is a surface of a desktop shell.
    pub(super) fn layer(&self) -> Option<LayerAttributes> {
        match &self.attributes.borrow().role {
            SurfaceRole::Layer(layer) => Some(layer.clone()),
            _ => None,
        }
    }

    /// Returns whether the window is a surface of a desktop shell.
    pub(super) fn is_layer(&self) -> bool {
        matches!(self.attributes.borrow().role, SurfaceRole::Layer(_))
    }

    /// Returns the monitor that the surface opens on: the one that the app names, or the
    /// one with the pointer.
    pub(super) fn first_monitor(&self) -> Option<OutputId> {
        let before = self.on.get().filter(|_| self.reopens.take());
        let monitors = self.shell.monitors.borrow();
        let named = self.attributes.borrow().output;
        let mut named = [before, named].into_iter().flatten();
        let named = named.find(|output| monitors.find(*output).is_some());
        named
            .or_else(|| {
                let connection = &self.shell.connection;
                let pointer = connection.query_pointer(self.shell.root).ok()?;
                let pointer = pointer.reply().ok()?;
                let at = PhysicalPosition::new(pointer.root_x.into(), pointer.root_y.into());
                monitors.under(at, PhysicalSize::new(1, 1))
            })
            .or_else(|| monitors.outputs().first().map(|output| output.id))
    }

    /// Returns where the surface that sits like `layer` is on its monitor.
    pub(super) fn seat(&self, layer: &LayerAttributes) -> Put {
        let shell = &self.shell;
        let scale = shell.scale_on(self.on.get());
        let mut room = self.monitor_area();
        if layer.exclusive_zone == ExclusiveZone::None
            && let Some(free) = shell.work_area().and_then(|free| room.shared(free))
        {
            room = free;
        }
        let area = seat(layer, self.attributes.borrow().size, room, scale);
        let long = |from: i32, to: i32| to.saturating_sub(from).clamp(1, LONGEST).cast_unsigned();
        Put {
            corner: (area.left, area.top),
            size: (long(area.left, area.right), long(area.top, area.bottom)),
            scale,
        }
    }

    /// Returns the monitor of the surface, or the whole desktop where the server names
    /// none.
    fn monitor_area(&self) -> Area {
        let monitors = self.shell.monitors.borrow();
        let found = self.on.get().and_then(|on| monitors.find(on));
        found.map_or_else(
            || {
                let (right, bottom) = self.shell.desktop_size();
                Area {
                    left: 0,
                    top: 0,
                    right,
                    bottom,
                }
            },
            |(_, monitor)| Area::of(monitor),
        )
    }

    /// Tells the window manager of the space that the surface at `put` reserves.
    pub(super) fn tell_strut(&self, window: Window, layer: &LayerAttributes, put: Put) {
        let shell = &self.shell;
        let far = |from: i32, length: u32| from.saturating_add_unsigned(length);
        let seat = Area {
            left: put.corner.0,
            top: put.corner.1,
            right: far(put.corner.0, put.size.0),
            bottom: far(put.corner.1, put.size.1),
        };
        let reserved = reserved(layer, seat, put.scale);
        let numbers = reserved.and_then(|reserved| {
            if layer.layer == ShellLayer::Overlay {
                shell.excuse("a surface on the overlay layer reserves no space on X11");
                return None;
            }
            let on = self.on.get();
            let monitors = shell.monitors.borrow();
            let others = monitors.outputs().into_iter();
            let others = others.filter(|other| Some(other.id) != on);
            let others = others.filter_map(|other| Some(Area::of(monitors.find(other.id)?.1)));
            let numbers = strut(reserved, self.monitor_area(), others, shell.desktop_size());
            if numbers.is_none() {
                shell.excuse(
                    "a surface reserves no space at an edge between two monitors, \
                     because X11 counts it from the edge of the whole desktop",
                );
            }
            numbers
        });
        let connection = &shell.connection;
        let (whole, plain) = (shell.atoms._NET_WM_STRUT_PARTIAL, shell.atoms._NET_WM_STRUT);
        if let Some(numbers) = numbers {
            for (name, numbers) in [(whole, &numbers[..]), (plain, &numbers[..4])] {
                let (mode, kind) = (PropMode::REPLACE, AtomEnum::CARDINAL);
                let _ = connection.change_property32(mode, window, name, kind, numbers);
            }
        } else {
            for name in [whole, plain] {
                let _ = connection.delete_property(window, name);
            }
        }
    }

    /// Tells the window manager that the surface is on every virtual desktop.
    pub(super) fn tell_everywhere(&self, window: Window) {
        let (name, kind) = (self.shell.atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL);
        let mode = PropMode::REPLACE;
        let connection = &self.shell.connection;
        let _ = connection.change_property32(mode, window, name, kind, &[EVERYWHERE]);
    }

    /// Returns what the window manager keeps the surface in order by.
    pub(super) fn layer_type(&self, layer: &LayerAttributes) -> Atom {
        let atoms = &self.shell.atoms;
        match layer.layer {
            ShellLayer::Background => atoms._NET_WM_WINDOW_TYPE_DESKTOP,
            ShellLayer::Bottom | ShellLayer::Top => atoms._NET_WM_WINDOW_TYPE_DOCK,
            ShellLayer::Overlay if layer.keyboard == KeyboardInteractivity::None => {
                atoms._NET_WM_WINDOW_TYPE_NOTIFICATION
            }
            ShellLayer::Overlay => atoms._NET_WM_WINDOW_TYPE_NORMAL,
        }
    }

    /// Puts the surface where it belongs now, if it is not there. One whose monitor is
    /// gone closes.
    pub(super) fn arrange(&self, window: Window) {
        let Some(layer) = self.layer() else {
            return;
        };
        let monitors = self.shell.monitors.borrow();
        let is_gone = self.on.get().is_some_and(|on| monitors.find(on).is_none());
        drop(monitors);
        if is_gone {
            return self.close();
        }
        let put = self.seat(&layer);
        self.tell_strut(window, &layer, put);
        if self.seated.replace(Some(put)) == Some(put) {
            return;
        }
        if self.scale.replace(put.scale) != put.scale {
            self.outdated.set(true);
            self.tell_region(window);
        }
        self.tell_limits(window, put.size);
        let place = ConfigureWindowAux::new()
            .x(put.corner.0)
            .y(put.corner.1)
            .width(put.size.0)
            .height(put.size.1);
        let _ = self.shell.connection.configure_window(window, &place);
    }

    /// Follows that the app changed how the surface sits, which was like `before`.
    ///
    /// Nobody can hand a window over to the window manager while it shows, and few window
    /// managers follow another type, so another layer opens the window again.
    pub(super) fn sit(&self, window: Window, before: &LayerAttributes) {
        let Some(layer) = self.layer() else {
            return;
        };
        if self.layer_type(before) != self.layer_type(&layer) || before.layer != layer.layer {
            self.reopens.set(true);
            return;
        }
        self.tell_class(window);
        self.tell_keyboard(window);
        self.arrange(window);
    }

    /// Returns whether the surface takes the keyboard from every window while it shows.
    fn takes_keys(&self) -> bool {
        let attributes = self.attributes.borrow();
        matches!(&attributes.role, SurfaceRole::Layer(layer)
            if layer.keyboard == KeyboardInteractivity::Exclusive
                && layer.layer >= ShellLayer::Top)
    }

    /// Returns whether a window manager may give the keyboard to the window.
    pub(super) fn accepts_keys(&self) -> bool {
        let attributes = self.attributes.borrow();
        !matches!(&attributes.role, SurfaceRole::Layer(layer)
            if layer.keyboard == KeyboardInteractivity::None)
    }

    /// Takes the keyboard for a surface that was pressed. Window managers leave it where
    /// it is for one.
    pub(super) fn pressed(&self) {
        if self.is_layer() && self.accepts_keys() && !self.takes_keys() {
            self.take_focus();
        }
    }

    fn take_focus(&self) {
        if let Some(window) = self.id() {
            let (connection, time) = (&self.shell.connection, self.shell.time.get());
            let _ = connection.set_input_focus(InputFocus::PARENT, window, time);
        }
    }
}

impl Shell {
    /// Says `why` something is another way than the app wants it, once.
    pub(super) fn excuse(&self, why: &'static str) {
        let mut excuses = self.excuses.borrow_mut();
        if !excuses.contains(&why) {
            excuses.push(why);
            warn(why);
        }
    }

    /// Returns the size of the whole desktop in pixels.
    fn desktop_size(&self) -> (i32, i32) {
        let size = self.connection.get_geometry(self.root);
        let size = size.ok().and_then(|size| size.reply().ok());
        size.map_or((LONGEST, LONGEST), |size| {
            (size.width.into(), size.height.into())
        })
    }

    /// Returns the part of the desktop that the window manager leaves to the windows.
    fn work_area(&self) -> Option<Area> {
        let atoms = &self.atoms;
        let ask = |name: Atom, from: u32, length: u32| {
            let kind = AtomEnum::CARDINAL;
            let connection = &self.connection;
            let sent = connection.get_property(false, self.root, name, kind, from, length);
            let numbers = sent.ok()?.reply().ok()?;
            Some(numbers.value32()?.collect::<Vec<_>>())
        };
        let desktop = ask(atoms._NET_CURRENT_DESKTOP, 0, 1)?.first().copied();
        let from = desktop.unwrap_or(0).checked_mul(4)?;
        let numbers = ask(atoms._NET_WORKAREA, from, 4)?;
        let [left, top, width, height] = numbers[..] else {
            return None;
        };
        let (left, top) = (left.cast_signed(), top.cast_signed());
        Some(Area {
            left,
            top,
            right: left.saturating_add_unsigned(width),
            bottom: top.saturating_add_unsigned(height),
        })
    }

    /// Returns the window that takes the keyboard from all others: the surface below the
    /// open menus, which hangs off no window that could have it, or the highest surface
    /// that asks for it.
    fn taker(&self) -> Option<Window> {
        if let Some(mut below) = self.last_menu() {
            while let Some(parent) = below.parent.upgrade().filter(|_| below.popup.is_some()) {
                below = parent;
            }
            if below.is_layer() {
                return below.id();
            }
        }
        let windows = self.windows.borrow();
        let each = windows.iter().filter_map(|window| window.upgrade());
        let each = each.filter(|window| window.takes_keys() && window.seen.get());
        let highest = each.max_by_key(|window| window.layer().map(|layer| layer.layer));
        highest?.id()
    }

    /// Returns whether `window` has the keyboard, whatever the others hear.
    pub(super) fn keeps_keys(&self, window: Window) -> bool {
        let keys = self.keys.borrow();
        keys.held.is_some() && keys.wanted.is_some_and(|(wanted, _)| wanted == window)
    }

    /// Returns when to ask for the keyboard again.
    pub(super) fn next_keys(&self) -> Option<Instant> {
        self.keys.borrow().next
    }

    /// Gives the keyboard to the surface that takes it from all others, and lets go of it
    /// once there is none.
    pub(super) fn follow_keys(&self) {
        let taker = self.taker();
        let now = Instant::now();
        let mut keys = self.keys.borrow_mut();
        let before = keys.wanted.map(|(window, _)| window);
        if taker == before && keys.next.is_none_or(|next| next > now) {
            return;
        }
        let Some(window) = taker else {
            if let Some(keyboard) = keys.held {
                let _ = self
                    .connection
                    .xinput_xi_ungrab_device(x11rb::CURRENT_TIME, keyboard);
            }
            *keys = Keys::default();
            return;
        };
        if taker != before {
            keys.wanted = Some((window, now));
        }
        keys.next = None;
        let kept = self.grab_keys(window);
        if kept.is_some() {
            keys.held = kept;
            return;
        }
        let since = keys.wanted.map_or(now, |(_, since)| since);
        if now.saturating_duration_since(since) < PATIENCE {
            keys.next = Some(now + AGAIN);
            return;
        }
        drop(keys);
        self.excuse("a surface shares the keyboard, because another program keeps it");
        if let Some(shown) = self.window(window) {
            shown.take_focus();
        }
    }

    /// Asks for the keyboard for `window`, and returns which one it got.
    fn grab_keys(&self, window: Window) -> Option<u16> {
        let connection = &self.connection;
        let devices = connection.xinput_xi_query_device(Device::ALL_MASTER).ok()?;
        let pointer = connection.xinput_xi_get_client_pointer(NONE).ok()?;
        let (devices, pointer) = (devices.reply().ok()?.infos, pointer.reply().ok()?.deviceid);
        let mut devices = devices.into_iter();
        let keyboard = devices.find(|device| {
            device.type_ == DeviceType::MASTER_KEYBOARD && device.attachment == pointer
        })?;
        let mode = GrabMode::ASYNC;
        let grab = connection.xinput_xi_grab_device(
            window,
            x11rb::CURRENT_TIME,
            NONE,
            keyboard.deviceid,
            mode,
            mode,
            GrabOwner::OWNER,
            &[input::typing().into()],
        );
        let grab = grab.ok()?.reply().ok()?;
        (grab.status == GrabStatus::SUCCESS).then_some(keyboard.deviceid)
    }
}

#[cfg(test)]
#[path = "layer_tests.rs"]
mod tests;
