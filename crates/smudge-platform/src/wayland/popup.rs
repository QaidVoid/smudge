//! The windows that belong to another one, such as a menu of a panel.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use smudge_core::diagnostics::warn;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::style::{Edges, WritingDirection};
use smudge_core::window::{PopupAlign, PopupPlace, PopupSide};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::shell::client::xdg_popup::{self, XdgPopup};
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    self, Anchor, ConstraintAdjustment, Gravity, XdgPositioner,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

use super::outputs::SCALE_STEPS;
use super::pointer::Press;
use super::window::{Configure, Role, Shown, physical};
use super::{Shell, State};

/// The versions of the popups that this module knows.
pub(super) const POPUPS: std::ops::RangeInclusive<u32> = 1..=7;

/// What a window is that belongs to another one.
pub(super) struct Popup {
    place: Cell<PopupPlace>,
    parent: Weak<Shown>,
    /// The room on its monitor that its content was measured for.
    pub(super) room: Cell<Size>,
    /// The size in logical pixels that its content wants, without the shadow.
    wanted: Cell<(u32, u32)>,
    /// The size that the compositor gives with its next `configure`.
    given: Cell<(u32, u32)>,
    /// Its corner beside the parent that the compositor told last, both without
    /// their shadow, until the app hears of it.
    put: Cell<Option<(i32, i32)>>,
    /// Whether the pointer goes through it, as through a tooltip.
    pub(super) is_passed: bool,
    /// What somebody pressed to open it, until it opens.
    press: Cell<Option<Press>>,
    /// Whether it asked for the pointer and the keyboard.
    pub(super) grabs: Cell<bool>,
}

impl Popup {
    /// Describes a popup at `place` beside `parent`, for a content that wants
    /// `size` in this `room`. It opens on the press at hand, if there is one. The
    /// pointer goes through one that `is_passed`.
    pub(super) fn new(
        place: PopupPlace,
        parent: &Rc<Shown>,
        room: Size,
        size: Size,
        is_passed: bool,
    ) -> Popup {
        Popup {
            place: Cell::new(place),
            parent: Rc::downgrade(parent),
            room: Cell::new(room),
            wanted: Cell::new(whole(without(size, place.shadow), parent.scale())),
            given: Cell::default(),
            put: Cell::default(),
            is_passed,
            press: Cell::new(parent.shell.press()),
            grabs: Cell::default(),
        }
    }

    /// Returns whether the popup is a menu, which a press elsewhere closes.
    pub(super) fn is_menu(&self) -> bool {
        self.place.get().grab
    }

    /// Returns whether a press on `window` at `position` hits what the popup
    /// hangs off.
    fn hangs_off(&self, window: &Shown, position: Point) -> bool {
        self.place.get().anchor.contains(position) && std::ptr::eq(self.parent.as_ptr(), window)
    }

    /// Asks for the pointer and the keyboard with the press that opened `popup`
    /// beside `parent`. The protocol ends the connection of an app that does so on
    /// a popup which did not.
    fn grab(&self, popup: &XdgPopup, parent: &Shown) {
        let on_top = parent
            .popup
            .as_ref()
            .is_none_or(|parent| parent.grabs.get());
        let there = |press: &Press| parent.shell.seats.borrow().has(&press.seat);
        match self.press.take().filter(there) {
            Some(_) if !on_top => {
                warn("a menu on a popup without a grab cannot take the keyboard");
            }
            Some(press) if press.used.replace(true) => {
                warn("a menu cannot take the keyboard with the press of another one");
            }
            Some(press) => {
                popup.grab(&press.seat, press.serial);
                self.grabs.set(true);
            }
            None => warn("a menu that opens without a press cannot take the keyboard"),
        }
    }

    /// Returns whether the popup belongs right to `window`.
    pub(super) fn is_beside(&self, window: &Shown) -> bool {
        std::ptr::eq(self.parent.as_ptr(), window)
    }

    /// Returns the window that it belongs to, while that is there.
    pub(super) fn parent(&self) -> Option<Rc<Shown>> {
        self.parent.upgrade()
    }

    /// Returns the corner of its surface on that of its parent, if the compositor
    /// told it since the last call.
    pub(super) fn take_position(&self) -> Option<Point> {
        let [left, top, ..] = self.parent()?.frame();
        let shadow = self.shadow();
        let (x, y) = self.put.take()?;
        Some(Point {
            x: x as f32 + left as f32 - shadow.left as f32,
            y: y as f32 + top as f32 - shadow.top as f32,
        })
    }

    /// Returns the shadow at each edge in whole logical pixels.
    pub(super) fn shadow(&self) -> Edges<u32> {
        edges(self.place.get().shadow)
    }

