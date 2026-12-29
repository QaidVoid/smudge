//! The window's Wayland data devices, for clipboard text and file drags.
//!
//! These events reach the client that owns the focused surface or the surface
//! under a drag. So the devices live on the connection of the windows, with a
//! queue of their own. On winit's display a thread reads the socket and wakes the
//! main loop when that queue has work. The native backend reads its socket itself,
//! and the thread only follows the pipes of drags there.
//! Protocol dispatch does not run app callbacks; the window delivers any drag
//! events after releasing its borrow of this client.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::hash::{BuildHasher, RandomState};
use std::io::ErrorKind;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smudge_core::clipboard::{Clipboard, Reading};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use smudge_core::window::SurfaceId;
use wayland_client::backend::{Backend, WaylandError};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::{
    wl_callback, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
    wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_surface, wl_touch,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1;
use winit::event_loop::OwnedDisplayHandle;

use crate::clipboard::{
    Asked, BestMime, READ_LIMIT as TEXT_LIMIT, READ_TIMEOUT as TEXT_TIMEOUT, SECRET_MIME, Slot,
    TEXT_MIMES, flush_within, offered, read_later, read_to_end_with, serve_as, text_of,
};
use crate::drag_out::DragNews;

mod drag_out;
mod drag_reader;
mod primary;
use drag_out::{Outgoing, Press};
use drag_reader::{Completion, ReadId, Reader, Transfers};
use primary::Primary;

/// The type a file manager offers its file list under.
const URI_LIST_MIME: &str = "text/uri-list";

/// Private text subtype by which the app knows what it copied or drags itself.
const COPY_TAG_PREFIX: &str = "text/x-smudge-selection-";

/// How long a released drag may wait for its file list.
const READ_TIMEOUT: Duration = Duration::from_secs(1);

/// How long the reading thread waits for the window to take the events that are
/// already there, during which it cannot watch the display.
const READ_POLL: Duration = Duration::from_millis(200);

/// The size of each read from the pipe a drop receives its list through.
const READ_CHUNK: usize = 16 * 1024;

/// The most bytes a received list may grow to before it is abandoned.
const READ_LIMIT: usize = 1024 * 1024;

/// The latest supported data device manager, with negotiated drag actions.
const MANAGER_VERSION: u32 = 3;

/// The latest seat version we need, with release for the seat and its inputs.
const SEAT_VERSION: u32 = 5;

/// The app's data-device client. Nothing is bound on other displays.
#[derive(Clone)]
pub(crate) struct WaylandDataDevice(Rc<RefCell<Client>>);

impl WaylandDataDevice {
    /// Opens the device client when the display offers a manager.
    pub(crate) fn open(
        display: OwnedDisplayHandle,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let RawDisplayHandle::Wayland(handle) = display.display_handle().ok()?.as_raw() else {
            return None;
        };
        let foreign = handle.display.as_ptr();
        // SAFETY: Client holds the display until after the reader and all protocol
        // objects are dropped. The foreign backend does not close winit's display.
        let backend = unsafe { Backend::from_foreign_display(foreign.cast()) };
        let connection = Connection::from_backend(backend);
        Self::start(connection, wake, None, Some(display))
    }

    /// Opens the device client on the `connection` of a loop that reads the socket
    /// itself and sleeps until `bell` wakes it.
    pub(crate) fn on(connection: Connection, bell: Waker) -> Option<Self> {
        let ring = bell.clone();
        Self::start(connection, move || ring.wake_by_ref(), Some(bell), None)
    }

    /// Opens the device client on `connection`. The thread follows the socket too,
    /// unless there is a `bell`.
    fn start(
        connection: Connection,
        wake: impl Fn() + Send + Sync + 'static,
        bell: Option<Waker>,
        display: Option<OwnedDisplayHandle>,
    ) -> Option<Self> {
        let (globals, queue) = registry_queue_init::<State>(&connection).ok()?;
        let handle = queue.handle();
        let manager = globals.bind(&handle, 1..=MANAGER_VERSION, ()).ok()?;
        let (transfers, drag_reader) = Transfers::pair().ok()?;
        let mut state = State {
            manager: Some(manager),
            primaries: globals.bind(&handle, 1..=1, ()).ok(),
            transfers: Some(transfers),
            ..State::default()
        };
        let registry = globals.registry();
        for global in globals.contents().clone_list() {
            if global.interface == wl_seat::WlSeat::interface().name {
                state.add_seat(registry, global.name, global.version, &handle);
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let reader = {
            let connection = bell.is_none().then(|| connection.clone());
            let stop = Arc::clone(&stop);
            let thread = std::thread::Builder::new().name("smudge-data-device".into());
            thread.spawn(move || match connection {
                Some(connection) => read_socket(connection, wake, stop, drag_reader),
                None => read_pipes(wake, stop, drag_reader),
            })
        };
        let Ok(reader) = reader else {
            state.release_all();
            let _ = connection.flush();
            return None;
        };
        Some(Self(Rc::new(RefCell::new(Client {
            connection,
            globals,
            queue,
            state,
            bell,
            stop,
            reader: Some(reader),
            _display: display,
        }))))
    }

    /// The optional core clipboard route; the event loop continues to own the
    /// client.
    pub(crate) fn clipboard(&self) -> Box<dyn Clipboard> {
        let held = |slot, selected| CoreClipboard {
            client: Rc::downgrade(&self.0),
            slot,
            selected,
        };
        let keeps = self.0.borrow().state.primaries.is_some();
        let selected = keeps.then(|| Box::new(held(Slot::Selected, None)));
        Box::new(held(Slot::Copied, selected))
    }

    /// Dispatches pending protocol events and consumes the drag events, each
    /// with the surface it is for.
    ///
    /// `target` names the surface that a drag enters and tells whether it wants
    /// the files before the drop. The answer holds for the whole drag, because a
    /// later window can get the address of a closed one.
    pub(crate) fn poll(
        &self,
        target: impl FnMut(&wl_surface::WlSurface) -> (Option<SurfaceId>, bool),
    ) -> Vec<(SurfaceId, InputEvent)> {
        let mut client = self.0.borrow_mut();
        client.dispatch();
        let Client {
            state, connection, ..
        } = &mut *client;
        state.settle_copies();
        state.dispatch_drags(target);
        state.finish_transfers();
        let _ = connection.flush();
        let events = state.events.drain(..);
        events
            .filter_map(|(surface, event)| Some((surface?, event)))
            .collect()
    }

    /// Tells the programs whose files the last [`poll`](Self::poll) dropped that
    /// they arrived, if the surface `is_there`. A program may delete a file that it
    /// believes to have been moved, so one that reached no surface did not arrive.
    pub(crate) fn conclude(&self, mut is_there: impl FnMut(SurfaceId) -> bool) {
        let mut client = self.0.borrow_mut();
        if client.state.dropped.is_empty() {
            return;
        }
        for (surface, offer) in client.state.dropped.drain(..) {
            if offer.version() >= 3 && surface.is_some_and(&mut is_there) {
                offer.finish();
            }
            offer.destroy();
        }
        let _ = client.connection.flush();
    }

    /// Keeps what is over `surface` or was dropped on it from the window that opens
    /// for it next, because the one that it was meant for hides.
    pub(crate) fn forget(&self, surface: SurfaceId) {
        let state = &mut self.0.borrow_mut().state;
        state.forget_drag(surface);
        let drops = state.drops.values_mut().map(|drop| &mut drop.surface);
        let drags = state.seats.values_mut().map(|seat| &mut seat.drag.surface);
        for over in drops.chain(drags) {
            over.take_if(|over| *over == surface);
        }
    }

    /// Lets the clipboard act for the seat whose global is `seat`, as long as it has
    /// the keyboard, while the app handles what somebody pressed there. Without one,
    /// it acts for the seat that typed last.
    pub(crate) fn act_for(&self, seat: Option<u32>) {
        self.0.borrow_mut().state.acting = seat;
    }

    /// Notes that somebody pressed something with a pen on `seat`, whose `serial` lets a
    /// copy count.
    #[cfg(target_os = "linux")]
    pub(crate) fn pressed_by_pen(&self, seat: u32, serial: u32) {
        let mut client = self.0.borrow_mut();
        client.dispatch();
        client.state.serial(seat, serial, false);
    }
}

/// Owns the queue and its reader while the event loop lives.
struct Client {
    /// Shares the connection of the windows.
    connection: Connection,
    /// What the compositor has.
    globals: GlobalList,
    /// Receives our data and input events alongside the queue of the windows.
    queue: EventQueue<State>,
    /// Dispatch state, accessed only on the main thread.
    state: State,
    /// What wakes the loop that reads the socket itself, if there is one. No
    /// thread reads it then.
    bell: Option<Waker>,
    /// Set before joining the thread.
    stop: Arc<AtomicBool>,
    /// Joined before releasing the protocol objects or the display.
    reader: Option<JoinHandle<()>>,
    /// Last field: owns a foreign display until the other fields are dropped.
    _display: Option<OwnedDisplayHandle>,
}

impl Client {
    /// Dispatches the events already read from the display without waiting. The
    /// bell rings for each that anything but the loop reads later.
    fn dispatch(&mut self) -> bool {
        let works = match &self.bell {
            Some(bell) => {
                let mut context = Context::from_waker(bell);
                let done = self
                    .queue
                    .poll_dispatch_pending(&mut context, &mut self.state);
                !matches!(done, Poll::Ready(Err(_)))
            }
            None => self.queue.dispatch_pending(&mut self.state).is_ok(),
        };
        if !works {
            self.state.release_all();
        }
        works
    }

    /// Does what [`dispatch`](Self::dispatch) does while the app waits for an
    /// answer, so the loop that reads the socket cannot do that.
    fn dispatch_waiting(&mut self) -> bool {
        if self.bell.is_some()
            && let Some(guard) = self.queue.prepare_read()
            && has_bytes(&guard.connection_fd())
        {
            match guard.read() {
                Err(WaylandError::Io(error))
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(_) => {
                    self.state.release_all();
                    return false;
                }
                Ok(_) => {}
            }
        }
        self.dispatch()
    }

    /// Asks for the active seat's text in `slot`, without a pipe for our own
    /// selection source.
    fn ask(&mut self, slot: Slot) -> Option<Asked> {
        if !self.dispatch() {
            return None;
        }
        self.state.settle_copies();
        let seat = self.state.focused_seat()?;
        let (reader, writer) = std::io::pipe().ok()?;
        if slot == Slot::Selected {
            if let Some(text) = seat.primary.as_ref()?.receive(writer.as_fd())? {
                return Some(Asked::Own(text));
            }
        } else {
            match seat.paste_request()? {
                PasteRequest::Local(text) => return Some(Asked::Own(text.to_string())),
                PasteRequest::Offer { offer, mime } => offer.receive(mime, writer.as_fd()),
            }
        }
        drop(writer);
        flush_within(&self.connection, TEXT_TIMEOUT).then_some(Asked::Pipe(reader))
    }

    /// Reads the active seat's text. Services requests to our other seats'
    /// clipboard sources while waiting for EOF. Drag events remain queued for the
    /// window to dispatch.
    fn paste(&mut self, slot: Slot) -> Option<String> {
        let deadline = Instant::now() + TEXT_TIMEOUT;
        let reader = match self.ask(slot)? {
            Asked::Own(text) => return Some(text),
            Asked::Pipe(reader) => reader,
        };
        let left = deadline.checked_duration_since(Instant::now())?;
        let dispatch = Some(|| self.dispatch_waiting());
        text_of(read_to_end_with(reader, left, TEXT_LIMIT, dispatch))
    }

    /// Tells the compositor that `text` was selected on the last keyboard seat, and
    /// returns whether that seat may do so. Nothing waits for the compositor.
    fn select(&mut self, text: String) -> bool {
        let queue = self.queue.handle();
        let selected = self.dispatch() && self.state.select(text.into(), &queue);
        let _ = self.connection.flush();
        selected
    }

    /// Publishes fresh text on the last keyboard seat using its latest serial.
    /// Distinguishes an accepted selection from a flush or a late reply.
    /// Cut must leave the editor alone unless copy has been confirmed.
    fn copy(&mut self, text: String, secret: bool) -> bool {
        if !self.dispatch() {
            return false;
        }
        self.state.settle_copies();
        let queue = self.queue.handle();
        let Some(copy) = self.state.begin_copy(text.into(), secret, &queue) else {
            return false;
        };
        self.connection
            .display()
            .sync(&queue, Arc::clone(&copy.barrier));
        let deadline = Instant::now() + TEXT_TIMEOUT;
        let mut synced = false;
        if flush_within(&self.connection, TEXT_TIMEOUT) {
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                if !self.dispatch_waiting() {
                    break;
                }
                if copy.barrier.load(Ordering::Relaxed) {
                    synced = true;
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(4)));
            }
        }
        let copied = self.state.finish_copy(copy, synced);
        let _ = self.connection.flush();
        copied
    }
}

/// Returns whether `socket` has something to read. Reading without that would wait
/// for every other thread that is about to read it.
fn has_bytes(socket: &impl AsFd) -> bool {
    let mut fds = [PollFd::new(socket, PollFlags::IN)];
    poll(&mut fds, Some(&Timespec::default())).is_ok_and(|ready| ready > 0)
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(transfers) = &self.state.transfers {
            transfers.end();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.state.release_all();
        let _ = self.connection.flush();
    }
}

/// The app weakly borrows the window's data devices for text.
struct CoreClipboard {
    /// The device client, which the window owns.
    client: Weak<RefCell<Client>>,
    /// The text that this clipboard holds.
    slot: Slot,
    /// The clipboard of what was selected last, beside that of the copies.
    selected: Option<Box<CoreClipboard>>,
}

impl Clipboard for CoreClipboard {
    fn get(&mut self) -> Option<String> {
        self.client
            .upgrade()?
            .try_borrow_mut()
            .ok()?
            .paste(self.slot)
    }

    fn read(&mut self) -> Reading {
        let client = self.client.upgrade();
        read_later(client.and_then(|client| client.try_borrow_mut().ok()?.ask(self.slot)))
    }

    fn selection(&mut self) -> Option<&mut dyn Clipboard> {
        let selected = self.selected.as_deref_mut()?;
        Some(selected)
    }

    fn set(&mut self, text: String) {
        let _ = self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        self.copy(text, false)
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        self.copy(text, true)
    }

    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.copy(text, true)
    }
}

