//! The windows that belong to another one, such as a menu, on Windows and macOS.
//!
//! The windowing library keeps each one above its parent and moves it along. A popup
//! takes no focus when it opens, so the keyboard stays with the window that has it, and
//! this module hands the keys to the menu that opened last. Nothing takes the pointer
//! away from the other programs. A press on one of them shows in the focus that the app
//! loses.

use std::sync::Arc;

use dpi::PhysicalPosition;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{InputEvent, Modifiers};
use smudge_core::window::{PopupPlace, SurfaceError, SurfaceId, SurfaceRole};
use winit::event::{ElementState, WindowEvent};
use winit::window::{
    WindowAnchor, WindowAttributes, WindowConstraintAdjustment, WindowGravity, WindowPositioner,
    WindowType,
};

use super::super::monitors::Monitor;
use super::super::{Backend, BackendEvent, SurfaceRequest};
use super::{InputMethod, Window};
use crate::driver::Driver;
use crate::driver::pane::Pane;

/// What a window is that belongs to another one.
pub(super) struct Popup {
    place: PopupPlace,
    /// The size in logical pixels that its content wants, with the shadow.
    wanted: Size,
    /// The room on its monitor that its content was measured for.
    room: Size,
    /// Where it was put last.
    put: Put,
    parent: SurfaceId,
    /// What the input method was told for a text field in it.
    pub(super) ime: InputMethod,
    /// The window of the parent. The popup closes before it.
    pub(super) beside: Arc<Window>,
    /// The first window below that is no popup, which has the keyboard.
    pub(super) root: Arc<Window>,
    /// The corner of the parent on that window, in logical pixels.
    parent_within: Point,
}

/// Where a popup is.
#[derive(Clone, Copy, PartialEq)]
struct Put {
    /// Its corner on the content of the parent, in physical pixels.
    corner: PhysicalPosition<i32>,
    /// The scale of the parent.
    scale: f32,
    /// The size in logical pixels.
    size: Size,
}

/// The window beside which a popup opens.
struct Parent {
    id: SurfaceId,
    window: Arc<Window>,
    root: Arc<Window>,
    /// Its corner on `root`, in logical pixels.
    within: Point,
    /// What its monitor covers, in the logical pixels of the window.
    room: Rect,
}

impl Parent {
    /// Describes the window of `pane`, unless that is hidden.
    fn of(pane: &Pane) -> Option<Parent> {
        let Backend::Winit(backend) = &pane.backend else {
            return None;
        };
        let window = backend
            .window
            .as_ref()
            .filter(|_| backend.hidden.is_none())?;
        let (root, within) = match &backend.popup {
            Some(popup) => (&popup.root, popup.within()),
            None => (window, Point::default()),
        };
        Some(Parent {
            id: pane.id,
            window: Arc::clone(window),
            root: Arc::clone(root),
            within,
            room: room(root, within, window.scale_factor() as f32),
        })
    }
}

/// Returns what the monitor covers that `root` is on, in the logical pixels of a window
/// whose corner is `within` it. A system that names no monitor has room everywhere.
fn room(root: &Window, within: Point, scale: f32) -> Rect {
    let Some(monitor) = root.current_monitor().map(|on| Monitor::read(&on)) else {
        let far = f32::from(i16::MAX);
        return Rect::new(-far, -far, far, far);
    };
    let outer = root.outer_position().unwrap_or_default();
    let content = root.surface_position();
    let along = |edge: i32, outer: i32, content: i32, within: f32| {
        (edge - outer - content) as f32 / scale - within
    };
    let x = along(monitor.corner.x, outer.x, content.x, within.x);
    let y = along(monitor.corner.y, outer.y, content.y, within.y);
    let long = |length: u32| length as f32 / scale;
    let (width, height) = (long(monitor.size.width), long(monitor.size.height));
    Rect::new(x, y, x + width, y + height)
}

