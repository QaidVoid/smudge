//! A small compositor that a check scripts, and that records what a client
//! asks of it in the order it arrives.
//!
//! It shows nothing. It answers a layer surface as a real compositor does,
//! unless the check holds an answer back, and it ends the connection of a
//! client that breaks a rule of the protocol.

use std::fs::File;
use std::mem;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use wayland_protocols::ext::background_effect::v1::server::{
    ext_background_effect_manager_v1::{
        self, Capability as Effect, ExtBackgroundEffectManagerV1 as EffectManager,
    },
    ext_background_effect_surface_v1::{self, ExtBackgroundEffectSurfaceV1 as SurfaceEffect},
};
use wayland_protocols::ext::session_lock::v1::server::{
    ext_session_lock_manager_v1::{self, ExtSessionLockManagerV1},
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};
use wayland_protocols::wp::cursor_shape::v1::server::{
    wp_cursor_shape_device_v1::{self, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::{self, WpCursorShapeManagerV1},
};
use wayland_protocols::wp::fractional_scale::v1::server::{
    wp_fractional_scale_manager_v1::{self, WpFractionalScaleManagerV1},
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::pointer_constraints::zv1::server::{
    zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
    zwp_pointer_constraints_v1::{self, Lifetime, ZwpPointerConstraintsV1},
};
use wayland_protocols::wp::pointer_gestures::zv1::server::{
    zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1},
    zwp_pointer_gesture_swipe_v1::{self, ZwpPointerGestureSwipeV1},
    zwp_pointer_gestures_v1::{self, ZwpPointerGesturesV1},
};
use wayland_protocols::wp::relative_pointer::zv1::server::{
    zwp_relative_pointer_manager_v1::{self, ZwpRelativePointerManagerV1},
    zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_manager_v2::ZwpTabletManagerV2;
use wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::viewporter::server::{
    wp_viewport::{self, WpViewport},
    wp_viewporter::{self, WpViewporter},
};
use wayland_protocols::xdg::activation::v1::server::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::{self, XdgActivationV1},
};
use wayland_protocols::xdg::decoration::zv1::server::{
    zxdg_decoration_manager_v1::{self, ZxdgDecorationManagerV1},
    zxdg_toplevel_decoration_v1::{self, Mode, ZxdgToplevelDecorationV1},
};
use wayland_protocols::xdg::foreign::zv2::server::{
    zxdg_exported_v2::{self, ZxdgExportedV2},
    zxdg_exporter_v2::{self, ZxdgExporterV2},
};
use wayland_protocols::xdg::shell::server::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::{self, XdgPositioner},
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, WmCapabilities, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_protocols::xdg::toplevel_icon::v1::server::{
    xdg_toplevel_icon_manager_v1::{self, XdgToplevelIconManagerV1},
    xdg_toplevel_icon_v1::{self, XdgToplevelIconV1},
};
use wayland_protocols::xdg::xdg_output::zv1::server::{
    zxdg_output_manager_v1::{self, ZxdgOutputManagerV1},
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_wlr::layer_shell::v1::server::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1},
};
use wayland_server::backend::{ClientData, GlobalId};
use wayland_server::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::{self, WlCompositor},
    wl_data_device_manager::WlDataDeviceManager,
    wl_keyboard::{self, KeymapFormat, WlKeyboard},
    wl_output::{self, WlOutput},
    wl_pointer::{self, WlPointer},
    wl_region::{self, WlRegion},
    wl_seat::{self, Capability, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::{self, WlShmPool},
    wl_subcompositor::{self, WlSubcompositor},
    wl_subsurface::{self, WlSubsurface},
    wl_surface::{self, WlSurface},
    wl_touch::{self, WlTouch},
};
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, ListeningSocket, New,
    Resource,
};

use crate::data::Data;
use crate::primary::Primary;
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1;
use crate::input_methods::TextInput;
use crate::pens::Pens;
#[cfg(feature = "a11y")]
use crate::server::{Server, start_bus};
use crate::server::{PATIENCE, private, private_dir, wait_for};

/// The name of the compositor's socket.
const SOCKET: &str = "wayland-scripted";

/// The serial with which the compositor asks whether a client is there.
const PING: u32 = 77;

/// What a client damaged that counts in units of the surface, as some graphics
/// drivers do.
pub(crate) const EVERYTHING: [i32; 4] = [0, 0, i32::MAX, i32::MAX];

/// Something to do on the compositor's thread.
type Task = Box<dyn FnOnce(&mut Desk) + Send>;

/// A monitor of the compositor.
#[derive(Clone, Copy)]
pub(crate) struct Screen {
    pub(crate) name: &'static str,
    /// The size in physical pixels.
    pub(crate) mode: (i32, i32),
    /// The size in logical pixels.
    pub(crate) logical: (i32, i32),
}

/// What the compositor offers.
pub(crate) struct Offer {
    pub(crate) screens: Vec<Screen>,
    /// Whether it knows the surfaces of a desktop shell.
    pub(crate) layers: bool,
    /// The version of the popups, or 0 where there are none.
    pub(crate) popups: u32,
    /// Whether it draws the frames of ordinary windows.
    pub(crate) decorations: bool,
    /// Whether it names windows for other programs.
    pub(crate) names: bool,
    /// The sizes of the icons it prefers, if it shows icons of windows.
    pub(crate) icons: Option<Vec<i32>>,
    /// Whether it blurs what is behind windows from the start, if it ever does.
    pub(crate) blurs: Option<bool>,
    /// Whether it scales by fractions, for which it stretches buffers.
    pub(crate) fractions: bool,
    /// Whether it gives programs tokens for the focus.
    pub(crate) tokens: bool,
    /// Whether it lets a program lock the session.
    pub(crate) locks: bool,
    /// Whether it knows cursors by name.
    pub(crate) shapes: bool,
    /// Whether it tells of the gestures on a touchpad.
    pub(crate) gestures: bool,
    /// Whether it tells of graphics tablets.
    pub(crate) tablets: bool,
    /// Whether it can keep the pointer in place.
    pub(crate) constraints: bool,
    /// Whether it tells how far a mouse moves.
    pub(crate) motions: bool,
    /// Whether it has input methods.
    pub(crate) text_inputs: bool,
    /// The version of what carries the clipboard and drags, or 0 where nothing does.
    pub(crate) data: u32,
    /// The version of the surfaces. From 6 on they have whole scales of their own.
    pub(crate) surfaces: u32,
    /// The version of the seat, whose mouse and keyboard are there from the start.
    pub(crate) seat: u32,
    /// How many of them there are.
    pub(crate) seats: u32,
}

/// How a held key repeats. The default is that it does not.
#[derive(Clone, Copy, Default)]
pub(crate) struct Rate {
    /// How many milliseconds pass before the first repeat.
    pub(crate) delay: i32,
    /// How many repeats come in a second, or 0 for none.
    pub(crate) each_second: i32,
}

/// What the keys of the keyboard mean.
struct Keymap {
    file: File,
    size: u32,
    format: KeymapFormat,
}

impl Keymap {
    fn send(&self, keyboard: &WlKeyboard) {
        keyboard.keymap(self.format, self.file.as_fd(), self.size);
    }
}

/// The running compositor. It ends with the check.
pub(crate) struct Scripted {
    /// Missing once the compositor has to end.
    tasks: Option<Sender<Task>>,
    thread: Option<JoinHandle<()>>,
    dir: PathBuf,
}

impl Drop for Scripted {
    /// Waits until the socket is gone, so that a later compositor can have the
    /// same name.
    ///
    /// # Panics
    ///
    /// Panics when the compositor broke or does not end in time.
    fn drop(&mut self) {
        self.tasks = None;
        let thread = self.thread.take().expect("only a drop ends it");
        let ended = wait_for(|| thread.is_finished().then_some(()));
        let ended = ended.map(|()| thread.join());
        let _ = std::fs::remove_dir_all(&self.dir);
        if thread::panicking() {
            return;
        }
        match ended {
            Some(Ok(())) => {}
            Some(Err(_)) => panic!("the compositor broke"),
            None => panic!("the compositor does not end"),
        }
    }
}

impl Scripted {
    /// Starts a compositor for the check `name`.
    pub(crate) fn start(name: &str, offer: Offer) -> Scripted {
        let dir = private_dir(name);
        let (tasks, waiting) = channel();
        let (ready, started) = channel();
        let socket = dir.join(SOCKET);
        let thread = thread::spawn(move || {
            let socket = ListeningSocket::bind_absolute(socket).expect("a new socket");
            let mut display = Display::new().expect("a display");
            let mut desk = Desk::new(display.handle(), offer);
            ready.send(()).expect("the check waits");
            serve(&mut display, &mut desk, &socket, &waiting);
        });
        started
            .recv_timeout(PATIENCE)
            .expect("the compositor starts in time");
        Scripted {
            tasks: Some(tasks),
            thread: Some(thread),
            dir,
        }
    }

    /// Starts a message bus that the clients find, or returns what is missing.
    #[cfg(feature = "a11y")]
    pub(crate) fn start_bus(&self) -> Result<Server, String> {
        start_bus(&self.dir)
    }

    /// Returns the socket of the message bus, which is there once it started.
    #[cfg(feature = "a11y")]
    pub(crate) fn bus(&self) -> PathBuf {
        self.dir.join("bus")
    }

    /// Prepares `program` as a client.
    pub(crate) fn client(&self, program: &Command) -> Command {
        let mut command = private(program, &self.dir);
        command.env("WAYLAND_DISPLAY", SOCKET);
        command
    }

    /// Writes the cursor `name` of the theme "test" with a square picture and a
    /// tip for each of `sizes`, and returns the directory of the theme.
    pub(crate) fn write_cursor(&self, name: &str, sizes: &[(u32, u32)]) -> PathBuf {
        const IMAGE: u32 = 0xfffd_0002;
        let (mut index, mut images) = (Vec::new(), Vec::new());
        for (size, tip) in sizes {
            let at = 16 + 12 * sizes.len() + 4 * images.len();
            index.extend([IMAGE, *size, at as u32]);
            images.extend([36, IMAGE, *size, 1, *size, *size, *tip, *tip, 0]);
            images.extend(vec![0xffff_0000; (size * size) as usize]);
        }
        let head = [
            u32::from_le_bytes(*b"Xcur"),
            16,
            0x1_0000,
            sizes.len() as u32,
        ];
        let words = head.into_iter().chain(index).chain(images);
        let bytes: Vec<u8> = words.flat_map(u32::to_le_bytes).collect();
        let themes = self.dir.join("icons");
        let cursors = themes.join("test/cursors");
        std::fs::create_dir_all(&cursors).expect("the directory is writable");
        std::fs::write(cursors.join(name), bytes).expect("the directory is writable");
        themes
    }

    /// Writes `bytes` to the file `name` of the compositor, and returns its path.
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, bytes).expect("the directory is writable");
        path
    }

    /// Runs `task` with the state of the compositor, without waiting for it.
    pub(crate) fn start_task(&self, task: impl FnOnce(&mut Desk) + Send + 'static) {
        let tasks = self.tasks.as_ref().expect("only a drop ends it");
        tasks.send(Box::new(task)).expect("the compositor runs");
    }

    /// Runs `task` with the state of the compositor.
    pub(crate) fn with<T: Send + 'static>(
        &self,
        task: impl FnOnce(&mut Desk) -> T + Send + 'static,
    ) -> T {
        let (answer, answered) = channel();
        self.start_task(move |desk| {
            let _ = answer.send(task(desk));
        });
        answered
            .recv_timeout(PATIENCE)
            .expect("the compositor answers in time")
    }

    /// Asks `ready` until it has an answer.
    ///
    /// # Panics
    ///
    /// Panics with `what` when none comes.
    pub(crate) fn wait<T: Send + 'static>(
        &self,
        what: &str,
        ready: impl Fn(&Desk) -> Option<T> + Send + Sync + 'static,
    ) -> T {
        let ready = Arc::new(ready);
        let found = wait_for(|| {
            let ready = Arc::clone(&ready);
            self.with(move |desk| ready(desk))
        });
        found.unwrap_or_else(|| {
            let traces = self.with(|desk| {
                let each = desk.surfaces.iter();
                each.map(|one| one.trace.clone()).collect::<Vec<_>>()
            });
            panic!("{what}, after {traces:#?}")
        })
    }
}

