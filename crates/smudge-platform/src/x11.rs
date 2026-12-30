//! Windows on an X11 server.
//!
//! One connection carries all windows of an app. The events of the server only change
//! what [`Shown`] holds, and the run loop looks at that afterwards, so no code of the
//! app runs while an event is read. What other programs say reaches the app through
//! the server and can hold anything, so nothing here trusts it.

use std::cell::{Cell, RefCell};
use std::io;
use std::mem;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use smudge_core::geometry::{PixelRect, Point, Size};
use smudge_core::input::{InputEvent, Modifiers};
use smudge_core::window::{
    Capability, OutputId, SurfaceError, SurfaceId, SurfaceRole, WindowAttributes,
};
use web_time::Instant;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::errors::{ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::present::{
    CompleteKind, ConnectionExt as _, X11_EXTENSION_NAME as PRESENT_NAME,
};
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::sync::{self, ConnectionExt as _};
use x11rb::protocol::xinput::{self, ChangeReason, ConnectionExt as _};
use x11rb::protocol::xkb::NKNDetail;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, ExposeEvent, PropertyNotifyEvent, Timestamp, Visibility,
    Visualid, Window,
};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;
use x11rb::x11_utils::X11Error;

use self::atoms::Atoms;
use self::control::Press;
use self::cursor::Cursors;
use self::drag::{Incoming, Outgoing, Told};
use self::ime::Typing;
use self::input::{Heard, Pointers};
use self::keyboard::Keyboard;
use self::layer::Keys;
use self::look::Look;
use self::manager::Manager;
use self::pointer_lock::PointerLock;
use self::popup::Popup;
use self::selection::Selections;
use self::window::News;
use crate::backend::monitors::Monitors;
use crate::backend::{Backend, BackendEvent, PlatformEvent, Waker};
use crate::bell::{Bell, Ringer};
use crate::color_scheme::Watch;
use crate::cursor_theme;
use crate::driver::pane::Pane;
use crate::driver::{Driver, FIRST_FRAME_HOLD, Setup, Wanted, earliest};
use crate::error::{BackendError, PlatformError};
use crate::exchange::Hears;

mod atoms;
mod control;
mod cursor;
mod drag;
mod ime;
mod input;
mod keyboard;
mod layer;
#[cfg(feature = "gpu")]
mod lent;
mod look;
mod manager;
mod output;
mod pace;
mod pointer_lock;
mod popup;
mod present;
#[cfg(feature = "a11y")]
mod reader;
mod selection;
#[cfg(test)]
mod server;
mod settings;
mod window;
mod xim;

pub(crate) use present::X11Presenter;
pub(crate) use window::{Shown, X11Window};

/// How many events the loop reads before it lets the app go on.
const ROUND: usize = 4096;

/// The connection and what all windows share.
pub(crate) struct Shell {
    connection: RustConnection,
    atoms: Atoms,
    /// The number of the screen, which dialog libraries ask for.
    #[cfg(not(feature = "gpu"))]
    screen: usize,
    root: Window,
    /// The visual of the root window.
    visual: Visualid,
    /// What an opaque window is made of.
    look: Look,
    /// What a window is made of that lets through what is behind it, if there is that.
    translucent: Option<Look>,
    /// The selection that the program owns which puts the windows together.
    compositing: Atom,
    /// Whether such a program runs, and the window that it owns the selection with.
    composited: Cell<bool>,
    compositor: Cell<Window>,
    /// The name of this machine, without which a process has no number.
    machine: Option<Vec<u8>>,
    /// Whether the server reads the pixels from shared memory.
    shares: Cell<bool>,
    /// The first byte of the requests about shared memory.
    shm: Option<u8>,
    /// Whether the server tells when the next frame is due.
    paces: bool,
    /// Whether the server has counters for the window manager to wait on.
    counts: bool,
    /// Whether the server can let clicks through a window.
    shapes: bool,
    /// Whether the server tells which monitors there are.
    has_monitors: bool,
    monitors: RefCell<Monitors<u32>>,
    manager: RefCell<Manager>,
    /// The scale that the resolution for text stands for, and the one that the desktop
    /// asks for, which counts more.
    text_scale: Cell<Option<f32>>,
    desktop_scale: Cell<Option<f32>>,
    /// The window that has the settings of the desktop.
    settings: Option<Window>,
    /// What of the desktop changed since the run loop last looked.
    news: Cell<DesktopNews>,
    /// What is pressed.
    press: Cell<Option<Press>>,
    selections: RefCell<Selections>,
    /// What ends the sleep of the run once a copied image is encoded.
    ringer: Arc<Ringer>,
    /// What the graphics driver talks to the server through.
    #[cfg(feature = "gpu")]
    driver: lent::DriverConnection,
    /// What wakes the run for assistive technology.
    #[cfg(feature = "a11y")]
    waker: Waker,
    /// The menus that are open, the last one at the end.
    menus: RefCell<Vec<Weak<Shown>>>,
    /// The pointer that the app grabbed for them.
    grabbed: Cell<Option<u16>>,
    /// The drag of another program over the app, and the one of the app.
    incoming: RefCell<Option<Incoming>>,
    outgoing: RefCell<Option<Outgoing>>,
    /// What the app has not heard about its own drag.
    told: RefCell<Vec<Told>>,
    /// Why drags stayed in the app, each of which is said once.
    excuses: RefCell<Vec<&'static str>>,
    windows: RefCell<Vec<Weak<Shown>>>,
    pointers: RefCell<Pointers>,
    keyboard: RefCell<Keyboard>,
    keys: RefCell<Keys>,
    typing: RefCell<Typing>,
    lock: RefCell<PointerLock>,
    cursors: RefCell<Cursors>,
    /// The cursor theme and the size in it that the resources of the server name.
    cursor_theme: Option<String>,
    cursor_size: Option<u32>,
    /// What the user did since the run loop last looked.
    inputs: RefCell<Vec<Heard>>,
    /// When the user last did something, by the clock of the server.
    time: Cell<Timestamp>,
    /// What tells the app about the desktop, which ends with the run.
    watches: RefCell<Vec<Watch>>,
}

