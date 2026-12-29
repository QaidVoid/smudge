//! A small Wayland compositor whose title bars Smudge draws.
//!
//! It stacks the windows of its clients on one output in memory, and gives
//! each a title bar and a window menu. A drag on the title moves the window,
//! and one on its edges resizes it. The menus of the clients show above their
//! windows. An input method types into the clients and into the fields of the
//! compositor. A panel lists the windows, and a launcher starts programs. Other
//! programs can open bars and launchers of their own. Text and files go from
//! program to program with a drag, also out of the launcher and onto the panel.
//!
//! Everything runs on one event loop: input reaches either a client or a
//! title bar, a timer draws the next frame once something asks for one, and an
//! idle compositor sleeps.

mod cursor;
mod drag;
mod drawing;
mod input_method;
pub mod keyboard;
pub mod launcher;
mod layers;
mod panel;
mod pointer;
mod popups;
mod protocols;
mod text_input;
mod title_bars;
mod virtual_keyboard;
mod windows;

use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Instant;

use smithay::desktop::{PopupGrab, PopupManager};
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{self, Interest, LoopHandle, PostAction, ping};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_surface::XdgSurface;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::WmCapabilities;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shell::xdg::{PopupSurface, XdgShellState};
use smithay::wayland::shm::ShmState;
use smudge::commands::WindowCommand;
use smudge::embed::HostRequest;

use drag::{Dragging, Incoming, Outgoing};
use drawing::Screen;
use input_method::InputMethod;
use keyboard::{HeldKey, LentKey};
use launcher::Programs;
use layers::Layers;
use panel::Panel;
use pointer::{Hold, Target};
use protocols::ClientState;
use title_bars::TitleBars;
use windows::{Framed, Menu};

pub use pointer::{LEFT_BUTTON, RIGHT_BUTTON};
pub use smithay::input::pointer::CursorIcon;

/// How many times a second a held key repeats, and after how many milliseconds.
const KEY_REPEAT: (i32, i32) = (30, 400);

/// What can go wrong between the compositor and its libraries.
pub type Error = Box<dyn std::error::Error>;

/// The compositor, which is the state of its event loop.
pub struct Compositor {
    display: DisplayHandle,
    events: LoopHandle<'static, Compositor>,
    compositor_state: CompositorState,
    shell_state: XdgShellState,
    _decoration_state: XdgDecorationState,
    shm_state: ShmState,
    clipboard_state: DataDeviceState,
    _cursor_shape_state: CursorShapeManagerState,
    seat_state: SeatState<Compositor>,
    seat: Seat<Compositor>,
    layers: Layers,
    bars: TitleBars,
    /// The object whose request runs, which a new window belongs to.
    new_role: Option<XdgSurface>,
    /// The windows, with the topmost last. Some may not show yet.
    windows: Vec<Framed>,
    /// The window menu, which has the keyboard while it shows.
    menu: Option<Menu>,
    /// The popups of all windows, and the hold that some have on the pointer
    /// and the keyboard.
    popups: PopupManager,
    popup_grab: Option<PopupGrab<Compositor>>,
    /// The objects that hear of the errors of the popups.
    popup_roles: Vec<(PopupSurface, XdgSurface)>,
    pointer: Point<f64, Logical>,
    /// When the pointer did something last, on the clock of its device.
    pointer_time: u32,
    /// What was under the pointer when that was last sent.
    over: Option<Target>,
    /// The buttons that are down, and what they belong to.
    buttons: Vec<u32>,
    hold: Option<Hold>,
    /// What the client below the pointer wants that to look like.
    client_cursor: CursorImageStatus,
    /// What goes along with the pointer, the files that a client still has to
    /// name, and what a client still has to take.
    drag: Option<Dragging>,
    incoming: Option<Incoming>,
    outgoing: Option<Outgoing>,
    /// What the clients heard of the buttons and of the keys since the last
    /// press of one. A client names one of these when it asks for something
    /// that only the user may set off.
    clicks: Vec<(Serial, WlSurface)>,
    strokes: Vec<(Serial, WlSurface)>,
    /// The keys that are down, and who heard of them.
    held_keys: Vec<HeldKey>,
    /// The presses that the input method has not handed back.
    lent_keys: Vec<LentKey>,
    input_method: InputMethod,
    /// The panel, once the host opened it, and what the launcher starts.
    panel: Option<Panel>,
    programs: Programs,
    output: Output,
    screen: Screen,
}