impl CoreClipboard {
    fn copy(&self, text: String, secret: bool) -> bool {
        self.client.upgrade().is_some_and(|client| {
            client
                .try_borrow_mut()
                .is_ok_and(|mut client| match self.slot {
                    Slot::Copied => client.copy(text, secret),
                    Slot::Selected => client.select(text),
                })
        })
    }
}

/// Follows winit's display and the drag pipes in one reader loop, which sleeps while
/// nothing arrives.
fn read_socket(
    connection: Connection,
    wake: impl Fn() + Send + Sync + 'static,
    stop: Arc<AtomicBool>,
    mut reader: Reader,
) {
    while !stop.load(Ordering::Relaxed) {
        let watch_write = match connection.flush() {
            Ok(()) => false,
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => true,
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                smudge_core::diagnostics::warn(&format!(
                    "the Wayland data-device reader stopped: {error}"
                ));
                break;
            }
        };
        let guard = connection.prepare_read();
        if guard.is_none() {
            wake();
        }
        let ready = match reader.poll(
            guard.as_ref().map(|guard| guard.connection_fd()),
            watch_write,
            guard.is_none().then_some(READ_POLL),
        ) {
            Ok(ready) => ready,
            Err(error) => {
                smudge_core::diagnostics::warn(&format!(
                    "the Wayland data-device reader stopped: {error}"
                ));
                break;
            }
        };
        if ready.transfers {
            wake();
        }
        if ready.display
            && let Some(guard) = guard
        {
            match guard.read() {
                Ok(_) => wake(),
                Err(WaylandError::Io(error))
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
                {
                    wake()
                }
                Err(error) => {
                    smudge_core::diagnostics::warn(&format!(
                        "the Wayland data-device reader stopped: {error}"
                    ));
                    break;
                }
            }
        }
    }
    reader.fail_all();
    drop(reader);
    wake();
}

