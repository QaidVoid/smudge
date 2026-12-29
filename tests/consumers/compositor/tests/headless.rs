//! Runs the compositor without a screen, with clients in the same process.

mod cursors;
mod drags;
mod host;
mod layers;
mod overlay;
mod shell;
mod typing;

use std::collections::HashMap;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use consumer_compositor::keyboard::key_event;
use consumer_compositor::{Compositor, LEFT_BUTTON, RIGHT_BUTTON};
use smithay::backend::input::{Axis, ButtonState, KeyState, Keycode};
use smithay::input::keyboard::{Keysym, ModifiersState};
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::EventLoop;
use smudge::core::input::Key;
use typing::{Heard, Typist};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_callback::WlCallback,
    wl_compositor::WlCompositor,
    wl_data_device::WlDataDevice,
    wl_data_device_manager::WlDataDeviceManager,
    wl_keyboard,
    wl_output::{self, WlOutput},
    wl_pointer,
    wl_registry::WlRegistry,
    wl_seat::WlSeat,
    wl_shm,
    wl_shm_pool::WlShmPool,
    wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface,
    wl_surface::{self, WlSurface},
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::xdg::shell::client::xdg_popup::{self, XdgPopup};
use wayland_protocols::xdg::shell::client::xdg_positioner::{self, XdgPositioner};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;

/// The size of the output in logical pixels.
const OUTPUT: (i32, i32) = (400, 300);

/// The size of a client's window.
const WINDOW: (i32, i32) = (200, 100);

/// The color of the client's window, with blue first.
const GREEN: [u8; 4] = [0, 200, 0, 255];

/// The color of the client's popups.
const BLUE: [u8; 4] = [200, 0, 0, 255];

/// The colors of popups that a test tells apart.
const RED: [u8; 4] = [0, 0, 200, 255];
const YELLOW: [u8; 4] = [0, 200, 200, 255];

/// A compositor on its event loop, with the scale of its output.
struct Desk {
    events: EventLoop<'static, Compositor>,
    compositor: Compositor,
    clients: Vec<Client>,
    /// The input method, if a test has one.
    typist: Option<Typist>,
    scale: f64,
    /// The time of the last key.
    time: u32,
}

/// A client with one window.
struct Client {
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    shell: XdgWmBase,
    layer_shell: ZwlrLayerShellV1,
    seat: WlSeat,
    mouse: wl_pointer::WlPointer,
    shapes: WpCursorShapeDeviceV1,
    clipboards: WlDataDeviceManager,
    clipboard: WlDataDevice,
    text_inputs: ZwpTextInputManagerV3,
    shm: wl_shm::WlShm,
    surface: WlSurface,
    role: XdgSurface,
    window: XdgToplevel,
}

/// What the compositor told a client.
#[derive(Default)]
struct Told {
    /// The surface of the window with what its pixels come from.
    surface: Option<(WlSurface, wl_shm::WlShm)>,
    /// The surfaces of further windows.
    others: Vec<(XdgSurface, WlSurface)>,
    /// Whether the client leaves what it is asked for unanswered, with the
    /// serial of the last such request.
    waits: bool,
    unanswered: Option<u32>,
    /// The size of the pixels the client showed last.
    size: (i32, i32),
    /// The size that the compositor asked for last.
    wanted: (i32, i32),
    /// Whether the window was to look active, for each configuration.
    activated: Vec<bool>,
    /// What the compositor can do with a window.
    capabilities: Vec<u8>,
    closes: usize,
    /// The popups in the order they opened.
    popups: Vec<Popup>,
    /// The layer surfaces in the order they opened.
    layers: Vec<layers::Layered>,
    /// How many frames the client may draw, and on how many outputs it is.
    frames: usize,
    outputs: usize,
    /// The serial that the pointer came with last.
    entered: Option<u32>,
    drags: drags::Drags,
    /// Whether the client has the pointer, and the keyboard.
    has_pointer: bool,
    has_keys: bool,
    /// The surfaces that the pointer and the keyboard came to last.
    pointed: Option<WlSurface>,
    typed: Option<WlSurface>,
    /// The serials of the buttons and keys that went down or up. A popup that
    /// takes the pointer names the last one.
    serials: Vec<u32>,
    /// The sizes that an output says it can have.
    modes: Vec<(i32, i32)>,
    /// How often the client got the keyboard.
    keys_given: usize,
    /// The pointer's buttons and the keys that went down and up, in order.
    buttons: Vec<bool>,
    keys: Vec<(u32, bool)>,
    /// The keys that the client takes for held.
    held: Held,
    /// A keyboard that the client bound later, and what is held on that.
    second: Option<(wl_keyboard::WlKeyboard, Held)>,
    /// How far the wheel turned down.
    scrolled: f64,
    /// The kinds of data that the clipboard offers.
    offered: Vec<String>,
    /// The modifiers that are held, as the bits of the keymap.
    modifiers: u32,
    /// How often the pointer moved over the client, and where it was last.
    motions: usize,
    pointer: (f64, f64),
    /// What the input method sent to the client's field.
    heard: Heard,
}

/// The keys that a program takes for held. It fails the test when a key goes
/// down twice, or comes up without having been down.
#[derive(Debug, Default, PartialEq)]
struct Held(Vec<u32>);

impl Held {
    fn hears(&mut self, code: u32, pressed: bool) {
        let index = self.0.iter().position(|held| *held == code);
        match (pressed, index) {
            (true, None) => self.0.push(code),
            (false, Some(index)) => drop(self.0.remove(index)),
            (true, Some(_)) => panic!("the key {code} went down twice"),
            (false, None) => panic!("the key {code} came up and was not down"),
        }
    }
}

/// A popup of a client.
struct Popup {
    surface: WlSurface,
    role: XdgSurface,
    popup: XdgPopup,
    /// The place next to its parent and the size that the compositor chose.
    area: (i32, i32, i32, i32),
    color: [u8; 4],
    is_dismissed: bool,
}

/// Where a popup goes next to its parent.
struct Place {
    /// The place in the parent that the popup starts from.
    at: (i32, i32),
    size: (i32, i32),
    /// Where the popup is from there.
    gravity: xdg_positioner::Gravity,
    /// What may change when the output has no room.
    adjustment: xdg_positioner::ConstraintAdjustment,
}

impl Place {
    /// A popup to the right of and below a place in the parent, which slides
    /// to stay on the output.
    fn below(at: (i32, i32), size: (i32, i32)) -> Place {
        type Adjustment = xdg_positioner::ConstraintAdjustment;
        Place {
            at,
            size,
            gravity: xdg_positioner::Gravity::BottomRight,
            adjustment: Adjustment::SlideX | Adjustment::SlideY,
        }
    }
}

impl Desk {
    fn new(scale: f64) -> Desk {
        let events = EventLoop::try_new().expect("the event loop starts");
        let pixels = |logical: i32| (f64::from(logical) * scale) as i32;
        let size = (pixels(OUTPUT.0), pixels(OUTPUT.1));
        let compositor =
            Compositor::new(events.handle(), size, scale).expect("the compositor starts");
        Desk {
            events,
            compositor,
            clients: Vec::new(),
            typist: None,
            scale,
            time: 0,
        }
    }

    /// Opens a window with a title and lets it show.
    fn open(&mut self, title: &str) {
        let mut client = self.connected(title);
        client.told.waits = false;
        client.surface.commit();
        self.clients.push(client);
        self.rest();
    }

    /// Connects a client whose window has no commit yet, and which answers
    /// nothing by itself.
    fn connect(&mut self, title: &str) {
        let client = self.connected(title);
        self.clients.push(client);
        self.rest();
    }

    fn connected(&mut self, title: &str) -> Client {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        self.compositor.connect(ours).expect("the client connects");
        let connection = Connection::from_socket(theirs).expect("the client connects");
        let title = title.to_owned();
        let opening = std::thread::spawn(move || Client::connect(connection, &title));
        while !opening.is_finished() {
            self.round(Duration::from_millis(1));
        }
        opening.join().expect("the client connects")
    }

    /// Runs one round of the event loop and lets the clients answer.
    fn round(&mut self, wait: Duration) {
        let events = &mut self.events;
        events
            .dispatch(wait, &mut self.compositor)
            .expect("the round runs");
        self.compositor.settle();
        for client in &mut self.clients {
            client.answer();
        }
        if let Some(typist) = &mut self.typist {
            typist.answer();
        }
    }

    /// Runs the event loop until nothing is planned any more, except for the
    /// next blink of a caret.
    fn rest(&mut self) {
        let start = Instant::now();
        let mut quiet = 0;
        while quiet < 3 {
            self.round(Duration::from_millis(1));
            let soon = Instant::now() + Duration::from_millis(50);
            let sleeps = self.compositor.next_frame().is_none_or(|due| due > soon);
            quiet = if sleeps { quiet + 1 } else { 0 };
            assert!(start.elapsed() < Duration::from_secs(5), "it never rests");
        }
    }

    fn point(&mut self, x: i32, y: i32) {
        let location = (f64::from(x), f64::from(y)).into();
        self.compositor.pointer_moved(location, 0);
        self.compositor.settle();
    }

    fn button(&mut self, state: ButtonState) {
        self.compositor.pointer_button(LEFT_BUTTON, state, 0);
        self.compositor.settle();
    }

    /// Scrolls down by some pixels, or up if there are less than none.
    fn scroll(&mut self, by: f64) {
        let turn = AxisFrame::new(0).value(Axis::Vertical, by);
        self.compositor.pointer_scrolled(turn);
        self.compositor.settle();
    }