/// What changed about the desktop.
#[derive(Clone, Copy, Default)]
struct DesktopNews {
    monitors: bool,
    resources: bool,
    settings: bool,
    manager: bool,
    room: bool,
}

impl Drop for Shell {
    fn drop(&mut self) {
        for watch in self.watches.take() {
            watch.end();
        }
    }
}

impl Shell {
    /// Asks the server on `connection` what it can do, and all of it at once.
    fn new(
        connection: RustConnection,
        screen: usize,
        ringer: Arc<Ringer>,
        #[cfg(feature = "a11y")] waker: Waker,
    ) -> Result<Shell, PlatformError> {
        let names = [
            format!("_XSETTINGS_S{screen}"),
            format!("_NET_WM_CM_S{screen}"),
        ];
        #[cfg(not(feature = "gpu"))]
        let number = screen;
        let screen = connection.setup().roots.get(screen);
        let screen = screen.ok_or_else(|| {
            BackendError::new("the window system could not be reached", "it has no screen")
        })?;
        let look = Look::opaque(connection.setup(), screen);
        let look = look.ok_or(PlatformError::Unsupported(Capability::Toplevel))?;
        let translucent = Look::translucent(connection.setup(), screen);
        let (root, visual) = (screen.root, screen.root_visual);
        let extensions = [
            shm::X11_EXTENSION_NAME,
            PRESENT_NAME,
            sync::X11_EXTENSION_NAME,
            xinput::X11_EXTENSION_NAME,
            randr::X11_EXTENSION_NAME,
            shape::X11_EXTENSION_NAME,
        ];
        for name in extensions {
            connection
                .prefetch_extension_information(name)
                .map_err(broken)?;
        }
        let atoms = Atoms::new(&connection).map_err(broken)?;
        let [selection, compositing] =
            names.map(|name| connection.intern_atom(false, name.as_bytes()));
        let (selection, compositing) = (selection.map_err(broken)?, compositing.map_err(broken)?);
        let resources = connection
            .get_property(
                false,
                root,
                AtomEnum::RESOURCE_MANAGER,
                AtomEnum::STRING,
                0,
                output::LONGEST / 4,
            )
            .map_err(broken)?;
        let atoms = atoms.reply().map_err(unanswered)?;
        let [shm, paces, counts, hears, screens, shapes] =
            extensions.map(|name| connection.extension_information(name));
        let shm = shm.map_err(broken)?.map(|own| own.major_opcode);
        let paces = paces.map_err(broken)?.is_some();
        let counts = counts.map_err(broken)?.is_some();
        let hears = hears
            .map_err(broken)?
            .map(|_| connection.xinput_xi_query_version(2, 2));
        let version = shm.map(|_| connection.shm_query_version());
        let screens = screens
            .map_err(broken)?
            .map(|_| connection.randr_query_version(1, 5));
        let shapes = shapes
            .map_err(broken)?
            .map(|_| connection.shape_query_version());
        let selection = selection.reply().map_err(unanswered)?.atom;
        let compositing = compositing.reply().map_err(unanswered)?.atom;
        let settings = connection.get_selection_owner(selection).map_err(broken)?;
        let paces = paces && connection.present_query_version(1, 0).is_ok();
        let counts = counts && connection.sync_initialize(3, 1).is_ok();
        let hears = hears.transpose().map_err(broken)?;
        if hears.is_none_or(|version| version.reply().is_err()) {
            let reason = "it has no XInput 2";
            return Err(BackendError::new("the window system tells of no input", reason).into());
        }
        let version = version.transpose().map_err(broken)?;
        let version = version.and_then(|version| version.reply().ok());
        let takes_files =
            version.is_some_and(|own| (own.major_version, own.minor_version) >= (1, 2));
        let shares = takes_files && is_local(&connection);
        let screens = screens.transpose().map_err(broken)?;
        let screens = screens.and_then(|version| version.reply().ok());
        let has_monitors =
            screens.is_some_and(|own| (own.major_version, own.minor_version) >= (1, 5));
        let shapes = shapes.transpose().map_err(broken)?;
        let shapes = shapes.and_then(|version| version.reply().ok());
        let settings = settings.reply().map_err(unanswered)?.owner;
        let resources = resources.reply().map_err(unanswered)?;
        let machine = std::fs::read("/proc/sys/kernel/hostname").ok();
        let shell = Shell {
            #[cfg(not(feature = "gpu"))]
            screen: number,
            atoms,
            root,
            visual,
            look,
            translucent,
            compositing,
            composited: Cell::default(),
            compositor: Cell::default(),
            machine: machine.map(|name| name.trim_ascii().to_vec()),
            shares: Cell::new(shares),
            shm,
            paces,
            counts,
            shapes: shapes.is_some_and(|version| manager::shapes_input(&version)),
            has_monitors,
            monitors: RefCell::default(),
            manager: RefCell::default(),
            text_scale: Cell::new(output::text_scale(&resources.value)),
            desktop_scale: Cell::default(),
            settings: (settings != x11rb::NONE).then_some(settings),
            news: Cell::default(),
            press: Cell::default(),
            selections: RefCell::default(),
            ringer,
            #[cfg(feature = "gpu")]
            driver: lent::DriverConnection::default(),
            #[cfg(feature = "a11y")]
            waker,
            menus: RefCell::default(),
            grabbed: Cell::default(),
            incoming: RefCell::default(),
            outgoing: RefCell::default(),
            told: RefCell::default(),
            excuses: RefCell::default(),
            windows: RefCell::default(),
            pointers: RefCell::default(),
            keyboard: RefCell::default(),
            keys: RefCell::default(),
            typing: RefCell::default(),
            lock: RefCell::default(),
            cursors: RefCell::default(),
            cursor_theme: output::resource(&resources.value, "Xcursor.theme").map(Into::into),
            cursor_size: output::resource(&resources.value, "Xcursor.size")
                .and_then(cursor_theme::sensible),
            inputs: RefCell::default(),
            time: Cell::new(x11rb::CURRENT_TIME),
            watches: RefCell::default(),
            connection,
        };
        shell.follow_desktop();
        shell.ask_for_compositor();
        shell.read_settings();
        shell.ask_for_monitors();
        shell.ask_for_manager();
        Ok(shell)
    }