/// Follows the drag pipes alone, and sleeps while there are none.
fn read_pipes(wake: impl Fn(), stop: Arc<AtomicBool>, mut reader: Reader) {
    while !stop.load(Ordering::Relaxed) {
        match reader.poll(None, false, None) {
            Ok(ready) if ready.transfers => wake(),
            Ok(_) => {}
            Err(error) => {
                smudge_core::diagnostics::warn(&format!(
                    "the Wayland drop reader stopped: {error}"
                ));
                break;
            }
        }
    }
    reader.fail_all();
    drop(reader);
    wake();
}

/// The state the window's data and input devices reach.
#[derive(Default)]
struct State {
    /// The global data device manager, which lives for the session.
    manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    /// What makes the devices for the text that was selected last. Missing where
    /// the compositor does not keep it.
    primaries: Option<ZwpPrimarySelectionDeviceManagerV1>,
    /// Per-seat objects indexed by their registry names.
    seats: BTreeMap<u32, Seat>,
    /// The most recent seat to deliver keyboard focus or a key.
    keyboard_seat: Option<u32>,
    /// The seat of the press that the app handles right now, if it is known.
    acting: Option<u32>,
    /// Drag events wait here until the window is ready to take its input.
    drags: Vec<(u32, wl_data_device::Event)>,
    /// The reader-thread link for URI transfer requests and completions.
    transfers: Option<Transfers>,
    /// A dropped offer stays alive until its asynchronous transfer finishes.
    drops: BTreeMap<ReadId, Dropping>,
    /// The seat displaying the app's one current file hover.
    hover_seat: Option<u32>,
    /// Seats that still have a file drag, least recent pointer activity first.
    hover_order: Vec<u32>,
    /// The surface that shows the hover.
    hover_surface: Option<SurfaceId>,
    /// Drag input for the windows to dispatch outside the queue borrow. What
    /// names no surface was over none of the app's windows.
    events: Vec<(Option<SurfaceId>, InputEvent)>,
    /// The offers whose files were dropped, each with the surface they are for,
    /// until it is known whether that is still there.
    dropped: Vec<(Option<SurfaceId>, wl_data_offer::WlDataOffer)>,
    /// The drag of the app that the compositor runs.
    outgoing: Option<Outgoing>,
    /// What the app has to hear of it.
    news: Vec<DragNews>,
    /// What makes the picture beside the pointer, since the first drag of the app.
    makers: Option<(WlCompositor, WlShm)>,
    /// The reasons to keep a drag in the app that were told.
    excused: Vec<&'static str>,
}

impl State {
    /// Binds each known or newly advertised seat and its data device.
    fn add_seat(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        queue: &QueueHandle<Self>,
    ) {
        let Some(manager) = &self.manager else {
            return;
        };
        self.seats.entry(name).or_insert_with(|| {
            let seat = registry.bind(name, version.min(SEAT_VERSION), queue, name);
            let device = manager.get_data_device(&seat, queue, name);
            let primaries = self.primaries.as_ref();
            let primary = primaries.map(|primaries| Primary::new(primaries, &seat, name, queue));
            Seat {
                primary,
                ..Seat::new(seat, device)
            }
        });
    }