impl Popup {
    /// Returns its corner on the content of the parent, in logical pixels.
    pub(super) fn position(&self) -> Point {
        let Put { corner, scale, .. } = self.put;
        Point {
            x: corner.x as f32 / scale,
            y: corner.y as f32 / scale,
        }
    }

    /// Returns its corner on the window that has the keyboard, in logical pixels.
    pub(super) fn within(&self) -> Point {
        let at = self.position();
        Point {
            x: self.parent_within.x + at.x,
            y: self.parent_within.y + at.y,
        }
    }

    /// Returns where `area` of its content is on that window.
    pub(super) fn on_root(&self, area: Rect) -> Rect {
        let Point { x, y } = self.within();
        Rect::new(area.x0 + x, area.y0 + y, area.x1 + x, area.y1 + y)
    }

    /// Returns the size of its window in logical pixels.
    pub(super) fn size(&self) -> Size {
        self.put.size
    }

    /// Adds to `attributes` what makes the window a popup.
    pub(super) fn attributes(&self, attributes: WindowAttributes) -> WindowAttributes {
        let attributes = attributes
            .with_window_type(WindowType::Popup)
            .with_positioner(self.positioner())
            .with_active(false)
            .with_decorations(false)
            .with_resizable(false);
        // To show a window later gives it the keyboard there, and the system draws a
        // shadow of its own around what is opaque.
        #[cfg(target_os = "macos")]
        let attributes = {
            use winit::platform::macos::WindowAttributesMacOS;
            let own = WindowAttributesMacOS::default().with_has_shadow(false);
            attributes
                .with_visible(true)
                .with_platform_attributes(Box::new(own))
        };
        attributes
    }

    /// Describes the place for the windowing library, which moves nothing on its own.
    pub(super) fn positioner(&self) -> WindowPositioner {
        let one_pixel = dpi::PhysicalSize::new(1, 1);
        WindowPositioner::new(
            WindowAnchor::TopLeft,
            (self.put.corner.into(), one_pixel.into()),
            PhysicalPosition::new(0, 0).into(),
            WindowGravity::BottomRight,
            WindowConstraintAdjustment::empty(),
        )
    }

    /// Finds the place beside `parent`, and returns whether it is a new one.
    fn follow(&mut self, parent: &Parent) -> bool {
        self.parent_within = parent.within;
        let put = put(&self.place, self.wanted, parent);
        std::mem::replace(&mut self.put, put) != put
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        self.ime.allow(&self.root, false);
    }
}

fn put(place: &PopupPlace, wanted: Size, parent: &Parent) -> Put {
    let scale = parent.window.scale_factor() as f32;
    let area = place.place(wanted, parent.room);
    let pixel = |at: f32| (at * scale).round() as i32;
    Put {
        corner: PhysicalPosition::new(pixel(area.x0), pixel(area.y0)),
        scale,
        size: Size::new(area.width().max(1.0), area.height().max(1.0)),
    }
}

/// Returns what the popup at `place` that shows `surface` is beside `parent`, after it
/// closed the menus that are in its way. Fails for one that cannot open.
pub(super) fn beside(
    driver: &mut Driver,
    surface: SurfaceId,
    place: PopupPlace,
    parent: SurfaceId,
) -> Result<Box<Popup>, (SurfaceError, &'static str)> {
    if place.grab {
        close_menus(driver, parent, None);
    }
    let refused = (SurfaceError::Refused, "a popup needs a window that shows");
    let parent = driver.pane(parent).and_then(|pane| Parent::of(pane));
    let parent = parent.ok_or(refused)?;
    let room = Size::new(parent.room.width(), parent.room.height());
    let wants = driver
        .app
        .surface_mut(surface)
        .and_then(|mut app| app.wanted_popup(room));
    let (place, wanted) = wants.unwrap_or((place, Size::default()));
    Ok(Box::new(Popup {
        place,
        wanted,
        room,
        put: put(&place, wanted, &parent),
        parent: parent.id,
        ime: InputMethod::default(),
        beside: parent.window,
        root: parent.root,
        parent_within: parent.within,
    }))
}

