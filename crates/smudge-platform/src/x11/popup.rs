//! The windows that belong to another one, such as a menu.
//!
//! No window manager handles them. The backend puts each one beside its parent and keeps
//! it there. The first menu grabs the pointer, so that the app hears of a press on
//! another program, and the last one lets go of it. The keyboard stays with the window
//! that has it, and the run loop hands the keys to the menu that opened last.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use smudge_core::diagnostics::warn;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::window::PopupPlace;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use x11rb::NONE;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xinput::{ConnectionExt as _, GrabOwner};
use x11rb::protocol::xproto::{
    ClipOrdering, ConfigureWindowAux, ConnectionExt as _, GrabMode, GrabStatus, Window,
};

use super::control::rectangle;
use super::window::pixels;
use super::{Shell, Shown, input};

/// What a window is that belongs to another one.
pub(super) struct Popup {
    place: Cell<PopupPlace>,
    /// The size in logical pixels that its content wants, with the shadow.
    wanted: Cell<Size>,
    /// The room on its monitor that its content was measured for.
    room: Cell<Size>,
    /// Whether the pointer goes through it, as through a tooltip.
    is_passed: bool,
    /// Where it was put last.
    put: Cell<Option<Put>>,
    /// Its corner on that of its parent, in logical pixels, until the app hears of it.
    news: Cell<Option<Point>>,
}

/// Where a popup is.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Put {
    /// The corner on the desktop and the size, in physical pixels.
    pub(super) corner: (i32, i32),
    pub(super) size: (u32, u32),
    pub(super) scale: f32,
}

impl Popup {
    /// Describes a popup at `place` for a content that wants `size` in this `room`.
    pub(super) fn new(place: PopupPlace, room: Size, size: Size, is_passed: bool) -> Popup {
        Popup {
            place: Cell::new(place),
            wanted: Cell::new(size),
            room: Cell::new(room),
            is_passed,
            put: Cell::default(),
            news: Cell::default(),
        }
    }

    /// Returns whether the popup is a menu, which a press elsewhere closes.
    pub(super) fn is_menu(&self) -> bool {
        self.place.get().grab
    }

    /// Returns where it goes beside `parent`.
    pub(super) fn put(&self, parent: &Shown) -> Put {
        let (scale, corner) = (parent.scale(), parent.corner.get());
        let area = self.place.get().place(self.wanted.get(), parent.room());
        let along = |from: i32, by: f32| from.saturating_add((by * scale).round() as i32);
        let put = Put {
            corner: (along(corner.0, area.x0), along(corner.1, area.y0)),
            size: pixels(Size::new(area.width(), area.height()), scale),
            scale,
        };
        let news = Point {
            x: (put.corner.0.saturating_sub(corner.0)) as f32 / scale,
            y: (put.corner.1.saturating_sub(corner.1)) as f32 / scale,
        };
        if self.put.replace(Some(put)) != Some(put) {
            self.news.set(Some(news));
        }
        put
    }

    /// Returns its corner on that of its parent, if the app has not heard of it.
    pub(super) fn take_position(&self) -> Option<Point> {
        self.news.take()
    }
}

impl Shown {
    /// Returns the monitor that the window is on, in the logical pixels of the window. A
    /// server that names no monitor has room everywhere.
    fn room(&self) -> Rect {
        let monitors = self.shell.monitors.borrow();
        let (corner, (width, height)) = (self.corner.get(), self.size());
        let under = monitors.under(
            PhysicalPosition::new(corner.0, corner.1),
            PhysicalSize::new(width, height),
        );
        let found = under.and_then(|on| monitors.find(on));
        let Some((_, monitor)) = found.or_else(|| monitors.first()) else {
            let far = f32::from(i16::MAX);
            return Rect::new(-far, -far, far, far);
        };
        let along = |at: i32, from: i32| at.saturating_sub(from) as f32 / self.scale();
        let (x, y) = (
            along(monitor.corner.x, corner.0),
            along(monitor.corner.y, corner.1),
        );
        let long = |length: u32| length as f32 / self.scale();
        let (width, height) = (long(monitor.size.width), long(monitor.size.height));
        Rect::new(x, y, x + width, y + height)
    }

    /// Returns the size of the room for a popup beside the window.
    pub(super) fn room_beside(&self) -> Size {
        let room = self.room();
        Size::new(room.width(), room.height())
    }

    /// Notes the `room` that the content of the popup is measured for, and returns whether
    /// it was another one.
    pub(super) fn change_room(&self, room: Size) -> bool {
        let popup = self.popup.as_ref();
        popup.is_some_and(|popup| popup.room.replace(room) != room)
    }

    /// Takes where the app `wants` the popup now.
    pub(super) fn follow_content(&self, (place, size): (PopupPlace, Size)) {
        if let Some(popup) = &self.popup {
            popup.place.set(place);
            popup.wanted.set(size);
        }
    }