    /// Releases this seat without touching another seat's drag or selection.
    fn remove_seat(&mut self, name: u32) {
        if self.drags_from(name) {
            self.lose_drag();
        }
        if let Some(seat) = self.seats.remove(&name) {
            if let Some(offer) = &seat.drag.offer {
                offer.cancel_read(self.transfers.as_ref());
            }
            seat.release();
        }
        self.drops.retain(|&id, dropping| {
            if dropping.seat == name {
                if let Some(transfers) = &self.transfers {
                    transfers.cancel(id);
                }
                dropping.offer.destroy();
                false
            } else {
                true
            }
        });
        if self.keyboard_seat == Some(name) {
            self.keyboard_seat = None;
        }
        self.forget_hover(name);
        self.restore_hover();
    }

    /// Retires all our objects on shutdown or connection failure.
    fn release_all(&mut self) {
        self.hover_order.clear();
        for name in self.seats.keys().copied().collect::<Vec<_>>() {
            self.remove_seat(name);
        }
        for (_, event) in self.drags.drain(..) {
            if let wl_data_device::Event::Enter {
                id: Some(offer), ..
            } = event
            {
                offer.destroy();
            }
        }
    }

    /// The seat that the clipboard acts for, only while our client still has its
    /// keyboard focus.
    fn focused_seat(&self) -> Option<&Seat> {
        self.seats
            .get(&self.clipboard_seat()?)
            .filter(|seat| seat.focused)
    }

    /// The seat of the press that the app handles, or else the last keyboard seat.
    fn clipboard_seat(&self) -> Option<u32> {
        let has_keys = |name: &u32| self.seats.get(name).is_some_and(|seat| seat.focused);
        self.acting.filter(has_keys).or(self.keyboard_seat)
    }

    /// Records an input serial in event order, including across wraparound.
    fn serial(&mut self, name: u32, serial: u32, keyboard: bool) {
        let Some(seat) = self.seats.get_mut(&name).filter(|seat| seat.focused) else {
            return;
        };
        seat.serial = Some(serial);
        if keyboard {
            self.keyboard_seat = Some(name);
        }
    }

    /// Installs a selection offer and retires whichever offer is superseded.
    fn selection(
        &mut self,
        name: u32,
        mut offer: Option<wl_data_offer::WlDataOffer>,
        tag: Option<&str>,
        retire: impl FnOnce(wl_data_offer::WlDataOffer),
    ) {
        if let Some(seat) = self.seats.get_mut(&name) {
            if offer.is_some()
                && let Some(pending) = &mut seat.pending
                && tag == Some(pending.data.tag.as_str())
            {
                pending.observed = true;
            }
            offer = seat.replace_selection(offer);
        }
        if let Some(offer) = offer {
            retire(offer);
        }
    }

    /// Queues an unconfirmed source without dropping the previous owner.
    fn begin_copy(
        &mut self,
        text: Arc<str>,
        secret: bool,
        queue: &QueueHandle<Self>,
    ) -> Option<PendingCopy> {
        let name = self.clipboard_seat()?;
        let manager = self.manager.as_ref()?;
        let seat = self.seats.get_mut(&name).filter(|seat| seat.focused)?;
        let serial = seat.serial?;
        if seat.pending.is_some() {
            return None;
        }
        let data = CopyText::new(name, text);
        let source = manager.create_data_source(queue, data.clone());
        for mime in offered(secret) {
            source.offer(mime.into());
        }
        source.offer(data.tag.clone());
        seat.device.set_selection(Some(&source), serial);
        let barrier = Arc::new(AtomicBool::new(false));
        seat.pending = Some(PendingSource {
            source: source.clone(),
            data,
            observed: false,
            barrier: Arc::clone(&barrier),
        });
        Some(PendingCopy {
            name,
            source,
            barrier,
        })
    }

    /// Promotes only the echoed source, even if focus moved after acceptance.
    fn finish_copy(&mut self, copy: PendingCopy, synced: bool) -> bool {
        let Some(seat) = self.seats.get_mut(&copy.name) else {
            return false;
        };
        if seat
            .pending
            .as_ref()
            .is_none_or(|pending| pending.source != copy.source)
        {
            return false;
        }
        seat.settle_copy() && synced
    }

    /// Hands `text` to the compositor as what was selected last.
    fn select(&mut self, text: Arc<str>, queue: &QueueHandle<Self>) -> bool {
        let (Some(name), Some(primaries)) = (self.clipboard_seat(), &self.primaries) else {
            return false;
        };
        let seat = self.seats.get_mut(&name).filter(|seat| seat.focused);
        let Some((serial, primary)) = seat.and_then(|seat| seat.serial.zip(seat.primary.as_mut()))
        else {
            return false;
        };
        primary.set(primaries, CopyText::new(name, text), serial, queue);
        true
    }

    /// Revisits outstanding writes when their seat gets an echo or refocuses.
    fn settle_copies(&mut self) {
        for seat in self.seats.values_mut() {
            seat.settle_copy();
        }
    }

    /// Handles queued drags. Starting a receive just hands off a pipe.
    fn dispatch_drags(
        &mut self,
        target: impl FnMut(&wl_surface::WlSurface) -> (Option<SurfaceId>, bool),
    ) {
        self.dispatch_drag_events(target, request_files);
    }

    /// Keeps protocol receive separate from state so headless fixtures can
    /// supply private pipes without a compositor.
    fn dispatch_drag_events(
        &mut self,
        mut target: impl FnMut(&wl_surface::WlSurface) -> (Option<SurfaceId>, bool),
        mut request: impl FnMut(
            &mut Transfers,
            &wl_data_offer::WlDataOffer,
            Option<Instant>,
        ) -> Option<ReadId>,
    ) {
        for (name, event) in std::mem::take(&mut self.drags) {
            let Some(event) = self.carry(name, event, &mut target) else {
                continue;
            };
            let Some(seat) = self.seats.get_mut(&name) else {
                if let wl_data_device::Event::Enter {
                    id: Some(offer), ..
                } = event
                {
                    offer.destroy();
                }
                continue;
            };
            let mut events = Vec::new();
            let dropping = seat.drag.event(
                event,
                &mut target,
                self.transfers.as_mut(),
                &mut request,
                &mut events,
            );
            if let Some((id, offer)) = dropping {
                self.drops.insert(
                    id,
                    Dropping {
                        seat: name,
                        offer,
                        surface: seat.drag.surface,
                        position: seat.drag.position,
                    },
                );
            }
            let surface = seat.drag.surface;
            let dropped = seat.drag.dropped.take();
            self.dropped.extend(dropped.map(|offer| (surface, offer)));
            self.publish_drag_events(name, surface, events);
        }
    }

