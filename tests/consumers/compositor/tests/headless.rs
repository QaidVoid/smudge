//! Runs the compositor without a screen, with clients in the same process.

mod host;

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
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_callback::WlCallback,
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::WlDataSource,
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
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::xdg::shell::client::xdg_popup::{self, XdgPopup};
use wayland_protocols::xdg::shell::client::xdg_positioner::XdgPositioner;
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase;

/// The size of the output in logical pixels.
const OUTPUT: (i32, i32) = (400, 300);

/// The size of a client's window.
const WINDOW: (i32, i32) = (200, 100);

/// The color of the client's window, with blue first.
const GREEN: [u8; 4] = [0, 200, 0, 255];

/// A compositor on its event loop, with the scale of its output.
struct Desk {
    events: EventLoop<'static, Compositor>,
    compositor: Compositor,
    clients: Vec<Client>,
    scale: f64,
}

/// A client with one window.
struct Client {
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    shell: XdgWmBase,
    clipboards: WlDataDeviceManager,
    clipboard: WlDataDevice,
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
    /// How many popups the compositor dismissed.
    dismissed: usize,
    /// How many frames the client may draw, and on how many outputs it is.
    frames: usize,
    outputs: usize,
    /// Whether the client has the pointer, and the keyboard.
    has_pointer: bool,
    has_keys: bool,
    /// The sizes that an output says it can have.
    modes: Vec<(i32, i32)>,
    /// How often the client got the keyboard.
    keys_given: usize,
    /// The pointer's buttons and the keys that went down and up, in order.
    buttons: Vec<bool>,
    keys: Vec<(u32, bool)>,
    /// How far the wheel turned down.
    scrolled: f64,
    /// The kinds of data that the clipboard offers.
    offered: Vec<String>,
    /// The modifiers that are held, as the bits of the keymap.
    modifiers: u32,
    /// How often the pointer moved over the client, and where it was last.
    motions: usize,
    pointer: (f64, f64),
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
            scale,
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
    }

    /// Runs the event loop until nothing is planned any more.
    fn rest(&mut self) {
        let start = Instant::now();
        let mut quiet = 0;
        while quiet < 3 {
            self.round(Duration::from_millis(1));
            let sleeps = self.compositor.next_frame().is_none();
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

    /// Returns where the green of a client's window is on the output, as its
    /// left, top, right and bottom.
    fn content(&mut self) -> (i32, i32, i32, i32) {
        let pixels = self.area((0, 0), OUTPUT);
        let mut found = (OUTPUT.0, OUTPUT.1, 0, 0);
        for (at, pixel) in pixels.iter().enumerate() {
            let (x, y) = (at as i32 % OUTPUT.0, at as i32 / OUTPUT.0);
            if pixel[..3] == GREEN[..3] {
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

    fn key(&mut self, code: u32) {
        self.key_goes(code, KeyState::Pressed);
        self.key_goes(code, KeyState::Released);
    }

    fn key_goes(&mut self, code: u32, state: KeyState) {
        self.compositor.key(Keycode::new(code), state, 0);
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
        let seat: WlSeat = globals.bind(&handle, 1..=5, ()).expect("a seat");
        let _: WlOutput = globals.bind(&handle, 1..=1, ()).expect("an output");
        let clipboards: WlDataDeviceManager = globals.bind(&handle, 1..=3, ()).expect("clipboards");
        let clipboard = clipboards.get_data_device(&seat, &handle, ());
        seat.get_pointer(&handle, ());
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
            clipboards,
            clipboard,
            shm,
            surface,
            role,
            window,
        }
    }

    /// Shows pixels of a size on a surface, whatever the compositor thinks.
    fn attach(&self, surface: &WlSurface, size: (i32, i32)) {
        let pixels = green(&self.shm, size, &self.queue.handle());
        surface.attach(Some(&pixels), 0, 0);
        surface.commit();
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
        let error = self.connection.protocol_error().expect("an error");
        let code = xdg_surface::Error::UnconfiguredBuffer as u32;
        assert_eq!(
            (&error.object_interface[..], error.object_id, error.code),
            ("xdg_surface", self.role.id().protocol_id(), code)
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

/// Creates a green buffer of a size in shared memory.
fn green(shm: &wl_shm::WlShm, (width, height): (i32, i32), handle: &QueueHandle<Told>) -> WlBuffer {
    let name = format!("{}/{:p}", env!("CARGO_TARGET_TMPDIR"), &width);
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&name)
        .expect("the file opens");
    std::fs::remove_file(&name).expect("the file is ours");
    file.write_all(&GREEN.repeat((width * height) as usize))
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
            if let Some((surface, shm)) = &told.surface {
                told.size = match told.wanted {
                    (0, 0) => WINDOW,
                    wanted => wanted,
                };
                let pixels = green(shm, told.size, handle);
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
            wl_pointer::Event::Enter { .. } => told.has_pointer = true,
            wl_pointer::Event::Leave { .. } => told.has_pointer = false,
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                told.motions += 1;
                told.pointer = (surface_x, surface_y);
            }
            wl_pointer::Event::Button { state, .. } => {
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
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        match event {
            wl_keyboard::Event::Enter { .. } => {
                told.has_keys = true;
                told.keys_given += 1;
            }
            wl_keyboard::Event::Leave { .. } => told.has_keys = false,
            wl_keyboard::Event::Key { key, state, .. } => {
                let pressed = WEnum::Value(wl_keyboard::KeyState::Pressed);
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
        _: &XdgPopup,
        event: xdg_popup::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        if let xdg_popup::Event::PopupDone = event {
            told.dismissed += 1;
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

impl Dispatch<WlDataDevice, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        if let wl_data_device::Event::DataOffer { .. } = event {
            told.offered.clear();
        }
    }

    event_created_child!(Told, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            told.offered.push(mime_type);
        }
    }
}

delegate_noop!(Told: WlDataDeviceManager);
delegate_noop!(Told: ignore WlDataSource);
delegate_noop!(Told: WlCompositor);
delegate_noop!(Told: WlShmPool);
delegate_noop!(Told: ignore WlSeat);
delegate_noop!(Told: WlSubcompositor);
delegate_noop!(Told: WlSubsurface);
delegate_noop!(Told: XdgPositioner);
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
fn a_popup_is_dismissed() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    let client = &desk.clients[0];
    let handle = client.queue.handle();
    let positioner = client.shell.create_positioner(&handle, ());
    positioner.set_size(20, 20);
    positioner.set_anchor_rect(0, 0, 10, 10);
    let surface = client.compositor.create_surface(&handle, ());
    let role = client.shell.get_xdg_surface(&surface, &handle, ());
    role.get_popup(Some(&client.role), &positioner, &handle, ());
    surface.commit();
    desk.rest();
    assert_eq!(desk.clients[0].told.dismissed, 1);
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
fn the_menu_stays_on_the_output() {
    let mut desk = Desk::new(1.0);
    desk.open("Terminal");
    desk.drag((40, 34), (330, 274));
    let above = ((285, 245), (110, 10));
    let plain = desk.area(above.0, above.1)[0];
    desk.click((390, 280), RIGHT_BUTTON);
    let menu = desk.area(above.0, above.1);
    assert!(!menu.contains(&plain), "the menu reaches up here");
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
    let (x, y) = host::server::wait_for(|| {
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
    .expect("the window shows what the client drew");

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