    /// Returns the size in logical pixels that its content wants, without the
    /// shadow.
    pub(super) fn wanted(&self) -> (u32, u32) {
        self.wanted.get()
    }

    /// Makes `surface` a popup, unless its parent does not show anymore.
    pub(super) fn show(
        &self,
        surface: &WlSurface,
        queue: &QueueHandle<State>,
        key: u64,
    ) -> Option<Role> {
        let parent = self.parent()?;
        let popups = parent.shell.popups.as_ref()?;
        parent.with_role(|role| {
            let (layer, above) = match role {
                Role::Layer { object, .. } => (Some(object), None),
                Role::Popup { object, .. } | Role::Toplevel { object, .. } => (None, Some(object)),
                Role::Lock(_) => return None,
            };
            let object = popups.get_xdg_surface(surface, queue, key);
            let rules = self.rules(popups, &parent, queue);
            let popup = object.get_popup(above, &rules, queue, key);
            if let Some(layer) = layer {
                layer.get_popup(&popup);
            }
            rules.destroy();
            if self.is_menu() {
                self.grab(&popup, &parent);
            }
            Some(Role::Popup { object, popup })
        })?
    }

    /// Goes to `place` with a content that wants `size` at `scale` now, for the
    /// window whose protocol object is `popup`. An older compositor cannot change
    /// either.
    pub(super) fn follow(
        &self,
        popup: &XdgPopup,
        (place, size): (PopupPlace, Size),
        scale: u32,
        queue: &QueueHandle<State>,
    ) {
        if popup.version() < xdg_popup::REQ_REPOSITION_SINCE {
            return;
        }
        let size = whole(without(size, place.shadow), scale);
        let moved = self.place.replace(place) != place;
        if self.wanted.replace(size) == size && !moved {
            return;
        }
        let Some(parent) = self.parent() else {
            return;
        };
        if let Some(popups) = &parent.shell.popups {
            let rules = self.rules(popups, &parent, queue);
            popup.reposition(&rules, 0);
            rules.destroy();
        }
    }

    /// Says where the popup goes beside `parent`. The protocol counts from the
    /// corner of the parent without its shadow.
    fn rules(
        &self,
        popups: &XdgWmBase,
        parent: &Shown,
        queue: &QueueHandle<State>,
    ) -> XdgPositioner {
        let rules = popups.create_positioner(queue, ());
        let (width, height) = self.wanted.get();
        rules.set_size(width as i32, height as i32);
        let [left, top, width, height] = parent.frame();
        let place = self.place.get();
        let anchor = place.anchor.translated(Point {
            x: -(left as f32),
            y: -(top as f32),
        });
        let [x, y, width, height] = within(anchor, (width, height));
        rules.set_anchor_rect(x, y, width, height);
        let (anchor, gravity, adjustment) = sides(&place);
        rules.set_anchor(anchor);
        rules.set_gravity(gravity);
        rules.set_constraint_adjustment(adjustment);
        if rules.version() >= xdg_positioner::REQ_SET_REACTIVE_SINCE {
            rules.set_reactive();
        }
        rules
    }
}

/// Returns `shadow` in whole pixels.
fn edges(shadow: Edges<f32>) -> Edges<u32> {
    let whole = |length: f32| length.ceil().clamp(0.0, i16::MAX.into()) as u32;
    Edges {
        top: whole(shadow.top),
        right: whole(shadow.right),
        bottom: whole(shadow.bottom),
        left: whole(shadow.left),
    }
}

/// Returns `size` without the `shadow` that is part of it.
fn without(size: Size, shadow: Edges<f32>) -> Size {
    let shadow = edges(shadow);
    Size {
        width: size.width - (shadow.left + shadow.right) as f32,
        height: size.height - (shadow.top + shadow.bottom) as f32,
    }
}

/// Returns the least whole size with room for `size` at `scale`, in steps of
/// 1/[`SCALE_STEPS`]. The physical pixels of a window are rounded, so that one
/// logical pixel more can be needed.
fn whole(size: Size, scale: u32) -> (u32, u32) {
    let length = |wanted: f32| {
        let length = wanted.ceil().max(1.0).min(i16::MAX.into()) as u32;
        let room = physical(length, scale) as f32 * SCALE_STEPS as f32 / scale as f32;
        length + u32::from(room + 0.01 < wanted)
    };
    (length(size.width), length(size.height))
}