/// Makes each popup as large as its content wants to be now, and puts it beside its
/// parent. One whose parent does not show closes.
pub(super) fn follow_parents(driver: &mut Driver) {
    let popups = driver.panes.iter().filter(|pane| popup_of(pane).is_some());
    for surface in popups.map(|pane| pane.id).collect::<Vec<_>>() {
        let Some(above) = driver
            .pane(surface)
            .and_then(|pane| Some(popup_of(pane)?.parent))
        else {
            continue;
        };
        let Some(parent) = driver.pane(above).and_then(|pane| Parent::of(pane)) else {
            driver.event(surface, BackendEvent::Closed);
            continue;
        };
        driver.on(surface, |pane, app| {
            let Backend::Winit(backend) = &mut pane.backend else {
                return;
            };
            let Some(popup) = &mut backend.popup else {
                return;
            };
            let room = Size::new(parent.room.width(), parent.room.height());
            let is_other_room = std::mem::replace(&mut popup.room, room) != room;
            if app.take_wanted_change() | is_other_room
                && let Some((place, wanted)) = app.wanted_popup(room)
            {
                popup.place = place;
                popup.wanted = wanted;
            }
            #[cfg(target_os = "macos")]
            if let Some(window) = &backend.window {
                window.share_level(&popup.root);
            }
            let before = popup.size();
            if !popup.follow(&parent) {
                return;
            }
            app.set_popup_position(popup.position());
            let (size, positioner) = (popup.size(), popup.positioner());
            if size != before {
                let size = smudge_core::window::WindowCommand::SetSize(size);
                backend.request(SurfaceRequest::Command(size));
            }
            if let Some(window) = &backend.window {
                window.set_positioner(positioner);
            }
        });
    }
}

fn popup_of(pane: &Pane) -> Option<&Popup> {
    match &pane.backend {
        Backend::Winit(window) => window.popup.as_deref(),
        _ => None,
    }
}

fn parent_of(driver: &Driver, surface: SurfaceId) -> Option<SurfaceId> {
    let pane = driver.panes.iter().find(|pane| pane.id == surface)?;
    popup_of(pane).map(|popup| popup.parent)
}

/// Returns the menu that opened last, if one is open.
pub(super) fn last_menu(driver: &Driver) -> Option<SurfaceId> {
    let is_menu = |pane: &&Pane| popup_of(pane).is_some_and(|popup| popup.place.grab);
    driver.panes.iter().rev().find(is_menu).map(|pane| pane.id)
}

/// Returns the menu to close first after a press on `window` at `position`, or before
/// another menu opens beside `window`. That is the last one that opened, unless `window`
/// belongs to it or the press hits what it hangs off.
fn menu_in_the_way(
    driver: &Driver,
    window: SurfaceId,
    position: Option<Point>,
) -> Option<SurfaceId> {
    let menu = last_menu(driver)?;
    let mut below = std::iter::successors(Some(window), |at| parent_of(driver, *at));
    if below.any(|at| at == menu) {
        return None;
    }
    let hangs_off = |position| {
        let pane = driver.panes.iter().find(|pane| pane.id == menu);
        let popup = pane.and_then(popup_of);
        popup.is_some_and(|popup| popup.parent == window && popup.place.anchor.contains(position))
    };
    (!position.is_some_and(hangs_off)).then_some(menu)
}

/// Closes the menus that are in the way of a press on `window` at `position`, or of a
/// menu that opens beside `window`, from the top down.
pub(super) fn close_menus(driver: &mut Driver, window: SurfaceId, position: Option<Point>) {
    while !driver.closing()
        && let Some(menu) = menu_in_the_way(driver, window, position)
    {
        driver.event(menu, BackendEvent::Closed);
    }
}