impl Compositor {
    /// Creates a compositor with an output of `size` pixels in memory, and
    /// adds its sources to an event loop. Call [`settle`](Self::settle) after
    /// each round of that loop.
    ///
    /// # Errors
    ///
    /// Returns an error when the output or the keyboard cannot be created.
    pub fn new(
        events: LoopHandle<'static, Compositor>,
        size: (i32, i32),
        scale: f64,
    ) -> Result<Compositor, Error> {
        let mut clients: Display<Compositor> = Display::new()?;
        let display = clients.handle();
        let readable = clients.backend().poll_fd().try_clone_to_owned()?;
        let source = Generic::new(readable, Interest::READ, calloop::Mode::Level);
        events.insert_source(source, move |_, _, compositor| {
            clients.dispatch_clients(compositor)?;
            Ok(PostAction::Continue)
        })?;

        let (ping, pinged) = ping::make_ping()?;
        events.insert_source(pinged, |(), (), _| {})?;

        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&display, "seat");
        let (rate, delay) = KEY_REPEAT;
        seat.add_keyboard(Default::default(), delay, rate)?;
        seat.add_pointer();

        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Memory".into(),
            model: "Memory".into(),
        };
        let input_method = InputMethod::new(&display)?;
        let output = Output::new("memory".into(), properties);
        output.create_global::<Compositor>(&display);
        set_mode(&output, size, scale);

        let mut compositor = Compositor {
            layers: Layers::new(&display),
            compositor_state: CompositorState::new::<Compositor>(&display),
            shell_state: XdgShellState::new_with_capabilities::<Compositor>(
                &display,
                [WmCapabilities::Maximize],
            ),
            _decoration_state: XdgDecorationState::new::<Compositor>(&display),
            shm_state: ShmState::new::<Compositor>(&display, []),
            clipboard_state: DataDeviceState::new::<Compositor>(&display),
            _cursor_shape_state: CursorShapeManagerState::new::<Compositor>(&display),
            seat_state,
            seat,
            display,
            events,
            bars: TitleBars::new(move || ping.ping()),
            new_role: None,
            windows: Vec::new(),
            menu: None,
            popups: PopupManager::default(),
            popup_grab: None,
            popup_roles: Vec::new(),
            pointer: (0.0, 0.0).into(),
            pointer_time: 0,
            over: None,
            buttons: Vec::new(),
            hold: None,
            client_cursor: CursorImageStatus::default_named(),
            drag: None,
            incoming: None,
            outgoing: None,
            clicks: Vec::new(),
            strokes: Vec::new(),
            held_keys: Vec::new(),
            lent_keys: Vec::new(),
            input_method,
            panel: None,
            programs: Programs::default(),
            screen: Screen::new(&output)?,
            output,
        };
        compositor.arrange_layers();
        Ok(compositor)
    }

    /// Gives the output another size in pixels and another scale. The maximized
    /// windows fill it again, and the others stay where they are as long as
    /// their title bars are in reach. Menus close, because their place was found
    /// for the old size.
    ///
    /// # Errors
    ///
    /// Returns an error when the memory for the output cannot be created.
    pub fn resize(&mut self, size: (i32, i32), scale: f64) -> Result<(), Error> {
        set_mode(&self.output, size, scale);
        self.screen.resize(&self.output)?;
        self.close_menu();
        self.end_popup_grab();
        self.windows.iter().for_each(Framed::dismiss_popups);
        self.dismiss_layer_popups();
        self.arrange_layers();
        self.give_keys();
        self.fit_panel();
        self.refit_windows();
        Ok(())
    }

    /// Takes a client that connected.
    ///
    /// # Errors
    ///
    /// Returns an error when the connection is already broken.
    pub fn connect(&mut self, stream: UnixStream) -> std::io::Result<()> {
        let data = Arc::new(ClientState::default());
        self.display.insert_client(stream, data).map(drop)
    }

    /// Takes the program that is the input method. It gets the keys before
    /// the clients do and types into all of them, so the compositor starts it
    /// itself and trusts nothing else that connects.
    ///
    /// # Errors
    ///
    /// Returns an error when the connection is already broken.
    pub fn connect_input_method(&mut self, stream: UnixStream) -> std::io::Result<()> {
        let data = Arc::new(ClientState::of_input_method());
        self.display.insert_client(stream, data).map(drop)
    }

    /// Ends a round of the event loop: does what the title bars asked for,
    /// plans the next frame and sends the clients what is waiting for them.
    pub fn settle(&mut self) {
        self.fit_layers();
        self.answer_requests();
        if self.screen.changed {
            self.update_hover(false);
            self.list_windows();
        }
        self.plan_frame();
        if let Err(error) = self.display.flush_clients() {
            eprintln!("a client did not get its events: {error}");
        }
    }

    /// Returns when the next frame is due, or `None` while the compositor
    /// sleeps until something happens.
    pub fn next_frame(&self) -> Option<Instant> {
        self.screen.next_frame()
    }

    /// Does what the title bars and the menu asked for. This follows each
    /// event they get, so a request always meets the press it came from.
    fn answer_requests(&mut self) {
        for request in self.bars.app.take_requests() {
            let (from, command) = match request {
                HostRequest::Window(from, command) => (from, command),
                HostRequest::WantedSize(_) => {
                    self.fit_menu();
                    continue;
                }
                HostRequest::TextInput(_, field) => {
                    self.input_method.follow(field);
                    self.screen.changed = true;
                    continue;
                }
                HostRequest::Drag(surface, Some(drag)) => {
                    self.start_app_drag(surface, drag);
                    continue;
                }
                HostRequest::Drag(_, None) => {
                    self.cancel_drag();
                    continue;
                }
                HostRequest::DragIcon(_, icon) => {
                    self.show_app_icon(&icon);
                    continue;
                }
                _ => continue,
            };
            let menu = self.menu.as_ref().filter(|menu| menu.drawn.id() == from);
            match (command, menu.map(|menu| menu.owner)) {
                (WindowCommand::Close, Some(owner)) => {
                    let menu = self.menu.as_ref();
                    let name = menu.and_then(|menu| menu.name.take());
                    if let Some((bar, name)) = owner.zip(name) {
                        self.name_window(bar, name);
                    }
                    self.close_menu();
                }
                (WindowCommand::Close, None) => {
                    if let Some(framed) = self.window(from) {
                        framed.toplevel.send_close();
                    }
                }
                (WindowCommand::ToggleMaximize, owner) => {
                    let bar = owner.flatten().unwrap_or(from);
                    if let Some(framed) = self.window(bar).filter(|framed| framed.can_toggle()) {
                        let maximized = !framed.state.maximized;
                        self.maximize(bar, maximized);
                    }
                }
                (WindowCommand::Focus, None) => self.raise(from),
                (WindowCommand::Move, None) => self.start_move(from),
                (WindowCommand::ShowMenu(at), None) => {
                    self.open_menu(from, (at.x as i32, at.y as i32));
                }
                _ => {}
            }
        }
    }
}

/// Tells an output and its clients its size in pixels and its scale. The
/// output forgets the size it had, which it cannot go back to.
fn set_mode(output: &Output, size: (i32, i32), scale: f64) {
    let mode = Mode {
        size: size.into(),
        refresh: 60_000,
    };
    let scale = Scale::Fractional(scale);
    let before = output.current_mode().filter(|before| *before != mode);
    output.change_current_state(Some(mode), None, Some(scale), Some((0, 0).into()));
    if let Some(before) = before {
        output.delete_mode(before);
    }
}