    /// Puts the popup where it belongs beside its parent, if it is not there.
    pub(super) fn follow_parent(&self) {
        let (Some(popup), Some(window)) = (&self.popup, self.id()) else {
            return;
        };
        let Some(parent) = self.parent.upgrade() else {
            return;
        };
        let before = popup.put.get();
        let put = popup.put(&parent);
        if before == Some(put) {
            return;
        }
        if self.scale.replace(put.scale) != put.scale {
            self.outdated.set(true);
        }
        self.corner.set(put.corner);
        let place = ConfigureWindowAux::new()
            .x(put.corner.0)
            .y(put.corner.1)
            .width(put.size.0)
            .height(put.size.1);
        let _ = self.shell.connection.configure_window(window, &place);
        self.tell_shape(window, put);
    }

    /// Leaves the clicks on the shadow of the popup to what is below, and the shadow away
    /// where nothing shows through it.
    pub(super) fn tell_shape(&self, window: Window, put: Put) {
        let Some(popup) = self.popup.as_ref().filter(|_| self.shell.shapes) else {
            return;
        };
        let shadow = popup.place.get().shadow;
        let long = |length: u32| length as f32 / put.scale;
        let frame = Rect::new(
            shadow.left,
            shadow.top,
            long(put.size.0) - shadow.right,
            long(put.size.1) - shadow.bottom,
        );
        let frame = rectangle(frame, put.scale);
        let connection = &self.shell.connection;
        let (set, order) = (shape::SO::SET, ClipOrdering::UNSORTED);
        if popup.is_passed || self.region.borrow().is_none() {
            let hit: Vec<_> = frame.into_iter().filter(|_| !popup.is_passed).collect();
            let input = shape::SK::INPUT;
            let _ = connection.shape_rectangles(set, input, order, window, 0, 0, &hit);
        }
        if self.look.depth != 32 {
            let seen: Vec<_> = frame.into_iter().collect();
            let bounding = shape::SK::BOUNDING;
            let _ = connection.shape_rectangles(set, bounding, order, window, 0, 0, &seen);
        }
    }

    /// Returns whether a press at `position` of `window` hits what the popup hangs off.
    fn hangs_off(&self, window: &Shown, position: Point) -> bool {
        let popup = self.popup.as_ref();
        let anchor = popup.map(|popup| popup.place.get().anchor);
        anchor.is_some_and(|anchor| anchor.contains(position))
            && std::ptr::eq(self.parent.as_ptr(), window)
    }

    /// Returns whether `position` is inside of the window.
    pub(super) fn contains(&self, position: Point) -> bool {
        let long = |length: u32| length as f32 / self.scale();
        let (width, height) = self.size();
        Rect::new(0.0, 0.0, long(width), long(height)).contains(position)
    }
}

impl Shell {
    /// Notes that the menu `shown` opened.
    pub(super) fn add_menu(&self, shown: &Rc<Shown>) {
        self.menus.borrow_mut().push(Rc::downgrade(shown));
        self.follow_menus();
    }

    /// Returns the menu that opened last, if one is open.
    pub(super) fn last_menu(&self) -> Option<Rc<Shown>> {
        let mut menus = self.menus.borrow_mut();
        menus.retain(|menu| menu.upgrade().is_some_and(|menu| menu.id().is_some()));
        menus.last().and_then(Weak::upgrade)
    }

    /// Returns the menu to close first after a press on `window` at `position`, or before
    /// another menu opens beside `window`. That is the last one that opened, unless
    /// `window` belongs to it or the press hits what it hangs off.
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
            below = window.parent.upgrade();
        }
        let hit = position.is_some_and(|position| menu.hangs_off(window, position));
        (!hit).then_some(menu)
    }

    /// Closes the menus because the person went to another program.
    pub(super) fn leave_menus(&self) {
        for menu in self.menus.borrow().iter().filter_map(Weak::upgrade) {
            menu.close();
        }
    }

    /// Grabs the pointer while a menu is open, and lets go of it otherwise.
    pub(super) fn follow_menus(&self) {
        let menu = self.last_menu();
        let connection = &self.connection;
        let Some(mut below) = menu else {
            if let Some(device) = self.grabbed.take() {
                let _ = connection.xinput_xi_ungrab_device(x11rb::CURRENT_TIME, device);
            }
            return;
        };
        if self.grabbed.get().is_some() || self.keeps_pointer().is_some() {
            return;
        }
        while let Some(parent) = below.parent.upgrade().filter(|_| below.popup.is_some()) {
            below = parent;
        }
        let Some(window) = below.id() else {
            return;
        };
        let press = self.press.get().map(|press| press.device);
        let device = press.or_else(|| {
            let pointer = connection.xinput_xi_get_client_pointer(NONE).ok()?;
            Some(pointer.reply().ok()?.deviceid)
        });
        let Some(device) = device else {
            return;
        };
        let mode = GrabMode::ASYNC;
        let grab = connection.xinput_xi_grab_device(
            window,
            x11rb::CURRENT_TIME,
            NONE,
            device,
            mode,
            mode,
            GrabOwner::OWNER,
            &[input::pointing().into()],
        );
        let grab = grab.ok().and_then(|grab| grab.reply().ok());
        if grab.is_some_and(|grab| grab.status == GrabStatus::SUCCESS) {
            self.grabbed.set(Some(device));
        } else {
            warn(
                "a press on another program does not close the menu, because the pointer is taken",
            );
        }
    }
}