    /// Delivers any completed reads after queued leave/drop/motion events.
    fn finish_transfers(&mut self) {
        let Some(transfers) = &self.transfers else {
            return;
        };
        let (completed, connected) = transfers.take_ready();
        for completion in completed {
            self.complete_transfer(completion);
        }
        if !connected {
            self.transfers = None;
            for id in self.drops.keys().copied().collect::<Vec<_>>() {
                self.complete_transfer(Completion { id, paths: None });
            }
            for seat in self.seats.values_mut() {
                if let Some(offer) = &mut seat.drag.offer
                    && matches!(offer.paths, DragPaths::Reading(_))
                {
                    offer.paths = DragPaths::Failed;
                }
            }
        }
    }

    /// Applies data only to the matching live offer or pending drop. A drop without
    /// a surface ends like one without files. One that ends without files leaves the
    /// hover alone that a later drag or drop of its seat shows.
    fn complete_transfer(&mut self, completion: Completion) {
        let Completion { id, paths } = completion;
        if let Some(drop) = self.drops.remove(&id) {
            let files = drop.surface.and(paths).unwrap_or_default();
            let files = files.into_iter().map(DroppedFile::from_path).collect();
            let (event, offer) = finish_drop(drop.offer, files, drop.position);
            self.dropped
                .extend(offer.map(|offer| (drop.surface, offer)));
            let hovers = self
                .seats
                .get(&drop.seat)
                .is_some_and(|seat| seat.drag.hover().is_some());
            let mut later = self.drops.range(id..);
            let is_last = !hovers && later.all(|(_, other)| other.seat != drop.seat);
            if is_last || !matches!(event, InputEvent::FileHoverCancelled) {
                self.publish_drag_events(drop.seat, drop.surface, vec![event]);
            }
            return;
        }
        for (&name, seat) in &mut self.seats {
            if let Some(drag) = &mut seat.drag.offer
                && matches!(drag.paths, DragPaths::Reading(active) if active == id)
            {
                let complete = paths.as_ref().is_some_and(|paths| !paths.is_empty());
                drag.paths = paths.map_or(DragPaths::Failed, |paths| {
                    DragPaths::Ready(paths.into_iter().map(DroppedFile::from_path).collect())
                });
                if complete
                    && self.hover_seat == Some(name)
                    && let Some(hover) = seat.drag.hover()
                {
                    let surface = seat.drag.surface;
                    self.publish(surface, hover);
                }
                return;
            }
        }
    }

    /// Reconciles the app's one hover with per-seat drag termination.
    fn publish_drag_events(
        &mut self,
        name: u32,
        surface: Option<SurfaceId>,
        events: Vec<InputEvent>,
    ) {
        for event in events {
            match event {
                InputEvent::FileHovered { .. } => {
                    self.hover_order.retain(|&seat| seat != name);
                    self.hover_order.push(name);
                    self.hover_seat = Some(name);
                }
                InputEvent::FileHoverCancelled => {
                    self.forget_hover(name);
                    continue;
                }
                InputEvent::FileDropped { .. } => {
                    if self
                        .seats
                        .get(&name)
                        .and_then(|seat| seat.drag.hover())
                        .is_none()
                    {
                        self.hover_order.retain(|&seat| seat != name);
                    }
                    self.hover_seat = None;
                }
                _ => {}
            }
            self.publish(surface, event);
        }
        self.restore_hover();
    }

    /// Ends a seat's published hover without clearing one from another seat.
    fn forget_hover(&mut self, name: u32) {
        self.hover_order.retain(|&seat| seat != name);
        if self.hover_seat == Some(name) {
            self.hover_seat = None;
            self.cancel_hover();
        }
    }

    /// Hands a hover or a drop to `surface`, and ends the hover another one
    /// shows.
    fn publish(&mut self, surface: Option<SurfaceId>, event: InputEvent) {
        if self.hover_surface.is_some() && self.hover_surface != surface {
            self.cancel_hover();
        }
        self.hover_surface = surface.filter(|_| matches!(event, InputEvent::FileHovered { .. }));
        self.events.push((surface, event));
    }

    /// Ends the hover on the surface that shows it.
    fn cancel_hover(&mut self) {
        let surface = self.hover_surface.take();
        self.events.push((surface, InputEvent::FileHoverCancelled));
    }

    /// Republishes a surviving drag when the app's one hover was cleared.
    fn restore_hover(&mut self) {
        if self.hover_seat.is_some() {
            return;
        }
        while let Some(&name) = self.hover_order.last() {
            let hover = self
                .seats
                .get(&name)
                .and_then(|seat| Some((seat.drag.surface, seat.drag.hover()?)));
            if let Some((surface, hover)) = hover {
                self.hover_seat = Some(name);
                self.publish(surface, hover);
                return;
            }
            self.hover_order.pop();
        }
    }
}

/// Identifies the request awaiting the compositor's barrier on this queue.
struct PendingCopy {
    /// Seat the copy request used.
    name: u32,
    /// The exact selection source object.
    source: wl_data_source::WlDataSource,
    /// Callback that proves the display processed requests through this copy.
    barrier: Arc<AtomicBool>,
}

/// A live source for which we are still waiting on the confirmation.
struct PendingSource {
    /// Protocol identity, checked against cancellation and copy completion.
    source: wl_data_source::WlDataSource,
    /// Clipboard text and its per-copy routing tag.
    data: CopyText,
    /// Whether the compositor advertised this exact tag as the selection.
    observed: bool,
    /// Original write barrier, or a fresh one after keyboard Enter. A
    /// second focus transition replaces the token, not the pending source.
    barrier: Arc<AtomicBool>,
}

/// User data carried by the selection source on the main queue.
#[derive(Clone)]
struct CopyText {
    /// Registry name of the seat that owns this source.
    seat: u32,
    /// Plain UTF-8 text served under the usual text types and the tag.
    text: Arc<str>,
    /// Opaque per-copy subtype, not derived from the text or a person.
    tag: String,
}