    /// Presses and releases a button at a place, and lets the clients answer.
    fn click(&mut self, (x, y): (i32, i32), button: u32) {
        self.point(x, y);
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.compositor.pointer_button(button, state, 0);
            self.compositor.settle();
        }
        self.rest();
    }

    /// Drags with the left button from one place to another.
    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.point(from.0, from.1);
        self.button(ButtonState::Pressed);
        self.rest();
        self.point((from.0 + to.0) / 2, (from.1 + to.1) / 2);
        self.rest();
        self.point(to.0, to.1);
        self.rest();
        self.button(ButtonState::Released);
        self.rest();
    }

    /// Opens a popup that takes the pointer and the keyboard, below the window
    /// of a client. A client that heard of no press yet hears of a key first.
    fn open_menu(&mut self, client: usize, at: (i32, i32)) {
        if self.clients[client].told.serials.is_empty() {
            self.key(LETTER);
            self.rest();
            self.clients[client].told.keys.clear();
        }
        let role = self.clients[client].role.clone();
        self.clients[client].open_popup(&role, Place::below(at, (60, 40)), true);
        self.rest();
    }

    /// Returns where the green of a client's window is on the output, as its
    /// left, top, right and bottom.
    fn content(&mut self) -> (i32, i32, i32, i32) {
        self.shown(GREEN)
    }

    /// Returns where a color is on the output.
    fn shown(&mut self, color: [u8; 4]) -> (i32, i32, i32, i32) {
        let pixels = self.area((0, 0), OUTPUT);
        let mut found = (OUTPUT.0, OUTPUT.1, 0, 0);
        for (at, pixel) in pixels.iter().enumerate() {
            let (x, y) = (at as i32 % OUTPUT.0, at as i32 / OUTPUT.0);
            if pixel[..3] == color[..3] {
                found = (
                    found.0.min(x),
                    found.1.min(y),
                    found.2.max(x + 1),
                    found.3.max(y + 1),
                );
            }
        }
        found
    }

    /// Returns where a color is on the output, if it is anywhere.
    fn shown_or_none(&mut self, color: [u8; 4]) -> Option<(i32, i32, i32, i32)> {
        Some(self.shown(color)).filter(|area| area.2 > 0)
    }

    /// Returns the colors of an area, each once.
    fn look(&mut self, at: (i32, i32), size: (i32, i32)) -> Vec<[u8; 4]> {
        let mut colors = self.area(at, size);
        colors.iter_mut().for_each(|color| color[3] = 255);
        colors.sort_unstable();
        colors.dedup();
        colors
    }

    /// Opens the menu of a window with a press on its title bar, which starts
    /// at `bar`, and returns the area of the menu above and below that bar.
    fn window_menu(&mut self, at: (i32, i32), bar: i32) -> (i32, i32, i32, i32) {
        self.point(at.0, at.1);
        self.rest();
        let before = self.area((0, 0), OUTPUT);
        self.click(at, RIGHT_BUTTON);
        let after = self.area((0, 0), OUTPUT);
        let logical = |at: usize| (at as f64 / self.scale) as i32;
        let width = (f64::from(OUTPUT.0) * self.scale) as usize;
        let changed = (0..after.len()).filter(|&at| before[at] != after[at]);
        let places = changed.map(|at| (logical(at % width), logical(at / width)));
        let outside = places.filter(|(_, y)| !(bar..bar + 30).contains(y));
        outside.fold((OUTPUT.0, OUTPUT.1, 0, 0), |found, (x, y)| {
            (
                found.0.min(x),
                found.1.min(y),
                found.2.max(x + 1),
                found.3.max(y + 1),
            )
        })
    }

    fn key(&mut self, code: u32) {
        self.key_goes(code, KeyState::Pressed);
        self.key_goes(code, KeyState::Released);
    }

    fn key_goes(&mut self, code: u32, state: KeyState) {
        self.time += 1;
        self.compositor.key(Keycode::new(code), state, self.time);
        self.compositor.settle();
    }

    /// Returns the pixels of an area of the output, given in logical pixels.
    fn area(&mut self, (x, y): (i32, i32), (width, height): (i32, i32)) -> Vec<[u8; 4]> {
        let pixels = self.compositor.pixels().expect("the output is readable");
        let scaled = |logical: i32| (f64::from(logical) * self.scale) as usize;
        let stride = scaled(OUTPUT.0);
        let mut area = Vec::new();
        for row in scaled(y)..scaled(y + height) {
            for column in scaled(x)..scaled(x + width) {
                let at = (row * stride + column) * 4;
                area.push(
                    pixels[at..at + 4]
                        .try_into()
                        .expect("a pixel has four bytes"),
                );
            }
        }
        area
    }

    /// Asserts that the last frame changed something, and only inside an area
    /// given in logical pixels.
    fn assert_changed_within(&self, (x, y): (i32, i32), (width, height): (i32, i32)) {
        let changes = self.compositor.changes();
        assert!(!changes.is_empty(), "nothing changed");
        for change in changes {
            let inside = change.loc.x >= x
                && change.loc.y >= y
                && change.loc.x + change.size.w <= x + width
                && change.loc.y + change.size.h <= y + height;
            assert!(inside, "{change:?} is outside");
        }
    }
}

impl Client {
    fn connect(connection: Connection, title: &str) -> Client {
        let (globals, queue) =
            registry_queue_init::<Told>(&connection).expect("the compositor has globals");
        let handle = queue.handle();
        let compositor: WlCompositor = globals.bind(&handle, 1..=4, ()).expect("a compositor");
        let subcompositor = globals.bind(&handle, 1..=1, ()).expect("subsurfaces");
        let shm: wl_shm::WlShm = globals.bind(&handle, 1..=1, ()).expect("shared memory");
        let shell: XdgWmBase = globals.bind(&handle, 1..=5, ()).expect("a shell");
        let layer_shell = globals.bind(&handle, 1..=4, ()).expect("a layer shell");
        let seat: WlSeat = globals.bind(&handle, 1..=5, ()).expect("a seat");
        let _: WlOutput = globals.bind(&handle, 1..=1, ()).expect("an output");
        let clipboards: WlDataDeviceManager = globals.bind(&handle, 1..=3, ()).expect("clipboards");
        let clipboard = clipboards.get_data_device(&seat, &handle, ());
        let text_inputs = globals.bind(&handle, 1..=1, ()).expect("text input");
        let mouse = seat.get_pointer(&handle, ());
        let shapes: WpCursorShapeManagerV1 = globals.bind(&handle, 1..=1, ()).expect("shapes");
        let shapes = shapes.get_pointer(&mouse, &handle, ());
        seat.get_keyboard(&handle, ());

        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, ());
        let window = role.get_toplevel(&handle, ());
        window.set_title(title.to_owned());
        connection.flush().expect("the client is connected");
        let told = Told {
            surface: Some((surface.clone(), shm.clone())),
            waits: true,
            ..Told::default()
        };
        Client {
            connection,
            queue,
            told,
            compositor,
            subcompositor,
            shell,
            layer_shell,
            seat,
            mouse,
            shapes,
            clipboards,
            clipboard,
            text_inputs,
            shm,
            surface,
            role,
            window,
        }
    }

    /// Shows pixels of a size on a surface, whatever the compositor thinks.
    fn attach(&self, surface: &WlSurface, size: (i32, i32)) {
        let pixels = buffer(&self.shm, size, GREEN, &self.queue.handle());
        surface.attach(Some(&pixels), 0, 0);
        surface.commit();
    }

    /// Describes a place for a popup.
    fn positioner(&self, place: Place) -> XdgPositioner {
        let positioner = self.shell.create_positioner(&self.queue.handle(), ());
        positioner.set_size(place.size.0, place.size.1);
        positioner.set_anchor_rect(place.at.0, place.at.1, 1, 1);
        positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
        positioner.set_gravity(place.gravity);
        positioner.set_constraint_adjustment(place.adjustment);
        positioner
    }

    /// Opens a popup next to a window or another popup, which may take the
    /// pointer and the keyboard.
    fn open_popup(&mut self, parent: &XdgSurface, place: Place, takes_input: bool) {
        let handle = self.queue.handle();
        let surface = self.compositor.create_surface(&handle, ());
        let role = self.shell.get_xdg_surface(&surface, &handle, ());
        let popup = role.get_popup(Some(parent), &self.positioner(place), &handle, ());
        if takes_input {
            let serial = self.told.serials.last().expect("a press opens it");
            popup.grab(&self.seat, *serial);
        }
        surface.commit();
        self.told.popups.push(Popup {
            surface,
            role,
            popup,
            area: (0, 0, 0, 0),
            color: BLUE,
            is_dismissed: false,
        });
    }

    /// Opens another window.
    fn open_window(&mut self) {
        let handle = self.queue.handle();
        let surface = self.compositor.create_surface(&handle, ());
        let role = self.shell.get_xdg_surface(&surface, &handle, ());
        role.get_toplevel(&handle, ());
        surface.commit();
        self.told.others.push((role, surface));
    }

    /// Closes the popup that opened last.
    fn close_popup(&mut self) {
        let closed = self.told.popups.pop().expect("a popup");
        closed.popup.destroy();
        closed.role.destroy();
        closed.surface.destroy();
    }

    /// Allows the window no other size.
    fn fix_size(&self) {
        self.window.set_min_size(WINDOW.0, WINDOW.1);
        self.window.set_max_size(WINDOW.0, WINDOW.1);
        self.surface.commit();
    }

    /// Takes the pixels of the window away.
    fn hide(&self) {
        self.surface.attach(None, 0, 0);
        self.surface.commit();
    }

    /// Asserts that the client was told off for pixels it showed too early.
    fn assert_unconfigured(&self) {
        self.assert_error(&self.role, xdg_surface::Error::UnconfiguredBuffer as u32);
    }

    /// Asserts that an object got an error, which ends the connection.
    fn assert_error<P: Proxy>(&self, object: &P, code: u32) {
        let error = self.connection.protocol_error().expect("an error");
        assert_eq!(
            (&error.object_interface[..], error.object_id, error.code),
            (P::interface().name, object.id().protocol_id(), code)
        );
    }

    /// Answers the last configuration that it left unanswered.
    fn answer_late(&self) {
        let serial = self.told.unanswered.expect("a configuration");
        self.role.ack_configure(serial);
        self.attach(&self.surface, self.told.wanted);
    }

    /// Reads what the compositor sent, without waiting for it.
    fn answer(&mut self) {
        if let Some(waiting) = self.queue.prepare_read() {
            let _ = waiting.read();
        }
        let read = self.queue.dispatch_pending(&mut self.told).is_ok();
        let is_connected = read && self.connection.flush().is_ok();
        assert!(is_connected || self.connection.protocol_error().is_some());
    }
}