/// Returns the corner and the size of `anchor` in whole pixels inside a parent of
/// the size `room`. The protocol knows no empty one and none outside. An edge that
/// is not a number counts as the start of the parent or of the anchor.
fn within(anchor: Rect, room: (u32, u32)) -> [i32; 4] {
    let along = |from: f32, to: f32, room: u32| {
        let room = room.max(1) as f32;
        let from = if from.is_nan() { 0.0 } else { from };
        let to = if to.is_nan() { from } else { to };
        let start = from.floor().clamp(0.0, room - 1.0);
        let end = to.ceil().clamp(start + 1.0, room);
        (start as i32, (end - start) as i32)
    };
    let (x, width) = along(anchor.x0, anchor.x1, room.0);
    let (y, height) = along(anchor.y0, anchor.y1, room.1);
    [x, y, width, height]
}

/// Returns the point of the anchor and the way from there that `place` means, and
/// what the compositor may do where there is no room. These are the rules of
/// [`PopupPlace::place`].
fn sides(place: &PopupPlace) -> (Anchor, Gravity, ConstraintAdjustment) {
    let mirrored = place.direction == Some(WritingDirection::RightToLeft);
    let at_end = place.align == PopupAlign::End;
    let anchor = place.anchor;
    let (point, line) = (anchor.x0 == anchor.x1, anchor.y0 == anchor.y1);
    let beside = matches!(place.side, PopupSide::After | PopupSide::Before);
    let (grows_right, grows_down) = if beside {
        (
            (place.side == PopupSide::After) != mirrored,
            line || !at_end,
        )
    } else {
        (point || at_end == mirrored, place.side != PopupSide::Above)
    };
    let (from_right, from_bottom) = if beside {
        (grows_right && !point, at_end && !line)
    } else {
        (!grows_right, grows_down && !line)
    };
    let anchor = match (from_right, from_bottom) {
        (false, false) => Anchor::TopLeft,
        (true, false) => Anchor::TopRight,
        (false, true) => Anchor::BottomLeft,
        (true, true) => Anchor::BottomRight,
    };
    let gravity = match (grows_right, grows_down) {
        (false, false) => Gravity::TopLeft,
        (true, false) => Gravity::TopRight,
        (false, true) => Gravity::BottomLeft,
        (true, true) => Gravity::BottomRight,
    };
    let mut adjustment = ConstraintAdjustment::SlideX
        | ConstraintAdjustment::SlideY
        | ConstraintAdjustment::ResizeX
        | ConstraintAdjustment::ResizeY;
    adjustment.set(ConstraintAdjustment::FlipX, beside || point);
    adjustment.set(ConstraintAdjustment::FlipY, !beside || line);
    (anchor, gravity, adjustment)
}

impl Shell {
    /// Returns the menu to close first after a press on `window` at `position`, or
    /// before another menu opens beside `window`. That is the last one that opened,
    /// unless `window` belongs to it or the press hits what it hangs off.
    pub(super) fn menu_in_the_way(
        &self,
        window: &Rc<Shown>,
        position: Option<Point>,
    ) -> Option<Rc<Shown>> {
        let menu = self.last_menu()?;
        let mut below = Some(Rc::clone(window));
        while let Some(window) = below {
            if Rc::ptr_eq(&window, &menu) {
                return None;
            }
            below = window.popup.as_ref().and_then(Popup::parent);
        }
        let popup = menu.popup.as_ref()?;
        let hit = position.is_some_and(|position| popup.hangs_off(window, position));
        (!hit).then_some(menu)
    }

    /// Returns the menu that opened last, if one is open.
    pub(super) fn last_menu(&self) -> Option<Rc<Shown>> {
        let mut menus = self.menus.borrow_mut();
        menus.retain(|menu| menu.upgrade().is_some_and(|menu| menu.is_open()));
        menus.last()?.upgrade()
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        popups: &XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            popups.pong(serial);
        }
    }
}

impl Dispatch<XdgPositioner, ()> for State {
    fn event(
        _: &mut Self,
        _: &XdgPositioner,
        _: xdg_positioner::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgSurface, u64> for State {
    fn event(
        state: &mut Self,
        _: &XdgSurface,
        event: xdg_surface::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event
            && let Some(window) = state.0.window(*key)
        {
            let given = window.popup.as_ref().map(|popup| popup.given.get());
            let size = given.unwrap_or_default();
            window.configure.set(Some(Configure { serial, size }));
        }
    }
}

impl Dispatch<XdgPopup, u64> for State {
    fn event(
        state: &mut Self,
        _: &XdgPopup,
        event: xdg_popup::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(window) = state.0.window(*key) else {
            return;
        };
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => {
                if let Some(popup) = &window.popup {
                    popup.put.set(Some((x, y)));
                    popup.given.set((width.max(0) as u32, height.max(0) as u32));
                }
            }
            xdg_popup::Event::PopupDone => {
                window.closed.set(true);
                state.0.closes.set(true);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "popup_tests.rs"]
mod tests;
