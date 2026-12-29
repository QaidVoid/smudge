//! A connection to the Wayland compositor for the protocols of an app's own.
//!
//! An app whose first window has the role [`SurfaceRole::Layer`] can use
//! protocols that Smudge does not know, such as a list of the windows of other
//! apps: [`connection`] returns a connection that belongs to the app alone, on
//! which it makes an event queue, and [`on_events`] tells when to look into that
//! queue. Any other app has no such connection.
//!
//! [`request_token`] and [`pass_token`] let a program that such an app starts
//! come to the front, [`focus_with`] does the same for a window of the app with a
//! token from another program, and [`lock`] locks the session.
//!
//! The types come from [`wayland_client`] in version 0.31, which this module
//! exports. Crates with protocols, such as `wayland-protocols` in version 0.32,
//! have to use the same one. A move to an incompatible version of it is a
//! breaking change of this module.
//!
//! The windows of Smudge are on another connection. So a protocol works here if
//! it needs neither one of these windows nor their input or focus, and a request
//! that the compositor answers with a protocol error ends only the connection of
//! the app.
//!
//! # Examples
//!
//! ```no_run
//! use smudge_core::reactive::{RwSignal, prelude::*};
//! use smudge_platform::wayland::{self, wayland_client};
//! use wayland_client::globals::{GlobalListContents, registry_queue_init};
//! use wayland_client::protocol::wl_registry::{self, WlRegistry};
//! use wayland_client::{Connection, Dispatch, QueueHandle};
//!
//! /// Counts the globals that come while the app runs.
//! struct Globals(usize);
//!
//! impl Dispatch<WlRegistry, GlobalListContents> for Globals {
//!     fn event(
//!         globals: &mut Self,
//!         _: &WlRegistry,
//!         event: wl_registry::Event,
//!         _: &GlobalListContents,
//!         _: &Connection,
//!         _: &QueueHandle<Self>,
//!     ) {
//!         if let wl_registry::Event::Global { .. } = event {
//!             globals.0 += 1;
//!         }
//!     }
//! }
//!
//! fn count_globals() -> Option<RwSignal<usize>> {
//!     let connection = wayland::connection()?;
//!     let (_, mut queue) = registry_queue_init::<Globals>(&connection).ok()?;
//!     let count = RwSignal::new(0);
//!     let counted = count.clone();
//!     let mut globals = Globals(0);
//!     wayland::on_events(move || {
//!         if queue.dispatch_pending(&mut globals).is_ok_and(|events| events > 0) {
//!             counted.set(globals.0);
//!         }
//!     });
//!     Some(count)
//! }
//! ```
//!
//! [`SurfaceRole::Layer`]: smudge_core::window::SurfaceRole::Layer