/// Creates a buffer of a size and a color in shared memory.
fn buffer<S>(
    shm: &wl_shm::WlShm,
    (width, height): (i32, i32),
    color: [u8; 4],
    handle: &QueueHandle<S>,
) -> WlBuffer
where
    S: Dispatch<WlShmPool, ()> + Dispatch<WlBuffer, ()> + 'static,
{
    let name = format!("{}/{:p}", env!("CARGO_TARGET_TMPDIR"), &width);
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&name)
        .expect("the file opens");
    std::fs::remove_file(&name).expect("the file is ours");
    file.write_all(&color.repeat((width * height) as usize))
        .expect("the pixels fit");
    let pool = shm.create_pool(file.as_fd(), width * height * 4, handle, ());
    let format = wl_shm::Format::Xrgb8888;
    pool.create_buffer(0, width, height, width * 4, format, handle, ())
}

impl Dispatch<XdgSurface, ()> for Told {
    fn event(
        told: &mut Told,
        role: &XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            if told.waits {
                told.unanswered = Some(serial);
                return;
            }
            role.ack_configure(serial);
            if let Some(popup) = told.popups.iter().find(|popup| popup.role == *role) {
                let (_, shm) = told.surface.as_ref().expect("shared memory");
                let size = (popup.area.2, popup.area.3);
                let pixels = buffer(shm, size, popup.color, handle);
                popup.surface.attach(Some(&pixels), 0, 0);
                popup.surface.commit();
            } else if let Some((surface, shm)) = &told.surface {
                told.size = match told.wanted {
                    (0, 0) => WINDOW,
                    wanted => wanted,
                };
                let mut others = told.others.iter();
                let other = others.find(|(other, _)| other == role);
                let surface = other.map_or(surface, |(_, surface)| surface);
                let pixels = buffer(shm, told.size, GREEN, handle);
                surface.attach(Some(&pixels), 0, 0);
                surface.commit();
            }
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Told {
    fn event(
        told: &mut Told,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        match event {
            xdg_toplevel::Event::Close => told.closes += 1,
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                told.wanted = (width, height);
                let active = (xdg_toplevel::State::Activated as u32).to_ne_bytes();
                told.activated
                    .push(states.chunks(4).any(|state| state == active));
            }
            xdg_toplevel::Event::WmCapabilities { capabilities } => {
                told.capabilities = capabilities;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Told {
    fn event(
        told: &mut Told,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        match event {
            wl_pointer::Event::Axis { value, .. } => told.scrolled += value,
            wl_pointer::Event::Enter {
                surface, serial, ..
            } => {
                told.entered = Some(serial);
                told.has_pointer = true;
                told.pointed = Some(surface);
            }
            wl_pointer::Event::Leave { .. } => told.has_pointer = false,
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                told.motions += 1;
                told.pointer = (surface_x, surface_y);
            }
            wl_pointer::Event::Button { state, serial, .. } => {
                told.serials.push(serial);
                let pressed = WEnum::Value(wl_pointer::ButtonState::Pressed);
                told.buttons.push(state == pressed);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Told {
    fn event(
        told: &mut Told,
        keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        let second = told.second.as_mut().filter(|second| second.0 == *keyboard);
        let is_second = second.is_some();
        let held = second.map_or(&mut told.held, |second| &mut second.1);
        match event {
            wl_keyboard::Event::Enter { surface, keys, .. } => {
                let codes = keys
                    .as_chunks()
                    .0
                    .iter()
                    .map(|code| u32::from_ne_bytes(*code) + 8);
                *held = Held(codes.collect());
                if is_second {
                    return;
                }
                told.typed = Some(surface);
                told.has_keys = true;
                told.keys_given += 1;
            }
            wl_keyboard::Event::Leave { .. } => {
                told.has_keys = false;
                *held = Held::default();
            }
            wl_keyboard::Event::Key {
                key, state, serial, ..
            } => {
                let pressed = WEnum::Value(wl_keyboard::KeyState::Pressed);
                held.hears(key + 8, state == pressed);
                if is_second {
                    return;
                }
                told.serials.push(serial);
                told.keys.push((key + 8, state == pressed));
            }
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                told.modifiers = mods_depressed;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlSurface,
        event: wl_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        match event {
            wl_surface::Event::Enter { .. } => told.outputs += 1,
            wl_surface::Event::Leave { .. } => told.outputs -= 1,
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlOutput,
        event: wl_output::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        if let wl_output::Event::Mode { width, height, .. } = event {
            told.modes.push((width, height));
        }
    }
}

impl Dispatch<WlCallback, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlCallback,
        _: <WlCallback as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        told.frames += 1;
    }
}

impl Dispatch<XdgPopup, ()> for Told {
    fn event(
        told: &mut Told,
        popup: &XdgPopup,
        event: xdg_popup::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        let mut popups = told.popups.iter_mut();
        let Some(popup) = popups.find(|one| one.popup == *popup) else {
            return;
        };
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => popup.area = (x, y, width, height),
            xdg_popup::Event::PopupDone => popup.is_dismissed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Told {
    fn event(
        _: &mut Told,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
    }
}

delegate_noop!(Told: WlDataDeviceManager);
delegate_noop!(Told: WlCompositor);
delegate_noop!(Told: WlShmPool);
delegate_noop!(Told: ignore WlSeat);
delegate_noop!(Told: WlSubcompositor);
delegate_noop!(Told: WlSubsurface);
delegate_noop!(Told: XdgPositioner);
delegate_noop!(Told: ZwpTextInputManagerV3);
delegate_noop!(Told: ignore WlBuffer);
delegate_noop!(Told: ignore wl_shm::WlShm);
delegate_noop!(Told: ignore XdgWmBase);

/// Counts the different colors of an area.
fn colors(area: &[[u8; 4]]) -> usize {
    let mut seen = HashMap::new();
    for pixel in area {
        *seen.entry(pixel).or_insert(0) += 1;
    }
    seen.len()
}

/// The area of the first window's title, without its buttons.
const TITLE: ((i32, i32), (i32, i32)) = ((20, 20), (120, 30));

/// The area of the first window's title bar.
const BAR: ((i32, i32), (i32, i32)) = ((20, 20), (200, 30));

/// A place on the first window's close button.
const CLOSE: (i32, i32) = (200, 34);

/// A place on the first window's maximize button.
const MAXIMIZE: (i32, i32) = (166, 34);

/// The codes of some keys.
const ESCAPE: u32 = 9;
const TAB: u32 = 23;
const ENTER: u32 = 36;
const SHIFT: u32 = 50;
const LETTER: u32 = 38;
const F3: u32 = 69;
const F10: u32 = 76;
const LOGO: u32 = 133;

#[test]
fn a_window_shows_below_its_title() {
    for scale in [1.0, 1.5] {
        let mut desk = Desk::new(scale);
        desk.open("Terminal");
        assert!(colors(&desk.area(TITLE.0, TITLE.1)) > 8, "text has edges");
        let content = desk.area((22, 52), (196, 94));
        assert!(content.iter().all(|pixel| pixel[..3] == GREEN[..3]));
        let before = desk.area(TITLE.0, TITLE.1);
        desk.clients[0].window.set_title("Editor".to_owned());
        desk.rest();
        assert_ne!(desk.area(TITLE.0, TITLE.1), before);
    }
}

#[test]
fn a_changed_title_repaints_only_its_bar() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    desk.clients[0].window.set_title("Three".to_owned());
    desk.rest();
    desk.assert_changed_within(TITLE.0, TITLE.1);
}

#[test]
fn the_close_button_lights_up_and_asks_the_client_to_close() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let plain = desk.area(BAR.0, BAR.1);
    desk.point(CLOSE.0, CLOSE.1);
    desk.rest();
    let hovered = desk.area(BAR.0, BAR.1);
    assert!(hovered != plain);
    desk.assert_changed_within(BAR.0, BAR.1);

    desk.button(ButtonState::Pressed);
    desk.rest();
    assert!(desk.area(BAR.0, BAR.1) != hovered);
    assert_eq!(desk.clients[0].told.closes, 0);
    desk.button(ButtonState::Released);
    desk.rest();
    assert_eq!(desk.clients[0].told.closes, 1);

    desk.point(1, 1);
    desk.rest();
    assert_eq!(desk.area(BAR.0, BAR.1), plain);
}

#[test]
fn a_press_on_a_title_bar_clicks_nothing_when_the_screen_loses_the_mouse() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(CLOSE.0, CLOSE.1);
    desk.button(ButtonState::Pressed);
    desk.compositor.release_buttons(0);
    desk.rest();
    assert_eq!(desk.clients[0].told.closes, 0);
    assert_eq!(desk.clients[0].told.buttons, []);
    assert!(!desk.compositor.is_pressed());
    desk.click(CLOSE, LEFT_BUTTON);
    assert_eq!(desk.clients[0].told.closes, 1);
}

#[test]
fn a_drag_on_the_title_moves_the_window() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(40, 34);
    desk.rest();
    let bar = desk.area(BAR.0, BAR.1);
    desk.button(ButtonState::Pressed);
    desk.point(70, 84);
    desk.point(90, 134);
    desk.button(ButtonState::Released);
    desk.point(300, 200);
    desk.rest();
    assert!(desk.area((70, 120), BAR.1) == bar);
    assert_eq!(colors(&desk.area(BAR.0, BAR.1)), 1);
    assert_eq!(desk.clients[0].told.closes, 0);
}

#[test]
fn the_keyboard_opens_the_window_menu_and_works_in_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let plain = desk.area((0, 0), OUTPUT);
    let open = |desk: &mut Desk| {
        desk.key_goes(LOGO, KeyState::Pressed);
        desk.key(F10);
        desk.key_goes(LOGO, KeyState::Released);
        desk.rest();
    };
    open(&mut desk);
    assert!(desk.area((0, 0), OUTPUT) != plain, "the menu shows");
    desk.key(ESCAPE);
    desk.key(ENTER);
    desk.rest();
    assert!(desk.area((0, 0), OUTPUT) == plain, "the menu is gone");
    assert_eq!(desk.clients[0].told.closes, 0);

    open(&mut desk);
    for key in [TAB, TAB, ENTER] {
        desk.key(key);
    }
    desk.rest();
    assert_eq!(desk.clients[0].told.closes, 1);
    assert!(desk.area((0, 0), OUTPUT) == plain, "a choice ends the menu");
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn a_secondary_press_on_the_title_opens_a_menu_that_a_press_elsewhere_closes() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let (beside, menu) = ((300, 200), ((60, 40), (120, 60)));
    desk.click(beside, LEFT_BUTTON);
    let plain = desk.area(menu.0, menu.1);
    desk.click((60, 40), RIGHT_BUTTON);
    desk.point(beside.0, beside.1);
    desk.rest();
    assert!(desk.area(menu.0, menu.1) != plain, "the menu shows");
    desk.click(beside, LEFT_BUTTON);
    assert!(desk.area(menu.0, menu.1) == plain, "the menu is gone");
}

#[test]
fn a_window_maximizes_and_comes_back_to_its_place() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let floating = (20, 50, 220, 150);
    assert_eq!(desk.content(), floating);
    desk.click(MAXIMIZE, LEFT_BUTTON);
    assert_eq!(desk.content(), (0, 30, OUTPUT.0, OUTPUT.1));
    desk.drag((100, 15), (150, 80));
    assert_eq!(desk.content(), (0, 30, OUTPUT.0, OUTPUT.1));

    desk.click((OUTPUT.0 - 54, 15), LEFT_BUTTON);
    assert_eq!(desk.content(), floating);
    desk.clients[0].window.set_maximized();
    desk.rest();
    assert_eq!(desk.content(), (0, 30, OUTPUT.0, OUTPUT.1));
    desk.clients[0].window.unset_maximized();
    desk.rest();
    assert_eq!(desk.content(), floating);
}

#[test]
fn an_edge_or_corner_resizes_the_window_and_the_opposite_one_stays() {
    for (from, to, expected) in [
        ((222, 100), (252, 110), (20, 50, 250, 150)),
        ((222, 152), (252, 172), (20, 50, 250, 170)),
        ((18, 100), (8, 110), (10, 50, 220, 150)),
        ((18, 18), (8, 13), (10, 45, 220, 150)),
        ((100, 152), (110, 182), (20, 50, 220, 180)),
    ] {
        let mut desk = Desk::new(1.0);
        desk.open("Terminal");
        desk.drag(from, to);
        assert_eq!(desk.content(), expected, "from {from:?}");
        assert!(desk.clients[0].told.buttons.is_empty());
        desk.drag((to.0 + 3, 250), (to.0, 260));
        assert_eq!(desk.content(), expected, "the edge let go");
    }
}

#[test]
fn a_window_of_a_fixed_size_offers_neither_maximizing_nor_edges() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let resizable = desk.area(BAR.0, BAR.1);
    desk.clients[0].fix_size();
    desk.rest();
    assert!(desk.area(BAR.0, BAR.1) != resizable, "a button is gone");
    desk.drag((222, 100), (252, 110));
    desk.click(MAXIMIZE, LEFT_BUTTON);
    assert_eq!(desk.content(), (20, 50, 220, 150));
}

#[test]
fn a_window_that_closes_takes_its_bar_along() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(CLOSE.0, CLOSE.1);
    desk.clients.clear();
    desk.rest();
    assert_eq!(colors(&desk.area((0, 0), OUTPUT)), 1);
}

#[test]
fn a_button_pressed_in_a_client_belongs_to_it_until_it_comes_up() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let plain = desk.area(BAR.0, BAR.1);
    desk.point(100, 100);
    desk.button(ButtonState::Pressed);
    desk.rest();
    let motions = desk.clients[0].told.motions;
    desk.point(CLOSE.0, CLOSE.1);
    desk.rest();
    let told = &desk.clients[0].told;
    assert!(
        told.has_pointer && told.motions > motions,
        "the drag goes on"
    );
    assert_eq!(told.pointer, (180.0, -16.0));
    assert!(desk.area(BAR.0, BAR.1) == plain, "the bar hears nothing");
    desk.button(ButtonState::Released);
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!((&told.buttons[..], told.closes), (&[true, false][..], 0));
    assert!(!told.has_pointer, "the pointer is over the bar now");

    desk.button(ButtonState::Pressed);
    desk.button(ButtonState::Released);
    desk.rest();
    assert_eq!(desk.clients[0].told.closes, 1);
}

#[test]
fn a_client_gives_the_keyboard_up_while_the_menu_has_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    assert!(desk.clients[0].told.has_keys);
    desk.key_goes(LETTER, KeyState::Pressed);
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F10);
    desk.rest();
    let told = &mut desk.clients[0].told;
    assert!(!told.has_keys, "nothing repeats in the client any more");
    told.keys.clear();

    desk.key_goes(LETTER, KeyState::Released);
    desk.key_goes(LOGO, KeyState::Released);
    desk.key_goes(TAB, KeyState::Pressed);
    desk.key_goes(ESCAPE, KeyState::Pressed);
    desk.rest();
    assert!(desk.clients[0].told.has_keys);
    desk.key_goes(TAB, KeyState::Released);
    desk.key_goes(ESCAPE, KeyState::Released);
    desk.key(LETTER);
    desk.rest();
    assert_eq!(
        desk.clients[0].told.keys,
        [(LETTER, true), (LETTER, false)],
        "a release goes where its press went"
    );
}