fn serve(
    display: &mut Display<Desk>,
    desk: &mut Desk,
    socket: &ListeningSocket,
    tasks: &Receiver<Task>,
) {
    struct Nothing;
    impl ClientData for Nothing {}

    loop {
        while let Ok(Some(stream)) = socket.accept() {
            let mut display = display.handle();
            desk.clients += 1;
            let _ = display.insert_client(stream, Arc::new(Nothing));
        }
        display.dispatch_clients(desk).expect("the socket works");
        if !desk.holds_frames {
            for callback in desk.callbacks.drain(..) {
                callback.done(0);
            }
        }
        display.flush_clients().expect("the socket works");
        match tasks.recv_timeout(Duration::from_millis(1)) {
            Ok(task) => task(desk),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// What the compositor holds.
pub(crate) struct Desk {
    /// Creates the objects that the compositor makes for its clients.
    pub(crate) display: DisplayHandle,
    /// How many connections ever asked for windows.
    pub(crate) windowing: usize,
    /// How many connections clients ever opened.
    pub(crate) clients: usize,
    monitors: Vec<Monitor>,
    /// Every surface that a client ever made.
    pub(crate) surfaces: Vec<Surface>,
    /// Every surface that a client ever made a part of another one.
    pub(crate) parts: Vec<Part>,
    /// Whether the compositor blurs what is behind windows, and who hears of that.
    blurs: bool,
    effects: Vec<EffectManager>,
    /// Whether nobody tells the clients when to draw the next frame.
    pub(crate) holds_frames: bool,
    /// Whether it leaves the frame of a window to a client that asks it for one.
    pub(crate) leaves_frames: bool,
    /// Whether the compositor keeps every buffer it gets.
    pub(crate) keeps_buffers: bool,
    /// Whether a new layer surface gets no size.
    pub(crate) silent: bool,
    /// Where the next popup goes, as its corner beside that of its parent.
    pub(crate) puts: (i32, i32),
    /// The size and the states that a new ordinary window hears first.
    pub(crate) starts: ((i32, i32), Vec<xdg_toplevel::State>),
    /// The commands that it says that it has for an ordinary window.
    pub(crate) allows: Vec<WmCapabilities>,
    /// Whether the next layer surface that gets a popup closes right before that.
    pub(crate) snatches: bool,
    /// The monitor for a surface that names none, instead of the first one.
    pub(crate) chooses: Option<&'static str>,
    /// The size that each popup had that is gone, in the order they went.
    pub(crate) gone: Vec<(i32, i32)>,
    /// Whether a client said that it is there still.
    pub(crate) awake: bool,
    /// What the clients asked of the cursor.
    pub(crate) cursors: Vec<String>,
    /// The tokens that the clients asked for.
    pub(crate) tokens: Vec<Token>,
    /// Whether a new one gets no answer.
    pub(crate) holds_tokens: bool,
    /// The tokens with which clients asked for the front, each with the number of
    /// the surface.
    pub(crate) fronts: Vec<(String, Option<usize>)>,
    /// What the clients asked of their text inputs.
    pub(crate) text_inputs: Vec<TextInput>,
    /// The clipboards and the drags.
    pub(crate) data: Data,
    /// What a person selected last.
    pub(crate) primary: Primary,
    /// The graphics tablets.
    pub(crate) pens: Pens,
    /// The locks that the clients asked for.
    pub(crate) locks: Vec<Lock>,
    /// Whether a new one gets no answer.
    pub(crate) holds_locks: bool,
    /// The globals of the seats that are there.
    offered: Vec<GlobalId>,
    seats: Vec<WlSeat>,
    pointers: Vec<WlPointer>,
    /// The locks of pointers that clients asked for, each with its surface.
    aims: Vec<(WlSurface, ZwpLockedPointerV1)>,
    motions: Vec<ZwpRelativePointerV1>,
    swipes: Vec<ZwpPointerGestureSwipeV1>,
    pinches: Vec<ZwpPointerGesturePinchV1>,
    keyboards: Vec<WlKeyboard>,
    screens: Vec<WlTouch>,
    keymap: Option<Keymap>,
    rate: Rate,
    callbacks: Vec<WlCallback>,
    /// The buffers that the compositor keeps, with their pixels.
    kept: Vec<(WlBuffer, Vec<u8>)>,
    serial: u32,
}

struct Monitor {
    screen: Screen,
    global: GlobalId,
    bound: Vec<WlOutput>,
    /// What tells its logical size.
    details: Vec<ZxdgOutputV1>,
}

/// A surface and what a client asked of it.
pub(crate) struct Surface {
    pub(crate) object: WlSurface,
    /// Every request since it exists.
    pub(crate) trace: Vec<String>,
    pub(crate) role: Option<Role>,
    /// What it is as a popup, if it is one.
    pub(crate) popup: Option<Popup>,
    /// What it is as an ordinary window, if it is one.
    pub(crate) toplevel: Option<Toplevel>,
    /// What it is on a monitor of a locked session, if it is for that.
    pub(crate) cover: Option<Cover>,
    /// Whether it is there still.
    pub(crate) alive: bool,
    /// The buffers that the client gave it.
    buffers: Vec<WlBuffer>,
    /// How many of them were still there when it went.
    pub(crate) left: usize,
    /// The buffer of the next commit, or none to show nothing from then on.
    attached: Option<Option<WlBuffer>>,
    damage: Vec<[i32; 4]>,
    frames: Vec<WlCallback>,
    destination: Option<(i32, i32)>,
    /// The part of the buffer that it shows, if not all.
    source: Option<[f64; 4]>,
    scale: i32,
    /// Where the client said that nothing shows through, in logical pixels.
    pub(crate) opaque: Option<Vec<[i32; 4]>>,
    /// Where the client said that it takes clicks, if it takes them not everywhere,
    /// and what the next commit makes of that.
    pub(crate) clickable: Option<Vec<[i32; 4]>>,
    clicks: Option<Option<Vec<[i32; 4]>>>,
    fraction: Option<WpFractionalScaleV1>,
    effect: Option<SurfaceEffect>,
    /// Where the client wants a blur behind it, and what the next commit makes of that.
    pub(crate) blurred: Vec<[i32; 4]>,
    blur: Option<Vec<[i32; 4]>>,
    /// What it shows.
    pub(crate) picture: Option<Picture>,
    /// What each commit with a buffer said that changed.
    pub(crate) presents: Vec<Vec<[i32; 4]>>,
    /// The size that it showed after each commit, and its parts then.
    pub(crate) shades: Vec<((i32, i32), Vec<Piece>)>,
}

/// A surface that is a part of another one, and changes only together with it.
pub(crate) struct Part {
    surface: Surface,
    above: WlSurface,
    /// Whether the client put it below the other one.
    is_below: bool,
    put: (i32, i32),
    /// What its last commit made of it, and what the last one of the other surface
    /// showed of that.
    next: Option<Piece>,
    shown: Option<Piece>,
    /// How often the client committed it.
    pub(crate) commits: usize,
}

/// What a [`Part`] shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    /// Its corner on the other surface, and its size.
    pub(crate) place: [i32; 4],
    /// The part of the picture.
    pub(crate) source: [f64; 4],
    pub(crate) picture: (i32, i32),
    /// The strongest alpha of the picture.
    pub(crate) dark: u8,
    /// Where it takes clicks, from its own corner.
    pub(crate) clickable: Vec<[i32; 4]>,
}

/// The pixels of a surface and how large they show.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub(crate) size: (i32, i32),
    pub(crate) shows: Option<(i32, i32)>,
    /// How many pixels of the buffer make one of the surface.
    pub(crate) scale: i32,
    /// Whether the compositor may leave out all that is behind.
    pub(crate) opaque: bool,
    pub(crate) format: wl_shm::Format,
    /// Blue, green, red and alpha.
    pub(crate) pixels: Vec<u8>,
}

impl Surface {
    /// Returns whether this is what the client knows as `object`.
    pub(crate) fn is(&self, object: &WlSurface) -> bool {
        self.object == *object
    }

    /// Returns whether the client has an object for the effects behind it.
    pub(crate) fn has_effect(&self) -> bool {
        self.effect.as_ref().is_some_and(Resource::is_alive)
    }
}

impl Picture {
    /// Takes the parts of `pixels` that `damage` names, as a compositor may that
    /// keeps a copy.
    fn update(&mut self, pixels: &[u8], damage: &[[i32; 4]]) {
        let (columns, rows) = self.size;
        for [x, y, width, height] in damage {
            let (left, right) = ((*x).max(0), (x + width).min(columns));
            for row in (*y).max(0)..(y + height).min(rows) {
                let at = |column: i32| ((row * columns + column) * 4) as usize;
                let part = at(left)..at(right);
                self.pixels[part.clone()].copy_from_slice(&pixels[part]);
            }
        }
    }
}

/// The place of a layer surface.
pub(crate) struct Role {
    object: ZwlrLayerSurfaceV1,
    /// The name of the monitor that shows it, if there is one.
    pub(crate) screen: Option<&'static str>,
    size: (u32, u32),
    anchor: Anchor,
    /// The sizes it was told and has not answered, each with its serial.
    told: Vec<(u32, (u32, u32))>,
    /// The size that it answered last.
    answered: Option<(u32, u32)>,
    /// Whether it was told to close, after which it takes nothing anymore.
    closed: bool,
}

/// A token and what a client said about it.
pub(crate) struct Token {
    object: XdgActivationTokenV1,
    /// The number of the seat and the serial of the press.
    pub(crate) press: Option<(usize, u32)>,
    /// The number of the surface.
    pub(crate) surface: Option<usize>,
    pub(crate) app_id: Option<String>,
}

impl Token {
    /// Returns whether the client still waits for it.
    pub(crate) fn is_awaited(&self) -> bool {
        self.object.is_alive()
    }
}

/// A lock and what its client asked of it.
pub(crate) struct Lock {
    object: ExtSessionLockV1,
    /// The requests that end it.
    pub(crate) requests: Vec<&'static str>,
    /// Whether the compositor said that the session is locked.
    granted: bool,
}

impl Lock {
    /// Returns whether its client has ended it or is gone.
    pub(crate) fn is_over(&self) -> bool {
        !self.object.is_alive()
    }
}

/// The place of a surface that covers a monitor.
pub(crate) struct Cover {
    object: ExtSessionLockSurfaceV1,
    /// The name of its monitor.
    pub(crate) screen: &'static str,
    /// The sizes it was told and has not answered, each with its serial.
    told: Vec<(u32, (i32, i32))>,
    /// The size that it answered last.
    pub(crate) answered: Option<(i32, i32)>,
}

impl Cover {
    fn configure(&mut self, serial: u32, (width, height): (i32, i32)) {
        self.told.push((serial, (width, height)));
        self.object.configure(serial, width as u32, height as u32);
    }

    /// Returns the rule that a commit breaks after which the surface has `size`,
    /// if it has a picture then.
    fn broken_by(&self, size: Option<(i32, i32)>) -> Option<ext_session_lock_surface_v1::Error> {
        use ext_session_lock_surface_v1::Error;
        match (self.answered, size) {
            (None, _) => Some(Error::CommitBeforeFirstAck),
            (_, None) => Some(Error::NullBuffer),
            (answered, size) if answered != size => Some(Error::DimensionsMismatch),
            _ => None,
        }
    }
}

/// The place of a popup.
pub(crate) struct Popup {
    object: XdgPopup,
    shell: XdgSurface,
    /// The surface it belongs to, once that is known.
    parent: Option<WlSurface>,
    /// The part of it that counts for its place, if the client named one.
    pub(crate) framed: Option<[i32; 4]>,
    /// Where it goes, as the client said last.
    pub(crate) rules: Rules,
    /// The corner that the client hears of, beside that of the parent.
    put: (i32, i32),
    /// The number of the seat and the serial with which it asked for the pointer and
    /// the keyboard, if it did.
    pub(crate) grab: Option<(usize, u32)>,
    /// The sizes it was told and has not answered, each with its serial.
    told: Vec<(u32, (i32, i32))>,
    /// The size that it answered last.
    answered: Option<(i32, i32)>,
    /// Whether a commit made that answer count.
    pub(crate) settled: bool,
}

/// The pictures of an icon: the side in pixels, the scale, and the blue, green, red
/// and alpha of every pixel.
pub(crate) type Icon = Vec<(i32, i32, Vec<u8>)>;

/// An icon that the client makes, with the buffers it came in.
#[derive(Default)]
struct Making {
    icon: Icon,
    buffers: Vec<WlBuffer>,
    is_set: bool,
}

/// What an ordinary window is.
pub(crate) struct Toplevel {
    object: XdgToplevel,
    shell: XdgSurface,
    pub(crate) title: String,
    pub(crate) app_id: String,
    /// The least and the most that it takes, and what the next commit makes of them.
    pub(crate) limits: [(i32, i32); 2],
    asked: [(i32, i32); 2],
    /// The surface that it belongs to, if it is a dialog.
    pub(crate) parent: Option<WlSurface>,
    /// The pictures of its icon, and what the next commit makes of them.
    pub(crate) icon: Icon,
    chosen: Option<Icon>,
    decoration: Option<ZxdgToplevelDecorationV1>,
    /// What names it for other programs.
    pub(crate) exported: Option<ZxdgExportedV2>,
    /// Whether the client asked the compositor for the frame, if it said so.
    pub(crate) decorated: Option<bool>,
    /// The sizes it was told and has not answered, each with its serial.
    told: Vec<(u32, (i32, i32))>,
    /// The size that it answered last.
    answered: Option<(i32, i32)>,
    /// What of the surface the client says is the window.
    pub(crate) framed: Option<[i32; 4]>,
}

impl Toplevel {
    /// Ends the connection when no size is within the limits.
    fn check_limits(&self) {
        let [least, most] = self.asked;
        if (most.0 > 0 && most.0 < least.0) || (most.1 > 0 && most.1 < least.1) {
            let error = xdg_toplevel::Error::InvalidSize;
            self.object.post_error(error, "limits without a size");
        }
    }
}

/// Where a popup goes beside its parent.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Rules {
    pub(crate) size: (i32, i32),
    /// The corner and the size of what it hangs off.
    pub(crate) anchor: [i32; 4],
    /// The point of the anchor, the way from there, and what may change.
    pub(crate) sides: [String; 3],
    pub(crate) reactive: bool,
}