impl CopyText {
    /// Assigns an ephemeral tag distinct from other applications' offers.
    fn new(seat: u32, text: Arc<str>) -> Self {
        let tag = fresh_tag();
        Self { seat, text, tag }
    }
}

/// Returns a type that no other source has.
fn fresh_tag() -> String {
    let hash = RandomState::new();
    format!(
        "{COPY_TAG_PREFIX}{:016x}{:016x}",
        hash.hash_one(0_u8),
        hash.hash_one(1_u8)
    )
}

/// Either our retained text or a transfer requested from a selection offer.
enum PasteRequest<'a> {
    /// No pipe needed to get the current source's text.
    Local(&'a str),
    /// Read the selected type from this offer.
    Offer {
        offer: &'a wl_data_offer::WlDataOffer,
        mime: String,
    },
}

/// The protocol objects and serial state of one seat.
struct Seat {
    /// Receives changing input capabilities.
    seat: wl_seat::WlSeat,
    /// Receives drags and selections for this seat.
    device: wl_data_device::WlDataDevice,
    /// Additional input objects, used only to obtain event serials.
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    /// Whether a surface of this client has keyboard focus.
    focused: bool,
    /// Serial from the latest eligible input event while focused.
    serial: Option<u32>,
    /// Latest selection offer for this seat. Never used without focus.
    selection: Option<wl_data_offer::WlDataOffer>,
    /// Our live copy source and the text that bypasses a round trip on paste.
    source: Option<(wl_data_source::WlDataSource, Arc<str>)>,
    /// A source not yet confirmed as the compositor's current selection.
    pending: Option<PendingSource>,
    /// What was selected last. Missing where the compositor does not keep it.
    primary: Option<Primary>,
    /// Any drag in progress on this seat.
    drag: DragState,
    /// What the pointer holds, with which a drag of the app can begin.
    press: Press,
}

impl Seat {
    /// Initializes a seat with no focus or advertised input capabilities yet.
    fn new(seat: wl_seat::WlSeat, device: wl_data_device::WlDataDevice) -> Self {
        Self {
            seat,
            device,
            keyboard: None,
            pointer: None,
            touch: None,
            focused: false,
            serial: None,
            selection: None,
            source: None,
            pending: None,
            primary: None,
            drag: DragState::default(),
            press: Press::default(),
        }
    }

    /// Settles only an observed or definitively superseded selection source.
    fn settle_copy(&mut self) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        if !pending.observed && (!self.focused || !pending.barrier.load(Ordering::Relaxed)) {
            return false;
        }
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if !pending.observed {
            pending.source.destroy();
            return false;
        }
        if let Some((previous, _)) = self.source.replace((pending.source, pending.data.text)) {
            previous.destroy();
        }
        true
    }

    /// Reads the owned text before considering any compositor offer.
    fn paste_request(&self) -> Option<PasteRequest<'_>> {
        if let Some((_, text)) = &self.source {
            return Some(PasteRequest::Local(text));
        }
        let offer = self.selection.as_ref()?;
        let mime = offer.data::<OfferTypes>()?.text.get()?;
        Some(PasteRequest::Offer { offer, mime })
    }

    /// Replaces the current offer, returning the old object for destruction.
    fn replace_selection(
        &mut self,
        next: Option<wl_data_offer::WlDataOffer>,
    ) -> Option<wl_data_offer::WlDataOffer> {
        std::mem::replace(&mut self.selection, next)
    }

    /// Drops the keyboard and makes its focus and serial unusable.
    fn release_keyboard(&mut self) {
        if let Some(device) = self.keyboard.take().filter(|device| device.version() >= 3) {
            device.release();
        }
        self.lose_focus();
    }

    /// Clears focus and prevents reuse of a serial across a focus change.
    fn lose_focus(&mut self) {
        self.focused = false;
        self.serial = None;
        if let Some(primary) = &mut self.primary {
            primary.offered(None);
        }
    }

    /// Drops the pointer after loss of capability.
    fn release_pointer(&mut self) {
        if let Some(device) = self.pointer.take().filter(|device| device.version() >= 3) {
            device.release();
        }
        self.press = Press::default();
    }

    /// Drops the touch interface after loss of capability.
    fn release_touch(&mut self) {
        if let Some(device) = self.touch.take().filter(|device| device.version() >= 3) {
            device.release();
        }
    }

    /// Releases the seat's child resources before the seat itself.
    fn release(mut self) {
        if let Some(previous) = self.replace_selection(None) {
            previous.destroy();
        }
        if let Some((source, _)) = self.source.take() {
            source.destroy();
        }
        if let Some(pending) = self.pending.take() {
            pending.source.destroy();
        }
        if let Some(drag) = self.drag.offer.take() {
            drag.offer.destroy();
        }
        self.release_keyboard();
        self.release_pointer();
        self.release_touch();
        if let Some(primary) = self.primary.take() {
            primary.release();
        }
        if self.device.version() >= 2 {
            self.device.release();
        }
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == wl_seat::WlSeat::interface().name => {
                state.add_seat(registry, name, version, queue);
            }
            wl_registry::Event::GlobalRemove { name } => state.remove_seat(name),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_data_device_manager::WlDataDeviceManager,
        _: <wl_data_device_manager::WlDataDeviceManager as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The manager has no events.
    }
}