#[test]
fn a_shortcut_on_another_layout_names_its_letter_and_types_nothing() {
    let held = ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    };
    let event = key_event(&held, Keysym::Cyrillic_es, true).expect("the key has a name");
    assert_eq!(event.key, Key::Character("\u{441}".to_owned()));
    assert_eq!(event.text, None);
}

#[test]
fn a_drag_that_ends_before_the_compositor_looks_leaves_the_window_there() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let compositor = &mut desk.compositor;
    compositor.pointer_moved((40.0, 34.0).into(), 0);
    compositor.pointer_button(LEFT_BUTTON, ButtonState::Pressed, 0);
    compositor.pointer_moved((60.0, 44.0).into(), 0);
    compositor.pointer_button(LEFT_BUTTON, ButtonState::Released, 0);
    compositor.settle();
    desk.rest();
    let dragged = (40, 60, 240, 160);
    assert_eq!(desk.content(), dragged);
    desk.point(200, 200);
    desk.rest();
    assert_eq!(desk.content(), dragged, "nothing holds the window");
}

#[test]
fn a_window_that_maximizes_during_its_drag_stays_in_its_corner() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(40, 34);
    desk.button(ButtonState::Pressed);
    desk.point(50, 44);
    desk.rest();
    assert_eq!(desk.content(), (30, 60, 230, 160));
    desk.clients[0].window.set_maximized();
    desk.rest();
    desk.point(80, 90);
    desk.rest();
    assert_eq!(desk.content(), (0, 30, OUTPUT.0, OUTPUT.1));
    desk.button(ButtonState::Released);
    desk.clients[0].window.unset_maximized();
    desk.rest();
    assert_eq!(desk.content(), (30, 60, 230, 160));
    assert!(desk.clients[0].told.buttons.is_empty());
}

#[test]
fn a_press_after_a_quick_drag_is_a_press_of_its_own() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let compositor = &mut desk.compositor;
    compositor.pointer_moved((40.0, 34.0).into(), 0);
    compositor.pointer_button(LEFT_BUTTON, ButtonState::Pressed, 0);
    compositor.pointer_moved((60.0, 44.0).into(), 0);
    compositor.pointer_button(LEFT_BUTTON, ButtonState::Released, 0);
    let close = (f64::from(CLOSE.0 + 20), f64::from(CLOSE.1 + 10));
    compositor.pointer_moved(close.into(), 0);
    compositor.pointer_button(LEFT_BUTTON, ButtonState::Pressed, 0);
    compositor.settle();
    desk.button(ButtonState::Released);
    desk.rest();
    assert_eq!(desk.content(), (40, 60, 240, 160));
    assert_eq!(desk.clients[0].told.closes, 1);
}

#[test]
fn a_window_is_configured_after_its_first_commit_and_active_once_it_shows() {
    let mut desk = Desk::new(1.0);
    desk.connect("Terminal");
    desk.clients[0].window.set_maximized();
    desk.clients[0].window.unset_maximized();
    desk.rest();
    assert_eq!(desk.clients[0].told.unanswered, None);
    desk.clients[0].surface.commit();
    desk.rest();
    let client = &desk.clients[0];
    assert_eq!(client.told.activated, [false]);
    assert!(!client.told.has_keys);

    let serial = client.told.unanswered.expect("a configuration");
    client.role.ack_configure(serial);
    client.attach(&client.surface, WINDOW);
    desk.rest();
    assert_eq!(desk.clients[0].told.activated, [false, true]);
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn pixels_before_the_first_answer_are_an_error() {
    let mut desk = Desk::new(1.0);
    desk.connect("Terminal");
    desk.clients[0].surface.commit();
    desk.rest();
    let client = &desk.clients[0];
    client.attach(&client.surface, WINDOW);
    desk.rest();
    desk.clients[0].assert_unconfigured();
    assert_eq!(colors(&desk.area((0, 0), OUTPUT)), 1, "nothing shows");
}

#[test]
fn a_window_that_hides_starts_over() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    let client = &mut desk.clients[1];
    client.told.waits = true;
    client.told.activated.clear();
    client.surface.attach(None, 0, 0);
    client.surface.commit();
    desk.rest();
    assert!(desk.clients[0].told.has_keys, "the other one is active");
    assert_eq!(desk.clients[1].told.activated, []);
    assert_eq!(colors(&desk.area((230, 100), (30, 90))), 1, "it is gone");

    let client = &mut desk.clients[1];
    client.told.waits = false;
    client.surface.commit();
    desk.rest();
    assert_eq!(desk.clients[1].told.activated, [false, true]);
    assert_eq!(desk.area((230, 150), (1, 1)), [GREEN]);
}