impl Desk {
    fn new(display: DisplayHandle, offer: Offer) -> Desk {
        display.create_global::<Desk, WlCompositor, ()>(offer.surfaces, ());
        display.create_global::<Desk, WlShm, ()>(1, ());
        display.create_global::<Desk, ZxdgOutputManagerV1, ()>(3, ());
        let seat = |at| display.create_global::<Desk, WlSeat, usize>(offer.seat, at);
        let offered = (0..offer.seats as usize).map(seat).collect();
        if offer.constraints {
            display.create_global::<Desk, ZwpPointerConstraintsV1, ()>(1, ());
        }
        if offer.motions {
            display.create_global::<Desk, ZwpRelativePointerManagerV1, ()>(1, ());
        }
        if offer.gestures {
            display.create_global::<Desk, ZwpPointerGesturesV1, ()>(1, ());
        }
        if offer.tablets {
            display.create_global::<Desk, ZwpTabletManagerV2, ()>(1, ());
        }
        if offer.shapes {
            display.create_global::<Desk, WpCursorShapeManagerV1, ()>(1, ());
        }
        if offer.data > 0 {
            display.create_global::<Desk, WlDataDeviceManager, ()>(offer.data, ());
            display.create_global::<Desk, ZwpPrimarySelectionDeviceManagerV1, ()>(1, ());
        }
        if offer.text_inputs {
            display.create_global::<Desk, ZwpTextInputManagerV3, ()>(1, ());
        }
        if offer.layers {
            display.create_global::<Desk, ZwlrLayerShellV1, ()>(4, ());
        }
        if offer.popups > 0 {
            display.create_global::<Desk, XdgWmBase, ()>(offer.popups, ());
        }
        if let Some(sizes) = offer.icons {
            display.create_global::<Desk, XdgToplevelIconManagerV1, Vec<i32>>(1, sizes);
        }
        if offer.blurs.is_some() {
            display.create_global::<Desk, EffectManager, ()>(1, ());
        }
        if offer.decorations {
            display.create_global::<Desk, ZxdgDecorationManagerV1, ()>(1, ());
        }
        if offer.names {
            display.create_global::<Desk, ZxdgExporterV2, ()>(1, ());
        }
        display.create_global::<Desk, WlSubcompositor, ()>(1, ());
        if offer.fractions {
            display.create_global::<Desk, WpViewporter, ()>(1, ());
            display.create_global::<Desk, WpFractionalScaleManagerV1, ()>(1, ());
        }
        if offer.tokens {
            display.create_global::<Desk, XdgActivationV1, ()>(1, ());
        }
        if offer.locks {
            display.create_global::<Desk, ExtSessionLockManagerV1, ()>(1, ());
        }
        let mut desk = Desk {
            display,
            monitors: Vec::new(),
            surfaces: Vec::new(),
            parts: Vec::new(),
            blurs: offer.blurs == Some(true),
            effects: Vec::new(),
            holds_frames: false,
            leaves_frames: false,
            keeps_buffers: false,
            windowing: 0,
            silent: false,
            puts: (0, 0),
            starts: ((0, 0), Vec::new()),
            allows: vec![
                WmCapabilities::Maximize,
                WmCapabilities::Minimize,
                WmCapabilities::WindowMenu,
                WmCapabilities::Fullscreen,
            ],
            snatches: false,
            chooses: None,
            gone: Vec::new(),
            awake: false,
            cursors: Vec::new(),
            tokens: Vec::new(),
            holds_tokens: false,
            fronts: Vec::new(),
            text_inputs: Vec::new(),
            data: Data::default(),
            primary: Primary::default(),
            pens: Pens::default(),
            locks: Vec::new(),
            holds_locks: false,
            offered,
            seats: Vec::new(),
            pointers: Vec::new(),
            aims: Vec::new(),
            motions: Vec::new(),
            swipes: Vec::new(),
            pinches: Vec::new(),
            clients: 0,
            keyboards: Vec::new(),
            screens: Vec::new(),
            keymap: None,
            rate: Rate::default(),
            callbacks: Vec::new(),
            kept: Vec::new(),
            serial: 0,
        };
        for screen in offer.screens {
            desk.plug(screen);
        }
        desk
    }

    /// Connects a monitor.
    pub(crate) fn plug(&mut self, screen: Screen) {
        let global = self
            .display
            .create_global::<Desk, WlOutput, _>(4, screen.name);
        self.monitors.push(Monitor {
            screen,
            global,
            bound: Vec::new(),
            details: Vec::new(),
        });
    }

    /// Returns how many monitors are connected.
    pub(crate) fn screens(&self) -> usize {
        self.monitors.len()
    }

    /// Starts to blur what is behind windows, or stops, and tells the clients.
    pub(crate) fn let_blur(&mut self, blurs: bool) {
        self.blurs = blurs;
        for manager in &self.effects {
            manager.capabilities(effects(blurs));
        }
    }

    /// Gives the monitor `name` another logical size.
    pub(crate) fn enlarge(&mut self, name: &str, logical: (i32, i32)) {
        let mut each = self.monitors.iter_mut();
        let monitor = each.find(|one| one.screen.name == name).expect("a monitor");
        monitor.screen.logical = logical;
        for details in &monitor.details {
            details.logical_size(logical.0, logical.1);
        }
        for output in &monitor.bound {
            output.done();
        }
    }

    /// Takes the monitor `name` away with the surfaces on it.
    pub(crate) fn unplug(&mut self, name: &str) {
        for surface in &mut self.surfaces {
            if let Some(role) = &mut surface.role
                && role.screen == Some(name)
                && surface.alive
            {
                role.close();
            }
        }
        let at = self
            .monitors
            .iter()
            .position(|one| one.screen.name == name)
            .expect("a monitor");
        let gone = self.monitors.remove(at);
        self.display.disable_global::<Desk>(gone.global);
    }

    /// Gives back every buffer that the compositor kept, and returns whether
    /// none of them changed meanwhile.
    pub(crate) fn release(&mut self) -> bool {
        self.release_oldest(self.kept.len())
    }

    /// Does what [`Desk::release`] does with the `count` buffers that the
    /// compositor has had for the longest time.
    pub(crate) fn release_oldest(&mut self, count: usize) -> bool {
        let mut untouched = true;
        for (buffer, before) in self.kept.drain(..count) {
            let pixels: &Pixels = buffer.data().expect("shared memory");
            untouched &= pixels.read() == before;
            buffer.release();
        }
        untouched
    }

    /// Returns the layer surfaces that are there.
    pub(crate) fn open(&self) -> impl Iterator<Item = &Surface> {
        let each = self.surfaces.iter();
        each.filter(|one| one.alive && one.role.is_some())
    }

    /// Returns the popups that are there, in the order they opened.
    pub(crate) fn popups(&self) -> impl Iterator<Item = &Surface> {
        let each = self.surfaces.iter();
        each.filter(|one| one.alive && one.popup.is_some())
    }

    /// Tells the ordinary window numbered `at` a size, with zero where it decides,
    /// and how it stands.
    pub(crate) fn tell(&mut self, at: usize, size: (i32, i32), states: &[xdg_toplevel::State]) {
        self.serial += 1;
        let toplevel = self.surfaces[at].toplevel.as_mut();
        let toplevel = toplevel.expect("an ordinary window");
        toplevel.configure(self.serial, size, states);
    }

    /// Tells the ordinary window numbered `at` that it has these commands from now
    /// on.
    pub(crate) fn allow(&mut self, at: usize, allows: Vec<WmCapabilities>) {
        self.allows = allows;
        let toplevel = self.surfaces[at].toplevel.as_ref();
        toplevel.expect("an ordinary window").allow(&self.allows);
    }

    /// Says who draws the frame of the ordinary window numbered `at` from now on,
    /// which stays as large as it is.
    pub(crate) fn leave_frame(&mut self, at: usize, is_left: bool) {
        let toplevel = self.surfaces[at].toplevel.as_ref();
        let decoration = toplevel.and_then(|toplevel| toplevel.decoration.as_ref());
        decoration
            .expect("a window with a frame")
            .configure(if is_left {
                Mode::ClientSide
            } else {
                Mode::ServerSide
            });
        self.tell(at, (0, 0), &[]);
    }

    /// Asks the ordinary window numbered `at` to close.
    pub(crate) fn ask_to_close(&self, at: usize) {
        let toplevel = self.surfaces[at].toplevel.as_ref();
        toplevel.expect("an ordinary window").object.close();
    }

    /// Returns the surfaces that cover a monitor, in the order they opened.
    pub(crate) fn covers(&self) -> impl Iterator<Item = &Surface> {
        let each = self.surfaces.iter();
        each.filter(|one| one.alive && one.cover.is_some())
    }

    /// Says that the session is locked by the lock numbered `at`.
    pub(crate) fn grant(&mut self, at: usize) {
        self.locks[at].granted = true;
        self.locks[at].object.locked();
    }

    /// Refuses the lock numbered `at`, or ends it.
    pub(crate) fn end_lock(&mut self, at: usize) {
        self.locks[at].object.finished();
    }

    /// Tells the client that nobody wants the popup numbered `at` anymore.
    pub(crate) fn dismiss(&mut self, at: usize) {
        let popup = self.surfaces[at].popup.as_ref().expect("a popup");
        popup.object.popup_done();
    }

    /// Moves the popup numbered `at` to this corner beside that of its parent.
    pub(crate) fn move_popup(&mut self, at: usize, put: (i32, i32)) {
        self.serial += 1;
        let popup = self.surfaces[at].popup.as_mut().expect("a popup");
        popup.put = put;
        popup.configure(self.serial);
    }

    /// Tells the surface numbered `at` another size. An ordinary window is maximized
    /// at it.
    pub(crate) fn resize(&mut self, at: usize, size: (u32, u32)) {
        self.serial += 1;
        if let Some(cover) = &mut self.surfaces[at].cover {
            return cover.configure(self.serial, (size.0 as i32, size.1 as i32));
        }
        if let Some(popup) = &mut self.surfaces[at].popup {
            popup.rules.size = (size.0 as i32, size.1 as i32);
            return popup.configure(self.serial);
        }
        if self.surfaces[at].toplevel.is_some() {
            let size = (size.0 as i32, size.1 as i32);
            return self.tell(at, size, &[xdg_toplevel::State::Maximized]);
        }
        let role = self.surfaces[at].role.as_mut().expect("a layer surface");
        role.configure(self.serial, size);
    }

