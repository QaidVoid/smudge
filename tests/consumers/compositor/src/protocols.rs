//! What the clients ask of the compositor.

use smithay::backend::renderer::utils::{
    RendererSurfaceState, on_commit_buffer_handler, with_renderer_surface_state,
};
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_popup::{self, XdgPopup};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_positioner::XdgPositioner;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId};
use smithay::reexports::wayland_server::protocol::{
    wl_buffer, wl_keyboard::WlKeyboard, wl_output::WlOutput, wl_pointer::WlPointer,
    wl_seat::{self, WlSeat}, wl_surface::WlSurface, wl_touch::WlTouch,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, Resource, delegate_dispatch, delegate_global_dispatch,
};
use smithay::utils::{Point, SERIAL_COUNTER, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface,
    with_states,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::seat::{
    KeyboardUserData, PointerUserData, SeatGlobalData, SeatUserData, TouchUserData,
};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, set_data_device_focus,
};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgPositionerUserData, XdgShellHandler,
    XdgShellState, XdgShellSurfaceUserData, XdgSurfaceUserData, XdgWmBaseUserData,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::{
    delegate_compositor, delegate_cursor_shape, delegate_data_device, delegate_output, delegate_shm, delegate_xdg_decoration,
};

use smudge::commands::SurfaceId;

use crate::Compositor;
use crate::windows::Framed;

/// What the compositor keeps for a client.
#[derive(Default)]
pub struct ClientState {
    compositor_state: CompositorClientState,
    /// Whether the client may be the input method.
    pub is_input_method: bool,
}

impl ClientState {
    /// The state of the program that is the input method.
    pub fn of_input_method() -> ClientState {
        ClientState {
            is_input_method: true,
            ..ClientState::default()
        }
    }
}

impl ClientData for ClientState {}

impl CompositorHandler for Compositor {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        let state = client.get_data::<ClientState>();
        &state
            .expect("every client connects through `connect`")
            .compositor_state
    }

    /// A client may destroy a surface before the role that it gave it.
    fn destroyed(&mut self, surface: &WlSurface) {
        self.forget_layer(surface);
        if self.is_picture(surface) {
            self.screen.changed = true;
        }
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Compositor>(surface);
        if is_sync_subsurface(surface) {
            return;
        }
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if self.picture_committed(&root) {
        } else if self.is_suggestions(&root) {
            self.screen.changed = true;
        } else if let Some(bar) = self.bar_of(&root) {
            self.window_committed(bar, surface == &root);
        } else if self.is_layer(&root) {
            self.layer_committed(&root, surface == &root);
        } else {
            self.popup_committed(&root);
        }
    }
}