use std::cell::{Cell, RefCell};
use std::io::ErrorKind;
use std::os::fd::{AsFd, OwnedFd};
use std::rc::{Rc, Weak};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{self, Arc};
use std::task::{self, Poll};
use std::time::Duration;

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::io::Errno;
use smudge_core::geometry::{Point, Size};
use smudge_core::input::{InputEvent, PointerButton, PointerKind};
use smudge_core::window::{Capability, SurfaceError, SurfaceId, SurfaceRole, ToplevelKind};
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::{self, WlCompositor};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_region::{self, WlRegion};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{self, Format, WlShm};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
    ext_background_effect_surface_v1::{self, ExtBackgroundEffectSurfaceV1},
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::{
    self, WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::{
    self, WpFractionalScaleManagerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::{
    self, ZwpPointerConstraintsV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::{
    self, ZwpPointerGesturesV1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::{
    self, ZwpRelativePointerManagerV1,
};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2::{self, ZwpTabletManagerV2},
    zwp_tablet_pad_ring_v2::{self, ZwpTabletPadRingV2},
    zwp_tablet_pad_strip_v2::{self, ZwpTabletPadStripV2},
};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::{
    self, ZwpTextInputManagerV3,
};
use wayland_protocols::wp::viewporter::client::wp_viewporter::{self, WpViewporter};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{self, XdgActivationV1};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase;
use wayland_protocols::xdg::toplevel_icon::v1::client::{
    xdg_toplevel_icon_manager_v1::XdgToplevelIconManagerV1,
    xdg_toplevel_icon_v1::{self, XdgToplevelIconV1},
};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::{
    self, ZxdgOutputManagerV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{self, ZwlrLayerShellV1};
use web_time::Instant;

use self::activation::Asked;
use self::cursor::Theme;
use self::events::{Look, Own, Reading};
use self::lock::SessionLock;
use self::outputs::Outputs;
use self::pointer::{Heard, Press, Said, Seats};
use self::pointer_lock::PointerLocks;
use self::popup::{POPUPS, Popup};
use self::toplevel::{Offered, Toplevel};
use self::window::News;
use crate::backend::{Backend, BackendEvent, PlatformEvent, SurfaceInfo, SurfaceRequest, Waker};
use crate::color_scheme::Watch;
use crate::driver::{Driver, FIRST_FRAME_HOLD, Setup, Wanted};
use crate::error::{BackendError, PlatformError};
use crate::shm::OutgoingBuffer;
use crate::wayland_data_device::WaylandDataDevice;

mod activation;
mod blur;
mod cursor;
mod data;
mod events;
mod gestures;
mod icon;
mod keyboard;
pub mod lock;
mod outputs;
mod pointer;
mod pointer_lock;
mod popup;
mod present;
#[cfg(feature = "a11y")]
mod reader;
mod tablet;
mod text_input;
mod toplevel;
mod touch;
mod window;

pub use activation::{TokenError, focus_with, pass_token, request_token};
pub use events::{connection, on_events};
pub(crate) use present::ShmPresenter;
/// The types of the connection, in the version that it has.
pub use wayland_client;
pub(crate) use window::{LayerWindow, Shown};

/// The oldest version of the layers that lets a person choose whether a surface
/// has the keyboard, and the newest that this module knows.
const LAYERS: std::ops::RangeInclusive<u32> = 4..=5;

/// The versions of a surface that this module knows. The oldest counts damage
/// in the pixels of the buffer.
const COMPOSITOR: std::ops::RangeInclusive<u32> = 4..=6;

/// The newest version of a monitor that this module knows.
const OUTPUT_VERSION: u32 = 4;

/// The connection and its objects that all windows share.
pub(crate) struct Shell {
    connection: Connection,
    /// What ends the sleep of the run loop from another thread.
    #[cfg(feature = "a11y")]
    waker: Waker,
    /// What the app has for protocols of its own.
    own: Own,
    queue: QueueHandle<State>,
    registry: WlRegistry,
    compositor: WlCompositor,
    shm: WlShm,
    /// Missing where the compositor has no surfaces for a desktop shell.
    layers: Option<ZwlrLayerShellV1>,
    /// What the windows of this connection can do, without the window commands.
    capabilities: Vec<Capability>,
    /// What makes popups and ordinary windows. Missing where there are only surfaces
    /// of a desktop shell.
    popups: Option<XdgWmBase>,
    /// Missing where the compositor draws no frames around windows.
    decorations: Option<ZxdgDecorationManagerV1>,
    /// Missing where windows have no icons of their own.
    icons: Option<XdgToplevelIconManagerV1>,
    /// The sides of the icons that the compositor prefers, in logical pixels.
    icon_sizes: RefCell<Vec<u32>>,
    /// Missing where the compositor has no effects behind windows.
    effects: Option<ExtBackgroundEffectManagerV1>,
    /// Whether it blurs what is behind them at the moment.
    blurs: Cell<bool>,
    /// Whether the region that blurs has changed for some window.
    blur_changed: Cell<bool>,
    /// Shows the cursor of a window to all that point at it. Only a pointer to it keeps
    /// the code for cursors out of the apps that never make a shell.
    show_cursor: fn(&mut Seats, u64, &Shown),
    viewporter: Option<WpViewporter>,
    /// Missing without the viewporter, which a fraction needs too.
    fractional: Option<WpFractionalScaleManagerV1>,
    output_details: Option<ZxdgOutputManagerV1>,
    /// Missing where cursors have no names.
    shapes: Option<WpCursorShapeManagerV1>,
    /// Missing where nobody tells of the gestures on a touchpad.
    gestures: Option<ZwpPointerGesturesV1>,
    pointer_locks: PointerLocks,
    /// Missing where nobody tells of graphics tablets.
    tablets: Option<ZwpTabletManagerV2>,
    /// Missing where no program gets a token.
    activation: Option<XdgActivationV1>,
    /// Missing where no app can lock the session.
    lock: Option<SessionLock>,
    /// The cursors to show where they have none.
    theme: RefCell<Theme>,
    outputs: RefCell<Outputs>,
    /// Missing where the compositor has no input methods.
    text_inputs: Option<ZwpTextInputManagerV3>,
    seats: RefCell<Seats>,
    /// The clipboard and the drops. Missing where the compositor has none.
    data: Option<WaylandDataDevice>,
    /// The press whose input the app handles right now.
    press: RefCell<Option<Press>>,
    /// The name of the window that it is in.
    pressed: Cell<u64>,
    /// The last press that the app handled, with the window that heard of it. A
    /// menu that opens in the next frame of that window opens on it.
    kept: RefCell<Option<(u64, Press)>>,
    /// Whether the app hears of input right now.
    handing: Cell<bool>,
    /// The tokens that the compositor was asked for.
    tokens: RefCell<Vec<Asked>>,
    /// The windows that come to the front with a token the app was handed.
    fronts: RefCell<Vec<(SurfaceId, String)>>,
    /// The popups that a press elsewhere closes, in the order they opened.
    menus: RefCell<Vec<Weak<Shown>>>,
    /// The windows that are open, by the name in their events.
    windows: RefCell<Vec<(u64, Weak<Shown>)>>,
    named: Cell<u64>,
    /// Whether a window is on other monitors than the app knows.
    moved: Cell<bool>,
    /// The window commands that the compositor has, and whether the app knows less
    /// or more of them.
    offered: Cell<Offered>,
    offers: Cell<bool>,
    /// Whether the compositor took a window away that the app still has.
    closes: Cell<bool>,
    /// What tells the app about the desktop, which ends with the run.
    watches: RefCell<Vec<Watch>>,
}

impl Drop for Shell {
    fn drop(&mut self) {
        for watch in self.watches.take() {
            watch.end();
        }
    }
}

impl Shell {
    /// Returns what the windows of an app can do here.
    fn capabilities(&self) -> Vec<Capability> {
        let mut all = self.capabilities.clone();
        if self.popups.is_some() {
            all.extend(self.offered.get().capabilities());
        }
        if self.data.as_ref().is_some_and(WaylandDataDevice::drags_out) {
            all.push(Capability::DragOut);
        }
        if self.blurs.get() {
            all.push(Capability::BackgroundBlur);
        }
        all
    }

    /// Returns the press that what the app does now belongs to, if there is one.
    fn press(&self) -> Option<Press> {
        let kept = || self.kept.borrow().as_ref().map(|(_, press)| press.clone());
        let resting = || self.resting().map(|(_, press)| press);
        let press = self.press.borrow().clone();
        press.or_else(kept).or_else(resting)
    }

    /// Returns a new name for `window`, under which its events find it.
    fn name(&self, window: &Rc<Shown>) -> u64 {
        let key = self.named.get() + 1;
        self.named.set(key);
        let mut windows = self.windows.borrow_mut();
        windows.retain(|(key, window)| window.upgrade().is_some_and(|window| window.is(*key)));
        windows.push((key, Rc::downgrade(window)));
        key
    }

    /// Returns the window that events call `key`, while it is open.
    fn window(&self, key: u64) -> Option<Rc<Shown>> {
        let windows = self.windows.borrow();
        let (_, window) = windows.iter().find(|(known, _)| *known == key)?;
        window.upgrade().filter(|window| window.is(key))
    }

    /// Returns the name of the window that `surface` belongs to.
    fn owner(&self, surface: &WlSurface) -> Option<u64> {
        let windows = self.windows.borrow();
        let mut open = windows.iter().filter_map(|(_, window)| window.upgrade());
        open.find_map(|window| window.name_of(surface))
    }

    /// Names `memory` to the compositor as a picture of `size` pixels in
    /// `format`, and lets `released` turn true whenever it lets go of it.
    fn buffer(
        &self,
        memory: &OutgoingBuffer,
        size: (u32, u32),
        format: Format,
        released: Arc<AtomicBool>,
    ) -> WlBuffer {
        let queue = &self.queue;
        let pool = self
            .shm
            .create_pool(memory.as_fd(), memory.size(), queue, ());
        // The size of the memory fits, and so does each side of it.
        let (width, height) = (size.0 as i32, size.1 as i32);
        let buffer = pool.create_buffer(0, width, height, width * 4, format, queue, released);
        pool.destroy();
        buffer
    }

    /// Starts to follow the global numbered `name`, if it is one that comes and
    /// goes.
    fn add_global(&self, name: u32, interface: &str, version: u32) {
        if interface == WlOutput::interface().name {
            self.add_output(name, version);
        } else if interface == WlSeat::interface().name {
            self.add_seat(name, version);
        }
    }

    /// Starts to follow the monitor of the global numbered `global`.
    fn add_output(&self, global: u32, version: u32) {
        let queue = &self.queue;
        let version = version.min(OUTPUT_VERSION);
        let handle: WlOutput = self.registry.bind(global, version, queue, global);
        let details = self.output_details.as_ref();
        let details = details.map(|all| all.get_xdg_output(&handle, queue, global));
        self.outputs.borrow_mut().add(global, handle, details);
    }
}

/// What the events of the compositor change.
pub(crate) struct State(Rc<Shell>);

/// A connection that is ready to run an app.
pub(crate) struct Prepared {
    setup: Setup,
    shell: Rc<Shell>,
    connection: Connection,
    events: EventQueue<State>,
    waker: Waker,
    posted: Receiver<PlatformEvent>,
    /// Counts the posted events, so that they end the sleep.
    bell: Arc<OwnedFd>,
}

/// Connects to the compositor of the session, to run `setup` there.
///
/// Returns [`PlatformError::Unsupported`] where it cannot show the first window,
/// also where the session has no compositor for a layer surface, and
/// [`PlatformError::Renderer`] when `setup` asks for the GPU in a build or with
/// options that rule it out.
pub(crate) fn prepare(setup: Setup) -> Result<Prepared, PlatformError> {
    let starts_with_layer = matches!(setup.options.window.role, SurfaceRole::Layer(_));
    setup.renderer.wants_gpu(setup.options.show_damage)?;
    let named = |name: &&str| std::env::var_os(name).is_some();
    if !["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(named) {
        return Err(if starts_with_layer {
            PlatformError::Unsupported(Capability::LayerShell)
        } else {
            BackendError::new(
                "the window system could not be reached",
                "the session has no Wayland compositor",
            )
            .into()
        });
    }
    let connection = Connection::connect_to_env()
        .map_err(|error| BackendError::new("the compositor could not be reached", error))?;
    Prepared::on(connection, setup)
}

impl Prepared {
    /// Finds on `connection` what the windows of `setup` need.
    fn on(connection: Connection, setup: Setup) -> Result<Prepared, PlatformError> {
        let globals = registry_queue_init::<State>(&connection)
            .map_err(|error| BackendError::new("the compositor did not answer", error))?;
        let (globals, mut events) = globals;
        let queue = events.handle();
        let layers: Option<ZwlrLayerShellV1> = globals.bind(&queue, LAYERS, ()).ok();
        let starts_with_layer = matches!(setup.options.window.role, SurfaceRole::Layer(_));
        if starts_with_layer && layers.is_none() {
            return Err(PlatformError::Unsupported(Capability::LayerShell));
        }
        let lacks = |error| BackendError::new("the compositor lacks a part that draws", error);
        let viewporter: Option<WpViewporter> = globals.bind(&queue, 1..=1, ()).ok();
        let popups: Option<XdgWmBase> = globals.bind(&queue, POPUPS, ()).ok();
        if !starts_with_layer && popups.is_none() {
            return Err(PlatformError::Unsupported(Capability::Toplevel));
        }
        let activation: Option<XdgActivationV1> = globals.bind(&queue, 1..=1, ()).ok();
        let text_inputs: Option<ZwpTextInputManagerV3> = globals.bind(&queue, 1..=1, ()).ok();
        let locks: Option<ExtSessionLockManagerV1> = globals.bind(&queue, 1..=1, ()).ok();
        let mut capabilities = vec![
            Capability::SeveralWindows,
            Capability::Hide,
            Capability::InputRegion,
        ];
        let offered = [
            (Capability::LayerShell, layers.is_some()),
            (Capability::OutputPlacement, starts_with_layer),
            (Capability::Popup, popups.is_some()),
            (Capability::Toplevel, popups.is_some()),
            (Capability::DialogParent, popups.is_some()),
            (Capability::Transparency, popups.is_some()),
            (Capability::Activate, activation.is_some()),
            (Capability::InputMethod, text_inputs.is_some()),
            (Capability::SessionLock, locks.is_some()),
        ];
        capabilities.extend(offered.iter().filter(|(_, is)| *is).map(|(one, _)| *one));
        let bell = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
            .map_err(|error| BackendError::new("the event loop could not be created", error))?;
        let bell = Arc::new(bell);
        let ringer = Arc::new(Ringer(Arc::downgrade(&bell)));
        let bell_ringer = Arc::clone(&ringer);
        let (post, posted) = channel();
        let waker = Waker::new(move |event| {
            if post.send(event).is_ok() {
                bell_ringer.ring();
            }
        });
        let shell = Rc::new(Shell {
            connection: connection.clone(),
            #[cfg(feature = "a11y")]
            waker: waker.clone(),
            own: Own::default(),
            registry: globals.registry().clone(),
            compositor: globals.bind(&queue, COMPOSITOR, ()).map_err(lacks)?,
            shm: globals.bind(&queue, 1..=1, ()).map_err(lacks)?,
            layers,
            capabilities,
            popups,
            decorations: globals.bind(&queue, 1..=1, ()).ok(),
            icons: globals.bind(&queue, 1..=1, ()).ok(),
            icon_sizes: RefCell::default(),
            effects: globals.bind(&queue, 1..=1, ()).ok(),
            blurs: Cell::default(),
            blur_changed: Cell::default(),
            show_cursor: Seats::show_cursor,
            fractional: match viewporter {
                Some(_) => globals.bind(&queue, 1..=1, ()).ok(),
                None => None,
            },
            viewporter,
            output_details: globals.bind(&queue, 1..=3, ()).ok(),
            shapes: globals.bind(&queue, 1..=1, ()).ok(),
            gestures: globals.bind(&queue, 1..=1, ()).ok(),
            pointer_locks: PointerLocks::new(&globals, &queue),
            tablets: globals.bind(&queue, 1..=1, ()).ok(),
            activation,
            lock: locks.map(SessionLock::new),
            theme: RefCell::default(),
            outputs: RefCell::default(),
            text_inputs,
            seats: RefCell::default(),
            data: WaylandDataDevice::on(connection.clone(), ringer.clone().into()),
            press: RefCell::default(),
            pressed: Cell::default(),
            kept: RefCell::default(),
            handing: Cell::default(),
            tokens: RefCell::default(),
            fronts: RefCell::default(),
            menus: RefCell::default(),
            windows: RefCell::default(),
            named: Cell::default(),
            moved: Cell::default(),
            offered: Cell::default(),
            offers: Cell::default(),
            closes: Cell::default(),
            watches: RefCell::default(),
            queue,
        });
        globals.contents().with_list(|all| {
            for global in all {
                shell.add_global(global.name, &global.interface, global.version);
            }
        });
        events
            .roundtrip(&mut State(Rc::clone(&shell)))
            .map_err(broken)?;
        Ok(Prepared {
            setup,
            shell,
            connection,
            events,
            waker,
            posted,
            bell,
        })
    }

    /// Returns what posts to the event loop.
    #[cfg(feature = "hot-reload")]
    pub(crate) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Runs the app until it ends.
    pub(crate) fn run(self) -> Result<(), PlatformError> {
        let hold = Instant::now() + FIRST_FRAME_HOLD;
        let connection = self.connection;
        let mut events = self.events;
        let mut state = State(Rc::clone(&self.shell));
        events::running(&self.shell);
        let first = &self.setup.options.window;
        let is_layer = matches!(first.role, SurfaceRole::Layer(_));
        let toplevel = (!is_layer).then(|| Toplevel::new(first, None));
        let mut window = LayerWindow::new(&self.shell, first, None, toplevel, None);
        let surface = if first.visible {
            let surface = show_first(&window, &mut events, &mut state, hold)?;
            window.request(SurfaceRequest::Icon(first.icon.as_ref()));
            Some(surface)
        } else {
            None
        };
        let framed = window.0.is_framed();
        let outputs = {
            let mut outputs = self.shell.outputs.borrow_mut();
            outputs.take_changed();
            outputs.list()
        };
        let mut driver = Driver::open(
            self.setup,
            Backend::Layer(window),
            self.waker,
            outputs,
            surface,
        )?;
        driver.set_framed(driver.root(), framed);
        let mut run = Run {
            connection: connection.clone(),
            events,
            state,
            posted: self.posted,
            ringer: Arc::new(Ringer(Arc::downgrade(&self.bell))).into(),
            bell: self.bell,
            hold: Some(hold),
            opening: Vec::new(),
            round: Vec::new(),
            inputs: Vec::new(),
            heard: Instant::now(),
        };
        if let Err(error) = run.drive(&mut driver) {
            let root = driver.root();
            driver.event(root, BackendEvent::ConnectionLost(error));
        }
        activation::end(&run.state.0, &mut driver);
        let ended = driver.finish();
        drop(run);
        // The compositor takes the windows away once it hears that they went.
        let _ = connection.flush();
        ended
    }
}

/// Opens the first `window`, and waits until the compositor said how large it
/// is.
fn show_first(
    window: &LayerWindow,
    events: &mut EventQueue<State>,
    state: &mut State,
    hold: Instant,
) -> Result<SurfaceInfo, PlatformError> {
    window.0.open();
    loop {
        match window.0.news() {
            Some(News::Configured(size, scale)) => {
                return Ok(window.0.info(size, scale, Some(hold)));
            }
            Some(_) => {
                return Err(BackendError::new(
                    "the window did not open",
                    "the compositor closed it before it showed",
                )
                .into());
            }
            None => events.blocking_dispatch(state).map_err(broken)?,
        };
    }
}

/// Wakes the event loop from any thread, as long as there is one.
struct Ringer(sync::Weak<OwnedFd>);

impl Ringer {
    fn ring(&self) {
        if let Some(bell) = self.0.upgrade() {
            // It fails only once so many rings wait that the loop wakes.
            let _ = rustix::io::write(&bell, &1_u64.to_ne_bytes());
        }
    }
}

impl task::Wake for Ringer {
    fn wake(self: Arc<Self>) {
        self.ring();
    }
}

/// An app while it runs.
///
/// One thread sleeps until the compositor or a service of this crate has news,
/// hands them to the [`Driver`], and draws the windows whose turn it is. The
/// protocol's events only change what [`Shown`] and [`Outputs`] hold, and no
/// code of the app runs until the loop has looked at that.
struct Run {
    connection: Connection,
    events: EventQueue<State>,
    state: State,
    posted: Receiver<PlatformEvent>,
    bell: Arc<OwnedFd>,
    /// Rings the bell for an event that anything but the loop reads, such as a
    /// roundtrip in the app's code.
    ringer: task::Waker,
    /// Until when the first frame of a window waits for the desktop's first
    /// appearance report.
    hold: Option<Instant>,
    /// The windows that the compositor has not answered yet.
    opening: Vec<(SurfaceId, LayerWindow)>,
    /// The windows to look at in this round, whose memory is used again.
    round: Vec<(SurfaceId, Rc<Shown>)>,
    /// The input to hand over in this round, whose memory is used again.
    inputs: Vec<Heard>,
    /// Up to when the loop knows what the compositor said.
    heard: Instant,
}

impl Run {
    /// Runs `driver` until the run is over.
    fn drive(&mut self, driver: &mut Driver) -> Result<(), PlatformError> {
        loop {
            let mut context = task::Context::from_waker(&self.ringer);
            if let Poll::Ready(Err(error)) = self
                .events
                .poll_dispatch_pending(&mut context, &mut self.state)
            {
                return Err(broken(error));
            }
            let shell = &self.state.0;
            let open = |key| shell.window(key).is_some();
            shell.seats.borrow_mut().repeat_keys(self.heard, open);
            if self.state.0.closes.take() {
                self.hand_over_input(driver);
            }
            self.tell_news(driver);
            self.hand_over_input(driver);
            self.follow_lock(driver);
            data::tell(&self.state.0, driver);
            while !driver.closing()
                && let Ok(event) = self.posted.try_recv()
            {
                if matches!(event, PlatformEvent::AppearanceChanged(_)) {
                    self.hold = None;
                }
                #[cfg(feature = "a11y")]
                if matches!(event, PlatformEvent::A11y(..)) && self.state.0.is_locking() {
                    self.catch_up(driver)?;
                }
                driver.service(event);
            }
            activation::tell(&self.state.0, driver, self.heard);
            events::tell(&self.state.0);
            let mut ran = self.open_windows(driver);
            ran |= self.draw(driver);
            ran |= self.greet(driver);
            self.follow_contents(driver);
            if driver.closing() {
                return Ok(());
            }
            let (until, turned) = driver.turn_watched();
            ran |= turned | self.open_windows(driver);
            if driver.closing() {
                return Ok(());
            }
            if self.state.0.blur_changed.take() {
                self.each(driver, |_, _, window| window.commit_blur());
            }
            self.tell_text_inputs(driver);
            self.state.0.use_handed_tokens(|surface| {
                let mut opening = self.opening.iter();
                let opening = opening.find(|(open, _)| *open == surface);
                let window = opening.map(|(_, window)| Rc::clone(&window.0));
                window.or_else(|| window_of(driver, surface))
            });
            // The app's code may have read events of its own queues, for which
            // nothing would end the sleep.
            let again = ran && self.state.0.own.listens();
            self.sleep(driver, if again { Some(Instant::now()) } else { until })?;
        }
    }

    /// Runs `each` with every window that has a pane.
    fn each(&mut self, driver: &mut Driver, each: impl Fn(&mut Driver, SurfaceId, &Rc<Shown>)) {
        let mut round = std::mem::take(&mut self.round);
        round.extend(driver.panes.iter().filter_map(|pane| match &pane.backend {
            Backend::Layer(window) => Some((pane.id, Rc::clone(&window.0))),
            _ => None,
        }));
        for (surface, window) in round.drain(..) {
            if driver.closing() {
                break;
            }
            each(driver, surface, &window);
        }
        self.round = round;
    }

    /// Hands to `driver` what the compositor said.
    fn tell_news(&mut self, driver: &mut Driver) {
        let shell = Rc::clone(&self.state.0);
        if shell.offers.take() {
            driver.app.set_capabilities(shell.capabilities());
        }
        let changed = shell.outputs.borrow_mut().take_changed();
        let moved = shell.moved.take();
        if changed {
            if let Some(lock) = &shell.lock {
                lock.look();
            }
            self.each(driver, |_, _, window| window.follow_outputs());
        }
        if changed || moved {
            let outputs = shell.outputs.borrow().list();
            driver.follow_outputs(outputs, |pane| match &pane.backend {
                Backend::Layer(window) => window.0.on(),
                _ => None,
            });
        }
        let hold = self.hold;
        self.each(driver, |driver, surface, window| match window.news() {
            Some(News::Closed) => driver.event(surface, BackendEvent::Closed),
            Some(News::Hides) => {
                driver.event(surface, BackendEvent::SurfaceLost);
                window.hide();
                if let Some(data) = &window.shell.data {
                    data.forget(surface);
                }
            }
            Some(News::Shows) => window.open(),
            Some(News::Reopens) => {
                driver.event(surface, BackendEvent::SurfaceLost);
                window.hide();
                window.open();
            }
            Some(News::Configured(size, scale)) => {
                if !driver.set_framed(surface, window.is_framed()) {
                    window.answer_as_it_is();
                }
                let shown = driver.pane(surface).is_some_and(|pane| pane.is_shown());
                let event = if shown {
                    BackendEvent::Configured {
                        size,
                        scale,
                        maximized: window.toplevel.as_ref().is_some_and(Toplevel::is_maximized),
                    }
                } else {
                    BackendEvent::SurfaceCreated(window.info(size, scale, hold))
                };
                driver.event(surface, event);
            }
            None => {}
        });
    }

    /// Hands to `driver` what people did, in order. A compositor can give the
    /// keyboard to a window that has no size yet, whose keys wait for its first
    /// frame.
    fn hand_over_input(&mut self, driver: &mut Driver) {
        let mut inputs = std::mem::take(&mut self.inputs);
        let said = {
            let mut seats = self.state.0.seats.borrow_mut();
            seats.take_inputs(&mut inputs);
            seats.take_said()
        };
        let mut handed = 0;
        for (at, said) in said {
            if driver.closing() {
                break;
            }
            let later = inputs.split_off(at - handed);
            self.hand_over(driver, &mut inputs);
            match said {
                Said::TextInput(global, said) => self.hear_text_input(driver, global, said),
                Said::Lock(answer) => self.hear_lock(driver, answer),
            }
            inputs = later;
            handed = at;
        }
        self.hand_over(driver, &mut inputs);
        self.inputs = inputs;
    }

    /// Hands the `inputs` to `driver`, in order.
    ///
    /// The windows that the app asks for open before it hears of the next press, and
    /// what it does on one press has happened before it hears of anything else. So
    /// each window names the press that it opens on, and one that closes on a press
    /// hears of no release. Only the motions of one press go together, because a
    /// mouse reports many of them.
    ///
    /// A menu can also open in the frame that a press asked for, which has the press
    /// until then, or until the next one.
    fn hand_over(&mut self, driver: &mut Driver, inputs: &mut Vec<Heard>) {
        self.state.0.handing.set(true);
        let mut each = inputs.drain(..).peekable();
        while !driver.closing()
            && let Some(first) = each.next()
        {
            self.open_windows(driver);
            let key = first.window;
            let Some(window) = self.state.0.hearing(key) else {
                continue;
            };
            if let InputEvent::PointerDown { position, .. } = first.input {
                self.close_menus(driver, &window, Some(position));
            }
            if !window.is_open() {
                continue;
            }
            let Some(Heard { input, press, .. }) = window.in_time(first) else {
                continue;
            };
            let is_gone = takes_pen(&input);
            if (is_gone || (press.is_none() && hovers_with_pen(&input)))
                && let Some(data) = &self.state.0.data
                && let Some(news) = data.follow_pen(is_gone)
            {
                driver.hear_of_drag(news);
            }
            let mut panes = driver.panes.iter_mut();
            let pane = panes.find(|pane| match &pane.backend {
                Backend::Layer(window) => window.0.is(key),
                _ => false,
            });
            let Some(pane) = pane.filter(|pane| pane.is_shown()) else {
                continue;
            };
            let surface = pane.id;
            let mut together = std::mem::take(&mut pane.spare_inputs);
            let moves = |input: &InputEvent| matches!(input, InputEvent::PointerMoved { .. });
            let first_moves = moves(&input);
            let presses = matches!(input, InputEvent::PointerDown { .. });
            let lifts = matches!(input, InputEvent::PointerUp { .. });
            together.push(input);
            let alike = |next: &Heard| {
                let same_press = match (&press, &next.press) {
                    (None, None) => true,
                    (Some(one), Some(other)) => first_moves && moves(&next.input) && one.is(other),
                    _ => false,
                };
                next.window == key && same_press && !takes_pen(&next.input)
            };
            while let Some(next) = each.next_if(alike) {
                together.push(next.input);
            }
            if press.is_none() {
                driver.event(surface, BackendEvent::Input(together));
                continue;
            }
            self.state.0.pressed.set(key);
            let seat = press.as_ref().and_then(|press| press.seat.data().copied());
            let act_for = |seat| {
                if let Some(data) = &self.state.0.data {
                    data.act_for(seat);
                }
            };
            act_for(seat);
            let pen = press.as_ref().and_then(|press| {
                let data = self.state.0.data.clone()?;
                Some((data, seat?, press.serial, press.by_pen?))
            });
            if let Some((data, seat, serial, _)) = pen.as_ref().filter(|_| presses) {
                data.pressed_by_pen(*seat, *serial);
            }
            self.state.0.press.replace(press);
            driver.event(surface, BackendEvent::Input(together));
            act_for(None);
            if let Some((data, _, _, PointerButton::Primary)) = pen.filter(|_| lifts) {
                data.withdraw_drag();
            }
            self.open_windows(driver);
            let press = self.state.0.press.take();
            let kept = press
                .filter(|_| window.wants_frame())
                .map(|press| (key, press));
            self.state.0.kept.replace(kept);
        }
        self.state.0.handing.set(false);
    }

    /// Closes the menus that are in the way of a press on `window` at `position`, or
    /// of a menu that opens beside `window`, from the top down.
    fn close_menus(&mut self, driver: &mut Driver, window: &Rc<Shown>, position: Option<Point>) {
        while !driver.closing()
            && let Some(menu) = self.state.0.menu_in_the_way(window, position)
        {
            self.close_menu(driver, &menu);
        }
    }

    /// Closes `menu` and tells the app. Its surface goes last, after what draws
    /// to it.
    fn close_menu(&mut self, driver: &mut Driver, menu: &Rc<Shown>) {
        let mut opening = self.opening.iter();
        let at = opening.position(|(_, window)| Rc::ptr_eq(&window.0, menu));
        let opening = at.map(|at| self.opening.remove(at).0);
        let mut panes = driver.panes.iter();
        let pane = panes.find(|pane| match &pane.backend {
            Backend::Layer(window) => Rc::ptr_eq(&window.0, menu),
            _ => false,
        });
        if let Some(surface) = opening.or(pane.map(|pane| pane.id)) {
            driver.event(surface, BackendEvent::Closed);
        }
        menu.hide();
    }

    /// Hands to `driver` what waited for the first frame of a window, and returns
    /// whether there was a new one.
    fn greet(&mut self, driver: &mut Driver) -> bool {
        let mut inputs = Vec::new();
        for pane in &driver.panes {
            if let Backend::Layer(window) = &pane.backend {
                inputs.extend(window.0.first_input().into_iter().flatten());
            }
        }
        let greeted = !inputs.is_empty();
        self.hand_over(driver, &mut inputs);
        greeted
    }

    /// Opens the windows the app asked for, and hands over those that the
    /// compositor has answered. One that the app no longer wants goes at once, and
    /// a popup that is gone before its first frame closed like any other.
    ///
    /// Returns whether the app heard of any.
    fn open_windows(&mut self, driver: &mut Driver) -> bool {
        let mut told = false;
        self.opening.retain(|(surface, window)| {
            let wanted = driver.wanted_attributes(*surface);
            if let Some(attributes) = wanted {
                window.0.follow(attributes);
            }
            wanted.is_some()
        });
        let mut at = 0;
        while at < self.opening.len() {
            let window = &self.opening[at].1.0;
            let news = match window.news() {
                Some(News::Reopens) => {
                    window.hide();
                    window.open();
                    None
                }
                news => news,
            };
            let Some(news) = news else {
                at += 1;
                continue;
            };
            let (surface, window) = self.opening.remove(at);
            told = true;
            match news {
                News::Configured(size, scale) => {
                    if let Some(wanted) = driver.take_wanted_for(surface) {
                        tell_position(driver, surface, &window.0);
                        driver.set_framed(surface, window.0.is_framed());
                        let info = window.0.info(size, scale, self.hold);
                        driver.opened(wanted, Backend::Layer(window), Some(info));
                    }
                }
                News::Hides => {
                    window.0.hide();
                    if let Some(wanted) = driver.take_wanted_for(surface) {
                        driver.opened(wanted, Backend::Layer(window), None);
                    }
                }
                _ if window.0.popup.is_some() => driver.event(surface, BackendEvent::Closed),
                _ => driver.refused(
                    surface,
                    SurfaceError::Refused,
                    &"the compositor closed it before it showed",
                ),
            }
        }
        while let Some(wanted) = driver.next_wanted(|wanted| self.waits(driver, wanted)) {
            let (surface, opener) = (wanted.surface, wanted.parent);
            let attributes = wanted.attributes.clone();
            let mut popup = None;
            if let SurfaceRole::Popup(place) = attributes.role {
                if place.grab && self.state.0.is_locked() {
                    driver.refused(
                        surface,
                        SurfaceError::Refused,
                        &"no menu opens while the session is locked",
                    );
                    told = true;
                    continue;
                }
                let parent = window_of(driver, opener);
                let parent = parent.filter(|parent| {
                    parent.is_open() && !parent.is_taken() && parent.guard.is_none()
                });
                let Some(parent) = parent else {
                    driver.refused(
                        surface,
                        SurfaceError::Refused,
                        &"a popup needs a window that shows and does not lock the session",
                    );
                    told = true;
                    continue;
                };
                if place.grab {
                    self.close_menus(driver, &parent, None);
                }
                let room = self.state.0.outputs.borrow().room(parent.on());
                let app = driver.app.surface_mut(surface);
                let is_passed = app.as_ref().is_some_and(|app| !app.takes_pointer());
                let wants = app.and_then(|mut app| app.wanted_popup(room));
                let (place, size) = wants.unwrap_or((place, Size::default()));
                popup = Some(Popup::new(place, &parent, room, size, is_passed));
            }
            let lock = self.state.0.lock.as_ref();
            let guard = lock.and_then(|lock| lock.guard(surface));
            let is_ordinary = matches!(attributes.role, SurfaceRole::Toplevel(_));
            let toplevel = (is_ordinary && guard.is_none())
                .then(|| Toplevel::new(&attributes, window_of(driver, opener).as_ref()));
            let window = LayerWindow::new(&self.state.0, &attributes, popup, toplevel, guard);
            if attributes.visible {
                window.0.open();
                self.opening.push((surface, window));
            } else if let Some(wanted) = driver.take_wanted_for(surface) {
                driver.opened(wanted, Backend::Layer(window), None);
                told = true;
            }
        }
        told
    }

    /// Returns whether the window that `wanted` asks for does not open now: it
    /// opens already, or it belongs to one that has not shown a frame yet.
    fn waits(&self, driver: &Driver, wanted: &Wanted) -> bool {
        let opens = |surface| self.opening.iter().any(|(open, _)| *open == surface);
        if opens(wanted.surface) {
            return true;
        }
        let role = &wanted.attributes.role;
        let dialog = matches!(role, SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }));
        if !dialog && !matches!(role, SurfaceRole::Popup(_)) {
            return false;
        }
        match window_of(driver, wanted.parent) {
            Some(parent) => parent.is_open() && parent.with_role(|_| ()).is_none(),
            None => opens(wanted.parent) || driver.wanted_attributes(wanted.parent).is_some(),
        }
    }

    /// Makes each popup as large as its content wants to be now.
    fn follow_contents(&mut self, driver: &mut Driver) {
        let shell = Rc::clone(&self.state.0);
        self.each(driver, |driver, surface, window| {
            if !window.is_shown_popup() {
                return;
            }
            tell_position(driver, surface, window);
            if let Some(mut app) = driver.app.surface_mut(surface) {
                let room = shell.outputs.borrow().room(window.on());
                if app.take_wanted_change() | window.change_room(room)
                    && let Some(wants) = app.wanted_popup(room)
                {
                    window.follow_content(wants);
                }
            }
        });
    }

    /// Draws the windows whose turn it is, and returns whether there were any. What
    /// the app asks for in the frame after a press opens on that press.
    fn draw(&mut self, driver: &mut Driver) -> bool {
        let (drew, ends) = (Cell::new(false), Cell::new(false));
        let kept = self.state.0.kept.borrow().as_ref().map(|(key, _)| *key);
        self.each(driver, |driver, surface, window| {
            if window.take_redraw() {
                driver.event(surface, BackendEvent::Redraw(None));
                drew.set(true);
                ends.set(ends.get() || kept.is_some_and(|key| window.is(key)));
            }
        });
        if ends.get() {
            self.open_windows(driver);
            self.state.0.kept.take();
        }
        drew.get()
    }

    /// Sleeps until `until` or the next news, whichever comes first.
    fn sleep(&mut self, driver: &mut Driver, until: Option<Instant>) -> Result<(), PlatformError> {
        let busy = Cell::new(false);
        self.each(driver, |_, _, window| {
            busy.set(busy.get() || window.is_busy())
        });
        let writes = match self.connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => PollFlags::OUT,
            // Reading tells why the connection broke.
            _ => PollFlags::empty(),
        };
        let Some(guard) = self.events.prepare_read() else {
            return Ok(());
        };
        let shell = Rc::clone(&self.state.0);
        let own = match shell.own.look() {
            Look::Unused => None,
            Look::Unread => return Ok(()),
            Look::Ready(own) => Some(own),
        };
        let repeat = self.state.0.seats.borrow_mut().next_repeat();
        let token = self.state.0.next_token();
        let lock = self.state.0.lock.as_ref().and_then(SessionLock::next);
        let until = until.into_iter().chain(repeat).chain(token).chain(lock);
        let until = until.min();
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        let left = if busy.get() {
            Some(Duration::ZERO)
        } else {
            left
        };
        let left = left.and_then(|left| Timespec::try_from(left).ok());
        let socket = guard.connection_fd();
        let nothing = || (self.bell.as_fd(), PollFlags::empty());
        let (own_socket, own_news) = own.as_ref().map_or_else(nothing, Reading::watched);
        let mut watched = [
            PollFd::from_borrowed_fd(socket, PollFlags::IN | writes),
            PollFd::from_borrowed_fd(self.bell.as_fd(), PollFlags::IN),
            PollFd::from_borrowed_fd(own_socket, own_news),
        ];
        match poll(&mut watched, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => {
                return Err(BackendError::new("the event loop could not sleep", error).into());
            }
        }
        self.heard = Instant::now();
        let news = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
        let [has_news, _, own_has_news] = watched.map(|fd| fd.revents().intersects(news));
        if has_news {
            read(guard)?;
        }
        if let Some(own) = own.filter(|_| own_has_news) {
            shell.own.read(own);
        }
        let _ = rustix::io::read(&self.bell, &mut [0; 8]);
        Ok(())
    }

    /// Hears what the compositor sent until now, so that what a reader asks for next
    /// does not overtake the answer to a lock. The next round looks at the rest of it.
    #[cfg(feature = "a11y")]
    fn catch_up(&mut self, driver: &mut Driver) -> Result<(), PlatformError> {
        self.heard = Instant::now();
        if let Some(guard) = self.events.prepare_read()
            && has_news(&guard)
        {
            read(guard)?;
        }
        let heard = self.events.dispatch_pending(&mut self.state);
        if heard.map_err(broken)? > 0 {
            self.ringer.wake_by_ref();
        }
        self.hand_over_input(driver);
        Ok(())
    }
}

/// Returns whether `input` says where a pen is.
fn hovers_with_pen(input: &InputEvent) -> bool {
    matches!(input, InputEvent::PointerMoved { pointer, .. }
        if matches!(pointer.kind, PointerKind::Pen | PointerKind::Eraser))
}

/// Returns whether `input` says that a pen went away that pressed something.
fn takes_pen(input: &InputEvent) -> bool {
    matches!(input, InputEvent::PointerCancelled { pointer }
        if matches!(pointer.kind, PointerKind::Pen | PointerKind::Eraser))
}

/// Returns whether the compositor sent something. A read without that waits for every
/// other thread that is about to read the connection.
#[cfg(feature = "a11y")]
fn has_news(guard: &ReadEventsGuard) -> bool {
    let news = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
    let socket = guard.connection_fd();
    let mut watched = [PollFd::from_borrowed_fd(socket, news)];
    poll(&mut watched, Some(&Timespec::default())).is_ok_and(|ready| ready > 0)
}

/// Reads what the compositor sent.
fn read(guard: ReadEventsGuard) -> Result<(), PlatformError> {
    match guard.read() {
        Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => Ok(()),
        Err(error) => Err(broken(DispatchError::Backend(error))),
        Ok(_) => Ok(()),
    }
}

/// Tells the app where the compositor put `window`, which shows `surface`, if that
/// is news.
fn tell_position(driver: &mut Driver, surface: SurfaceId, window: &Shown) {
    let position = window.popup.as_ref().and_then(Popup::take_position);
    if let Some(position) = position
        && let Some(mut app) = driver.app.surface_mut(surface)
    {
        app.set_popup_position(position);
    }
}

/// Returns the window that shows `surface`, if it opened.
fn window_of(driver: &Driver, surface: SurfaceId) -> Option<Rc<Shown>> {
    let pane = driver.panes.iter().find(|pane| pane.id == surface)?;
    match &pane.backend {
        Backend::Layer(window) => Some(Rc::clone(&window.0)),
        _ => None,
    }
}

/// Says why the connection to the compositor ended with `error`.
fn broken(error: DispatchError) -> PlatformError {
    match error {
        DispatchError::Backend(WaylandError::Io(_)) => PlatformError::Disconnected,
        error => BackendError::new("the compositor ended the connection", error).into(),
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => state.0.add_global(name, &interface, version),
            wl_registry::Event::GlobalRemove { name } => {
                state.0.outputs.borrow_mut().remove(name);
                state.0.seats.borrow_mut().remove(name);
            }
            _ => {}
        }
    }
}