    /// Tells the surface numbered `at` another scale, in steps of 1/120.
    pub(crate) fn rescale(&mut self, at: usize, scale: u32) {
        let surface = &self.surfaces[at];
        match &surface.fraction {
            Some(fraction) => fraction.preferred_scale(scale),
            None => surface.object.preferred_buffer_scale(scale as i32 / 120),
        }
    }

    /// Takes the layer surface numbered `at` away.
    pub(crate) fn close(&mut self, at: usize) {
        let role = self.surfaces[at].role.as_mut().expect("a layer surface");
        role.close();
    }

    /// Returns what lies below the surface numbered `at` as a part of it.
    pub(crate) fn pieces(&self, at: usize) -> Vec<Piece> {
        self.pieces_of(&self.surfaces[at].object)
    }

    fn pieces_of(&self, object: &WlSurface) -> Vec<Piece> {
        let each = self.parts.iter().filter(|part| part.above == *object);
        each.filter_map(|part| part.shown.clone()).collect()
    }

    /// Returns the surface of the first part of the one numbered `at` that takes a
    /// click at `x` and `y` of that, and the place on it.
    pub(crate) fn part_at(&self, at: usize, x: i32, y: i32) -> Option<(WlSurface, f64, f64)> {
        let above = &self.surfaces[at].object;
        let mut each = self.parts.iter().filter(|part| part.above == *above);
        each.find_map(|part| {
            let piece = part.shown.as_ref()?;
            let (x, y) = (x - piece.place[0], y - piece.place[1]);
            let hears = |[left, top, width, height]: &[i32; 4]| {
                (*left..left + width).contains(&x) && (*top..top + height).contains(&y)
            };
            let is_hit = piece.clickable.iter().any(hears);
            is_hit.then(|| (part.surface.object.clone(), f64::from(x), f64::from(y)))
        })
    }

    /// Keeps what the client committed to `object`, if it is a part of another surface,
    /// and returns whether it is one.
    fn commit_part(&mut self, object: &WlSurface) -> bool {
        let Some(part) = self.parts.iter_mut().find(|part| part.surface.is(object)) else {
            return false;
        };
        part.commits += 1;
        assert!(part.is_below, "a part covers the window");
        let surface = &mut part.surface;
        let buffer = surface.attached.take().flatten().expect("a picture");
        let pixels: &Pixels = buffer.data().expect("shared memory");
        let picture = pixels.size;
        let source = surface.source.expect("a part of the picture");
        let [x, y, width, height] = source;
        assert!(
            x >= 0.0
                && y >= 0.0
                && x + width <= f64::from(picture.0)
                && y + height <= f64::from(picture.1),
            "{source:?} is not in the picture of {picture:?}"
        );
        let clicks = surface.clicks.take();
        if let Some(clicks) = clicks {
            surface.clickable = clicks;
        }
        let (width, height) = surface.destination.expect("a size");
        let alphas = pixels.read();
        part.next = Some(Piece {
            place: [0, 0, width, height],
            source,
            picture,
            dark: alphas
                .iter()
                .skip(3)
                .step_by(4)
                .copied()
                .max()
                .expect("a pixel"),
            clickable: surface
                .clickable
                .clone()
                .expect("it says where it takes clicks"),
        });
        true
    }

    /// Shows the parts of `object` as they were committed.
    fn show_parts(&mut self, object: &WlSurface) {
        for part in self.parts.iter_mut().filter(|part| part.above == *object) {
            let (x, y) = part.put;
            part.shown = part.next.clone().map(|piece| {
                let [_, _, width, height] = piece.place;
                let place = [x, y, width, height];
                Piece { place, ..piece }
            });
        }
        let pieces = self.pieces_of(object);
        let surface = self.surface(object);
        if let Some(shows) = surface.picture.as_ref().and_then(|picture| picture.shows) {
            surface.shades.push((shows, pieces));
        }
    }

    /// Runs `event` with the pointer of the client whose surface is numbered
    /// `at`, and that surface.
    pub(crate) fn point(&mut self, at: usize, event: impl Fn(&WlPointer, &WlSurface)) {
        let surface = &self.surfaces[at].object;
        let theirs = |one: &&WlPointer| one.client() == surface.client();
        for pointer in self.pointers.iter().filter(theirs) {
            event(pointer, surface);
            if pointer.version() >= wl_pointer::EVT_FRAME_SINCE {
                pointer.frame();
            }
        }
    }

    /// Does what [`Desk::point`] does with the pointer `which` alone, the first of
    /// which is 0.
    pub(crate) fn point_with(
        &mut self,
        which: usize,
        at: usize,
        event: impl Fn(&WlPointer, &WlSurface),
    ) {
        event(&self.pointers[which], &self.surfaces[at].object);
        self.pointers[which].frame();
    }

    /// Notes that a client shows `surface`, whose `tip` points, as the cursor of what
    /// entered with `serial`.
    pub(crate) fn set_cursor(&mut self, serial: u32, surface: Option<WlSurface>, tip: (i32, i32)) {
        let said = surface.map(|surface| {
            let picture = self.surface(&surface).picture.as_ref();
            let picture = picture.expect("a cursor with a picture");
            let (width, scale) = (picture.size.0, picture.scale);
            format!("{width} pixels at scale {scale}, tip {} {}", tip.0, tip.1)
        });
        let said = said.unwrap_or_else(|| String::from("nothing"));
        self.cursors.push(format!("{said} {serial}"));
    }

    /// Returns how many pointers clients ever asked for.
    pub(crate) fn pointers(&self) -> usize {
        self.pointers.len()
    }

    /// Runs `event` with the touchpad that pinches on the surface numbered `at`,
    /// and that surface.
    pub(crate) fn pinch(
        &mut self,
        at: usize,
        event: impl Fn(&ZwpPointerGesturePinchV1, &WlSurface),
    ) {
        for pinch in self.pinches.iter().filter(|one| one.is_alive()) {
            event(pinch, &self.surfaces[at].object);
        }
    }

    /// Returns the locks of pointers that clients want, each with the number of its
    /// surface.
    pub(crate) fn aims(&self) -> impl Iterator<Item = (usize, &ZwpLockedPointerV1)> {
        let there = self.aims.iter().filter(|(_, lock)| lock.is_alive());
        there.map(|(surface, lock)| {
            let mut each = self.surfaces.iter();
            let at = each.position(|one| one.object == *surface);
            (at.expect("a surface"), lock)
        })
    }

    /// Returns what tells clients how far the mouse moves.
    pub(crate) fn motions(&self) -> impl Iterator<Item = &ZwpRelativePointerV1> {
        self.motions.iter().filter(|one| one.is_alive())
    }

    /// Does what [`Desk::pinch`] does with a swipe.
    pub(crate) fn swipe(
        &mut self,
        at: usize,
        event: impl Fn(&ZwpPointerGestureSwipeV1, &WlSurface),
    ) {
        for swipe in self.swipes.iter().filter(|one| one.is_alive()) {
            event(swipe, &self.surfaces[at].object);
        }
    }

    /// Lets the seat have `devices` and no others.
    pub(crate) fn equip(&mut self, devices: Capability) {
        for seat in &self.seats {
            seat.capabilities(devices);
        }
    }

    /// Takes the seat away that was there first.
    pub(crate) fn unplug_seat(&mut self) {
        let gone = self.offered.remove(0);
        self.display.disable_global::<Desk>(gone);
    }

    /// Runs `event` with the keyboards of the client whose surface is numbered
    /// `at`, and that surface.
    pub(crate) fn type_at(&mut self, at: usize, event: impl Fn(&WlKeyboard, &WlSurface)) {
        let surface = &self.surfaces[at].object;
        let theirs = |one: &&WlKeyboard| one.is_alive() && one.client() == surface.client();
        for keyboard in self.keyboards.iter().filter(theirs) {
            event(keyboard, surface);
        }
    }

    /// Does what [`Desk::type_at`] does on the keyboard `which` alone, the first
    /// of which is 0.
    pub(crate) fn type_on(
        &mut self,
        which: usize,
        at: usize,
        event: impl Fn(&WlKeyboard, &WlSurface),
    ) {
        event(&self.keyboards[which], &self.surfaces[at].object);
    }

    /// Does what [`Desk::type_at`] does with the keyboards of the seat numbered
    /// `seat` alone. A client can have several of them.
    pub(crate) fn type_from(
        &mut self,
        seat: usize,
        at: usize,
        event: impl Fn(&WlKeyboard, &WlSurface),
    ) {
        self.type_at(at, |keyboard, surface| {
            if keyboard.data::<usize>() == Some(&seat) {
                event(keyboard, surface);
            }
        });
    }

    /// Runs `event` with the touch screens of the client whose surface is numbered
    /// `at`, and that surface.
    pub(crate) fn touch(&mut self, at: usize, event: impl Fn(&WlTouch, &WlSurface)) {
        let surface = &self.surfaces[at].object;
        let theirs = |one: &&WlTouch| one.is_alive() && one.client() == surface.client();
        for screen in self.screens.iter().filter(theirs) {
            event(screen, surface);
            screen.frame();
        }
    }

    /// Does what [`Desk::touch`] does on the touch screen `which` alone, the first
    /// of which is 0.
    pub(crate) fn touch_with(
        &mut self,
        which: usize,
        at: usize,
        event: impl Fn(&WlTouch, &WlSurface),
    ) {
        event(&self.screens[which], &self.surfaces[at].object);
        self.screens[which].frame();
    }

    /// Returns how many touch screens clients follow.
    pub(crate) fn touches(&self) -> usize {
        let each = self.screens.iter();
        each.filter(|screen| screen.is_alive()).count()
    }

    /// Returns how many keyboards, pointers and touch screens clients follow.
    pub(crate) fn devices(&self) -> (usize, usize, usize) {
        let keyboards = self.keyboards.iter().filter(|one| one.is_alive());
        let pointers = self.pointers.iter().filter(|one| one.is_alive());
        (keyboards.count(), pointers.count(), self.touches())
    }

    /// Hands out the token numbered `at`.
    pub(crate) fn hand_out(&mut self, at: usize) {
        self.tokens[at].object.done(format!("token {at}"));
    }

    /// Returns how many keyboards clients ever asked for.
    pub(crate) fn keyboards(&self) -> usize {
        self.keyboards.len()
    }

    /// Tells every keyboard, also those that come later, that its keymap is
    /// what the first `size` bytes of `file` say in `format`.
    pub(crate) fn change_keymap(&mut self, file: File, size: u32, format: KeymapFormat) {
        let keymap = Keymap { file, size, format };
        for keyboard in &self.keyboards {
            keymap.send(keyboard);
        }
        self.keymap = Some(keymap);
    }

    /// Tells every keyboard, also those that come later, how its keys repeat.
    pub(crate) fn change_rate(&mut self, rate: Rate) {
        self.rate = rate;
        for keyboard in &self.keyboards {
            self.tell_rate(keyboard);
        }
    }

    fn tell_rate(&self, keyboard: &WlKeyboard) {
        if keyboard.version() >= wl_keyboard::EVT_REPEAT_INFO_SINCE {
            keyboard.repeat_info(self.rate.each_second, self.rate.delay);
        }
    }

    fn surface(&mut self, object: &WlSurface) -> &mut Surface {
        let parts = self.parts.iter_mut().map(|part| &mut part.surface);
        let mut each = self.surfaces.iter_mut().chain(parts);
        each.find(|one| one.object == *object).expect("a surface")
    }

    fn layer(&mut self, object: &ZwlrLayerSurfaceV1) -> &mut Surface {
        let mut each = self.surfaces.iter_mut();
        let found = each.find(|one| one.role.as_ref().is_some_and(|role| role.object == *object));
        found.expect("a layer surface")
    }

    fn popup(&mut self, object: &XdgPopup) -> &mut Surface {
        let mut each = self.surfaces.iter_mut();
        let found = each.find(|one| one.popup.as_ref().is_some_and(|one| one.object == *object));
        found.expect("a popup")
    }

    fn toplevel(&mut self, object: &XdgToplevel) -> &mut Surface {
        let mut each = self.surfaces.iter_mut();
        let found = each.find(|one| {
            let toplevel = one.toplevel.as_ref();
            toplevel.is_some_and(|one| one.object == *object)
        });
        found.expect("an ordinary window")
    }