#[test]
fn an_answer_from_before_a_window_hid_allows_no_pixels() {
    for starts_over in [false, true] {
        let mut desk = Desk::new(1.0);
        desk.open("Terminal");
        desk.clients[0].told.waits = true;
        desk.clients[0].window.set_maximized();
        desk.rest();
        let client = &desk.clients[0];
        let stale = client.told.unanswered.expect("a configuration");
        client.hide();
        if starts_over {
            client.surface.commit();
        }
        client.role.ack_configure(stale);
        client.attach(&client.surface, WINDOW);
        desk.rest();
        desk.clients[0].assert_unconfigured();
        assert_eq!(colors(&desk.area((0, 0), OUTPUT)), 1, "nothing shows");
    }
}

#[test]
fn a_window_that_hides_loses_its_title() {
    let mut desk = Desk::new(1.0);
    desk.open("");
    let untitled = desk.area(TITLE.0, TITLE.1);
    desk.clients[0].window.set_title("Terminal".to_owned());
    desk.rest();
    assert!(desk.area(TITLE.0, TITLE.1) != untitled);
    desk.clients[0].hide();
    desk.rest();
    desk.clients[0].surface.commit();
    desk.rest();
    assert_eq!(desk.content(), (20, 50, 220, 150));
    assert!(desk.area(TITLE.0, TITLE.1) == untitled);
}

#[test]
fn a_held_surface_that_moves_hears_where_the_pointer_is_on_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let client = &desk.clients[0];
    let handle = client.queue.handle();
    let inside = client.compositor.create_surface(&handle, ());
    let place = (client.subcompositor).get_subsurface(&inside, &client.surface, &handle, ());
    place.set_position(10, 10);
    place.set_desync();
    client.surface.commit();
    client.attach(&inside, (50, 50));
    desk.rest();
    desk.point(40, 70);
    desk.button(ButtonState::Pressed);
    desk.point(41, 71);
    desk.rest();
    assert_eq!(desk.clients[0].told.pointer, (11.0, 11.0));

    place.set_position(40, 30);
    inside.commit();
    desk.clients[0].surface.commit();
    desk.rest();
    desk.point(42, 72);
    desk.rest();
    assert_eq!(desk.clients[0].told.pointer, (-18.0, -8.0));
    desk.point(80, 90);
    desk.rest();
    desk.button(ButtonState::Released);
    desk.point(81, 91);
    desk.rest();
    assert_eq!(desk.clients[0].told.pointer, (21.0, 11.0));
}

#[test]
fn a_client_hears_only_of_what_the_compositor_can_do_and_gets_each_answer() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let maximize = (xdg_toplevel::WmCapabilities::Maximize as u32).to_ne_bytes();
    assert_eq!(desk.clients[0].told.capabilities, maximize);
    for ask in [
        XdgToplevel::set_maximized,
        XdgToplevel::unset_maximized,
        XdgToplevel::unset_maximized,
        |window: &XdgToplevel| window.set_fullscreen(None),
        XdgToplevel::unset_fullscreen,
    ] {
        let answers = desk.clients[0].told.activated.len();
        ask(&desk.clients[0].window);
        desk.rest();
        assert_eq!(desk.clients[0].told.activated.len(), answers + 1);
    }
}

#[test]
fn a_button_of_a_window_that_is_gone_reaches_no_other() {
    for place in [(80, 74), (100, 120), (262, 120)] {
        let mut desk = Desk::new(1.0);
        desk.open("One");
        desk.open("Two");
        desk.point(place.0, place.1);
        desk.button(ButtonState::Pressed);
        desk.point(place.0 - 10, place.1 + 5);
        desk.clients.pop();
        desk.rest();
        desk.point(100, 100);
        desk.button(ButtonState::Released);
        desk.rest();
        let told = &desk.clients[0].told;
        assert!(told.buttons.is_empty(), "pressed at {place:?}");
        assert!(told.has_pointer && told.has_keys);
        desk.click((100, 100), LEFT_BUTTON);
        assert_eq!(desk.clients[0].told.buttons, [true, false]);
    }
}

#[test]
fn a_client_hears_of_a_modifier_that_went_down_before_it_had_the_keyboard() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F10);
    desk.key_goes(LOGO, KeyState::Released);
    desk.key_goes(SHIFT, KeyState::Pressed);
    desk.key(ESCAPE);
    desk.rest();
    assert_ne!(desk.clients[0].told.modifiers, 0, "shift is held");
    desk.key_goes(SHIFT, KeyState::Released);
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!(told.modifiers, 0);
    assert!(told.keys.iter().all(|(key, _)| *key != SHIFT));
}

#[test]
fn a_window_outside_the_output_draws_no_frames() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let ask = |desk: &mut Desk| {
        let client = &desk.clients[0];
        client.surface.frame(&client.queue.handle(), ());
        client.surface.commit();
        desk.rest();
    };
    ask(&mut desk);
    let told = &desk.clients[0].told;
    assert_eq!((told.frames, told.outputs), (1, 1));
    desk.drag((40, 34), (540, 34));
    ask(&mut desk);
    let told = &desk.clients[0].told;
    assert_eq!((told.frames, told.outputs), (1, 0));
    desk.drag((540, 34), (40, 34));
    let told = &desk.clients[0].told;
    assert_eq!((told.frames, told.outputs), (2, 1));
}

#[test]
fn a_covered_window_draws_no_frames() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    desk.drag((80, 74), (40, 24));
    let client = &desk.clients[0];
    client.surface.frame(&client.queue.handle(), ());
    client.surface.commit();
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!((told.frames, told.outputs), (1, 1), "a strip still shows");
    desk.drag((40, 24), (40, 34));
    let client = &desk.clients[0];
    client.surface.frame(&client.queue.handle(), ());
    client.surface.commit();
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!((told.frames, told.outputs), (1, 1));
}

#[test]
fn no_gap_shows_between_a_title_bar_and_its_window() {
    let mut desk = Desk::new(1.21);
    desk.open("Terminal");
    for y in [31, 42, 53, 64, 75] {
        desk.drag((40, y + 3), (40, y + 14));
        let column = desk.area((100, y + 1), (1, 125));
        let background = desk.area((300, 250), (1, 1))[0];
        assert!(!column.contains(&background), "the bar is at {y}");
    }
}

#[test]
fn a_subsurface_that_grows_alone_widens_the_title_bar() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let client = &desk.clients[0];
    let handle = client.queue.handle();
    let beside = client.compositor.create_surface(&handle, ());
    let place = (client.subcompositor).get_subsurface(&beside, &client.surface, &handle, ());
    place.set_position(WINDOW.0, 0);
    place.set_desync();
    client.surface.commit();
    client.attach(&beside, (50, 50));
    desk.rest();
    assert_eq!(desk.content(), (20, 50, 270, 150));
    let plain = desk.area((300, 250), (1, 1))[0];
    assert!(!desk.area((225, 22), (40, 26)).contains(&plain));
}

#[test]
fn a_click_where_windows_overlap_goes_to_the_one_that_shows() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    desk.click((100, 120), LEFT_BUTTON);
    assert_eq!(desk.clients[1].told.buttons, [true, false]);
    assert!(desk.clients[1].told.has_keys);
    assert!(desk.clients[0].told.buttons.is_empty());
}

#[test]
fn a_menu_that_opens_below_a_still_pointer_gets_the_press() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(80, 95);
    desk.rest();
    assert!(desk.clients[0].told.has_pointer);
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F10);
    desk.key_goes(LOGO, KeyState::Released);
    desk.rest();
    assert!(!desk.clients[0].told.has_pointer, "the menu covers it");
    desk.button(ButtonState::Pressed);
    desk.button(ButtonState::Released);
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!((told.closes, told.buttons.len()), (1, 0));
    assert!(told.has_pointer, "the menu is gone");
}

#[test]
fn a_shadow_that_takes_input_leaves_the_edge_to_the_compositor() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let client = &desk.clients[0];
    client.role.set_window_geometry(10, 10, 180, 80);
    client.surface.commit();
    desk.rest();
    desk.point(202, 100);
    desk.rest();
    assert!(!desk.clients[0].told.has_pointer);
    desk.drag((202, 100), (222, 100));
    assert_eq!(desk.clients[0].told.wanted, (200, 80));
    assert!(desk.clients[0].told.buttons.is_empty());
}

#[test]
fn the_menu_of_a_window_with_a_fixed_size_only_closes_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.clients[0].fix_size();
    desk.rest();
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F10);
    desk.key_goes(LOGO, KeyState::Released);
    desk.key(TAB);
    desk.key(ENTER);
    desk.rest();
    assert_eq!(desk.clients[0].told.closes, 1);
    assert_eq!(desk.content(), (20, 50, 220, 150));
}

#[test]
fn a_menu_closes_when_its_window_changes() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.click((60, 40), RIGHT_BUTTON);
    assert!(!desk.clients[0].told.has_keys, "the menu has the keyboard");
    desk.clients[0].window.set_maximized();
    desk.rest();
    assert!(desk.clients[0].told.has_keys);
    assert_eq!(desk.content(), (0, 30, OUTPUT.0, OUTPUT.1));
}

#[test]
fn the_menu_opens_away_from_the_edges_of_the_output() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let (left, _, right, bottom) = desk.window_menu((60, 40), 20);
    assert_eq!(left, 60);
    desk.key(ESCAPE);
    desk.drag((40, 34), (330, 274));
    let flipped = desk.window_menu((390, 280), 260);
    let above = 280 - (bottom - 40);
    assert_eq!(flipped, (390 - (right - left), above, 390, 260));
}

