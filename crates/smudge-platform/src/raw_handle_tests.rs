use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Size};
use smudge_core::widget::panel;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::{self, WlCompositor};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::xdg::shell::server::xdg_wm_base::XdgWmBase;
use wayland_protocols_wlr::layer_shell::v1::server::zwlr_layer_shell_v1::ZwlrLayerShellV1;
use wayland_server::Resource;
use wayland_server::backend::protocol::{Argument, Interface, Message};
use wayland_server::backend::{
    Backend as Server, ClientData, ClientId, DisconnectReason, GlobalHandler, GlobalId, Handle,
    ObjectData, ObjectId,
};
use wayland_server::protocol::wl_compositor::WlCompositor as ServerCompositor;
use wayland_server::protocol::wl_output::WlOutput;
use wayland_server::protocol::wl_shm::WlShm;

use super::*;
use crate::handle::{opened, with_window_handles};

/// The name of a layer surface that the compositor closes after its first frame.
pub(crate) const TAKEN: &str = "taken";

/// The name of a layer surface after whose first frame the compositor ends the lock
/// of the session.
pub(crate) const ENDS_LOCK: &str = "ends the lock";

/// What a [`Keeper`] damages when it goes, so that the compositor hears of it in
/// its order. Nothing else of the crate uses that request.
const MARK: i32 = 7;

/// What the compositor heard about a surface, by the number of the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// The holder of its handle went.
    Kept(usize),
    /// What says that it is a window went.
    RoleGone(usize),
    /// The surface itself went.
    Gone(usize),
}

/// A surface as the compositor sees it.
#[derive(Default)]
struct Seen {
    /// What says that it is a window, and what has the first configure.
    role: Option<(ObjectId, Vec<ObjectId>)>,
    configured: bool,
    taken: bool,
    ends_lock: bool,
    buffer: Option<ObjectId>,
    frames: Vec<ObjectId>,
}

/// A compositor that knows just enough to show a window.
#[derive(Default)]
struct Desk {
    heard: Vec<Heard>,
    surfaces: Vec<Seen>,
    /// The number of the surface that each object belongs to.
    belongs: HashMap<ObjectId, usize>,
    /// The lock of the session, which nobody is refused.
    lock: Option<ObjectId>,
}

/// What each object and each global of the compositor does.
struct Thing;

impl GlobalHandler<Desk> for Thing {
    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        _: &mut Desk,
        _: ClientId,
        _: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Desk>> {
        if object.interface().name == "wl_output" {
            let [current, width, height] =
                [Argument::Uint(1), Argument::Int(40), Argument::Int(40)];
            send(
                handle,
                &object,
                1,
                [current, width, height, Argument::Int(0)],
            );
        }
        self
    }
}

fn send<const N: usize>(handle: &Handle, to: &ObjectId, opcode: u16, args: [Arg; N]) {
    let _ = handle.send_event(Message {
        sender_id: to.clone(),
        opcode,
        args: args.into_iter().collect(),
    });
}

type Arg = Argument<ObjectId, i32>;

impl ObjectData<Desk> for Thing {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        desk: &mut Desk,
        _: ClientId,
        message: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Desk>>> {
        let sender = message.sender_id;
        let interface = sender.interface();
        let request = interface.requests[usize::from(message.opcode)].name;
        let mut new = None;
        let mut objects = Vec::new();
        let mut numbers = Vec::new();
        let mut name = String::new();
        for argument in message.args {
            match argument {
                Argument::NewId(id) => new = Some(id),
                Argument::Object(id) => objects.push(id),
                Argument::Int(number) => numbers.push(number),
                Argument::Str(Some(text)) => name = text.to_string_lossy().into_owned(),
                _ => {}
            }
        }
        if let Some(new) = &new {
            desk.create(handle, (&sender, request), new, objects.first(), &name);
        } else if let Some(at) = desk.belongs.get(&sender).copied() {
            desk.change(handle, at, (interface.name, request), &objects, &numbers);
        }
        new.map(|_| self as Arc<dyn ObjectData<Desk>>)
    }

    fn destroyed(self: Arc<Self>, _: &Handle, desk: &mut Desk, _: ClientId, object: ObjectId) {
        desk.belongs.remove(&object);
    }
}