    /// Returns the surface that `popup` belongs to in the end.
    fn root_of(&self, popup: &WlSurface) -> Option<&Surface> {
        let surface = self.surfaces.iter().find(|one| one.object == *popup)?;
        match &surface.popup {
            Some(popup) => self.root_of(popup.parent.as_ref()?),
            None => Some(surface),
        }
    }

    /// Returns the monitor of the surface that `popup` belongs to in the end.
    fn screen_of(&self, popup: &WlSurface) -> Option<&'static str> {
        let root = self.root_of(popup)?;
        if root.toplevel.is_some() {
            return self.monitors.first().map(|one| one.screen.name);
        }
        root.role.as_ref()?.screen
    }

    fn commit(&mut self, object: &WlSurface) {
        let screen_of = self.screen_of(object);
        let (silent, serial) = (self.silent, self.serial + 1);
        let (starts, allows) = (self.starts.clone(), self.allows.clone());
        let sizes: Vec<Screen> = self.monitors.iter().map(|one| one.screen).collect();
        let surface = self.surface(object);
        surface.trace.push(String::from("commit"));
        if let Some(clicks) = surface.clicks.take() {
            surface.clickable = clicks;
        }
        if let Some(blur) = surface.blur.take() {
            surface.blurred = blur;
        }
        let frames = mem::take(&mut surface.frames);
        let damage = std::mem::take(&mut surface.damage);
        let attached = surface.attached.take();
        if let (Some(None), Some(popup)) = (&attached, &mut surface.popup) {
            surface.picture = None;
            popup.told.clear();
            popup.answered = None;
            return;
        }
        let clears = matches!(attached, Some(None));
        let buffer = attached.flatten();
        let mut entered = None;
        if let Some(cover) = &surface.cover {
            let fresh = buffer.as_ref().map(|buffer| {
                let pixels: &Pixels = buffer.data().expect("shared memory");
                (pixels.size, surface.scale)
            });
            let shown = surface.picture.as_ref().filter(|_| !clears);
            let picture = fresh.or(shown.map(|shown| (shown.size, surface.scale)));
            let size = picture.map(|((width, height), scale)| {
                let own = (width / scale, height / scale);
                surface.destination.unwrap_or(own)
            });
            if let Some(error) = cover.broken_by(size) {
                let answered = cover.answered;
                let said = format!("{size:?} after the answer to {answered:?}");
                return cover.object.post_error(error, said);
            }
            if surface.picture.is_none() {
                entered = Some(cover.screen);
            }
        }
        if let Some(role) = &mut surface.role {
            let (left, right) = (Anchor::Left, Anchor::Right);
            let (top, bottom) = (Anchor::Top, Anchor::Bottom);
            if role.size.0 == 0 && !role.anchor.contains(left | right)
                || role.size.1 == 0 && !role.anchor.contains(top | bottom)
            {
                let error = zwlr_layer_surface_v1::Error::InvalidSize;
                role.object.post_error(error, "a size of zero");
                return;
            }
            if buffer.is_some() && role.answered.is_none() {
                let error = zwlr_layer_surface_v1::Error::InvalidSurfaceState;
                role.object
                    .post_error(error, "a buffer before the first answer");
                return;
            }
            if role.told.is_empty() && role.answered.is_none() && !silent {
                let screen = sizes.iter().find(|one| Some(one.name) == role.screen);
                match screen {
                    Some(screen) => {
                        let or = |own: u32, all: i32| if own == 0 { all as u32 } else { own };
                        let width = or(role.size.0, screen.logical.0);
                        let height = or(role.size.1, screen.logical.1);
                        role.configure(serial, (width, height));
                    }
                    None => role.close(),
                }
            }
            if buffer.is_some() && surface.picture.is_none() {
                entered = role.screen;
            }
        }
        if let Some(popup) = &mut surface.popup {
            if popup.parent.is_none() {
                let error = xdg_wm_base::Error::InvalidPopupParent;
                popup.shell.post_error(error, "no parent");
                return;
            }
            if buffer.is_some() && popup.answered.is_none() {
                let error = xdg_surface::Error::UnconfiguredBuffer;
                popup
                    .shell
                    .post_error(error, "a buffer before the first answer");
                return;
            }
            popup.settled = popup.told.is_empty() && popup.answered.is_some();
            if popup.told.is_empty() && popup.answered.is_none() && !silent {
                popup.configure(serial);
            }
            if buffer.is_some() && surface.picture.is_none() {
                entered = screen_of;
            }
        }
        if let Some(toplevel) = &mut surface.toplevel {
            if buffer.is_some() && toplevel.answered.is_none() {
                let error = xdg_surface::Error::UnconfiguredBuffer;
                let shell = &toplevel.shell;
                shell.post_error(error, "a buffer before the first answer");
                return;
            }
            toplevel.limits = toplevel.asked;
            if let Some(icon) = toplevel.chosen.take() {
                toplevel.icon = icon;
            }
            if toplevel.told.is_empty() && toplevel.answered.is_none() && !silent {
                toplevel.allow(&allows);
                toplevel.configure(serial, starts.0, &starts.1);
            }
            if buffer.is_some() && surface.picture.is_none() {
                entered = screen_of;
            }
        }
        if let Some(buffer) = &buffer {
            let pixels: &Pixels = buffer.data().expect("a buffer of shared memory");
            let whole = pixels.read();
            let (width, height) = pixels.size;
            assert!(
                width % surface.scale == 0 && height % surface.scale == 0,
                "a part of a logical pixel"
            );
            if let Some(shown) = &mut surface.picture
                && shown.size == pixels.size
            {
                shown.update(&whole, &damage);
                let same = shown.pixels == whole;
                assert!(same, "the damage or the buffer misses a change: {damage:?}");
            }
            let (wide, high) = surface
                .destination
                .unwrap_or((width / surface.scale, height / surface.scale));
            let covers = |[x, y, width, height]: &[i32; 4]| {
                *x <= 0
                    && *y <= 0
                    && x.saturating_add(*width) >= wide
                    && y.saturating_add(*height) >= high
            };
            surface.picture = Some(Picture {
                size: pixels.size,
                shows: surface.destination,
                scale: surface.scale,
                opaque: surface.opaque.iter().flatten().any(covers),
                format: pixels.format,
                pixels: whole,
            });
            surface.presents.push(damage);
        }
        if let Some(shown) = &surface.picture {
            let own = (shown.size.0 / shown.scale, shown.size.1 / shown.scale);
            let mut shows = shown.shows.unwrap_or(own);
            let mut agreed = None;
            if let Some(role) = &surface.role {
                agreed = role.answered.map(|size| (size.0 as i32, size.1 as i32));
            }
            if let Some(popup) = &surface.popup {
                agreed = popup.answered;
                if let Some([_, _, width, height]) = popup.framed {
                    shows = (width, height);
                }
            }
            if let Some(toplevel) = &surface.toplevel {
                agreed = toplevel.answered;
            }
            let (width, height) = agreed.unwrap_or_default();
            assert!(
                [0, shows.0].contains(&width) && [0, shows.1].contains(&height),
                "a commit shows {shows:?} after {agreed:?} was agreed on"
            );
        }
        self.serial = serial;
        self.callbacks.extend(frames);
        if let Some(name) = entered {
            let mut each = self.monitors.iter();
            let monitor = each.find(|one| one.screen.name == name);
            let bound = monitor.iter().flat_map(|one| &one.bound);
            for output in bound.filter(|output| output.client() == object.client()) {
                object.enter(output);
            }
        }
        match buffer {
            Some(buffer) if self.keeps_buffers => {
                let pixels: &Pixels = buffer.data().expect("shared memory");
                let now = pixels.read();
                self.kept.push((buffer, now));
            }
            Some(buffer) => buffer.release(),
            None => {}
        }
    }
}

impl Role {
    fn configure(&mut self, serial: u32, size: (u32, u32)) {
        self.told.push((serial, size));
        self.object.configure(serial, size.0, size.1);
    }

    fn close(&mut self) {
        self.closed = true;
        self.object.closed();
    }
}

impl Toplevel {
    fn allow(&self, allows: &[WmCapabilities]) {
        if self.object.version() >= xdg_toplevel::EVT_WM_CAPABILITIES_SINCE {
            let each = allows.iter();
            let each = each.flat_map(|one| u32::from(*one).to_ne_bytes());
            self.object.wm_capabilities(each.collect());
        }
    }

    fn configure(&mut self, serial: u32, size: (i32, i32), states: &[xdg_toplevel::State]) {
        self.told.push((serial, size));
        let states = states.iter();
        let states = states.flat_map(|state| u32::from(*state).to_ne_bytes());
        self.object.configure(size.0, size.1, states.collect());
        self.shell.configure(serial);
    }
}

impl Popup {
    fn configure(&mut self, serial: u32) {
        let (width, height) = self.rules.size;
        self.told.push((serial, (width, height)));
        self.settled = false;
        let (x, y) = self.put;
        self.object.configure(x, y, width, height);
        self.shell.configure(serial);
    }
}

/// The part of a client's memory that a buffer names.
struct Pixels {
    memory: Arc<File>,
    offset: i32,
    stride: i32,
    size: (i32, i32),
    format: wl_shm::Format,
}

/// The rectangles that a client gave to a region.
type Area = Mutex<Vec<[i32; 4]>>;

/// The memory that a client shares, and how much of it the client named.
struct Pool {
    memory: Arc<File>,
    size: AtomicI32,
}

impl Pixels {
    /// Reads the blue, green, red and alpha bytes of every pixel.
    fn read(&self) -> Vec<u8> {
        let row = self.size.0 as usize * 4;
        let mut pixels = vec![0; row * self.size.1 as usize];
        for (at, row) in pixels.chunks_exact_mut(row).enumerate() {
            let at = self.offset as u64 + at as u64 * self.stride as u64;
            self.memory
                .read_exact_at(row, at)
                .expect("the client gave all of its memory");
        }
        pixels
    }
}

/// Hands out a global that says nothing when a client binds it.
macro_rules! offer {
    ($($global:ty),* $(,)?) => {$(
        impl GlobalDispatch<$global, ()> for Desk {
            fn bind(
                _: &mut Desk,
                _: &DisplayHandle,
                _: &Client,
                new: New<$global>,
                (): &(),
                init: &mut DataInit<'_, Desk>,
            ) {
                init.init(new, ());
            }
        }
    )*};
}

offer!(
    WlCompositor,
    WlSubcompositor,
    ZxdgOutputManagerV1,
    ZwlrLayerShellV1,
    WpViewporter,
    WpFractionalScaleManagerV1,
    WpCursorShapeManagerV1,
    ZwpPointerConstraintsV1,
    ZwpPointerGesturesV1,
    ZwpRelativePointerManagerV1,
    XdgActivationV1,
    ZxdgDecorationManagerV1,
    ZxdgExporterV2,
    ExtSessionLockManagerV1,
);

/// Answers the requests of an object, for which `$desk`, `$object`, `$request`,
/// `$data` and `$init` name what a request comes with.
macro_rules! requests {
    ($object:ty, $data:ty, $module:ident,
     |$desk:pat_param, $resource:pat_param, $request:ident, $user:pat_param, $init:pat_param| $body:expr) => {
        impl Dispatch<$object, $data> for Desk {
            fn request(
                $desk: &mut Desk,
                _: &Client,
                $resource: &$object,
                $request: $module::Request,
                $user: &$data,
                _: &DisplayHandle,
                $init: &mut DataInit<'_, Desk>,
            ) {
                $body
            }
        }
    };
}

impl GlobalDispatch<XdgWmBase, ()> for Desk {
    fn bind(
        desk: &mut Desk,
        _: &DisplayHandle,
        _: &Client,
        new: New<XdgWmBase>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        desk.windowing += 1;
        init.init(new, ()).ping(PING);
    }
}

impl GlobalDispatch<WlShm, ()> for Desk {
    fn bind(
        _: &mut Desk,
        _: &DisplayHandle,
        _: &Client,
        new: New<WlShm>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        let shm = init.init(new, ());
        shm.format(wl_shm::Format::Argb8888);
        shm.format(wl_shm::Format::Xrgb8888);
    }
}

impl GlobalDispatch<WlSeat, usize> for Desk {
    fn bind(
        desk: &mut Desk,
        _: &DisplayHandle,
        _: &Client,
        new: New<WlSeat>,
        at: &usize,
        init: &mut DataInit<'_, Desk>,
    ) {
        let seat = init.init(new, *at);
        seat.capabilities(Capability::Pointer | Capability::Keyboard);
        desk.seats.push(seat);
    }
}