    /// Returns whether an event has brought something that the run loop has not looked at.
    fn has_news(&self) -> bool {
        let news = self.news.get();
        !self.inputs.borrow().is_empty()
            || !self.told.borrow().is_empty()
            || news.monitors
            || news.resources
            || news.settings
            || news.manager
            || news.room
    }

    /// Returns the dialogs that belong to `parent`.
    fn dialogs_of(&self, parent: &Shown) -> Vec<Rc<Shown>> {
        let windows = self.windows.borrow();
        let each = windows.iter().filter_map(Weak::upgrade);
        each.filter(|window| std::ptr::eq(window.parent.as_ptr(), parent))
            .collect()
    }

    /// Notes that somebody changed the property `event` is about.
    fn hear_property(&self, event: &PropertyNotifyEvent) {
        if self.hear_transfer(event) {
            return;
        }
        let mut news = self.news.get();
        if Some(event.window) == self.settings {
            news.settings = true;
        } else if event.window == self.root {
            news.resources |= event.atom == AtomEnum::RESOURCE_MANAGER.into();
            news.manager |= [
                self.atoms._NET_SUPPORTING_WM_CHECK,
                self.atoms._NET_SUPPORTED,
            ]
            .contains(&event.atom);
            news.room |=
                [self.atoms._NET_WORKAREA, self.atoms._NET_CURRENT_DESKTOP].contains(&event.atom);
            if event.atom == self.atoms.XIM_SERVERS {
                self.seek_method();
            }
        } else if let Some(window) = self.window(event.window) {
            window.property_changed(event.atom);
        }
        self.news.set(news);
    }

    fn note_manager(&self) {
        let news = self.news.get();
        self.news.set(DesktopNews {
            manager: true,
            ..news
        });
    }

    fn note_monitors(&self) {
        let news = self.news.get();
        self.news.set(DesktopNews {
            monitors: true,
            ..news
        });
    }

    /// Returns the window that the server calls `id`, while it is there.
    fn window(&self, id: Window) -> Option<Rc<Shown>> {
        let windows = self.windows.borrow();
        let mut open = windows.iter().filter_map(Weak::upgrade);
        open.find(|window| window.is(id))
    }

    /// Forgets the window `id`, which is gone.
    fn forget(&self, id: Window) {
        self.forget_lock(id);
        self.forget_pointers(id);
        self.forget_keyboard(id);
        self.forget_drags(id);
    }