#[test]
fn the_menu_is_as_large_as_its_items() {
    let sizes = [1.0, 2.0].map(|scale| {
        let mut desk = Desk::new(scale);
        desk.open("Terminal");
        let (left, _, right, bottom) = desk.window_menu((60, 40), 20);
        desk.key(ESCAPE);
        desk.clients[0].fix_size();
        desk.rest();
        let only_close = desk.window_menu((60, 40), 20);
        assert_eq!(only_close.3 - 40, (bottom - 40 + 1) / 2);
        assert!(only_close.2 < right, "the longer item is gone");
        (right - left, bottom - 40)
    });
    assert_eq!(sizes[0].1, sizes[1].1);
    assert!((sizes[0].0 - sizes[1].0).abs() <= 1, "{sizes:?}");
}

#[test]
fn a_resize_keeps_the_limits_of_the_client_and_the_side_that_was_not_pulled() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.clients[0].window.set_max_size(120, 0);
    desk.clients[0].surface.commit();
    desk.rest();
    desk.drag((100, 152), (100, 172));
    assert_eq!(desk.clients[0].told.wanted, (200, 120));
    desk.drag((222, 100), (212, 100));
    assert_eq!(desk.clients[0].told.wanted, (120, 120));
}

#[test]
fn the_other_edge_stays_until_the_client_has_drawn_the_last_size() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.clients[0].told.waits = true;
    desk.drag((18, 100), (8, 100));
    desk.clients[0].surface.commit();
    desk.rest();
    assert_eq!(desk.content(), (20, 50, 220, 150));
    desk.clients[0].answer_late();
    desk.rest();
    assert_eq!(desk.content(), (10, 50, 220, 150));
}

#[test]
fn a_window_that_moves_before_it_has_its_last_size_stays_where_it_is_put() {
    for answers_on_the_way in [false, true] {
        let mut desk = Desk::new(1.0);
        desk.open("Terminal");
        desk.clients[0].told.waits = true;
        desk.drag((18, 100), (8, 100));
        desk.point(60, 34);
        desk.button(ButtonState::Pressed);
        desk.point(75, 49);
        desk.rest();
        if answers_on_the_way {
            desk.clients[0].answer_late();
            desk.rest();
            assert_eq!(desk.content(), (25, 65, 235, 165));
        }
        desk.point(90, 64);
        desk.button(ButtonState::Released);
        desk.rest();
        if !answers_on_the_way {
            assert_eq!(desk.content(), (50, 80, 250, 180));
            desk.clients[0].answer_late();
            desk.rest();
        }
        assert_eq!(desk.content(), (40, 80, 250, 180));
    }
}

#[test]
fn an_edge_and_a_maximize_do_not_mix_while_the_client_is_late() {
    for edge_first in [false, true] {
        let mut desk = Desk::new(1.0);
        desk.open("Terminal");
        desk.clients[0].told.waits = true;
        if edge_first {
            desk.drag((18, 100), (8, 100));
        }
        desk.clients[0].window.set_maximized();
        desk.rest();
        if !edge_first {
            desk.drag((18, 100), (8, 100));
        }
        let whole = (OUTPUT.0, OUTPUT.1 - 30);
        assert_eq!(desk.clients[0].told.wanted, whole);
        desk.clients[0].answer_late();
        desk.rest();
        assert_eq!(desk.content(), (0, 30, OUTPUT.0, OUTPUT.1));
        desk.clients[0].window.unset_maximized();
        desk.rest();
        desk.clients[0].answer_late();
        desk.rest();
        assert_eq!(desk.content(), (20, 50, 220, 150));
    }
}

#[test]
fn a_window_that_has_its_own_size_keeps_it_when_it_asks_for_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.drag((222, 100), (242, 100));
    assert_eq!(desk.content(), (20, 50, 240, 150));
    desk.clients[0].window.unset_maximized();
    desk.rest();
    assert_eq!(desk.content(), (20, 50, 240, 150));
}

#[test]
fn a_window_that_goes_away_below_its_menu_does_not_get_the_keyboard() {
    let hides: fn(&Client) = |client| client.hide();
    let closes: fn(&Client) = |client| client.window.destroy();
    for go_away in [hides, closes] {
        let mut desk = Desk::new(1.0);
        desk.open("One");
        desk.open("Two");
        desk.click((100, 74), RIGHT_BUTTON);
        assert!(!desk.clients[1].told.has_keys, "the menu has the keyboard");
        let given = desk.clients[1].told.keys_given;
        go_away(&desk.clients[1]);
        desk.rest();
        assert!(desk.clients[0].told.has_keys);
        assert_eq!(desk.clients[1].told.keys_given, given);
    }
}

#[test]
fn a_window_that_hides_loses_its_limits() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.clients[0].fix_size();
    desk.clients[0].hide();
    desk.rest();
    desk.clients[0].surface.commit();
    desk.rest();
    desk.drag((222, 100), (242, 100));
    assert_eq!(desk.clients[0].told.wanted, (220, 100));
}

#[test]
fn the_wheel_scrolls_the_client_below_the_pointer() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(100, 100);
    desk.scroll(30.0);
    desk.scroll(-15.0);
    desk.rest();
    assert_eq!(desk.clients[0].told.scrolled, 15.0);
    desk.point(100, 34);
    desk.scroll(15.0);
    desk.rest();
    assert_eq!(desk.clients[0].told.scrolled, 15.0);
}

#[test]
fn a_client_offers_what_it_copied_to_the_next_one_with_the_keyboard() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    let client = &desk.clients[1];
    let source = client
        .clipboards
        .create_data_source(&client.queue.handle(), ());
    source.offer("text/plain".to_owned());
    client.clipboard.set_selection(Some(&source), 1);
    desk.rest();
    assert!(desk.clients[0].told.offered.is_empty());
    desk.click((40, 34), LEFT_BUTTON);
    assert_eq!(desk.clients[0].told.offered, ["text/plain"]);
}

#[test]
fn an_output_of_another_size_shows_everything_and_refits_maximized_windows() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    desk.clients[0].window.set_maximized();
    desk.rest();
    desk.clients[1].told.activated.clear();
    desk.compositor
        .resize((900, 600), 1.5)
        .expect("the output takes the size");
    desk.rest();
    assert_eq!(desk.clients[0].told.wanted, (600, 370));
    assert_eq!(desk.clients[1].told.activated, []);
    let pixels = desk.compositor.pixels().expect("the output is readable");
    assert_eq!(pixels.len(), 900 * 600 * 4);
    let corner = pixels.as_chunks().0[595 * 900 + 895];
    assert_eq!(corner, GREEN, "the window reaches the corner");
}

/// The compositor's own window opens on a headless desktop, which this needs
/// `labwc` for. `SMUDGE_LABWC` names another program for it.
#[test]
fn the_window_shows_the_output_and_hands_the_input_over() {
    let mut host = match host::Host::start("window") {
        Ok(host) => host,
        Err(reason) if !host::server::required() => return eprintln!("skipped: {reason}"),
        Err(reason) => panic!("{reason}"),
    };
    let path = env!("CARGO_BIN_EXE_consumer-compositor");
    let program = host::server::Client::start(host.program(path));
    let line = program.line().expect("it says how to start a program");
    let display = line.split("WAYLAND_DISPLAY=").nth(1).expect("its display");
    let display = display.split(' ').next().expect("the name of it");
    let stream = host::connect(&mut host.program(path), Some(display));
    let connection = Connection::from_socket(stream).expect("the client connects");
    let mut client = Client::connect(connection, "Terminal");
    client.told.waits = false;
    client.surface.commit();

    let is_green = |pixel: &[u8; 4]| pixel[..3] == GREEN[..3];
    let find = |host: &mut host::Host, client: &mut Client| {
        host::server::wait_for(|| {
            client.answer();
            let picture = host.picture();
            let count = picture
                .pixels
                .iter()
                .filter(|pixel| is_green(pixel))
                .count();
            let first = picture.pixels.iter().position(is_green)? as i32;
            let whole = count == (WINDOW.0 * WINDOW.1) as usize;
            whole.then_some((first % picture.width, first / picture.width))
        })
    };
    let (x, y) = find(&mut host, &mut client).expect("the window shows what the client drew");

    let wait = |client: &mut Client, done: fn(&Told) -> bool| {
        host::server::wait_for(|| {
            client.answer();
            done(&client.told).then_some(())
        })
        .is_some()
    };
    host.point((x + 100, y + 50));
    host.scroll();
    host.click();
    assert!(wait(&mut client, |told| told.buttons == [true, false]));
    assert_eq!(client.told.pointer, (100.0, 50.0));
    assert_eq!(client.told.scrolled, 15.0);
    host.key(LETTER - 8, true);
    assert!(wait(&mut client, |told| told.keys == [(LETTER, true)]));
    host.button(true);
    assert!(wait(&mut client, |told| told.buttons.len() == 3));

    let other = host::server::Client::start(host.program(path));
    assert!(wait(&mut client, |told| told.keys.len() == 2), "it let go");
    assert_eq!(client.told.keys[1], (LETTER, false));
    assert!(wait(&mut client, |told| told.buttons.len() == 4));
    host.key(LETTER - 8, false);
    host.button(false);
    drop(other);
    assert_eq!(
        find(&mut host, &mut client),
        Some((x, y)),
        "nothing covers it"
    );
    host.point((x + 180, y - 16));
    host.click();
    assert!(wait(&mut client, |told| told.closes == 1));
    assert_eq!(client.told.buttons, [true, false, true, false]);
}

#[test]
fn a_new_client_hears_of_the_size_that_the_output_has_alone() {
    let mut desk = Desk::new(1.0);
    for size in [(300, 200), (500, 400), (300, 200)] {
        let resized = desk.compositor.resize(size, 1.0);
        resized.expect("the output takes the size");
    }
    desk.open("Terminal");
    assert_eq!(desk.clients[0].told.modes, [(300, 200)]);
}