impl GlobalDispatch<WlOutput, &'static str> for Desk {
    fn bind(
        desk: &mut Desk,
        _: &DisplayHandle,
        _: &Client,
        new: New<WlOutput>,
        name: &&'static str,
        init: &mut DataInit<'_, Desk>,
    ) {
        let output = init.init(new, *name);
        let mut each = desk.monitors.iter_mut();
        let Some(monitor) = each.find(|one| one.screen.name == *name) else {
            return;
        };
        let (width, height) = monitor.screen.mode;
        let scale = (width + monitor.screen.logical.0 - 1) / monitor.screen.logical.0;
        output.geometry(
            0,
            0,
            0,
            0,
            wl_output::Subpixel::Unknown,
            String::new(),
            String::new(),
            wl_output::Transform::Normal,
        );
        output.mode(wl_output::Mode::Current, width, height, 60_000);
        output.scale(scale);
        output.name((*name).to_owned());
        output.done();
        monitor.bound.push(output);
    }
}

requests!(WlOutput, &'static str, wl_output, |_, _, request, _, _| {
    let _ = request;
});
requests!(WlRegion, Area, wl_region, |_, _, request, area, _| {
    if let wl_region::Request::Add {
        x,
        y,
        width,
        height,
    } = request
    {
        let mut area = area.lock().expect("nothing panicked");
        area.push([x, y, width, height]);
    }
});
requests!(WlCallback, (), wl_callback, |_, _, request, _, _| {
    let _ = request;
});
requests!(WlBuffer, Pixels, wl_buffer, |_, _, request, _, _| {
    let _ = request;
});
requests!(ZxdgOutputV1, (), zxdg_output_v1, |_, _, request, _, _| {
    let _ = request;
});
requests!(
    WpFractionalScaleV1,
    (),
    wp_fractional_scale_v1,
    |_, _, request, _, _| {
        let _ = request;
    }
);

requests!(WlSeat, usize, wl_seat, |desk, _, request, at, init| {
    match request {
        wl_seat::Request::GetPointer { id } => desk.pointers.push(init.init(id, ())),
        wl_seat::Request::GetKeyboard { id } => {
            let keyboard = init.init(id, *at);
            if let Some(keymap) = &desk.keymap {
                keymap.send(&keyboard);
            }
            desk.tell_rate(&keyboard);
            desk.keyboards.push(keyboard);
        }
        wl_seat::Request::GetTouch { id } => desk.screens.push(init.init(id, ())),
        _ => {}
    }
});
requests!(
    XdgActivationV1,
    (),
    xdg_activation_v1,
    |desk, _, request, _, init| {
        match request {
            xdg_activation_v1::Request::GetActivationToken { id } => desk.tokens.push(Token {
                object: init.init(id, ()),
                press: None,
                surface: None,
                app_id: None,
            }),
            xdg_activation_v1::Request::Activate { token, surface } => {
                let mut surfaces = desk.surfaces.iter();
                let at = surfaces.position(|one| one.object == surface);
                desk.fronts.push((token, at));
            }
            _ => {}
        }
    }
);
requests!(
    XdgActivationTokenV1,
    (),
    xdg_activation_token_v1,
    |desk, object, request, _, _| {
        use xdg_activation_token_v1::Request;
        let each = |token: &Token| token.object == *object;
        let at = desk.tokens.iter().position(each).expect("a token");
        match request {
            Request::SetSerial { serial, seat } => {
                let seat = desk.seats.iter().position(|one| *one == seat);
                desk.tokens[at].press = seat.map(|seat| (seat, serial));
            }
            Request::SetSurface { surface } => {
                let mut surfaces = desk.surfaces.iter();
                desk.tokens[at].surface = surfaces.position(|one| one.object == surface);
            }
            Request::SetAppId { app_id } => desk.tokens[at].app_id = Some(app_id),
            Request::Commit if !desk.holds_tokens => desk.hand_out(at),
            _ => {}
        }
    }
);
requests!(
    ExtSessionLockManagerV1,
    (),
    ext_session_lock_manager_v1,
    |desk, _, request, _, init| {
        if let ext_session_lock_manager_v1::Request::Lock { id } = request {
            desk.locks.push(Lock {
                object: init.init(id, ()),
                requests: Vec::new(),
                granted: false,
            });
            if !desk.holds_locks {
                desk.grant(desk.locks.len() - 1);
            }
        }
    }
);
requests!(
    ExtSessionLockV1,
    (),
    ext_session_lock_v1,
    |desk, object, request, _, init| {
        use ext_session_lock_v1::{Error, Request};
        let each = |lock: &Lock| lock.object == *object;
        let at = desk.locks.iter().position(each).expect("a lock");
        match request {
            Request::Destroy => {
                desk.locks[at].requests.push("destroy");
                if desk.locks[at].granted {
                    object.post_error(Error::InvalidDestroy, "the session is locked");
                }
            }
            Request::UnlockAndDestroy => {
                desk.locks[at].requests.push("unlock_and_destroy");
                if !desk.locks[at].granted {
                    object.post_error(Error::InvalidUnlock, "the session is not locked");
                }
            }
            Request::GetLockSurface {
                id,
                surface,
                output,
            } => {
                let cover = init.init(id, surface.clone());
                let screen: &&'static str = output.data().expect("a monitor");
                if desk.covers().any(|one| {
                    let cover = one.cover.as_ref().expect("it covers a monitor");
                    cover.object.is_alive() && cover.screen == *screen
                }) {
                    let error = Error::DuplicateOutput;
                    return object.post_error(error, "a monitor has one surface");
                }
                let mut monitors = desk.monitors.iter();
                let monitor = monitors.find(|one| one.screen.name == *screen);
                let logical = monitor.map(|one| one.screen.logical);
                desk.serial += 1;
                let (serial, silent) = (desk.serial, desk.silent);
                let mut cover = Cover {
                    object: cover,
                    screen,
                    told: Vec::new(),
                    answered: None,
                };
                if let Some(size) = logical.filter(|_| !silent) {
                    cover.configure(serial, size);
                }
                let surface = desk.surface(&surface);
                surface.trace.push(format!("get_lock_surface {screen}"));
                surface.cover = Some(cover);
            }
            _ => {}
        }
    }
);
requests!(
    ExtSessionLockSurfaceV1,
    WlSurface,
    ext_session_lock_surface_v1,
    |desk, object, request, surface, _| {
        if let ext_session_lock_surface_v1::Request::AckConfigure { serial } = request {
            let surface = desk.surface(surface);
            surface.trace.push(String::from("ack_configure"));
            let cover = surface.cover.as_mut().expect("it covers a monitor");
            let at = cover.told.iter().position(|(told, _)| *told == serial);
            let Some(at) = at else {
                let error = ext_session_lock_surface_v1::Error::InvalidSerial;
                return object.post_error(error, "an answer to nothing");
            };
            cover.answered = cover.told.drain(..=at).next_back().map(|(_, size)| size);
        }
    }
);
requests!(WlKeyboard, usize, wl_keyboard, |_, _, request, _, _| {
    let _ = request;
});
requests!(
    ZwpPointerConstraintsV1,
    (),
    zwp_pointer_constraints_v1,
    |desk, _, request, _, init| {
        if let zwp_pointer_constraints_v1::Request::LockPointer {
            id,
            surface,
            lifetime,
            ..
        } = request
        {
            assert_eq!(lifetime.into_result().ok(), Some(Lifetime::Persistent));
            desk.aims.push((surface, init.init(id, ())));
        }
    }
);
requests!(
    ZwpLockedPointerV1,
    (),
    zwp_locked_pointer_v1,
    |_, _, request, _, _| {
        let _ = request;
    }
);
requests!(
    ZwpRelativePointerManagerV1,
    (),
    zwp_relative_pointer_manager_v1,
    |desk, _, request, _, init| {
        use zwp_relative_pointer_manager_v1::Request;
        if let Request::GetRelativePointer { id, .. } = request {
            desk.motions.push(init.init(id, ()));
        }
    }
);
requests!(
    ZwpRelativePointerV1,
    (),
    zwp_relative_pointer_v1,
    |_, _, request, _, _| {
        let _ = request;
    }
);
requests!(
    ZwpPointerGesturesV1,
    (),
    zwp_pointer_gestures_v1,
    |desk, _, request, _, init| {
        use zwp_pointer_gestures_v1::Request;
        match request {
            Request::GetSwipeGesture { id, .. } => desk.swipes.push(init.init(id, ())),
            Request::GetPinchGesture { id, .. } => desk.pinches.push(init.init(id, ())),
            _ => {}
        }
    }
);
requests!(
    ZwpPointerGestureSwipeV1,
    (),
    zwp_pointer_gesture_swipe_v1,
    |_, _, request, _, _| {
        let _ = request;
    }
);
requests!(
    ZwpPointerGesturePinchV1,
    (),
    zwp_pointer_gesture_pinch_v1,
    |_, _, request, _, _| {
        let _ = request;
    }
);
requests!(WlTouch, (), wl_touch, |_, _, request, _, _| {
    let _ = request;
});
requests!(WlPointer, (), wl_pointer, |desk, _, request, _, _| {
    if let wl_pointer::Request::SetCursor {
        serial,
        surface,
        hotspot_x,
        hotspot_y,
    } = request
    {
        desk.set_cursor(serial, surface, (hotspot_x, hotspot_y));
    }
});
requests!(
    WpCursorShapeManagerV1,
    (),
    wp_cursor_shape_manager_v1,
    |_, _, request, _, init| {
        use wp_cursor_shape_manager_v1::Request;
        if let Request::GetPointer {
            cursor_shape_device,
            ..
        }
        | Request::GetTabletToolV2 {
            cursor_shape_device,
            ..
        } = request
        {
            init.init(cursor_shape_device, ());
        }
    }
);
requests!(
    WpCursorShapeDeviceV1,
    (),
    wp_cursor_shape_device_v1,
    |desk, _, request, _, _| {
        if let wp_cursor_shape_device_v1::Request::SetShape { serial, shape } = request {
            let shape = shape.into_result().expect("a known shape");
            desk.cursors.push(format!("{shape:?} {serial}"));
        }
    }
);

requests!(
    WlCompositor,
    (),
    wl_compositor,
    |desk, _, request, _, init| match request {
        wl_compositor::Request::CreateSurface { id } => {
            let object = init.init(id, ());
            desk.surfaces.push(Surface {
                object,
                trace: Vec::new(),
                role: None,
                popup: None,
                toplevel: None,
                cover: None,
                alive: true,
                buffers: Vec::new(),
                left: 0,
                attached: None,
                damage: Vec::new(),
                frames: Vec::new(),
                destination: None,
                source: None,
                opaque: None,
                clickable: None,
                clicks: None,
                scale: 1,
                fraction: None,
                effect: None,
                blurred: Vec::new(),
                blur: None,
                picture: None,
                presents: Vec::new(),
                shades: Vec::new(),
            });
        }
        wl_compositor::Request::CreateRegion { id } => {
            init.init(id, Area::default());
        }
        _ => {}
    }
);

requests!(
    WlSubcompositor,
    (),
    wl_subcompositor,
    |desk, _, request, _, init| {
        if let wl_subcompositor::Request::GetSubsurface {
            id,
            surface,
            parent,
        } = request
        {
            init.init(id, surface.clone());
            let mut each = desk.surfaces.iter();
            let at = each.position(|one| one.is(&surface)).expect("a surface");
            desk.parts.push(Part {
                surface: desk.surfaces.remove(at),
                above: parent,
                is_below: false,
                put: (0, 0),
                next: None,
                shown: None,
                commits: 0,
            });
        }
    }
);

requests!(
    WlSubsurface,
    WlSurface,
    wl_subsurface,
    |desk, _, request, surface, _| {
        let mut each = desk.parts.iter_mut();
        let part = each.find(|part| part.surface.is(surface));
        let part = part.expect("a part");
        match request {
            wl_subsurface::Request::SetPosition { x, y } => part.put = (x, y),
            wl_subsurface::Request::PlaceBelow { sibling } => {
                part.is_below = sibling == part.above;
            }
            wl_subsurface::Request::SetDesync => panic!("a part changes on its own"),
            wl_subsurface::Request::Destroy => {
                assert!(part.surface.alive, "a part goes before its surface");
                (part.next, part.shown) = (None, None);
            }
            _ => {}
        }
    }
);