    /// Changes what the windows are by `event`.
    fn hear(&self, event: &Event) {
        match event {
            Event::Expose(event) => {
                if let Some(window) = self.window(event.window) {
                    window.expose(exposed(event));
                }
            }
            Event::ConfigureNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.configured(event);
                }
            }
            Event::MapNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.set_mapped(true);
                }
            }
            Event::UnmapNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.set_mapped(false);
                }
            }
            Event::VisibilityNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.set_covered(event.state == Visibility::FULLY_OBSCURED);
                }
            }
            Event::DestroyNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.close();
                }
                self.forget_drags(event.window);
                self.forget_method(event.window);
                if event.window == self.compositor.get() {
                    self.note_manager();
                }
            }
            Event::ReparentNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.framed.set(event.parent != self.root);
                }
            }
            Event::PropertyNotify(event) => self.hear_property(event),
            Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => self.note_monitors(),
            Event::SelectionClear(event) => {
                self.hear_selection_clear(event.owner, event.selection);
            }
            Event::SelectionRequest(event) => self.hear_selection_request(event),
            Event::SelectionNotify(event) => self.hear_selection(event),
            Event::ClientMessage(event) if self.hear_drag(event) || self.hear_method(event) => {}
            Event::ClientMessage(event) if event.window == self.root => {
                let is_new = event.format == 32 && event.type_ == self.atoms.MANAGER;
                if is_new && event.data.as_data32()[1] == self.compositing {
                    self.note_manager();
                }
            }
            Event::ClientMessage(event) => {
                if let Some(window) = self.window(event.window) {
                    window.hear(event);
                }
            }
            Event::ShmCompletion(event) => {
                if let Some(window) = self.window(event.drawable) {
                    window.read_from(event.shmseg);
                }
            }
            Event::PresentCompleteNotify(event) if event.kind == CompleteKind::NOTIFY_MSC => {
                if let Some(window) = self.window(event.window) {
                    window.ticked(event.msc);
                }
            }
            Event::XinputMotion(event)
            | Event::XinputButtonPress(event)
            | Event::XinputButtonRelease(event) => self.hear_pointer(event),
            Event::XinputEnter(event) | Event::XinputLeave(event) => self.hear_crossing(event),
            Event::XinputTouchBegin(event)
            | Event::XinputTouchUpdate(event)
            | Event::XinputTouchEnd(event) => self.hear_finger(event),
            Event::XinputRawMotion(event) => self.hear_raw_motion(event),
            Event::XinputDeviceChanged(event) if event.reason == ChangeReason::DEVICE_CHANGE => {
                self.forget_devices();
            }
            Event::XinputKeyPress(event) | Event::XinputKeyRelease(event) => self.hear_key(event),
            Event::XinputFocusIn(event) | Event::XinputFocusOut(event) => self.hear_focus(event),
            Event::XkbStateNotify(event) => self.hear_state(event),
            Event::XkbMapNotify(_) => self.change_keymap(),
            Event::XkbNewKeyboardNotify(event) if event.changed.contains(NKNDetail::KEYCODES) => {
                self.change_keymap();
            }
            Event::Error(error)
                if Some(error.major_opcode) == self.shm
                    && ends_sharing(error)
                    && self.shares.replace(false) =>
            {
                let windows = self.windows.borrow();
                for window in windows.iter().filter_map(Weak::upgrade) {
                    window.stop_sharing();
                }
            }
            _ => {}
        }
    }
}

/// Returns whether `error` says that the server cannot read the memory of the app, or
/// not show what is in it. A window that has just gone says nothing about that.
fn ends_sharing(error: &X11Error) -> bool {
    let request = u8::try_from(error.minor_opcode);
    let shows = request == Ok(shm::PUT_IMAGE_REQUEST);
    let is_gone = matches!(error.error_kind, ErrorKind::Drawable | ErrorKind::Window);
    request == Ok(shm::ATTACH_FD_REQUEST) || shows && !is_gone
}

/// Returns whether the server is on this machine, so that it takes descriptors.
fn is_local(connection: &RustConnection) -> bool {
    let own = connection.stream().as_fd().try_clone_to_owned();
    own.is_ok_and(|own| UnixStream::from(own).peer_addr().is_ok())
}

/// Returns whether an app can open a window because of `input`.
fn presses(input: &InputEvent) -> bool {
    matches!(
        input,
        InputEvent::PointerDown { .. } | InputEvent::PointerUp { .. } | InputEvent::Key(_)
    )
}

/// Returns whether `input` comes from an input method.
fn is_composed(input: &InputEvent) -> bool {
    matches!(
        input,
        InputEvent::ImePreedit { .. } | InputEvent::ImeCommit { .. }
    )
}

/// Returns the part of the window that `event` is about.
fn exposed(event: &ExposeEvent) -> PixelRect {
    PixelRect {
        x: event.x.into(),
        y: event.y.into(),
        width: event.width.into(),
        height: event.height.into(),
    }
}

/// A connection that is ready to run an app.
pub(crate) struct Prepared {
    setup: Setup,
    shell: Rc<Shell>,
    waker: Waker,
    posted: Receiver<PlatformEvent>,
    /// Counts the posted events, so that they end the sleep.
    bell: Bell,
}

/// Connects to the X11 server of the session, to run `setup` there.
///
/// Returns [`PlatformError::Unsupported`] where it cannot show the first window.
pub(crate) fn prepare(setup: Setup) -> Result<Prepared, PlatformError> {
    let (connection, screen) = RustConnection::connect(None)
        .map_err(|error| BackendError::new("the window system could not be reached", error))?;
    Prepared::on(connection, screen, setup)
}