impl Desk {
    /// Notes what `request` of `sender` makes, which belongs to a surface or to the
    /// object named by `of`.
    fn create(
        &mut self,
        handle: &Handle,
        (sender, request): (&ObjectId, &str),
        new: &ObjectId,
        of: Option<&ObjectId>,
        name: &str,
    ) {
        let owner = of.and_then(|of| self.belongs.get(of).copied());
        let same = self.belongs.get(sender).copied();
        let at = match (request, owner, same) {
            ("create_surface", ..) => {
                self.surfaces.push(Seen::default());
                Some(self.surfaces.len() - 1)
            }
            ("get_layer_surface", Some(at), _) => {
                self.surfaces[at].role = Some((new.clone(), vec![new.clone()]));
                self.surfaces[at].taken = name == TAKEN;
                self.surfaces[at].ends_lock = name == ENDS_LOCK;
                Some(at)
            }
            ("lock", ..) => {
                send(handle, new, 0, []);
                self.lock = Some(new.clone());
                None
            }
            ("get_lock_surface", Some(at), _) => {
                self.surfaces[at].role = Some((new.clone(), Vec::new()));
                let size = Argument::Uint(40);
                send(handle, new, 0, [Argument::Uint(0), size.clone(), size]);
                Some(at)
            }
            ("get_xdg_surface", Some(at), _) => Some(at),
            ("get_popup" | "get_toplevel", _, Some(at)) => {
                self.surfaces[at].role = Some((new.clone(), vec![new.clone(), sender.clone()]));
                Some(at)
            }
            ("frame", _, Some(at)) => {
                self.surfaces[at].frames.push(new.clone());
                None
            }
            _ => None,
        };
        if let Some(at) = at {
            self.belongs.insert(new.clone(), at);
        }
    }

    /// Follows a request on an object of the surface numbered `at`.
    fn change(
        &mut self,
        handle: &Handle,
        at: usize,
        (interface, request): (&str, &str),
        objects: &[ObjectId],
        numbers: &[i32],
    ) {
        let seen = &mut self.surfaces[at];
        match (interface, request) {
            ("wl_surface", "attach") => {
                seen.buffer = objects.first().filter(|buffer| !buffer.is_null()).cloned();
            }
            ("wl_surface", "commit") => {
                let shows = seen.commit(handle);
                if shows
                    && std::mem::take(&mut seen.ends_lock)
                    && let Some(lock) = &self.lock
                {
                    send(handle, lock, 1, []);
                }
            }
            ("wl_surface", "damage") if *numbers == [MARK; 4] => self.heard.push(Heard::Kept(at)),
            ("wl_surface", "destroy") => self.heard.push(Heard::Gone(at)),
            (
                "zwlr_layer_surface_v1"
                | "xdg_popup"
                | "xdg_toplevel"
                | "ext_session_lock_surface_v1",
                "destroy",
            ) => self.heard.push(Heard::RoleGone(at)),
            _ => {}
        }
    }
}

impl Seen {
    /// Answers a commit, and returns whether it brought a picture.
    fn commit(&mut self, handle: &Handle) -> bool {
        let Some((role, asked)) = &self.role else {
            return false;
        };
        if !std::mem::replace(&mut self.configured, true) {
            for object in asked {
                let args = |text: &str| -> Vec<Arg> {
                    text.chars()
                        .map(|kind| match kind {
                            'u' => Argument::Uint(0),
                            'i' => Argument::Int(0),
                            'n' => Argument::Int(40),
                            _ => Argument::Array(Box::default()),
                        })
                        .collect()
                };
                let args = args(match object.interface().name {
                    "zwlr_layer_surface_v1" => "uuu",
                    "xdg_popup" => "iinn",
                    "xdg_toplevel" => "iia",
                    _ => "u",
                });
                let _ = handle.send_event(Message {
                    sender_id: object.clone(),
                    opcode: 0,
                    args: args.into_iter().collect(),
                });
            }
        }
        for frame in self.frames.drain(..) {
            send(handle, &frame, 0, [Argument::Uint(0)]);
        }
        let Some(buffer) = self.buffer.take() else {
            return false;
        };
        send(handle, &buffer, 0, []);
        if std::mem::take(&mut self.taken) {
            send(handle, role, 1, []);
        }
        true
    }
}