requests!(WlShm, (), wl_shm, |_, _, request, _, init| {
    if let wl_shm::Request::CreatePool { id, fd, size } = request {
        let pool = Pool {
            memory: Arc::new(File::from(fd)),
            size: AtomicI32::new(size),
        };
        init.init(id, pool);
    }
});

requests!(
    WlShmPool,
    Pool,
    wl_shm_pool,
    |_, _, request, pool, init| match request {
        wl_shm_pool::Request::CreateBuffer {
            id,
            offset,
            width,
            height,
            stride,
            format,
        } => {
            let end = i64::from(offset) + i64::from(stride) * i64::from(height);
            assert!(
                offset >= 0 && width > 0 && height > 0 && stride >= width * 4,
                "no room for a picture"
            );
            assert!(
                end <= i64::from(pool.size.load(Ordering::Relaxed)),
                "the buffer ends behind its pool"
            );
            init.init(
                id,
                Pixels {
                    memory: Arc::clone(&pool.memory),
                    offset,
                    stride,
                    size: (width, height),
                    format: format.into_result().expect("a known format"),
                },
            );
        }
        wl_shm_pool::Request::Resize { size } => pool.size.store(size, Ordering::Relaxed),
        _ => {}
    }
);

requests!(
    WlSurface,
    (),
    wl_surface,
    |desk, object, request, _, init| {
        if matches!(request, wl_surface::Request::Commit) {
            if desk.commit_part(object) {
                return;
            }
            desk.commit(object);
            return desk.show_parts(object);
        }
        let surface = desk.surface(object);
        match request {
            wl_surface::Request::Attach { buffer, .. } => {
                surface.trace.push(match &buffer {
                    Some(buffer) => {
                        let pixels: &Pixels = buffer.data().expect("shared memory");
                        format!("attach {} {}", pixels.size.0, pixels.size.1)
                    }
                    None => String::from("attach nothing"),
                });
                if let Some(buffer) = &buffer
                    && !surface.buffers.contains(buffer)
                {
                    surface.buffers.retain(Resource::is_alive);
                    surface.buffers.push(buffer.clone());
                }
                surface.attached = Some(buffer);
            }
            wl_surface::Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } => surface.damage.push([x, y, width, height]),
            wl_surface::Request::Damage { .. } => surface.damage.push(EVERYTHING),
            wl_surface::Request::SetBufferScale { scale } => surface.scale = scale,
            wl_surface::Request::SetOpaqueRegion { region } => {
                surface.opaque = region.map(|region| {
                    let area: &Area = region.data().expect("a region");
                    area.lock().expect("nothing panicked").clone()
                });
            }
            wl_surface::Request::SetInputRegion { region } => {
                let area = region.map(|region| {
                    let area: &Area = region.data().expect("a region");
                    area.lock().expect("nothing panicked").clone()
                });
                surface.clicks = Some(area);
            }
            wl_surface::Request::Frame { callback } => {
                surface.trace.push(String::from("frame"));
                surface.frames.push(init.init(callback, ()));
            }
            wl_surface::Request::Destroy => {
                let popup = surface.popup.as_ref();
                assert!(
                    popup.is_none_or(|popup| !popup.shell.is_alive()),
                    "a popup without its surface"
                );
                let toplevel = surface.toplevel.as_ref();
                assert!(
                    toplevel.is_none_or(|toplevel| !toplevel.shell.is_alive()),
                    "a window without its surface"
                );
                surface.trace.push(String::from("destroy"));
                surface.alive = false;
                surface.left = surface.buffers.iter().filter(|one| one.is_alive()).count();
            }
            _ => {}
        }
    }
);

requests!(
    ZxdgOutputManagerV1,
    (),
    zxdg_output_manager_v1,
    |desk, _, request, _, init| {
        if let zxdg_output_manager_v1::Request::GetXdgOutput { id, output } = request {
            let details = init.init(id, ());
            let name: &&str = output.data().expect("a monitor");
            let mut each = desk.monitors.iter_mut();
            if let Some(monitor) = each.find(|one| one.screen.name == *name) {
                monitor.details.push(details.clone());
                details.logical_position(0, 0);
                let (width, height) = monitor.screen.logical;
                details.logical_size(width, height);
                output.done();
            }
        }
    }
);

requests!(WpViewporter, (), wp_viewporter, |_, _, request, _, init| {
    if let wp_viewporter::Request::GetViewport { id, surface } = request {
        init.init(id, surface);
    }
});

requests!(
    WpViewport,
    WlSurface,
    wp_viewport,
    |desk, _, request, surface, _| {
        match request {
            wp_viewport::Request::SetDestination { width, height } => {
                desk.surface(surface).destination = Some((width, height));
            }
            wp_viewport::Request::SetSource {
                x,
                y,
                width,
                height,
            } => desk.surface(surface).source = Some([x, y, width, height]),
            _ => {}
        }
    }
);

requests!(
    WpFractionalScaleManagerV1,
    (),
    wp_fractional_scale_manager_v1,
    |desk, _, request, _, init| {
        if let wp_fractional_scale_manager_v1::Request::GetFractionalScale { id, surface } = request
        {
            desk.surface(&surface).fraction = Some(init.init(id, ()));
        }
    }
);

requests!(
    ZwlrLayerShellV1,
    (),
    zwlr_layer_shell_v1,
    |desk, _, request, _, init| {
        if let zwlr_layer_shell_v1::Request::GetLayerSurface {
            id,
            surface,
            output,
            layer,
            namespace,
        } = request
        {
            let object = init.init(id, ());
            let screen = match &output {
                Some(output) => output.data::<&'static str>().copied(),
                None => {
                    let first = desk.monitors.first().map(|one| one.screen.name);
                    desk.chooses.or(first)
                }
            };
            let known = desk
                .monitors
                .iter()
                .any(|one| Some(one.screen.name) == screen);
            let surface = desk.surface(&surface);
            let layer = layer.into_result().expect("a known layer");
            surface
                .trace
                .push(format!("get_layer_surface {layer:?} {namespace}"));
            surface.role = Some(Role {
                object,
                screen: screen.filter(|_| known),
                size: (0, 0),
                anchor: Anchor::empty(),
                told: Vec::new(),
                answered: None,
                closed: false,
            });
        }
    }
);

requests!(
    ZwlrLayerSurfaceV1,
    (),
    zwlr_layer_surface_v1,
    |desk, object, request, _, _| {
        use zwlr_layer_surface_v1::Request;
        if let Request::GetPopup { popup } = &request {
            let snatches = std::mem::take(&mut desk.snatches);
            let role = desk.layer(object).role.as_mut().expect("a layer surface");
            if snatches {
                role.close();
            }
            if role.closed {
                return;
            }
            let parent = desk.layer(object).object.clone();
            let popup = desk.popup(popup).popup.as_mut().expect("a popup");
            assert!(popup.parent.is_none(), "a popup has one parent");
            popup.parent = Some(parent);
            return;
        }
        let surface = desk.layer(object);
        let role = surface.role.as_mut().expect("a layer surface");
        let said = match request {
            Request::SetSize { width, height } => {
                role.size = (width, height);
                format!("set_size {width} {height}")
            }
            Request::SetAnchor { anchor } => {
                role.anchor = anchor.into_result().expect("known edges");
                format!("set_anchor {}", role.anchor.bits())
            }
            Request::SetExclusiveZone { zone } => format!("set_exclusive_zone {zone}"),
            Request::SetMargin {
                top,
                right,
                bottom,
                left,
            } => format!("set_margin {top} {right} {bottom} {left}"),
            Request::SetKeyboardInteractivity {
                keyboard_interactivity,
            } => {
                let keys = keyboard_interactivity.into_result().expect("a known way");
                format!("set_keyboard_interactivity {keys:?}")
            }
            Request::SetLayer { layer } => {
                format!(
                    "set_layer {:?}",
                    layer.into_result().expect("a known layer")
                )
            }
            Request::Destroy => {
                let (own, alive) = (surface.object.clone(), surface.alive);
                let above = desk.popups().any(|one| {
                    let popup = one.popup.as_ref().expect("a popup");
                    popup.object.is_alive() && popup.parent.as_ref() == Some(&own)
                });
                assert!(!alive || !above, "a popup goes before its parent");
                return;
            }
            Request::AckConfigure { serial } => {
                let at = role.told.iter().position(|(told, _)| *told == serial);
                let at = at.expect("an answer to something");
                role.answered = role.told.drain(..=at).next_back().map(|(_, size)| size);
                String::from("ack_configure")
            }
            _ => return,
        };
        surface.trace.push(said);
    }
);

requests!(XdgWmBase, (), xdg_wm_base, |desk, _, request, _, init| {
    match request {
        xdg_wm_base::Request::CreatePositioner { id } => {
            init.init(id, Mutex::<Rules>::default());
        }
        xdg_wm_base::Request::Pong { serial } => desk.awake |= serial == PING,
        xdg_wm_base::Request::GetXdgSurface { id, surface } => {
            init.init(id, surface);
        }
        _ => {}
    }
});

requests!(
    XdgPositioner,
    Mutex<Rules>,
    xdg_positioner,
    |_, _, request, rules, _| {
        use xdg_positioner::Request;
        let mut rules = rules.lock().expect("nothing panicked");
        match request {
            Request::SetSize { width, height } => rules.size = (width, height),
            Request::SetAnchorRect {
                x,
                y,
                width,
                height,
            } => rules.anchor = [x, y, width, height],
            Request::SetAnchor { anchor } => {
                rules.sides[0] = format!("{:?}", anchor.into_result().expect("a known side"));
            }
            Request::SetGravity { gravity } => {
                rules.sides[1] = format!("{:?}", gravity.into_result().expect("a known side"));
            }
            Request::SetConstraintAdjustment {
                constraint_adjustment,
            } => {
                let known = constraint_adjustment.into_result().expect("known changes");
                let names = known.iter_names().map(|(name, _)| name);
                rules.sides[2] = names.collect::<Vec<_>>().join(" ");
            }
            Request::SetReactive => rules.reactive = true,
            _ => {}
        }
    }
);

requests!(
    XdgSurface,
    WlSurface,
    xdg_surface,
    |desk, object, request, surface, init| {
        match request {
            xdg_surface::Request::GetPopup {
                id,
                parent,
                positioner,
            } => {
                let parent = parent.map(|parent| {
                    let surface: &WlSurface = parent.data().expect("a surface");
                    surface.clone()
                });
                let object = object.clone();
                let popup = Popup {
                    object: init.init(id, ()),
                    shell: object,
                    parent,
                    framed: None,
                    rules: rules(&positioner),
                    put: desk.puts,
                    grab: None,
                    told: Vec::new(),
                    answered: None,
                    settled: false,
                };
                let surface = desk.surface(surface);
                surface.trace.push(String::from("get_popup"));
                surface.popup = Some(popup);
            }
            xdg_surface::Request::GetToplevel { id } => {
                let toplevel = Toplevel {
                    object: init.init(id, ()),
                    shell: object.clone(),
                    title: String::new(),
                    app_id: String::new(),
                    limits: [(0, 0); 2],
                    asked: [(0, 0); 2],
                    parent: None,
                    icon: Icon::new(),
                    chosen: None,
                    decoration: None,
                    exported: None,
                    decorated: None,
                    told: Vec::new(),
                    answered: None,
                    framed: None,
                };
                let surface = desk.surface(surface);
                surface.trace.push(String::from("get_toplevel"));
                surface.toplevel = Some(toplevel);
            }
            xdg_surface::Request::AckConfigure { serial } => {
                let surface = desk.surface(surface);
                surface.trace.push(String::from("ack_configure"));
                let (told, answered) = match (&mut surface.popup, &mut surface.toplevel) {
                    (Some(popup), _) => (&mut popup.told, &mut popup.answered),
                    (None, toplevel) => {
                        let toplevel = toplevel.as_mut().expect("a role");
                        (&mut toplevel.told, &mut toplevel.answered)
                    }
                };
                let at = told.iter().position(|(told, _)| *told == serial);
                let Some(at) = at else {
                    let error = xdg_surface::Error::InvalidSerial;
                    return object.post_error(error, "an answer to nothing");
                };
                *answered = told.drain(..=at).next_back().map(|(_, size)| size);
            }
            xdg_surface::Request::SetWindowGeometry {
                x,
                y,
                width,
                height,
            } => {
                let framed = Some([x, y, width, height]);
                let surface = desk.surface(surface);
                if let Some(popup) = &mut surface.popup {
                    popup.framed = framed;
                }
                if let Some(toplevel) = &mut surface.toplevel {
                    toplevel.framed = framed;
                }
            }
            _ => {}
        }
    }
);