impl Prepared {
    /// Finds on `connection` what the windows of `setup` need.
    fn on(
        connection: RustConnection,
        screen: usize,
        setup: Setup,
    ) -> Result<Prepared, PlatformError> {
        if matches!(setup.options.window.role, SurfaceRole::Popup(_)) {
            return Err(PlatformError::Unsupported(Capability::Popup));
        }
        let bell = Bell::new()
            .map_err(|error| BackendError::new("the event loop could not be created", error))?;
        let (waker, posted) = bell.waker();
        let shell = Shell::new(
            connection,
            screen,
            bell.ringer(),
            #[cfg(feature = "a11y")]
            waker.clone(),
        );
        let shell = Rc::new(shell?);
        Ok(Prepared {
            setup,
            shell,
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
        let shell = self.shell;
        let hold = Instant::now() + FIRST_FRAME_HOLD;
        let first = &self.setup.options.window;
        let window = X11Window::new(&shell, first, None, None);
        let surface = if first.visible {
            window.0.open().map_err(refused)?;
            Some(window.0.info(Some(hold)))
        } else {
            None
        };
        let mut driver = Driver::open(
            self.setup,
            Backend::X11(window),
            self.waker,
            shell.monitors.borrow().outputs(),
            surface,
        )?;
        let mut run = Run {
            shell: Rc::clone(&shell),
            posted: self.posted,
            bell: self.bell,
            hold: Some(hold),
            on: Vec::new(),
            round: Vec::new(),
            next: None,
            focus: None,
        };
        if let Err(error) = run.drive(&mut driver) {
            let root = driver.root();
            driver.event(root, BackendEvent::ConnectionLost(error));
        }
        let ended = driver.finish();
        drop(run);
        shell.save_clipboard();
        // The server takes the windows away once it hears that they went.
        let _ = shell.connection.flush();
        ended
    }
}

/// Returns the pane of the window `id`.
fn pane_of(driver: &mut Driver, id: Window) -> Option<&mut Pane> {
    driver.panes.iter_mut().find(|pane| match &pane.backend {
        Backend::X11(window) => window.0.is(id),
        _ => false,
    })
}

/// Returns the window that shows `surface`, if it opened.
fn window_of(driver: &Driver, surface: SurfaceId) -> Option<Rc<Shown>> {
    let pane = driver.panes.iter().find(|pane| pane.id == surface)?;
    match &pane.backend {
        Backend::X11(window) => Some(Rc::clone(&window.0)),
        _ => None,
    }
}

/// Returns the surface that the window `id` shows.
fn surface_of(driver: &Driver, id: Window) -> Option<SurfaceId> {
    let mut panes = driver.panes.iter();
    panes.find_map(|pane| match &pane.backend {
        Backend::X11(window) if window.0.is(id) => Some(pane.id),
        _ => None,
    })
}

/// Returns whether the window that `wanted` asks for is a popup of one that opens now.
fn waits(driver: &Driver, wanted: &Wanted) -> bool {
    matches!(wanted.attributes.role, SurfaceRole::Popup(_))
        && window_of(driver, wanted.parent)
            .is_some_and(|parent| parent.id().is_some() && !parent.shows.get())
}

/// Closes `menu` and tells the app. Its window goes last, after what draws to it.
fn close_menu(driver: &mut Driver, menu: &Rc<Shown>) {
    if let Some(pane) = menu.id().and_then(|id| pane_of(driver, id)) {
        let surface = pane.id;
        driver.event(surface, BackendEvent::Closed);
    }
    menu.hide();
}

/// Tells the app where its popup `window` is beside the parent, if that is news.
fn tell_position(driver: &mut Driver, surface: SurfaceId, window: &Shown) {
    if let Some(position) = window.popup.as_ref().and_then(Popup::take_position)
        && let Some(mut app) = driver.app.surface_mut(surface)
    {
        app.set_popup_position(position);
    }
}

/// An app while it runs.
///
/// One thread sleeps until the server or a service of this crate has news, hands them
/// to the [`Driver`], and draws the windows whose turn it is.
struct Run {
    shell: Rc<Shell>,
    posted: Receiver<PlatformEvent>,
    bell: Bell,
    /// Until when the first frame of a window waits for the desktop's first
    /// appearance report.
    hold: Option<Instant>,
    /// The monitor of each window, as the app knows it.
    on: Vec<(SurfaceId, Option<OutputId>)>,
    /// The windows to look at in this round, whose memory is used again.
    round: Vec<(SurfaceId, Rc<Shown>)>,
    /// The window that has the keyboard, and the one that hears of the keys, which is the
    /// menu that opened last.
    focus: Option<(Window, Window)>,
    /// An event that came just before the sleep.
    next: Option<Event>,
}

impl Run {
    /// Runs `driver` until the run is over.
    fn drive(&mut self, driver: &mut Driver) -> Result<(), PlatformError> {
        loop {
            self.read()?;
            self.shell.answer_waiting();
            self.shell.end_stalled();
            self.shell.end_late_drop();
            self.answer_drag(driver);
            self.tell_news(driver);
            self.hand_over(driver);
            self.tell_drags(driver);
            while !driver.closing()
                && let Ok(event) = self.posted.try_recv()
            {
                if matches!(event, PlatformEvent::AppearanceChanged(_)) {
                    self.hold = None;
                }
                driver.service(event);
            }
            self.open_windows(driver);
            self.draw(driver);
            if driver.closing() {
                return Ok(());
            }
            let until = driver.turn();
            self.open_windows(driver);
            self.follow_popups(driver);
            self.shell.follow_keys();
            self.move_keyboard(driver);
            self.follow_field(driver);
            if driver.closing() {
                return Ok(());
            }
            self.each(driver, |_, _, window| {
                window.answer_without_frame();
                #[cfg(feature = "a11y")]
                window.tell_place();
            });
            self.sleep(driver, until)?;
        }
    }

    /// Reads what the server said, up to as much as one round takes.
    fn read(&mut self) -> Result<(), PlatformError> {
        if let Some(event) = self.next.take() {
            self.shell.hear(&event);
        }
        for _ in 0..ROUND {
            let Some(event) = self.poll()? else {
                return Ok(());
            };
            self.shell.hear(&event);
        }
        Ok(())
    }

    /// Returns the next event, if one is there. One that says nothing sensible counts as
    /// an unknown one.
    fn poll(&self) -> Result<Option<Event>, PlatformError> {
        let connection = &self.shell.connection;
        let raw = connection.poll_for_raw_event().map_err(broken)?;
        Ok(raw.map(|raw| {
            let event = connection.parse_event(&raw);
            event.unwrap_or(Event::Unknown(Vec::new()))
        }))
    }

    /// Runs `each` with every window that has a pane.
    fn each(&mut self, driver: &mut Driver, each: impl Fn(&mut Driver, SurfaceId, &Rc<Shown>)) {
        let mut round = mem::take(&mut self.round);
        round.extend(driver.panes.iter().filter_map(|pane| match &pane.backend {
            Backend::X11(window) => Some((pane.id, Rc::clone(&window.0))),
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

    /// Hands to `driver` what became of the desktop.
    fn tell_desktop(&mut self, driver: &mut Driver) {
        let shell = Rc::clone(&self.shell);
        let news = shell.news.take();
        if news.manager {
            shell.ask_for_manager();
            shell.ask_for_compositor();
            driver.app.set_capabilities(shell.capabilities());
        }
        if news.settings {
            shell.read_settings();
        }
        if news.resources {
            shell.read_resources();
        }
        let changes = news.monitors || news.settings || news.resources;
        if changes {
            shell.ask_for_monitors();
        } else if news.room {
            self.each(driver, |_, _, window| {
                if let Some(id) = window.id() {
                    window.arrange(id);
                }
            });
        }
        if changes {
            self.each(driver, |_, _, window| {
                if let Some(id) = window.id() {
                    window.follow_monitor(id);
                }
            });
        }
        let before = mem::take(&mut self.on);
        let on = driver.panes.iter().filter_map(|pane| match &pane.backend {
            Backend::X11(window) => Some((pane.id, window.0.output())),
            _ => None,
        });
        self.on.extend(on);
        if changes || self.on != before {
            let outputs = shell.monitors.borrow().outputs();
            driver.follow_outputs(outputs, |pane| match &pane.backend {
                Backend::X11(window) => window.0.output(),
                _ => None,
            });
        }
    }

    /// Hands to `driver` what became of the windows.
    fn tell_news(&mut self, driver: &mut Driver) {
        self.tell_desktop(driver);
        let hold = self.hold;
        self.each(driver, |driver, surface, window| match window.news() {
            Some(News::Closed) => driver.event(surface, BackendEvent::Closed),
            Some(News::Hides) => {
                driver.event(surface, BackendEvent::SurfaceLost);
                window.remember();
                window.hide();
            }
            Some(News::Shows) => match window.open() {
                Ok(()) => {
                    if hold.is_none() {
                        window.show();
                    }
                    driver.event(surface, BackendEvent::SurfaceCreated(window.info(hold)));
                }
                Err(error) => {
                    driver.event(surface, BackendEvent::ConnectionLost(refused(error)));
                }
            },
            Some(News::Changed(event)) => driver.event(surface, event),
            None => {}
        });
    }

    /// Hands to `driver` what the user did, in order.
    ///
    /// The windows that the app asks for open before it hears of the next press, so
    /// presses go one by one and what is between them goes together. What an input method
    /// types goes alone as well, because a field can have dropped its composition.
    fn hand_over(&mut self, driver: &mut Driver) {
        let mut inputs = self.shell.inputs.take();
        let mut each = inputs.drain(..).peekable();
        while !driver.closing()
            && let Some(first) = each.next()
        {
            self.open_windows(driver);
            if let InputEvent::PointerDown { position, .. } = first.input
                && !self.close_menus_for(driver, first.window, position)
            {
                continue;
            }
            self.move_keyboard(driver);
            let window = self.hearing(&first);
            let Some(pane) = pane_of(driver, window).filter(|pane| pane.is_shown()) else {
                continue;
            };
            if is_composed(&first.input) && pane.drops_composition() {
                continue;
            }
            let surface = pane.id;
            let mut together = mem::take(&mut pane.spare_inputs);
            let alone = |input: &InputEvent| presses(input) || is_composed(input);
            let is_alone = alone(&first.input);
            together.push(first.input);
            while !is_alone
                && let Some(next) =
                    each.next_if(|next| next.window == first.window && !alone(&next.input))
            {
                together.push(next.input);
            }
            driver.event(surface, BackendEvent::Input(together));
        }
        drop(each);
        inputs.clear();
        // A paste that waits for its text can hear more input meanwhile.
        let mut later = self.shell.inputs.borrow_mut();
        if later.is_empty() {
            *later = inputs;
        }
    }

    /// Closes the menus that are in the way of a press at `position` of the window `id`.
    /// Returns whether anything of the app hears of that press. What is outside of the
    /// window is on another program, which the grab of the menus tells of.
    fn close_menus_for(&mut self, driver: &mut Driver, id: Window, position: Point) -> bool {
        let Some(window) = self.shell.window(id) else {
            return true;
        };
        if self.shell.last_menu().is_none() {
            return true;
        }
        if window.contains(position) {
            self.close_menus(driver, &window, Some(position));
            return true;
        }
        while !driver.closing()
            && let Some(menu) = self.shell.last_menu()
        {
            close_menu(driver, &menu);
        }
        false
    }

    /// Closes the menus that are in the way of a press on `window` at `position`, or of a
    /// menu that opens beside `window`, from the top down.
    fn close_menus(&mut self, driver: &mut Driver, window: &Rc<Shown>, position: Option<Point>) {
        while !driver.closing()
            && let Some(menu) = self.shell.menu_in_the_way(window, position)
        {
            close_menu(driver, &menu);
        }
    }

    /// Returns the window that hears of `heard`. A menu stands in for the window that has
    /// the keyboard.
    fn hearing(&mut self, heard: &Heard) -> Window {
        let stand_in = |shell: &Shell| {
            let menu = shell.last_menu().and_then(|menu| menu.id());
            menu.unwrap_or(heard.window)
        };
        match heard.input {
            InputEvent::Key(_) | InputEvent::ModifiersChanged(_) => stand_in(&self.shell),
            InputEvent::WindowFocus(true) => {
                let window = stand_in(&self.shell);
                self.focus = Some((heard.window, window));
                window
            }
            InputEvent::WindowFocus(false) => {
                let focus = self.focus.take_if(|(own, _)| *own == heard.window);
                focus.map_or(heard.window, |(_, at)| at)
            }
            _ => heard.window,
        }
    }

    /// Lets the menu that opened last hear of the keys, or the window that has the
    /// keyboard once no menu is open.
    fn move_keyboard(&mut self, driver: &mut Driver) {
        let Some((window, before)) = self.focus else {
            return;
        };
        if self.shell.window(window).is_none() {
            self.focus = None;
            return;
        }
        let menu = self.shell.last_menu().and_then(|menu| menu.id());
        let now = menu.unwrap_or(window);
        if now == before {
            return;
        }
        self.focus = Some((window, now));
        let held = self.shell.keyboard.borrow().modifiers();
        for (id, has) in [(before, false), (now, true)] {
            let Some(pane) = pane_of(driver, id).filter(|pane| pane.is_shown()) else {
                continue;
            };
            let surface = pane.id;
            let held = if has { held } else { Modifiers::default() };
            let mut inputs = mem::take(&mut pane.spare_inputs);
            inputs.extend([
                InputEvent::WindowFocus(has),
                InputEvent::ModifiersChanged(held),
            ]);
            driver.event(surface, BackendEvent::Input(inputs));
        }
    }

    /// Lets the input method follow the field that hears of the keys.
    fn follow_field(&mut self, driver: &mut Driver) {
        let window = self.focus.map(|(_, hears)| hears);
        let pane = window.and_then(|window| pane_of(driver, window));
        let surface = pane.map(|pane| pane.id);
        let key = surface.and_then(|surface| driver.app.editor_key(surface));
        let stay = key.map(|key| (key.node, key.focus));
        self.shell.follow_field(window, stay);
    }

    /// Makes each popup as large as its content wants to be now, and puts it beside its
    /// parent. One whose parent does not show closes.
    fn follow_popups(&mut self, driver: &mut Driver) {
        self.each(driver, |driver, surface, window| {
            if window.popup.is_none() || window.id().is_none() {
                return;
            }
            let parent = window.parent.upgrade();
            let Some(parent) = parent.filter(|parent| parent.id().is_some()) else {
                window.close();
                return;
            };
            if let Some(mut app) = driver.app.surface_mut(surface) {
                let room = parent.room_beside();
                if app.take_wanted_change() | window.change_room(room)
                    && let Some(wants) = app.wanted_popup(room)
                {
                    window.follow_content(wants);
                }
            }
            window.follow_parent();
            tell_position(driver, surface, window);
        });
    }

    /// Tells another program whether the app takes what it drags over a window.
    fn answer_drag(&mut self, driver: &mut Driver) {
        if let Some(over) = self.shell.hovered() {
            let over = surface_of(driver, over);
            let hears = over.and_then(|over| driver.on(over, |_, app| Hears::of(app)));
            self.shell.answer_drag(hears.unwrap_or_default());
        }
    }

    /// Hands to `driver` what became of the drags.
    fn tell_drags(&mut self, driver: &mut Driver) {
        let shell = Rc::clone(&self.shell);
        shell.follow_drag();
        for news in shell.drag_news(|id| surface_of(driver, id)) {
            driver.hear_of_drag(news);
        }
    }

    /// Opens the windows the app asked for. A popup waits until its parent shows.
    fn open_windows(&mut self, driver: &mut Driver) {
        while let Some(wanted) = driver.next_wanted(|wanted| waits(driver, wanted)) {
            let (surface, parent) = (wanted.surface, window_of(driver, wanted.parent));
            let attributes = wanted.attributes.clone();
            let popup = self.popup_for(driver, surface, &attributes, parent.as_ref());
            let Some(wanted) = driver.take_wanted_for(surface) else {
                continue;
            };
            let popup = match popup {
                Ok(popup) => popup,
                Err((why, reason)) => {
                    driver.refused(surface, why, &reason);
                    continue;
                }
            };
            let window = X11Window::new(&self.shell, &attributes, parent.as_ref(), popup);
            let mut info = None;
            if attributes.visible {
                if let Err(error) = window.0.open() {
                    driver.refused(surface, SurfaceError::Refused, &error);
                    continue;
                }
                info = Some(window.0.info(self.hold));
            }
            let shown = Rc::clone(&window.0);
            let shows = info.is_some() && self.hold.is_none();
            tell_position(driver, surface, &shown);
            driver.opened(wanted, Backend::X11(window), info);
            if shows {
                shown.show();
            }
        }
    }

    /// Returns what the window with `attributes` that shows `surface` is beside `parent`,
    /// if it is a popup. Fails for one that cannot open.
    fn popup_for(
        &mut self,
        driver: &mut Driver,
        surface: SurfaceId,
        attributes: &WindowAttributes,
        parent: Option<&Rc<Shown>>,
    ) -> Result<Option<Popup>, (SurfaceError, &'static str)> {
        let SurfaceRole::Popup(place) = attributes.role else {
            return Ok(None);
        };
        let parent = parent.filter(|parent| parent.id().is_some());
        let refused = (SurfaceError::Refused, "a popup needs a window that shows");
        let parent = parent.ok_or(refused)?;
        if place.grab {
            self.close_menus(driver, parent, None);
        }
        let room = parent.room_beside();
        let app = driver.app.surface_mut(surface);
        let is_passed = app.as_ref().is_some_and(|app| !app.takes_pointer());
        let wants = app.and_then(|mut app| app.wanted_popup(room));
        let (place, size) = wants.unwrap_or((place, Size::default()));
        Ok(Some(Popup::new(place, room, size, is_passed)))
    }

    /// Shows what the server lost, and draws the windows whose turn it is.
    fn draw(&mut self, driver: &mut Driver) {
        self.each(driver, |driver, surface, window| {
            window.repair_exposed();
            let now = Instant::now();
            window.wait_no_longer(now);
            if window.take_redraw(now) {
                driver.event(surface, BackendEvent::Redraw(None));
            }
        });
    }

    /// Sleeps until `until` or the next news, whichever comes first.
    fn sleep(&mut self, driver: &mut Driver, until: Option<Instant>) -> Result<(), PlatformError> {
        let (busy, due) = (Cell::new(false), Cell::new(None));
        self.each(driver, |_, _, window| {
            busy.set(busy.get() || window.is_busy());
            due.set(earliest(due.get(), window.next_frame()));
        });
        self.shell.connection.flush().map_err(broken)?;
        // An answer or a full socket can bring events along, which nothing would tell of
        // during the sleep.
        self.next = self.poll()?;
        if busy.get() || self.next.is_some() || self.shell.has_news() {
            return Ok(());
        }
        let stall = self.shell.next_stall().into_iter();
        let until = until.into_iter().chain(stall).chain(self.shell.next_drop());
        let until = until.chain(self.shell.next_keys()).chain(due.get());
        let until = until.min();
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        watch(&self.shell.connection, Some(&self.bell), left)
            .map_err(|error| BackendError::new("the event loop could not sleep", error))?;
        self.bell.silence();
        Ok(())
    }
}

/// Sleeps until the server says something, `bell` rings or `left` is over.
fn watch(
    connection: &RustConnection,
    bell: Option<&Bell>,
    left: Option<Duration>,
) -> Result<(), Errno> {
    let left = left.and_then(|left| Timespec::try_from(left).ok());
    let socket = connection.stream().as_fd();
    let of = |own| PollFd::from_borrowed_fd(own, PollFlags::IN);
    let mut watched = [of(socket), of(bell.map_or(socket, Bell::as_fd))];
    match poll(&mut watched, left.as_ref()) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Says why the connection to the server ended with `error`.
fn broken(error: ConnectionError) -> PlatformError {
    match error {
        ConnectionError::IoError(_) => PlatformError::Disconnected,
        error => BackendError::new("the connection to the window system ended", error).into(),
    }
}

/// Says why the server did not answer a question, because of `error`.
fn unanswered(error: ReplyError) -> PlatformError {
    match error {
        ReplyError::ConnectionError(error) => broken(error),
        ReplyError::X11Error(error) => {
            let kind = match error.error_kind {
                ErrorKind::Alloc => io::ErrorKind::OutOfMemory,
                _ => io::ErrorKind::Other,
            };
            let error = io::Error::new(kind, format!("{error:?}"));
            BackendError::new("the window system did not answer", error).into()
        }
    }
}

/// Says why a window did not open, because of `error`.
fn refused(error: ReplyOrIdError) -> PlatformError {
    match error {
        ReplyOrIdError::ConnectionError(error) => broken(error),
        error => BackendError::new("the window could not be created", error).into(),
    }
}

#[cfg(test)]
#[path = "x11_tests.rs"]
mod tests;