/// Closes the menus unless the focus is on the window that they belong to or on one of
/// its popups.
pub(super) fn leave_menus(driver: &mut Driver) {
    let root = |driver: &Driver, surface| {
        std::iter::successors(Some(surface), |at| parent_of(driver, *at)).last()
    };
    while !driver.closing()
        && let Some(menu) = last_menu(driver)
    {
        let below = root(driver, menu);
        let mut focused = driver.panes.iter().filter(|pane| match &pane.backend {
            Backend::Winit(window) => window.has_focus(),
            _ => false,
        });
        if focused.any(|pane| root(driver, pane.id) == below) {
            return;
        }
        driver.event(menu, BackendEvent::Closed);
    }
}

/// The window that has the keyboard, and the one that hears of the keys, which is the
/// menu that opened last.
pub(super) type Focus = Option<(SurfaceId, SurfaceId)>;

/// Returns the surface that hears of `event` in the window of `surface`. A menu stands in
/// for the window that has the keyboard.
pub(super) fn hearing(
    driver: &mut Driver,
    focus: &mut Focus,
    surface: SurfaceId,
    event: &WindowEvent,
) -> SurfaceId {
    match event {
        WindowEvent::KeyboardInput { .. }
        | WindowEvent::ModifiersChanged(_)
        | WindowEvent::Ime(_) => {
            move_keyboard(driver, focus);
            last_menu(driver).unwrap_or(surface)
        }
        WindowEvent::Focused(true) => {
            let hears = last_menu(driver).unwrap_or(surface);
            *focus = Some((surface, hears));
            lend_keys(driver, surface, hears != surface);
            hears
        }
        WindowEvent::Focused(false) => {
            let left = focus.take_if(|(own, _)| *own == surface);
            lend_keys(driver, surface, false);
            left.map_or(surface, |(_, hears)| hears)
        }
        _ => surface,
    }
}

/// Lets the menu that opened last hear of the keys, or the window that has the keyboard
/// once no menu is open.
pub(super) fn move_keyboard(driver: &mut Driver, focus: &mut Focus) {
    let Some((window, before)) = *focus else {
        return;
    };
    let Some(own) = driver.pane(window) else {
        *focus = None;
        return;
    };
    let held = match &own.backend {
        Backend::Winit(window) => window.translator.modifiers(),
        _ => Modifiers::default(),
    };
    let now = last_menu(driver).unwrap_or(window);
    if now == before {
        return;
    }
    *focus = Some((window, now));
    if now != window {
        lend_keys(driver, window, true);
    }
    for (surface, has) in [(before, false), (now, true)] {
        let Some(pane) = driver.pane(surface) else {
            continue;
        };
        let mut inputs = std::mem::take(&mut pane.spare_inputs);
        inputs.extend([
            InputEvent::WindowFocus(has),
            InputEvent::ModifiersChanged(if has { held } else { Modifiers::default() }),
        ]);
        driver.event(surface, BackendEvent::Input(inputs));
    }
    if now == window {
        lend_keys(driver, window, false);
    }
}

/// Lets the window of `surface` look like the active one while a menu of it hears of its
/// keys.
fn lend_keys(driver: &mut Driver, surface: SurfaceId, lends: bool) {
    driver.on(surface, |pane, app| {
        let Backend::Winit(backend) = &mut pane.backend else {
            return;
        };
        if std::mem::replace(&mut backend.lends_keys, lends) == lends {
            return;
        }
        pane.geometry.active = lends;
        app.set_window_state(pane.geometry);
        pane.redraw_if_needed(app);
    });
}

/// Returns where a button or a finger went down, if `event` tells that, in physical
/// pixels.
pub(super) fn press(event: &WindowEvent) -> Option<PhysicalPosition<f64>> {
    match event {
        WindowEvent::PointerButton {
            state: ElementState::Pressed,
            position,
            ..
        } => Some(*position),
        _ => None,
    }
}

/// Returns where a window with this `role` wants to be, if it is a popup.
pub(super) fn place_of(role: &SurfaceRole) -> Option<PopupPlace> {
    match role {
        SurfaceRole::Popup(place) => Some(*place),
        _ => None,
    }
}