impl Dispatch<wl_seat::WlSeat, u32> for State {
    fn event(
        state: &mut Self,
        proxy: &wl_seat::WlSeat,
        event: wl_seat::Event,
        name: &u32,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let Some(seat) = state.seats.get_mut(name) else {
            return;
        };
        let wl_seat::Event::Capabilities { capabilities } = event else {
            return;
        };
        let caps = wl_seat::Capability::from_bits_truncate(match capabilities {
            WEnum::Value(value) => value.bits(),
            WEnum::Unknown(bits) => bits,
        });
        if caps.contains(wl_seat::Capability::Keyboard) {
            seat.keyboard
                .get_or_insert_with(|| proxy.get_keyboard(queue, *name));
        } else {
            seat.release_keyboard();
        }
        if caps.contains(wl_seat::Capability::Pointer) {
            seat.pointer
                .get_or_insert_with(|| proxy.get_pointer(queue, *name));
        } else {
            seat.release_pointer();
        }
        if caps.contains(wl_seat::Capability::Touch) {
            seat.touch
                .get_or_insert_with(|| proxy.get_touch(queue, *name));
        } else {
            seat.release_touch();
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, u32> for State {
    fn event(
        state: &mut Self,
        proxy: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        name: &u32,
        connection: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if !state
            .seats
            .get(name)
            .is_some_and(|seat| seat.keyboard.as_ref() == Some(proxy))
        {
            return;
        }
        match event {
            wl_keyboard::Event::Keymap { fd, .. } => drop(fd),
            wl_keyboard::Event::Enter { serial, .. } => {
                if let Some(seat) = state.seats.get_mut(name) {
                    seat.focused = true;
                    if let Some(pending) = &mut seat.pending
                        && !pending.observed
                    {
                        let barrier = Arc::new(AtomicBool::new(false));
                        connection.display().sync(queue, Arc::clone(&barrier));
                        pending.barrier = barrier;
                    }
                    state.serial(*name, serial, true);
                }
            }
            wl_keyboard::Event::Key { serial, .. } => state.serial(*name, serial, true),
            wl_keyboard::Event::Leave { .. } => {
                if let Some(seat) = state.seats.get_mut(name) {
                    seat.lose_focus();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, u32> for State {
    fn event(
        state: &mut Self,
        proxy: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .seats
            .get(name)
            .is_some_and(|seat| seat.pointer.as_ref() == Some(proxy))
        {
            return;
        }
        if let Some(seat) = state.seats.get_mut(name) {
            seat.press.follow(&event);
        }
        state.check_drag(*name, &event);
        if let wl_pointer::Event::Button { serial, .. } = event {
            state.serial(*name, serial, false);
        }
    }
}

impl Dispatch<wl_touch::WlTouch, u32> for State {
    fn event(
        state: &mut Self,
        proxy: &wl_touch::WlTouch,
        event: wl_touch::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .seats
            .get(name)
            .is_some_and(|seat| seat.touch.as_ref() == Some(proxy))
        {
            return;
        }
        if let wl_touch::Event::Down { serial, .. } = event {
            state.serial(*name, serial, false);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, CopyText> for State {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        data: &CopyText,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd }
                if TEXT_MIMES.contains(&mime_type.as_str())
                    || mime_type == SECRET_MIME
                    || mime_type == data.tag =>
            {
                serve_as(&mime_type, &data.text, fd);
            }
            wl_data_source::Event::Cancelled => {
                if let Some(seat) = state.seats.get_mut(&data.seat) {
                    if seat
                        .source
                        .as_ref()
                        .is_some_and(|(active, _)| active == source)
                    {
                        seat.source = None;
                    }
                    if seat
                        .pending
                        .as_ref()
                        .is_some_and(|pending| &pending.source == source)
                    {
                        seat.pending = None;
                    }
                }
                source.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        done: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        done.store(true, Ordering::Relaxed);
    }
}

impl Dispatch<wl_data_device::WlDataDevice, u32> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id } => {
                let tag = id
                    .as_ref()
                    .and_then(|offer| offer.data::<OfferTypes>())
                    .and_then(OfferTypes::tag);
                state.selection(*name, id, tag.as_deref(), |offer| offer.destroy());
            }
            wl_data_device::Event::DataOffer { .. } => {}
            drag => state.drags.push((*name, drag)),
        }
    }

    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, OfferTypes::default()),
    ]);
}

/// The URI-list bit and text preference advertised on one offer.
#[derive(Default)]
struct OfferTypes {
    /// Whether the offer carries file paths.
    files: AtomicBool,
    /// Preferred clipboard text MIME name, exactly as advertised.
    text: BestMime,
    /// The opaque core copy tag, if present (never a preferred paste type).
    tag: Mutex<Option<String>>,
}

impl OfferTypes {
    /// Records the MIME as a file list, copy tag or recognized plain text.
    fn advertise(&self, mime: String) {
        if mime == URI_LIST_MIME {
            self.files.store(true, Ordering::Relaxed);
        } else if mime.starts_with(COPY_TAG_PREFIX) {
            *self.tag.lock().unwrap_or_else(PoisonError::into_inner) = Some(mime);
        } else {
            self.text.advertise(&mime);
        }
    }

    /// Returns the independent ownership tag advertised on this offer.
    fn tag(&self) -> Option<String> {
        self.tag
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, OfferTypes> for State {
    fn event(
        _: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        types: &OfferTypes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            types.advertise(mime_type);
        }
    }
}

/// The state of the one optional prefetch for a file drag.
#[derive(Default)]
enum DragPaths {
    /// The app did not request paths during hover yet.
    #[default]
    Unknown,
    /// This specific transfer may complete for hover or for a drop.
    Reading(ReadId),
    /// File paths already available for all later reports.
    Ready(Vec<DroppedFile>),
    /// The transfer failed before drop, which may try again.
    Failed,
}

/// What one drag over the window carries.
struct DragOffer {
    /// The offer the files come over.
    offer: wl_data_offer::WlDataOffer,
    /// The enter serial used to accept the offer.
    serial: u32,
    /// Whether the drag carries a file list.
    files: bool,
    /// Its file list, if the app requested one.
    paths: DragPaths,
}

impl DragOffer {
    /// Retires a pending hover read when its offer is no longer in use.
    fn cancel_read(&self, transfers: Option<&Transfers>) {
        if let (DragPaths::Reading(id), Some(transfers)) = (&self.paths, transfers) {
            transfers.cancel(*id);
        }
    }
}

/// A drop awaiting its file list after its seat's live drag was detached.
struct Dropping {
    /// The surface the drop is for, which may have closed since.
    surface: Option<SurfaceId>,
    /// The seat the drop came from.
    seat: u32,
    /// The offer is held through the final receive and finish request.
    offer: wl_data_offer::WlDataOffer,
    /// The last position reported before the drop.
    position: Point,
}

/// The drag and pointer position on one seat.
#[derive(Default)]
struct DragState {
    /// The surface the drag last entered.
    surface: Option<SurfaceId>,
    /// The drag offer over the window, if any.
    offer: Option<DragOffer>,
    /// The pointer position in the window.
    position: Point,
    /// The offer of a drop whose files were known before it, until the state takes
    /// it.
    dropped: Option<wl_data_offer::WlDataOffer>,
}

impl DragState {
    /// Reports the current hover and the paths already available (if any).
    fn hover(&self) -> Option<InputEvent> {
        let offer = self.offer.as_ref().filter(|offer| offer.files)?;
        let paths = match &offer.paths {
            DragPaths::Ready(paths) => paths.clone(),
            _ => Vec::new(),
        };
        Some(InputEvent::FileHovered {
            files: paths,
            position: self.position,
        })
    }

    /// Starts a file hover. Path prefetch is opt-in by the mounted handlers.
    fn enter(
        &mut self,
        mut drag: DragOffer,
        wants_hover: bool,
        mut transfers: Option<&mut Transfers>,
        request: &mut impl FnMut(
            &mut Transfers,
            &wl_data_offer::WlDataOffer,
            Option<Instant>,
        ) -> Option<ReadId>,
        events: &mut Vec<InputEvent>,
    ) {
        self.leave(transfers.as_deref(), events);
        if drag.files {
            drag.offer.accept(drag.serial, Some(URI_LIST_MIME.into()));
            if drag.offer.version() >= 3 {
                drag.offer.set_actions(
                    wl_data_device_manager::DndAction::Copy,
                    wl_data_device_manager::DndAction::Copy,
                );
            }
            if wants_hover
                && let Some(id) = transfers
                    .as_mut()
                    .and_then(|link| request(link, &drag.offer, None))
            {
                drag.paths = DragPaths::Reading(id);
            }
        }
        self.offer = Some(drag);
        events.extend(self.hover());
    }

    /// Ends a hover and stops its read before destroying the offer.
    fn leave(&mut self, transfers: Option<&Transfers>, events: &mut Vec<InputEvent>) {
        if let Some(drag) = self.offer.take() {
            drag.cancel_read(transfers);
            drag.offer.destroy();
            if drag.files {
                events.push(InputEvent::FileHoverCancelled);
            }
        }
    }

    /// Updates a drag without waiting for an incomplete transfer.
    fn event(
        &mut self,
        event: wl_data_device::Event,
        target: &mut impl FnMut(&wl_surface::WlSurface) -> (Option<SurfaceId>, bool),
        transfers: Option<&mut Transfers>,
        request: &mut impl FnMut(
            &mut Transfers,
            &wl_data_offer::WlDataOffer,
            Option<Instant>,
        ) -> Option<ReadId>,
        events: &mut Vec<InputEvent>,
    ) -> Option<(ReadId, wl_data_offer::WlDataOffer)> {
        match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                let (surface, wants_hover) = target(&surface);
                self.surface = surface;
                self.position = Point {
                    x: x as f32,
                    y: y as f32,
                };
                if let Some(offer) = id {
                    let files = offer
                        .data::<OfferTypes>()
                        .is_some_and(|types| types.files.load(Ordering::Relaxed));
                    self.enter(
                        DragOffer {
                            offer,
                            serial,
                            files,
                            paths: DragPaths::Unknown,
                        },
                        wants_hover,
                        transfers,
                        request,
                        events,
                    );
                } else {
                    self.leave(transfers.as_deref(), events);
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                self.position = Point {
                    x: x as f32,
                    y: y as f32,
                };
                events.extend(self.hover());
            }
            wl_data_device::Event::Leave => self.leave(transfers.as_deref(), events),
            wl_data_device::Event::Drop => {
                let drag = self.offer.take()?;
                if !drag.files {
                    drag.offer.destroy();
                } else {
                    let deadline = Instant::now() + READ_TIMEOUT;
                    match drag.paths {
                        DragPaths::Ready(paths) => {
                            let (event, offer) = finish_drop(drag.offer, paths, self.position);
                            events.push(event);
                            self.dropped = offer;
                        }
                        DragPaths::Reading(id) => {
                            if let Some(link) = transfers {
                                link.finish_by(id, deadline);
                            }
                            return Some((id, drag.offer));
                        }
                        DragPaths::Unknown | DragPaths::Failed => {
                            if let Some(id) = transfers
                                .and_then(|link| request(link, &drag.offer, Some(deadline)))
                            {
                                return Some((id, drag.offer));
                            }
                            events.push(finish_drop(drag.offer, Vec::new(), self.position).0);
                        }
                    }
                }
            }
            _ => {}
        }
        None
    }
}

/// Issues a Wayland receive and gives the reader thread the other pipe end.
fn request_files(
    transfers: &mut Transfers,
    offer: &wl_data_offer::WlDataOffer,
    deadline: Option<Instant>,
) -> Option<ReadId> {
    let (reader, writer) = std::io::pipe().ok()?;
    let id = transfers.read(reader, deadline)?;
    offer.receive(URI_LIST_MIME.into(), writer.as_fd());
    Some(id)
}

/// Returns what the surface hears of a drop, and the offer when it has files, so it
/// can be concluded. An offer without files is destroyed.
fn finish_drop(
    offer: wl_data_offer::WlDataOffer,
    files: Vec<DroppedFile>,
    position: Point,
) -> (InputEvent, Option<wl_data_offer::WlDataOffer>) {
    if files.is_empty() {
        offer.destroy();
        return (InputEvent::FileHoverCancelled, None);
    }
    (InputEvent::FileDropped { files, position }, Some(offer))
}

/// Parses the paths of a `text/uri-list`, the type a file manager offers.
///
/// Every line is one URI. Lines that name no `file` URI, that name a file
/// on another host, or that start with a comment mark yield nothing, and
/// the percent escapes of the rest are decoded. A path containing a NUL
/// byte yields nothing. A line that ends in a carriage return keeps its
/// paths, which is the form the protocol writes.
fn paths_from_uri_list(list: &[u8]) -> Vec<PathBuf> {
    list.split(|&byte| byte == b'\n')
        .filter_map(|mut uri| {
            while let Some(line) = uri.strip_suffix(b"\r") {
                uri = line;
            }
            if uri.is_empty() || uri.starts_with(b"#") {
                return None;
            }
            let rest = uri.strip_prefix(b"file://")?;
            // A URI with no authority names a file of this machine, and so
            // does one whose authority is exactly `localhost`. An authority
            // of another machine names a file this app cannot open.
            let path = match rest.strip_prefix(b"localhost") {
                Some(path) if path.starts_with(b"/") => path,
                None if rest.starts_with(b"/") => rest,
                _ => return None,
            };
            let path = percent_decode(path);
            if path.contains(&0) {
                return None;
            }
            Some(PathBuf::from(OsString::from_vec(path)))
        })
        .collect()
}

/// Decodes the percent escapes of a URI into bytes.
///
/// A byte sequence that is not a valid escape stays as it is, so a list
/// that is not quite a list still yields what it can.
fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    decoded
}

#[path = "wayland_data_device_tests.rs"]
#[cfg(test)]
mod wayland_tests;