/// Says when the client of a compositor is gone.
struct Client(Arc<AtomicBool>);

impl ClientData for Client {
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {
        self.0.store(true, Ordering::Release);
    }
}

/// A compositor on a thread of its own, for one client.
pub(crate) struct Compositor {
    gone: Arc<AtomicBool>,
    thread: JoinHandle<Vec<Heard>>,
}

impl Compositor {
    /// Starts one, and returns it with the connection of its client.
    pub(crate) fn start() -> (Compositor, Connection) {
        let (here, there) = UnixStream::pair().expect("a pair of sockets");
        let gone = Arc::new(AtomicBool::new(false));
        let client = Client(Arc::clone(&gone));
        let thread = thread::spawn(move || serve(there, client));
        let connection = Connection::from_socket(here).expect("the library is there");
        (Compositor { gone, thread }, connection)
    }

    /// Returns whether the client closed its connection.
    fn is_left(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    /// Waits until the client closes its connection, and returns what the
    /// compositor heard from it.
    pub(crate) fn heard(self) -> Vec<Heard> {
        self.thread.join().expect("the compositor runs to its end")
    }
}

fn serve(socket: UnixStream, client: Client) -> Vec<Heard> {
    let gone = Arc::clone(&client.0);
    let mut server = Server::<Desk>::new().expect("a server");
    let globals: [(&'static Interface, u32); 6] = [
        (ServerCompositor::interface(), 4),
        (WlShm::interface(), 1),
        (ZwlrLayerShellV1::interface(), 4),
        (XdgWmBase::interface(), 3),
        (WlOutput::interface(), 1),
        (ExtSessionLockManagerV1::interface(), 1),
    ];
    for (interface, version) in globals {
        server
            .handle()
            .create_global::<Desk>(interface, version, Arc::new(Thing));
    }
    let added = server.handle().insert_client(socket, Arc::new(client));
    added.expect("the client is there");
    let mut desk = Desk::default();
    while !gone.load(Ordering::Acquire) {
        wait(server.poll_fd());
        let _ = server.dispatch_all_clients(&mut desk);
        let _ = server.flush(None);
    }
    desk.heard
}

/// Waits a moment for something to read from `fd`.
fn wait(fd: BorrowedFd<'_>) {
    let moment = Timespec {
        tv_sec: 0,
        tv_nsec: 10_000_000,
    };
    let _ = poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&moment));
}

/// Stands where a renderer does that keeps the handle for as long as it lives.
pub(crate) struct Keeper {
    surface: Arc<OwnedSurface>,
    lent: NonNull<c_void>,
}

thread_local! {
    /// What the keepers of this thread found when they went, once one is wanted.
    static FOUND: RefCell<Option<Vec<bool>>> = const { RefCell::new(None) };
    /// The pointers that the keepers of this thread took.
    static TAKEN_UP: RefCell<Vec<NonNull<c_void>>> = const { RefCell::new(Vec::new()) };
}

impl Keeper {
    /// Has every presenter of this thread keep the handle of its window from now
    /// on.
    pub(crate) fn wanted() {
        FOUND.replace(Some(Vec::new()));
    }

    /// Keeps the handle of `surface`, if the check wants that.
    pub(crate) fn of(surface: Option<Arc<OwnedSurface>>) -> Option<Keeper> {
        FOUND.with_borrow(Option::is_some).then_some(())?;
        let surface = surface?;
        let lent = pointer(&*surface)?;
        TAKEN_UP.with_borrow_mut(|all| all.push(lent));
        Some(Keeper { surface, lent })
    }

    /// Returns the pointers that were kept so far.
    pub(crate) fn taken_up() -> Vec<NonNull<c_void>> {
        TAKEN_UP.with_borrow(Vec::clone)
    }