#[test]
fn a_maximized_window_keeps_a_size_on_an_output_as_low_as_its_title() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.clients[0].window.set_maximized();
    desk.rest();
    let resized = desk.compositor.resize((400, 20), 1.0);
    resized.expect("the output takes the size");
    desk.rest();
    assert_eq!(desk.clients[0].told.wanted, (400, 1));
}

#[test]
fn a_popup_shows_above_its_window_and_the_title_and_gets_the_pointer() {
    for scale in [1.0, 1.5] {
        let mut desk = Desk::new(scale);
        desk.open("Terminal");
        let role = desk.clients[0].role.clone();
        let place = Place::below((10, -20), (60, 40));
        desk.clients[0].open_popup(&role, place, false);
        desk.rest();
        let area = desk.area((32, 32), (56, 36));
        assert!(area.iter().all(|pixel| pixel[..3] == BLUE[..3]));
        desk.point(40, 34);
        desk.point(41, 35);
        desk.rest();
        let told = &desk.clients[0].told;
        assert_eq!(told.pointed.as_ref(), Some(&told.popups[0].surface));
        assert_eq!(told.pointer, (11.0, 5.0));
        assert_eq!(told.typed.as_ref(), Some(&desk.clients[0].surface));

        desk.clients[0].close_popup();
        desk.rest();
        assert_eq!(desk.shown(BLUE), (OUTPUT.0, OUTPUT.1, 0, 0));
    }
}

#[test]
fn a_popup_flips_or_slides_to_stay_on_the_output() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.drag((40, 34), (220, 164));
    assert_eq!(desk.content(), (200, 180, 400, 280));
    let role = desk.clients[0].role.clone();
    desk.clients[0].open_popup(&role, Place::below((180, 90), (60, 40)), false);
    desk.rest();
    assert_eq!(desk.shown(BLUE), (340, 260, 400, 300));
    desk.clients[0].close_popup();

    let place = Place {
        adjustment: xdg_positioner::ConstraintAdjustment::FlipY,
        ..Place::below((20, 90), (60, 40))
    };
    desk.clients[0].open_popup(&role, place, false);
    desk.rest();
    let shown = desk.shown(BLUE);
    assert!(shown.1 < 270 && shown.3 <= 271, "{shown:?} is below");
    assert_eq!(shown.3 - shown.1, 40);
}

#[test]
fn a_popup_of_a_popup_is_next_to_it_and_stays_on_the_output() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.open_menu(0, (150, 10));
    assert_eq!(desk.shown(BLUE), (170, 60, 230, 100));
    let menu = desk.clients[0].told.popups[0].role.clone();
    desk.clients[0].open_popup(&menu, Place::below((60, 20), (200, 40)), true);
    desk.rest();
    assert_eq!(desk.clients[0].told.popups[1].area, (30, 20, 200, 40));
    assert_eq!(desk.shown(BLUE), (170, 60, 400, 120));
    desk.point(390, 110);
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!(told.pointed.as_ref(), Some(&told.popups[1].surface));
}

#[test]
fn a_popup_takes_the_keyboard_and_gives_it_back_step_by_step() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.open_menu(0, (10, 10));
    let menu = desk.clients[0].told.popups[0].role.clone();
    desk.clients[0].open_popup(&menu, Place::below((60, 0), (60, 40)), true);
    desk.rest();
    let has_keys = |desk: &Desk, popup: usize| {
        let told = &desk.clients[0].told;
        told.has_keys && told.typed.as_ref() == Some(&told.popups[popup].surface)
    };
    assert!(has_keys(&desk, 1));
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.clients[0].told.keys, [(LETTER, true), (LETTER, false)]);

    desk.clients[0].close_popup();
    desk.rest();
    assert!(has_keys(&desk, 0));
    desk.clients[0].close_popup();
    desk.rest();
    let client = &desk.clients[0];
    assert!(client.told.has_keys);
    assert_eq!(client.told.typed.as_ref(), Some(&client.surface));
}

#[test]
fn one_press_opens_a_menu_and_ends_on_a_choice() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(40, 70);
    desk.button(ButtonState::Pressed);
    desk.rest();
    desk.open_menu(0, (20, 20));
    desk.point(60, 90);
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!(told.pointed.as_ref(), Some(&told.popups[0].surface));
    desk.button(ButtonState::Released);
    desk.rest();
    assert_eq!(desk.clients[0].told.buttons, [true, false]);
    assert!(!desk.clients[0].told.popups[0].is_dismissed);
}

#[test]
fn a_held_press_stays_where_it_began_when_a_key_opens_a_menu() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.point(40, 70);
    desk.button(ButtonState::Pressed);
    desk.rest();
    desk.clients[0].told.serials.clear();
    desk.open_menu(0, (20, 20));
    assert!(!desk.clients[0].told.popups[0].is_dismissed);
    desk.point(60, 90);
    desk.rest();
    let client = &desk.clients[0];
    assert_eq!(client.told.pointed.as_ref(), Some(&client.surface));
    desk.button(ButtonState::Released);
    desk.rest();
    let told = &desk.clients[0].told;
    assert_eq!(told.buttons, [true, false]);
    assert_eq!(told.pointed.as_ref(), Some(&told.popups[0].surface));
    assert!(!told.popups[0].is_dismissed);
}

#[test]
fn a_press_on_the_window_of_a_menu_is_for_its_client_to_decide() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.open_menu(0, (10, 10));
    desk.click((200, 140), LEFT_BUTTON);
    let client = &desk.clients[0];
    assert_eq!(client.told.pointed.as_ref(), Some(&client.surface));
    assert_eq!(client.told.buttons, [true, false]);
    assert!(!client.told.popups[0].is_dismissed);
}

#[test]
fn a_press_outside_of_its_client_closes_a_menu_and_counts_there() {
    const DESKTOP: (i32, i32) = (380, 280);
    const OWN_TITLE: (i32, i32) = (80, 74);
    const OTHER: (i32, i32) = (30, 100);
    for place in [DESKTOP, OWN_TITLE, OTHER] {
        let mut desk = Desk::new(1.0);
        desk.open("Other");
        desk.open("Terminal");
        desk.open_menu(1, (10, 10));
        let menu = desk.clients[1].told.popups[0].role.clone();
        desk.clients[1].open_popup(&menu, Place::below((60, 0), (60, 40)), true);
        desk.rest();
        desk.click(place, LEFT_BUTTON);
        let [other, client] = &desk.clients[..] else {
            panic!("there are two clients");
        };
        assert!(client.told.popups.iter().all(|popup| popup.is_dismissed));
        assert_eq!(client.told.buttons, []);
        assert_eq!(client.told.has_keys, place != OTHER);
        assert_eq!(other.told.has_keys, place == OTHER);
        if place == OTHER {
            assert_eq!(other.told.buttons, [true, false]);
        } else {
            assert_eq!(client.told.typed.as_ref(), Some(&client.surface));
        }
        assert_eq!(desk.shown(BLUE), (OUTPUT.0, OUTPUT.1, 0, 0));
        desk.clients[1].close_popup();
        desk.clients[1].close_popup();
        desk.rest();
        desk.click((200, 180), LEFT_BUTTON);
        assert_eq!(desk.clients[1].told.buttons, [true, false]);
    }
}

#[test]
fn a_menu_closes_when_another_window_or_the_window_menu_opens() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.open_menu(0, (10, 10));
    desk.open("Editor");
    assert!(desk.clients[0].told.popups[0].is_dismissed);
    assert!(!desk.clients[0].told.has_keys);
    assert!(desk.clients[1].told.has_keys);

    desk.open_menu(1, (10, 10));
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F10);
    desk.key_goes(LOGO, KeyState::Released);
    desk.rest();
    assert!(desk.clients[1].told.popups[0].is_dismissed);
    assert!(!desk.clients[1].told.has_keys);
}

#[test]
fn a_window_in_the_background_opens_no_menu() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.key(LETTER);
    desk.rest();
    desk.open("Editor");
    desk.open_menu(0, (10, 10));
    assert!(desk.clients[0].told.popups[0].is_dismissed);
    assert!(desk.clients[1].told.has_keys);
}

#[test]
fn a_button_of_a_menu_that_is_gone_reaches_nothing_else() {
    let mut desk = Desk::new(1.0);
    desk.open("Other");
    desk.open("Terminal");
    desk.open_menu(1, (-50, 20));
    desk.point(30, 120);
    desk.button(ButtonState::Pressed);
    desk.rest();
    assert_eq!(desk.clients[1].told.buttons, [true]);
    desk.clients[1].close_popup();
    desk.rest();
    desk.point(32, 122);
    desk.button(ButtonState::Released);
    desk.rest();
    assert_eq!(desk.clients[0].told.buttons, []);

    desk.click((200, 150), RIGHT_BUTTON);
    assert_eq!(desk.clients[1].told.buttons, [true, true, false]);
    desk.point(30, 120);
    desk.rest();
    assert!(desk.clients[0].told.has_pointer);
}

#[test]
fn a_popup_moves_when_its_client_describes_another_place() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let role = desk.clients[0].role.clone();
    desk.clients[0].open_popup(&role, Place::below((10, 10), (60, 40)), false);
    desk.rest();
    let place = desk.clients[0].positioner(Place::below((190, 10), (300, 50)));
    desk.clients[0].told.popups[0].popup.reposition(&place, 7);
    desk.rest();
    assert_eq!(desk.shown(BLUE), (100, 60, 400, 110));
}