/// Returns what the client told `positioner`, which has to be enough.
fn rules(positioner: &XdgPositioner) -> Rules {
    let rules: &Mutex<Rules> = positioner.data().expect("a positioner");
    let rules = rules.lock().expect("nothing panicked").clone();
    let [x, y, width, height] = rules.anchor;
    assert!(rules.size.0 > 0 && rules.size.1 > 0, "a popup has a size");
    assert!(
        x >= 0 && y >= 0 && width > 0 && height > 0,
        "a popup hangs off something"
    );
    rules
}

requests!(
    XdgPopup,
    (),
    xdg_popup,
    |desk, object, request, _, _| match request {
        xdg_popup::Request::Destroy => {
            let own = desk.popup(object).object.clone();
            let root = desk.root_of(&own).map(|one| &one.object);
            let above = {
                let each = desk.popups().skip_while(|one| one.object != own);
                let mut later = each.skip(1).filter(|one| {
                    let popup = one.popup.as_ref().expect("a popup");
                    popup.object.is_alive()
                });
                later.any(|one| desk.root_of(&one.object).map(|one| &one.object) == root)
            };
            assert!(!above, "only the popup that opened last may go");
            let surface = desk.popup(object);
            surface.trace.push(String::from("destroy popup"));
            let size = surface.popup.as_ref().expect("a popup").rules.size;
            desk.gone.push(size);
        }
        xdg_popup::Request::Grab { seat, serial } => {
            let seat = desk.seats.iter().position(|one| *one == seat);
            let own = desk.popup(object);
            let shows = own.trace.iter().any(|request| request == "commit");
            own.trace.push(String::from("grab"));
            let popup = own.popup.as_mut().expect("a popup");
            let parent = popup.parent.clone();
            let on_popup = |desk: &Desk| {
                let mut popups = desk.popups();
                popups.any(|one| Some(&one.object) == parent.as_ref())
            };
            let grabs = |one: &&Surface| {
                let popup = one.popup.as_ref().expect("a popup");
                popup.grab.is_some() && popup.object.is_alive()
            };
            let top = desk.popups().filter(grabs).last();
            let on_top = top.is_none_or(|top| Some(&top.object) == parent.as_ref());
            let holds = !on_popup(desk) || top.is_some();
            if shows || !on_top || !holds {
                let error = xdg_popup::Error::InvalidGrab;
                return object.post_error(error, "not the topmost popup");
            }
            let popup = desk.popup(object).popup.as_mut().expect("a popup");
            popup.grab = seat.map(|seat| (seat, serial));
        }
        xdg_popup::Request::Reposition { positioner, token } => {
            desk.serial += 1;
            let serial = desk.serial;
            let surface = desk.popup(object);
            surface.trace.push(String::from("reposition"));
            let popup = surface.popup.as_mut().expect("a popup");
            popup.rules = rules(&positioner);
            object.repositioned(token);
            popup.configure(serial);
        }
        _ => {}
    }
);

requests!(
    XdgToplevel,
    (),
    xdg_toplevel,
    |desk, object, request, _, _| {
        use xdg_toplevel::Request;
        if let Request::SetParent { parent } = &request {
            let parent = parent.as_ref().map(|parent| {
                let parent = desk.toplevel(parent);
                assert!(parent.picture.is_some(), "the parent shows already");
                parent.object.clone()
            });
            let toplevel = desk.toplevel(object).toplevel.as_mut();
            toplevel.expect("an ordinary window").parent = parent;
        }
        let own = desk.toplevel(object).object.clone();
        let above = desk.popups().any(|one| {
            let popup = one.popup.as_ref().expect("a popup");
            popup.object.is_alive() && popup.parent.as_ref() == Some(&own)
        });
        let seats = desk.seats.clone();
        let who = |seat: WlSeat| {
            let at = seats.iter().position(|one| *one == seat);
            at.expect("a seat of this compositor")
        };
        let surface = desk.toplevel(object);
        let toplevel = surface.toplevel.as_mut().expect("an ordinary window");
        let said = match request {
            Request::Move { seat, serial } => {
                let said = format!("move {} {serial}", who(seat));
                return surface.trace.push(said);
            }
            Request::Resize {
                seat,
                serial,
                edges,
            } => {
                let edges = edges.into_result().expect("a known edge");
                let said = format!("resize {} {serial} {edges:?}", who(seat));
                return surface.trace.push(said);
            }
            Request::ShowWindowMenu { seat, serial, x, y } => {
                let said = format!("show_window_menu {} {serial} {x} {y}", who(seat));
                return surface.trace.push(said);
            }
            Request::UnsetMaximized => "unset_maximized",
            Request::UnsetFullscreen => "unset_fullscreen",
            Request::SetMinimized => "set_minimized",
            Request::SetTitle { title } => {
                toplevel.title = title;
                "set_title"
            }
            Request::SetAppId { app_id } => {
                toplevel.app_id = app_id;
                "set_app_id"
            }
            Request::SetMinSize { width, height } => {
                toplevel.asked[0] = (width, height);
                return toplevel.check_limits();
            }
            Request::SetMaxSize { width, height } => {
                toplevel.asked[1] = (width, height);
                return toplevel.check_limits();
            }
            Request::SetParent { .. } => "set_parent",
            Request::SetMaximized => "set_maximized",
            Request::SetFullscreen { output } => {
                let name = output.and_then(|output| output.data::<&'static str>().copied());
                let said = format!("set_fullscreen {}", name.unwrap_or("anywhere"));
                return surface.trace.push(said);
            }
            Request::Destroy => {
                assert!(!above, "a popup goes before its parent");
                let decoration = toplevel.decoration.as_ref();
                assert!(
                    decoration.is_none_or(|decoration| !decoration.is_alive()),
                    "a frame goes before its window"
                );
                "destroy toplevel"
            }
            _ => return,
        };
        surface.trace.push(String::from(said));
    }
);

impl GlobalDispatch<XdgToplevelIconManagerV1, Vec<i32>> for Desk {
    fn bind(
        _: &mut Desk,
        _: &DisplayHandle,
        _: &Client,
        new: New<XdgToplevelIconManagerV1>,
        sizes: &Vec<i32>,
        init: &mut DataInit<'_, Desk>,
    ) {
        let manager = init.init(new, ());
        for size in sizes {
            manager.icon_size(*size);
        }
        manager.done();
    }
}

requests!(
    XdgToplevelIconManagerV1,
    (),
    xdg_toplevel_icon_manager_v1,
    |desk, _, request, _, init| {
        use xdg_toplevel_icon_manager_v1::Request;
        match request {
            Request::CreateIcon { id } => {
                init.init(id, Mutex::<Making>::default());
            }
            Request::SetIcon { toplevel, icon } => {
                let icon = icon.map(|icon| {
                    let making: &Mutex<Making> = icon.data().expect("an icon");
                    let mut making = making.lock().expect("nothing panicked");
                    making.is_set = true;
                    making.icon.clone()
                });
                let surface = desk.toplevel(&toplevel);
                surface.trace.push(String::from("set_icon"));
                let toplevel = surface.toplevel.as_mut().expect("an ordinary window");
                toplevel.chosen = Some(icon.unwrap_or_default());
            }
            _ => {}
        }
    }
);

requests!(
    XdgToplevelIconV1,
    Mutex<Making>,
    xdg_toplevel_icon_v1,
    |_, object, request, making, _| {
        use xdg_toplevel_icon_v1::{Error, Request};
        let mut making = making.lock().expect("nothing panicked");
        match request {
            Request::AddBuffer { buffer, scale } => {
                let pixels: &Pixels = buffer.data().expect("a buffer of shared memory");
                if making.is_set {
                    return object.post_error(Error::Immutable, "a window has this icon");
                }
                if pixels.size.0 != pixels.size.1 {
                    return object.post_error(Error::InvalidBuffer, "no square");
                }
                assert_eq!(pixels.format, wl_shm::Format::Argb8888);
                making.icon.push((pixels.size.0, scale, pixels.read()));
                making.buffers.push(buffer);
            }
            Request::Destroy if !making.buffers.iter().all(Resource::is_alive) => {
                object.post_error(Error::NoBuffer, "a buffer went before its icon");
            }
            _ => {}
        }
    }
);

/// Names the effects of a compositor that `blurs`.
fn effects(blurs: bool) -> Effect {
    if blurs { Effect::Blur } else { Effect::empty() }
}

impl GlobalDispatch<EffectManager, ()> for Desk {
    fn bind(
        desk: &mut Desk,
        _: &DisplayHandle,
        _: &Client,
        new: New<EffectManager>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        let manager = init.init(new, ());
        manager.capabilities(effects(desk.blurs));
        desk.effects.push(manager);
    }
}

requests!(
    EffectManager,
    (),
    ext_background_effect_manager_v1,
    |desk, object, request, _, init| {
        use ext_background_effect_manager_v1::{Error, Request};
        if let Request::GetBackgroundEffect { id, surface } = request {
            let effect = init.init(id, surface.clone());
            let surface = desk.surface(&surface);
            if surface.has_effect() {
                let error = Error::BackgroundEffectExists;
                return object.post_error(error, "the surface has its effects");
            }
            surface.trace.push(String::from("get_background_effect"));
            surface.effect = Some(effect);
        }
    }
);

requests!(
    SurfaceEffect,
    WlSurface,
    ext_background_effect_surface_v1,
    |desk, object, request, surface, _| {
        use ext_background_effect_surface_v1::{Error, Request};
        let surface = desk.surface(surface);
        match request {
            Request::SetBlurRegion { .. } if !surface.alive => {
                object.post_error(Error::SurfaceDestroyed, "the surface is gone");
            }
            Request::SetBlurRegion { region } => {
                surface.trace.push(String::from("set_blur_region"));
                let area = region.map(|region| {
                    let area: &Area = region.data().expect("a region");
                    area.lock().expect("nothing panicked").clone()
                });
                surface.blur = Some(area.unwrap_or_default());
            }
            Request::Destroy => surface.blur = Some(Vec::new()),
            _ => {}
        }
    }
);

requests!(
    ZxdgDecorationManagerV1,
    (),
    zxdg_decoration_manager_v1,
    |desk, _, request, _, init| {
        use zxdg_decoration_manager_v1::Request;
        if let Request::GetToplevelDecoration { id, toplevel } = request {
            let surface = desk.toplevel(&toplevel);
            assert!(
                surface.picture.is_none(),
                "a frame comes before the picture"
            );
            let decoration = init.init(id, toplevel);
            let toplevel = surface.toplevel.as_mut().expect("an ordinary window");
            toplevel.decoration = Some(decoration);
        }
    }
);

requests!(
    ZxdgExporterV2,
    (),
    zxdg_exporter_v2,
    |desk, _, request, _, init| {
        if let zxdg_exporter_v2::Request::ExportToplevel { id, surface } = request {
            let exported = init.init(id, ());
            let name = exported.id().protocol_id();
            exported.handle(format!("window-{name}"));
            let known = desk.surfaces.iter_mut();
            let known = known.filter_map(|one| Some((&one.object, one.toplevel.as_mut()?)));
            let mut named = known.filter(|(object, _)| **object == surface);
            let (_, toplevel) = named.next().expect("an ordinary window");
            toplevel.exported = Some(exported);
        }
    }
);

requests!(
    ZxdgExportedV2,
    (),
    zxdg_exported_v2,
    |_, _, _request, _, _| {}
);

requests!(
    ZxdgToplevelDecorationV1,
    XdgToplevel,
    zxdg_toplevel_decoration_v1,
    |desk, object, request, toplevel, _| {
        if let zxdg_toplevel_decoration_v1::Request::SetMode { mode } = request {
            let mode = mode.into_result().expect("a known mode");
            let answer = if desk.leaves_frames {
                Mode::ClientSide
            } else {
                mode
            };
            object.configure(answer);
            let surface = desk.toplevel(toplevel);
            let toplevel = surface.toplevel.as_mut().expect("an ordinary window");
            toplevel.decorated = Some(mode == Mode::ServerSide);
        }
    }
);
