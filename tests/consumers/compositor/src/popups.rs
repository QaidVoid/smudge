//! The popups of the clients, such as their menus: where they show, and who
//! has the pointer and the keyboard while one is open.

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy,
    find_popup_root_surface, get_popup_toplevel_coords,
};
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_surface;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER, Serial};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::{PopupSurface, PositionerState, XdgPopupSurfaceData};

use crate::Compositor;
use crate::layers::{ABOVE, BELOW, Layers};
use crate::pointer::{Hold, Target};
use crate::windows::{Framed, place_in_tree};

impl Framed {
    /// The popups of the window with the topmost first, and where the surface
    /// of each starts on the output. A newer popup is above an older one next
    /// to it, and each is above the one it belongs to.
    pub fn popups(&self) -> Vec<(PopupKind, Point<i32, Logical>)> {
        popups_of(self.toplevel.wl_surface(), self.content_area().loc)
    }

    /// Asks the client to close all popups of the window.
    pub fn dismiss_popups(&self) {
        dismiss_popups(self.toplevel.wl_surface());
    }
}

impl Layers {
    /// The popups of the layer surfaces that show, with the topmost first, and
    /// where the surface of each starts on the output. All of them are above the
    /// windows, so that a window hides no menu of a surface below it.
    pub fn popups(&self) -> Vec<(PopupKind, Point<i32, Logical>)> {
        let shown = self.on(ABOVE).chain(self.on(BELOW));
        shown
            .flat_map(|(surface, place)| popups_of(surface, place))
            .collect()
    }
}

impl Compositor {
    /// Takes over what a client committed to a popup. The first commit has no
    /// pixels and asks for the place of the popup.
    pub fn popup_committed(&mut self, surface: &WlSurface) {
        self.popups.commit(surface);
        let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface) else {
            return;
        };
        self.screen.changed = true;
        let has_pixels = with_renderer_surface_state(surface, |state| state.buffer().is_some());
        if has_pixels.unwrap_or_default() {
            let mut roles = self.popup_roles.iter();
            let role = roles.find(|(made, _)| *made == popup);
            if let Some((_, role)) = role.filter(|_| !is_configured(&popup)) {
                let error = xdg_surface::Error::UnconfiguredBuffer;
                role.post_error(error, "the pixels came too early");
            }
        } else if !popup.is_initial_configure_sent() {
            let positioner = popup.with_pending_state(|state| state.positioner);
            self.place_popup(&popup, positioner);
            let sent = popup.send_configure();
            sent.expect("the first configuration is always allowed");
        }
        if self.is_layer(&self.root_of(surface)) {
            self.output.enter(surface);
        }
    }

    /// Finds the place that a client describes for a popup. The popup flips,
    /// slides or shrinks to stay on the output, as far as the client allows
    /// that.
    pub fn place_popup(&self, popup: &PopupSurface, positioner: PositionerState) {
        let kind = PopupKind::from(popup.clone());
        let root = self.root_of(popup.wl_surface());
        let framed = self.bar_of(&root).and_then(|bar| self.window(bar));
        let corner = framed.map(|framed| framed.content_area().loc);
        let Some(corner) = corner.or_else(|| self.layers.place(&root)) else {
            return;
        };
        let parent = corner + get_popup_toplevel_coords(&kind);
        let room = Rectangle::new(Point::default() - parent, self.output_size());
        popup.with_pending_state(|state| {
            state.geometry = positioner.get_unconstrained_geometry(room);
            state.positioner = positioner;
        });
    }

    /// The window or the layer surface that a popup, a subsurface or one of
    /// those itself belongs to.
    pub fn root_of(&self, surface: &WlSurface) -> WlSurface {
        let (surface, _) = place_in_tree(surface);
        let root = self.popups.find_popup(&surface);
        let root = root.and_then(|popup| find_popup_root_surface(&popup).ok());
        root.unwrap_or(surface)
    }

    /// Gives the pointer and the keyboard to a popup of the active window or of a
    /// layer surface until it closes. The other surfaces of its client still hear
    /// of the pointer, and a press anywhere else closes the popup.
    ///
    /// The client has to name the press that the popup answers, so that none
    /// takes the input on its own accord. The popup closes at once otherwise.
    pub fn grab_for_popup(&mut self, popup: PopupSurface, serial: Serial) {
        let popup = PopupKind::from(popup);
        let Ok(root) = find_popup_root_surface(&popup) else {
            return;
        };
        let mut told = self.clicks.iter().chain(&self.strokes);
        let is_answer = told.any(|(press, surface)| {
            *press == serial && surface.id().same_client_as(&popup.wl_surface().id())
        });
        let is_active = |framed: &Framed| *framed.toplevel.wl_surface() == root;
        let may = self.active().is_some_and(is_active) || self.layers.place(&root).is_some();
        if !is_answer || !may || self.menu.is_some() {
            let _ = PopupManager::dismiss_popup(&root, &popup);
            return;
        }
        if self.grab_root().is_some_and(|before| before != root) {
            self.end_popup_grab();
        }
        let grab = self.popups.grab_popup(root, popup, &self.seat, serial);
        let (Ok(grab), Some(keyboard), Some(pointer)) =
            (grab, self.seat.get_keyboard(), self.seat.get_pointer())
        else {
            return;
        };
        let is_of_press = self.clicks.iter().any(|(press, _)| *press == serial);
        if is_of_press && matches!(self.hold, Some(Hold::Client(..))) {
            self.hold = Some(Hold::Popup);
        }
        keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        self.popup_grab = Some(grab);
        self.give_keys();
        self.update_hover(true);
    }

    /// Forgets the popups that their client closed. The one below has the
    /// keyboard next, and after the last one the window.
    pub fn popup_closed(&mut self) {
        self.popups.cleanup();
        self.screen.changed = true;
        self.give_keys();
    }

    /// The window or the layer surface whose popup has the pointer and the
    /// keyboard.
    pub fn grab_root(&self) -> Option<WlSurface> {
        let grab = self.popup_grab.as_ref()?;
        grab.keyboard_grab_start_data().focus.clone()
    }

    /// Whether something belongs to the client whose popup has the pointer.
    pub fn is_of_popup(&self, target: Option<&Target>) -> bool {
        let popup = self
            .popup_grab
            .as_ref()
            .and_then(|grab| grab.current_grab());
        match (target, popup) {
            (Some(Target::Client(_, surface, _)), Some(popup)) => {
                surface.same_client_as(&popup.id())
            }
            _ => false,
        }
    }

    /// Closes the popups that have the pointer and the keyboard, which are
    /// free again.
    pub fn end_popup_grab(&mut self) {
        let Some(mut grab) = self.popup_grab.take() else {
            return;
        };
        grab.ungrab(PopupUngrabStrategy::All);
        self.release_from_popups();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.unset_grab(self);
        }
        if let Some(pointer) = self.seat.get_pointer().filter(|_| self.drag.is_none()) {
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), self.pointer_time);
        }
        self.screen.changed = true;
        self.update_hover(true);
    }
}