impl XdgShellHandler for Compositor {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let step = 20 + 40 * self.windows.len() as i32;
        let place = self.work_area().loc + Point::from((step, step));
        let role = self.new_role.take();
        let role = role.expect("a toplevel is made from an xdg_surface");
        let framed = Framed::new(surface, role, self.bars.open_bar(), place);
        self.windows.push(framed);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(bar) = self.bar_of(surface.wl_surface()) {
            self.windows.retain(|framed| framed.bar.id() != bar);
            self.let_go(bar);
            self.bars.app.close_surface(bar);
            self.activate_top();
        }
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        let Some(bar) = self.bar_of(surface.wl_surface()) else {
            return;
        };
        if let Some(framed) = self.window(bar) {
            let title = framed.with_attributes(|attributes| attributes.title.clone());
            self.name_window(bar, title.unwrap_or_default());
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(bar) = self.bar_of(surface.wl_surface()) {
            self.maximize(bar, true);
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(bar) = self.bar_of(surface.wl_surface()) {
            self.maximize(bar, false);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _output: Option<WlOutput>) {
        configure(&surface);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        configure(&surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        let role = self.new_role.take();
        let role = role.expect("a popup is made from an xdg_surface");
        self.popup_roles.push((surface.clone(), role));
        let _ = self.popups.track_popup(surface.into());
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        self.popup_roles.retain(|(popup, _)| *popup != surface);
        self.popup_closed();
    }

    fn grab(&mut self, surface: PopupSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        self.grab_for_popup(surface, serial);
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        self.place_popup(&surface, positioner);
        surface.send_repositioned(token);
    }
}

impl Compositor {
    /// Finds the title bar of the window of a surface.
    pub fn bar_of(&self, surface: &WlSurface) -> Option<SurfaceId> {
        let mut windows = self.windows.iter();
        let found = windows.find(|framed| framed.toplevel.wl_surface() == surface)?;
        Some(found.bar.id())
    }

    /// Takes over what a client committed to its window. The first commit has
    /// no pixels and asks for a configuration, and the window shows once the
    /// client has answered that with some. A commit without pixels later hides
    /// the window, which then starts over.
    fn window_committed(&mut self, bar: SurfaceId, is_of_window: bool) {
        self.screen.changed = true;
        let Some(framed) = self.window_mut(bar) else {
            return;
        };
        let buffer = |state: &mut RendererSurfaceState| state.buffer().is_some();
        let has_pixels = with_renderer_surface_state(framed.toplevel.wl_surface(), buffer);
        let has_pixels = has_pixels.unwrap_or_default();
        if has_pixels && !framed.is_configured() {
            let error = xdg_surface::Error::UnconfiguredBuffer;
            framed.role.post_error(error, "the pixels came too early");
            return;
        }
        framed.window.on_commit();
        match (framed.is_mapped, has_pixels) {
            (false, false) if is_of_window && !framed.toplevel.is_initial_configure_sent() => {
                framed.configured_from = Some(framed.toplevel.send_configure());
            }
            (false, false) => {}
            (false, true) => {
                framed.is_mapped = true;
                self.follow_client(bar);
                self.keep_in_reach(bar);
                self.press_layer(None);
                self.raise(bar);
            }
            (true, true) => self.follow_client(bar),
            (true, false) => {
                self.hide(bar);
                self.let_go(bar);
                self.activate_top();
            }
        }
    }
}

/// Answers a request that a client waits for, also if nothing changed. A
/// client that has not committed yet gets the answer with its first
/// configuration.
pub fn configure(surface: &ToplevelSurface) {
    if surface.is_initial_configure_sent() {
        surface.send_configure();
    }
}

/// Keeps the object that a window is made from, which hears of the errors of
/// that window.
impl Dispatch<XdgSurface, XdgSurfaceUserData> for Compositor {
    fn request(
        compositor: &mut Compositor,
        client: &Client,
        role: &XdgSurface,
        request: xdg_surface::Request,
        data: &XdgSurfaceUserData,
        display: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        compositor.new_role = Some(role.clone());
        <XdgShellState as Dispatch<XdgSurface, _, Compositor>>::request(
            compositor, client, role, request, data, display, init,
        );
        compositor.new_role = None;
    }

    fn destroyed(
        compositor: &mut Compositor,
        client: ClientId,
        role: &XdgSurface,
        data: &XdgSurfaceUserData,
    ) {
        <XdgShellState as Dispatch<XdgSurface, _, Compositor>>::destroyed(
            compositor, client, role, data,
        );
    }
}

/// Keeps the shell that a surface comes from, which hears of the errors
/// between its popups.
impl Dispatch<XdgWmBase, XdgWmBaseUserData> for Compositor {
    fn request(
        compositor: &mut Compositor,
        client: &Client,
        shell: &XdgWmBase,
        request: xdg_wm_base::Request,
        data: &XdgWmBaseUserData,
        display: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        if let xdg_wm_base::Request::GetXdgSurface { surface, .. } = &request {
            with_states(surface, |states| {
                states
                    .data_map
                    .insert_if_missing_threadsafe(|| shell.clone());
            });
        }
        <XdgShellState as Dispatch<XdgWmBase, _, Compositor>>::request(
            compositor, client, shell, request, data, display, init,
        );
    }

    fn destroyed(
        compositor: &mut Compositor,
        client: ClientId,
        shell: &XdgWmBase,
        data: &XdgWmBaseUserData,
    ) {
        <XdgShellState as Dispatch<XdgWmBase, _, Compositor>>::destroyed(
            compositor, client, shell, data,
        );
    }
}

/// Refuses to close a popup before the ones that belong to it.
impl Dispatch<XdgPopup, XdgShellSurfaceUserData> for Compositor {
    fn request(
        compositor: &mut Compositor,
        client: &Client,
        popup: &XdgPopup,
        request: xdg_popup::Request,
        data: &XdgShellSurfaceUserData,
        display: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        if let xdg_popup::Request::Destroy = &request
            && let Some(closed) = compositor.shell_state.get_popup(popup)
        {
            let mut popups = compositor.shell_state.popup_surfaces().iter();
            let surface = closed.wl_surface();
            if popups.any(|other| other.get_parent_surface().as_ref() == Some(surface)) {
                let shell = with_states(surface, |states| states.data_map.get().cloned());
                let shell: XdgWmBase = shell.expect("a popup comes from a shell");
                let error = xdg_wm_base::Error::NotTheTopmostPopup;
                shell.post_error(error, "a popup closed before the one on it");
            }
        }
        <XdgShellState as Dispatch<XdgPopup, _, Compositor>>::request(
            compositor, client, popup, request, data, display, init,
        );
    }

    fn destroyed(
        compositor: &mut Compositor,
        client: ClientId,
        popup: &XdgPopup,
        data: &XdgShellSurfaceUserData,
    ) {
        <XdgShellState as Dispatch<XdgPopup, _, Compositor>>::destroyed(
            compositor, client, popup, data,
        );
    }
}

impl XdgDecorationHandler for Compositor {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| state.decoration_mode = Some(Mode::ServerSide));
        configure(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: Mode) {
        configure(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        configure(&toplevel);
    }
}

impl SeatHandler for Compositor {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Compositor> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Compositor>, focused: Option<&WlSurface>) {
        let client = focused.and_then(Resource::client);
        set_data_device_focus(&self.display, seat, client);
        self.input_method.follow_client(focused);
    }

    fn cursor_image(&mut self, _seat: &Seat<Compositor>, image: CursorImageStatus) {
        self.set_client_cursor(image);
    }
}

/// The shapes for the pointer come with those for pens, which this seat has
/// none of.
impl TabletSeatHandler for Compositor {}

/// The seat tells a new keyboard of its client which keys the user holds. The
/// client may have heard of others, because the input method takes and types
/// some, so the keyboard goes away and comes back with those that it heard of.
impl Dispatch<WlSeat, SeatUserData<Compositor>> for Compositor {
    fn request(
        compositor: &mut Compositor,
        client: &Client,
        seat: &WlSeat,
        request: wl_seat::Request,
        data: &SeatUserData<Compositor>,
        display: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        let binds = matches!(request, wl_seat::Request::GetKeyboard { .. });
        let keyboard = compositor.seat.get_keyboard().filter(|_| binds);
        let moves = keyboard.filter(|keyboard| keyboard.pressed_keys() != compositor.keys_heard());
        let focus = moves.and_then(|keyboard| Some((keyboard.current_focus()?, keyboard)));
        let focus = focus.filter(|(focus, _)| focus.id().same_client_as(&seat.id()));
        if let Some((_, keyboard)) = &focus {
            keyboard.set_focus(compositor, None, SERIAL_COUNTER.next_serial());
        }
        <SeatState<Compositor> as Dispatch<WlSeat, _, Compositor>>::request(
            compositor, client, seat, request, data, display, init,
        );
        if let Some((focus, keyboard)) = focus {
            keyboard.set_focus(compositor, Some(focus), SERIAL_COUNTER.next_serial());
        }
    }
}

/// The clipboard, which passes from client to client along with the keyboard.
impl SelectionHandler for Compositor {
    type SelectionUserData = ();
}

impl DataDeviceHandler for Compositor {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.clipboard_state
    }
}

impl BufferHandler for Compositor {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for Compositor {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl OutputHandler for Compositor {}

delegate_compositor!(Compositor);
delegate_cursor_shape!(Compositor);
delegate_data_device!(Compositor);
delegate_output!(Compositor);
delegate_global_dispatch!(Compositor: [WlSeat: SeatGlobalData<Compositor>] => SeatState<Compositor>);
delegate_dispatch!(Compositor: [WlPointer: PointerUserData<Compositor>] => SeatState<Compositor>);
delegate_dispatch!(Compositor: [WlKeyboard: KeyboardUserData<Compositor>] => SeatState<Compositor>);
delegate_dispatch!(Compositor: [WlTouch: TouchUserData<Compositor>] => SeatState<Compositor>);
delegate_shm!(Compositor);
delegate_xdg_decoration!(Compositor);
delegate_global_dispatch!(Compositor: [XdgWmBase: ()] => XdgShellState);
delegate_dispatch!(Compositor: [XdgPositioner: XdgPositionerUserData] => XdgShellState);
delegate_dispatch!(Compositor: [XdgToplevel: XdgShellSurfaceUserData] => XdgShellState);