#[test]
fn popups_close_when_their_window_hides_or_the_output_changes() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let role = desk.clients[0].role.clone();
    desk.clients[0].open_popup(&role, Place::below((10, 10), (60, 40)), false);
    desk.open_menu(0, (100, 10));
    desk.compositor
        .resize((400, 300), 1.0)
        .expect("the output takes the size");
    desk.rest();
    let told = &desk.clients[0].told;
    assert!(told.popups.iter().all(|popup| popup.is_dismissed));
    assert_eq!(told.typed.as_ref(), Some(&desk.clients[0].surface));

    desk.open_menu(0, (100, 10));
    desk.clients[0].told.waits = true;
    desk.clients[0].hide();
    desk.rest();
    let told = &desk.clients[0].told;
    assert!(told.popups[2].is_dismissed);
    assert!(!told.has_keys && !told.has_pointer);
}

#[test]
fn a_client_that_disconnects_takes_its_menu_along() {
    let mut desk = Desk::new(1.0);
    desk.open("Other");
    desk.open("Terminal");
    desk.open_menu(1, (10, 10));
    desk.point(80, 110);
    drop(desk.clients.pop());
    desk.rest();
    assert_eq!(desk.shown(BLUE), (OUTPUT.0, OUTPUT.1, 0, 0));
    assert!(desk.clients[0].told.has_keys);
    desk.click((80, 110), LEFT_BUTTON);
    assert_eq!(desk.clients[0].told.buttons, [true, false]);
}

#[test]
fn a_menu_opens_for_the_last_press_of_its_client_alone() {
    let mut desk = Desk::new(1.0);
    desk.open("Other");
    desk.click((60, 90), LEFT_BUTTON);
    let foreign = desk.clients[0].told.serials[0];
    desk.open("Terminal");
    let opens_for = |desk: &mut Desk, serial: u32| {
        desk.clients[1].told.serials.push(serial);
        desk.open_menu(1, (100, 10));
        let told = &desk.clients[1].told;
        let is_open = !told.popups[0].is_dismissed;
        assert_eq!(
            told.typed.as_ref() == Some(&told.popups[0].surface),
            is_open
        );
        desk.clients[1].close_popup();
        desk.rest();
        is_open
    };
    assert!(!opens_for(&mut desk, foreign));
    assert!(!opens_for(&mut desk, 1));

    desk.clients[1].told.serials.clear();
    desk.click((100, 150), LEFT_BUTTON);
    desk.click((100, 150), LEFT_BUTTON);
    let [before, released_before, pressed, released] = desk.clients[1].told.serials[..] else {
        panic!("there are two clicks");
    };
    assert!(!opens_for(&mut desk, before));
    assert!(!opens_for(&mut desk, released_before));
    assert!(opens_for(&mut desk, pressed));
    assert!(opens_for(&mut desk, released));
    desk.click((390, 290), LEFT_BUTTON);
    assert!(!opens_for(&mut desk, released));
}

#[test]
fn a_press_on_another_window_of_its_client_leaves_a_menu_open() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.clients[0].open_window();
    desk.rest();
    desk.key(LETTER);
    desk.rest();
    let client = &mut desk.clients[0];
    let (role, _) = client.told.others[0].clone();
    client.open_popup(&role, Place::below((100, 10), (60, 40)), true);
    desk.rest();
    desk.click((30, 100), LEFT_BUTTON);
    let client = &desk.clients[0];
    let told = &client.told;
    assert_eq!(told.pointed.as_ref(), Some(&client.surface));
    assert_eq!(told.buttons, [true, false]);
    assert!(!told.popups[0].is_dismissed);
    assert!(told.has_keys);
    assert_eq!(told.typed.as_ref(), Some(&told.popups[0].surface));
}

#[test]
fn the_newest_popup_is_on_top_and_each_is_above_the_one_it_belongs_to() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let window = desk.clients[0].role.clone();
    let client = &mut desk.clients[0];
    client.open_popup(&window, Place::below((10, 10), (60, 40)), false);
    client.open_popup(&window, Place::below((40, 10), (60, 40)), false);
    client.told.popups[1].color = RED;
    let first = client.told.popups[0].role.clone();
    client.open_popup(&first, Place::below((20, 20), (60, 40)), false);
    client.told.popups[2].color = YELLOW;
    desk.rest();
    for (at, popup) in [((80, 65), 1), ((80, 90), 1), ((55, 90), 2), ((40, 65), 0)] {
        desk.point(at.0, at.1);
        desk.rest();
        let told = &desk.clients[0].told;
        assert_eq!(told.pointed.as_ref(), Some(&told.popups[popup].surface));
        let color = told.popups[popup].color;
        assert_eq!(desk.area(at, (1, 1))[0][..3], color[..3], "at {at:?}");
    }
}

#[test]
fn a_popup_that_closes_before_the_one_on_it_is_an_error() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let window = desk.clients[0].role.clone();
    let client = &mut desk.clients[0];
    client.open_popup(&window, Place::below((10, 10), (60, 40)), false);
    client.open_popup(&window, Place::below((90, 10), (60, 40)), false);
    let second = client.told.popups[1].role.clone();
    client.open_popup(&second, Place::below((10, 10), (60, 40)), false);
    desk.rest();
    desk.clients[0].told.popups[0].popup.destroy();
    desk.rest();
    assert!(desk.clients[0].connection.protocol_error().is_none());
    desk.clients[0].told.popups[1].popup.destroy();
    desk.rest();
    let client = &desk.clients[0];
    let error = xdg_wm_base::Error::NotTheTopmostPopup;
    client.assert_error(&client.shell, error as u32);
}

#[test]
fn pixels_of_a_popup_before_its_first_answer_are_an_error() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let role = desk.clients[0].role.clone();
    desk.clients[0].told.waits = true;
    desk.clients[0].open_popup(&role, Place::below((10, 10), (60, 40)), false);
    desk.rest();
    let popup = &desk.clients[0].told.popups[0];
    desk.clients[0].attach(&popup.surface, (60, 40));
    desk.rest();
    let error = xdg_surface::Error::UnconfiguredBuffer;
    desk.clients[0].assert_error(&desk.clients[0].told.popups[0].role, error as u32);
}

#[test]
fn a_press_in_a_popup_belongs_to_it_until_it_comes_up() {
    let mut desk = Desk::new(1.0);
    desk.open("Other");
    desk.open("Terminal");
    desk.open_menu(1, (100, 10));
    desk.point(170, 110);
    desk.button(ButtonState::Pressed);
    for (x, y) in [(80, 180), (30, 100), (390, 290)] {
        desk.point(x, y);
        desk.rest();
        let told = &desk.clients[1].told;
        assert_eq!(told.pointed.as_ref(), Some(&told.popups[0].surface));
        assert_eq!(told.pointer, (f64::from(x - 160), f64::from(y - 100)));
    }
    desk.point(30, 100);
    for state in [ButtonState::Pressed, ButtonState::Released] {
        desk.compositor.pointer_button(RIGHT_BUTTON, state, 0);
    }
    desk.button(ButtonState::Released);
    desk.rest();
    let told = &desk.clients[1].told;
    assert_eq!(told.buttons, [true, true, false, false]);
    assert!(!told.popups[0].is_dismissed);
    assert_eq!(desk.clients[0].told.buttons, []);
}

#[test]
fn another_button_outside_of_its_client_closes_a_menu_that_a_held_one_opened() {
    let mut desk = Desk::new(1.0);
    desk.open("Other");
    desk.open("Terminal");
    desk.point(80, 110);
    desk.button(ButtonState::Pressed);
    desk.rest();
    desk.open_menu(1, (100, 10));
    desk.point(30, 100);
    for state in [ButtonState::Pressed, ButtonState::Released] {
        desk.compositor.pointer_button(RIGHT_BUTTON, state, 0);
        desk.rest();
    }
    desk.button(ButtonState::Released);
    desk.rest();
    assert!(desk.clients[1].told.popups[0].is_dismissed);
    assert_eq!(desk.clients[0].told.buttons, []);
    desk.click((30, 100), LEFT_BUTTON);
    assert_eq!(desk.clients[0].told.buttons, [true, false]);
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn a_press_that_makes_its_client_close_a_menu_still_ends_where_it_began() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.open_menu(0, (100, 10));
    desk.point(40, 120);
    desk.button(ButtonState::Pressed);
    desk.rest();
    desk.clients[0].close_popup();
    desk.rest();
    desk.point(390, 290);
    desk.button(ButtonState::Released);
    desk.rest();
    let client = &desk.clients[0];
    assert_eq!(client.told.pointed.as_ref(), Some(&client.surface));
    assert_eq!(client.told.pointer, (370.0, 240.0));
    assert_eq!(client.told.buttons, [true, false]);
    assert!(client.told.has_keys);
}

#[test]
fn a_press_whose_client_dies_reaches_no_other() {
    for in_popup in [false, true] {
        let mut desk = Desk::new(1.0);
        desk.open("Other");
        desk.open("Terminal");
        if in_popup {
            desk.open_menu(1, (10, 10));
        }
        desk.point(90, 120);
        desk.button(ButtonState::Pressed);
        desk.rest();
        assert_eq!(desk.clients[1].told.buttons, [true]);
        drop(desk.clients.pop());
        desk.rest();
        desk.point(92, 122);
        desk.button(ButtonState::Released);
        desk.rest();
        assert_eq!(desk.clients[0].told.buttons, []);
        desk.click((92, 122), LEFT_BUTTON);
        assert_eq!(desk.clients[0].told.buttons, [true, false]);
    }
}

#[test]
fn a_press_ends_when_the_screen_loses_the_mouse() {
    for in_popup in [false, true] {
        let mut desk = Desk::new(1.0);
        desk.open("Other");
        desk.open("Terminal");
        if in_popup {
            desk.open_menu(1, (10, 10));
        }
        desk.point(90, 120);
        desk.button(ButtonState::Pressed);
        desk.compositor.release_buttons(0);
        desk.point(-1, -1);
        desk.rest();
        assert_eq!(desk.clients[1].told.buttons, [true, false]);
        assert!(!desk.clients[1].told.has_pointer);
        desk.button(ButtonState::Released);
        desk.click((30, 100), LEFT_BUTTON);
        assert_eq!(desk.clients[1].told.buttons, [true, false]);
        assert_eq!(desk.clients[0].told.buttons, [true, false]);
    }
}