/// Whether the client answered a configuration of the popup.
fn is_configured(popup: &PopupSurface) -> bool {
    with_states(popup.wl_surface(), |states| {
        let data = states.data_map.get::<XdgPopupSurfaceData>();
        let data = data.expect("a popup has attributes");
        data.lock().expect("no reader panicked").configured
    })
}

/// The popups of a window or a layer surface with the topmost first, and where
/// each starts when the content of that surface starts at `corner`.
fn popups_of(
    surface: &WlSurface,
    corner: Point<i32, Logical>,
) -> Vec<(PopupKind, Point<i32, Logical>)> {
    let all: Vec<_> = PopupManager::popups_for_surface(surface).collect();
    let mut sorted = Vec::with_capacity(all.len());
    sort_popups(&all, surface, &mut sorted);
    for (popup, place) in &mut sorted {
        *place = corner + *place - popup.geometry().loc;
    }
    sorted
}

/// Asks a client to close all popups of its window or layer surface.
pub fn dismiss_popups(surface: &WlSurface) {
    for (popup, _) in popups_of(surface, Point::default()) {
        let _ = PopupManager::dismiss_popup(surface, &popup);
    }
}

/// Appends the popups that belong to a surface, the last one first, and each
/// after its own.
fn sort_popups(
    all: &[(PopupKind, Point<i32, Logical>)],
    parent: &WlSurface,
    sorted: &mut Vec<(PopupKind, Point<i32, Logical>)>,
) {
    for (popup, place) in all.iter().rev() {
        let PopupKind::Xdg(surface) = popup else {
            continue;
        };
        if surface.get_parent_surface().as_ref() == Some(parent) {
            sort_popups(all, popup.wl_surface(), sorted);
            sorted.push((popup.clone(), *place));
        }
    }
}