    /// Returns for each keeper that went whether its handle was good until then.
    pub(crate) fn found() -> Vec<bool> {
        FOUND.with_borrow(|found| found.clone().unwrap_or_default())
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        let good = pointer(&*self.surface) == Some(self.lent)
            && self.surface.display_handle().is_ok()
            && !is_given_away(self.lent);
        self.surface.damage(MARK, MARK, MARK, MARK);
        if let Some(connection) = self.surface.backend().upgrade() {
            let _ = connection.flush();
        }
        FOUND.with_borrow_mut(|found| found.as_mut().map(|found| found.push(good)));
    }
}

/// Returns the pointer that `window` lends.
pub(crate) fn pointer(window: &impl HasWindowHandle) -> Option<NonNull<c_void>> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Wayland(handle) => Some(handle.surface),
        _ => None,
    }
}

/// Returns whether the memory at `pointer` was given to somebody else. That proves
/// that it was free, but free memory can also wait unseen.
fn is_given_away(pointer: NonNull<c_void>) -> bool {
    let sizes = (16..512).step_by(8);
    let got: Vec<Vec<u8>> = sizes
        .flat_map(|size| (0..8).map(move |_| Vec::with_capacity(size)))
        .collect();
    got.iter()
        .any(|memory| std::ptr::eq(memory.as_ptr(), pointer.as_ptr().cast()))
}

/// Hears nothing.
struct Deaf;

impl Dispatch<WlRegistry, GlobalListContents> for Deaf {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlCompositor, ()> for Deaf {
    fn event(
        _: &mut Self,
        _: &WlCompositor,
        _: wl_compositor::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSurface, ()> for Deaf {
    fn event(
        _: &mut Self,
        _: &WlSurface,
        _: wl_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Creates a surface on `connection`, which only the queue keeps then.
fn bare(connection: Connection) -> (EventQueue<Deaf>, WlSurface) {
    let (globals, events) = registry_queue_init::<Deaf>(&connection).expect("an answer");
    let queue = events.handle();
    let compositor: WlCompositor = globals.bind(&queue, 1..=4, ()).expect("a compositor");
    let surface = compositor.create_surface(&queue, ());
    (events, surface)
}

/// Creates a surface on `connection`, which only it and the queue keep then.
fn surface(connection: Connection) -> (EventQueue<Deaf>, OwnedSurface) {
    let (events, surface) = bare(connection);
    (events, OwnedSurface::new(surface))
}

#[test]
fn a_surface_keeps_its_connection_for_as_long_as_somebody_holds_it() {
    let (compositor, connection) = Compositor::start();
    let (events, surface) = surface(connection);
    let lent = pointer(&surface).expect("a handle");
    drop(events);
    assert!(!is_given_away(lent), "the surface went with the connection");
    assert_eq!(pointer(&surface), Some(lent));
    assert!(surface.display_handle().is_ok());
    assert!(!compositor.is_left(), "the connection closed");

    let connection = surface.backend().upgrade().expect("it is open");
    drop(surface);
    let _ = connection.flush();
    drop(connection);
    assert_eq!(compositor.heard(), [Heard::Gone(0)]);
}

#[test]
fn a_surface_whose_connection_is_gone_lends_nothing() {
    let (compositor, connection) = Compositor::start();
    let (events, surface) = bare(connection);
    drop(events);
    compositor.heard();

    let late = OwnedSurface::new(surface);
    assert!(pointer(&late).is_none());
    assert!(late.display_handle().is_err());
}

#[test]
fn a_window_that_goes_while_its_handles_are_lent_leaves_them_good() {
    let (compositor, connection) = Compositor::start();
    let (events, surface) = surface(connection);
    drop(events);
    let surface = Arc::new(surface);
    let config = AppConfig {
        viewport: Size::new(40.0, 40.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, panel);
    let lender = Arc::downgrade(&surface);
    opened(app.root_surface(), lender);
    app.configure(move |_| {
        let lent = with_window_handles(|handles| {
            let lent = pointer(handles).expect("a handle");
            drop(surface);
            assert_eq!(pointer(handles), Some(lent));
            assert!(handles.display_handle().is_ok());
            assert!(!is_given_away(lent), "the surface went while it was lent");
        });
        assert!(lent.is_ok());
        assert!(with_window_handles(|_| ()).is_err());
    });
    compositor.heard();
}