/// Ignores the events of objects that have none this module needs.
macro_rules! ignore {
    ($($object:ident in $module:ident),* $(,)?) => {$(
        impl Dispatch<$object, ()> for State {
            fn event(
                _: &mut Self,
                _: &$object,
                _: $module::Event,
                (): &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

ignore!(
    WlCompositor in wl_compositor,
    XdgToplevelIconV1 in xdg_toplevel_icon_v1,
    WlRegion in wl_region,
    ExtBackgroundEffectSurfaceV1 in ext_background_effect_surface_v1,
    WlShm in wl_shm,
    ZwlrLayerShellV1 in zwlr_layer_shell_v1,
    WpCursorShapeManagerV1 in wp_cursor_shape_manager_v1,
    ZwpPointerGesturesV1 in zwp_pointer_gestures_v1,
    ZwpPointerConstraintsV1 in zwp_pointer_constraints_v1,
    ZwpRelativePointerManagerV1 in zwp_relative_pointer_manager_v1,
    ZxdgDecorationManagerV1 in zxdg_decoration_manager_v1,
    WpViewporter in wp_viewporter,
    XdgActivationV1 in xdg_activation_v1,
    WpFractionalScaleManagerV1 in wp_fractional_scale_manager_v1,
    ZxdgOutputManagerV1 in zxdg_output_manager_v1,
    ZwpTextInputManagerV3 in zwp_text_input_manager_v3,
    ZwpTabletManagerV2 in zwp_tablet_manager_v2,
    ZwpTabletPadRingV2 in zwp_tablet_pad_ring_v2,
    ZwpTabletPadStripV2 in zwp_tablet_pad_strip_v2,
);

#[cfg(test)]
#[path = "wayland_tests.rs"]
mod tests;
