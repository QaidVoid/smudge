//! A clipboard client for Wayland compositors that offer a data-control
//! protocol.
//!
//! The client opens its own connection to the compositor and binds
//! `ext_data_control_manager_v1` when the compositor offers it, or the older
//! `zwlr_data_control_manager_v1` otherwise. Both let a client read and set
//! the selection without a focused window, so a copy stays on the clipboard
//! after the window loses focus, for as long as the clipboard lives.
//!
//! A dispatch thread follows the selection on every seat and serves the
//! text this clipboard copied. A copy sets the selection on every seat. A
//! paste reads the first seat that has a selection, which is the only seat
//! on a single-seat desktop.

use std::io::{ErrorKind, PipeReader, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use smudge_core::clipboard::{Clipboard, CopiedImage, PastedImage, Reading};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_callback, wl_registry, wl_seat};
use wayland_client::{
    Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle, event_created_child,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
    ext_data_control_source_v1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1, zwlr_data_control_manager_v1, zwlr_data_control_offer_v1,
    zwlr_data_control_source_v1,
};

use crate::exchange::{
    Content, IMAGE_STALL, IMAGE_TIMEOUT, LATER_TIMEOUT, READ_LIMIT, READ_TIMEOUT, SEND_STALL,
    TEXT_MIMES, text_of,
};

/// The size of each read from the pipe a paste receives its text through.
const READ_CHUNK: usize = 16 * 1024;

/// How long the dispatch thread waits for the compositor to read the
/// requests it could not take yet before the connection counts as failed.
const CONNECTION_STALL: Duration = Duration::from_secs(5);

/// How long the end of a clipboard waits for programs that still read from it.
const LAST_SENDS: Duration = Duration::from_secs(2);

/// How long a flush pauses when the socket had room and still took nothing,
/// so a connection whose full-socket error never clears is not polled in a
/// busy loop until its deadline.
const FLUSH_PAUSE: Duration = Duration::from_millis(10);

/// The highest `wl_seat` version the client binds, the first with `release`.
const SEAT_VERSION: u32 = 5;

/// How many types of images are kept of an offer, and how long their names may be.
const IMAGES: usize = 32;
const LONGEST_NAME: usize = 256;

/// Which of the two copies of a session a clipboard holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Slot {
    /// What was copied last.
    Copied,
    /// What was selected last, which a middle click pastes.
    Selected,
}

/// The clipboard of a Wayland session, reached through a data-control
/// protocol.
pub(crate) struct WaylandClipboard {
    /// The connection, shared by the clipboards of both texts.
    link: Rc<Link>,
    /// The text that this clipboard holds.
    slot: Slot,
    /// The clipboard of what was selected last, beside that of the copies.
    selected: Option<Box<WaylandClipboard>>,
}

/// The connection of a clipboard to its compositor.
///
/// Dropping it stops its dispatch thread and closes its connection, which
/// clears a selection this clipboard still owns.
struct Link {
    /// The clipboard's own connection to the compositor.
    connection: Connection,
    /// The handle of the queue the dispatch thread reads.
    queue: QueueHandle<State>,
    /// The bound data-control manager, bound once. Compositors keep this
    /// global for the whole session, so its removal is not handled.
    manager: Manager,
    /// The seats, shared with the dispatch thread.
    seats: Arc<Mutex<Vec<Seat>>>,
    /// Whether the dispatch thread still runs. Once it stops, nothing reads
    /// the compositor's events, so copy and paste give up at once.
    alive: Arc<AtomicBool>,
}

impl WaylandClipboard {
    /// Connects to the compositor named by the environment and starts the
    /// dispatch thread.
    ///
    /// Returns `None` when there is no Wayland compositor to connect to, when
    /// it offers no data-control manager, or when the connection fails while
    /// it is set up.
    pub(crate) fn new() -> Option<WaylandClipboard> {
        let connection = Connection::connect_to_env().ok()?;
        let (globals, mut event_queue) = registry_queue_init::<State>(&connection).ok()?;
        let queue = event_queue.handle();
        let manager = match globals.bind(&queue, 1..=1, ()) {
            Ok(manager) => Manager::Ext(manager),
            Err(_) => Manager::Wlr(globals.bind(&queue, 1..=2, ()).ok()?),
        };
        let seats = Arc::new(Mutex::new(Vec::new()));
        let mut state = State {
            manager: manager.clone(),
            seats: Arc::clone(&seats),
            stopped: false,
        };
        for global in globals.contents().clone_list() {
            if global.interface == wl_seat::WlSeat::interface().name {
                state.add_seat(globals.registry(), global.name, global.version, &queue);
            }
        }
        event_queue.roundtrip(&mut state).ok()?;
        let alive = Arc::new(AtomicBool::new(true));
        std::thread::Builder::new()
            .name("smudge-clipboard".into())
            .spawn({
                let connection = connection.clone();
                let alive = Arc::clone(&alive);
                move || {
                    dispatch(&connection, event_queue, state);
                    alive.store(false, Ordering::Release);
                }
            })
            .ok()?;
        let link = Rc::new(Link {
            connection,
            queue,
            manager,
            seats,
            alive,
        });
        let selected = WaylandClipboard {
            link: Rc::clone(&link),
            slot: Slot::Selected,
            selected: None,
        };
        Some(WaylandClipboard {
            link,
            slot: Slot::Copied,
            selected: Some(Box::new(selected)),
        })
    }
}

impl WaylandClipboard {
    /// Asks for the content of the first seat that has some, in the type that `pick`
    /// finds in its offer. What the app itself has goes through `own`.
    fn ask<T>(
        &self,
        own: impl FnOnce(&Content) -> Option<T>,
        pick: impl FnOnce(&BestMime) -> Option<String>,
    ) -> Option<Asked<T>> {
        if !self.link.alive.load(Ordering::Acquire) {
            return None;
        }
        let reader = {
            let seats = lock(&self.link.seats);
            let mut held = seats.iter().map(|seat| seat.held(self.slot));
            let held = held.find(|held| held.source.is_some() || held.offer.is_some())?;
            if let Some(source) = &held.source {
                return own(source.content()?).map(Asked::Own);
            }
            let offer = held.offer.as_ref()?;
            let mime = pick(offer.types()?)?;
            let (reader, writer) = std::io::pipe().ok()?;
            offer.receive(&mime, &writer);
            reader
        };
        // The request carries its own duplicate of the write end, so with
        // ours dropped the pipe ends when the copying application closes its
        // copy.
        flush_within(&self.link.connection, READ_TIMEOUT).then_some(Asked::Pipe(reader))
    }
}

/// The answer to a paste.
pub(crate) enum Asked<T = String> {
    /// What this app copied.
    Own(T),
    /// The pipe that another program writes its content into.
    Pipe(PipeReader),
}

/// Follows the pipe of a paste in a thread of its own, so the app goes on.
pub(crate) fn read_later(asked: Option<Asked>) -> Reading {
    follow(asked, |pipe| {
        text_of(read_to_end(pipe, LATER_TIMEOUT, READ_LIMIT))
    })
}

/// Does that with the pipe of an image.
pub(crate) fn read_image_later(asked: Option<Asked<PastedImage>>) -> Reading<PastedImage> {
    follow(asked, |pipe| {
        let (never, limit) = (None::<fn() -> bool>, READ_LIMIT);
        let bytes = read_to_end_with(pipe, IMAGE_TIMEOUT, IMAGE_STALL, limit, never)?;
        (!bytes.is_empty()).then_some(PastedImage::Encoded(bytes))
    })
}

fn follow<T: Send + 'static>(
    asked: Option<Asked<T>>,
    read: impl FnOnce(PipeReader) -> Option<T> + Send + 'static,
) -> Reading<T> {
    let pipe = match asked {
        None => return Reading::Done(None),
        Some(Asked::Own(own)) => return Reading::Done(Some(own)),
        Some(Asked::Pipe(pipe)) => pipe,
    };
    Reading::Waits(Box::new(move |answer| {
        let sender = answer.clone();
        let thread = std::thread::Builder::new().name("smudge-paste".into());
        let reads = thread.spawn(move || {
            let _ = sender.send(read(pipe));
        });
        if reads.is_err() {
            let _ = answer.send(None);
        }
    }))
}

impl Clipboard for WaylandClipboard {
    fn get(&mut self) -> Option<String> {
        let deadline = Instant::now() + READ_TIMEOUT;
        match self.ask_text()? {
            Asked::Own(text) => Some(text),
            Asked::Pipe(pipe) => {
                let left = deadline.checked_duration_since(Instant::now())?;
                text_of(read_to_end(pipe, left, READ_LIMIT))
            }
        }
    }

    fn read(&mut self) -> Reading {
        read_later(self.ask_text())
    }

    fn try_set_image(&mut self, copy: CopiedImage) -> bool {
        self.slot == Slot::Copied && self.copy(Content::image(copy))
    }

    fn read_image(&mut self, types: &'static [&'static str]) -> Reading<PastedImage> {
        if self.slot == Slot::Selected {
            return Reading::Done(None);
        }
        read_image_later(self.ask(Content::own_image, |offered| offered.image(types)))
    }

    fn selection(&mut self) -> Option<&mut dyn Clipboard> {
        let selected = self.selected.as_deref_mut()?;
        lock(&self.link.seats)
            .iter()
            .any(|seat| seat.keeps_selected)
            .then_some(selected as &mut dyn Clipboard)
    }

    fn set(&mut self, text: String) {
        self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        self.copy(Content::text(text, false))
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        self.copy(Content::text(text, true))
    }

    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.copy(Content::text(text, true))
    }
}

impl WaylandClipboard {
    /// Asks for the text.
    fn ask_text(&self) -> Option<Asked> {
        self.ask(|own| own.own_text().map(String::from), BestMime::get)
    }

    /// Makes `content` the selection of every seat, and returns whether the
    /// compositor was told in time.
    fn copy(&mut self, content: Arc<Content>) -> bool {
        let link = &self.link;
        if !link.alive.load(Ordering::Acquire) {
            return false;
        }
        let mut seats = lock(&link.seats);
        if seats.is_empty() {
            return false;
        }
        for seat in seats.iter_mut() {
            let source = link
                .manager
                .create_source(Arc::clone(&content), &link.queue);
            seat.device.set_selection(&source, self.slot);
            if let Some(previous) = seat.held_mut(self.slot).source.replace(source) {
                previous.destroy();
            }
        }
        drop(seats);
        flush_within(&link.connection, READ_TIMEOUT)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        finish_sends();
        // The dispatch thread blocks until an event arrives, so the
        // compositor's answer to this sync is what wakes it to stop. A
        // compositor that never answers leaves the thread blocked, which
        // costs nothing in practice: the clipboard lives as long as its
        // window, and the process ends soon after.
        self.connection.display().sync(&self.queue, ());
        let _ = self.connection.flush();
    }
}

/// Dispatches the clipboard's events until the clipboard is dropped or the
/// connection fails.
fn dispatch(connection: &Connection, mut queue: EventQueue<State>, mut state: State) {
    while !state.stopped {
        match queue.blocking_dispatch(&mut state) {
            Ok(_) => {}
            // The compositor has not yet read the requests already sent, so
            // the flush that starts every dispatch could not write more.
            Err(DispatchError::Backend(WaylandError::Io(error)))
                if error.kind() == ErrorKind::WouldBlock =>
            {
                if !flush_within(connection, CONNECTION_STALL) {
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

/// Flushes the requests sent on `connection`, waiting for the compositor to
/// read them while its socket is full, and returns whether all of them were
/// sent within `timeout`.
///
/// Some versions of the system library turn a full socket into a fatal
/// error that keeps reporting itself as a full socket, so a flush that
/// still cannot write after `timeout` counts as a failed connection.
pub(crate) fn flush_within(connection: &Connection, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let mut had_room = false;
    loop {
        match connection.flush() {
            Ok(()) => return true,
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            Err(_) => return false,
        }
        if had_room {
            std::thread::sleep(FLUSH_PAUSE);
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        let Ok(left) = Timespec::try_from(left) else {
            return false;
        };
        let backend = connection.backend();
        let fd = backend.poll_fd();
        let mut fds = [PollFd::new(&fd, PollFlags::OUT)];
        match poll(&mut fds, Some(&left)) {
            Ok(0) => return false,
            Ok(_) => had_room = true,
            Err(Errno::INTR) => had_room = false,
            Err(_) => return false,
        }
    }
}

/// Reads `pipe` until the writer closes it.
///
/// Returns `None` when the writer neither finishes nor closes the pipe
/// within `timeout`, when it writes nothing for [`READ_TIMEOUT`], or when
/// reading fails.
fn read_to_end(pipe: PipeReader, timeout: Duration, limit: usize) -> Option<Vec<u8>> {
    read_to_end_with(pipe, timeout, READ_TIMEOUT, limit, None::<fn() -> bool>)
}

/// Allows the window's data-device queue to dispatch source work during a read.
/// A text offer on one seat can relay the same application's source on another. Without
/// that a writer that sends nothing for `stall` ends the read.
pub(crate) fn read_to_end_with(
    mut pipe: PipeReader,
    timeout: Duration,
    stall: Duration,
    limit: usize,
    mut dispatch: Option<impl FnMut() -> bool>,
) -> Option<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let mut chunk = [0; READ_CHUNK];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let left = if let Some(dispatch) = &mut dispatch {
            if !dispatch() {
                return None;
            }
            deadline
                .checked_duration_since(Instant::now())?
                .min(Duration::from_millis(10))
        } else {
            left.min(stall)
        };
        let left = Timespec::try_from(left).ok()?;
        let mut fds = [PollFd::new(&pipe, PollFlags::IN)];
        match poll(&mut fds, Some(&left)) {
            Ok(0) if dispatch.is_some() => continue,
            Ok(0) => return None,
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(_) => return None,
        }
        match pipe.read(&mut chunk) {
            Ok(0) => return Some(bytes),
            Ok(read) if read <= limit.saturating_sub(bytes.len()) => {
                bytes.extend_from_slice(&chunk[..read]);
            }
            Ok(_) => return None,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// [Serves](serve) what `content` holds under the type `mime`. An image is encoded there
/// too, and the reader gets nothing of it before all of it is there.
pub(crate) fn serve_as(mime: String, content: &Arc<Content>, fd: OwnedFd) {
    let content = Arc::clone(content);
    send_with(fd, move || content.bytes(&mime));
}

/// Writes `bytes` to `fd` on a thread of its own, then closes it.
///
/// A reader that is slow stalls only that thread, not the dispatch thread,
/// and one that stops reading ends it after [`SEND_STALL`]. See
/// [`write_within`].
pub(crate) fn serve(bytes: Arc<[u8]>, fd: OwnedFd) {
    send_with(fd, move || Some(bytes));
}

/// How many threads still write, and what tells that one is done.
static SENDS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// Counts as one of [`SENDS`] as long as it lives.
struct Sending;

impl Sending {
    fn new() -> Sending {
        *lock(&SENDS.0) += 1;
        Sending
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        *lock(&SENDS.0) -= 1;
        SENDS.1.notify_all();
    }
}

fn send_with(fd: OwnedFd, bytes: impl FnOnce() -> Option<Arc<[u8]>> + Send + 'static) {
    let counts = Sending::new();
    let _ = std::thread::Builder::new()
        .name("smudge-clipboard-send".into())
        .spawn(move || {
            if let Some(bytes) = bytes() {
                write_within(&fd, &bytes, SEND_STALL);
            }
            drop(fd);
            drop(counts);
        });
}

/// Waits until the programs that paste from the app have all that they asked for, at most
/// for [`LAST_SENDS`]. The end of the process would cut off the rest, which they cannot
/// tell from the end of the content.
pub(crate) fn finish_sends() {
    let sends = lock(&SENDS.0);
    let _ = SENDS
        .1
        .wait_timeout_while(sends, LAST_SENDS, |sends| *sends > 0);
}

/// Writes all of `bytes` to `fd`, waiting at most `stall` at a time for the
/// reader to make room, and returns whether everything was written.
///
/// The pasting application creates the pipe and picks its flags, and some
/// make the write end non-blocking, so `fd` is switched to non-blocking
/// writes either way and waits for room through `poll`.
fn write_within(fd: &OwnedFd, mut bytes: &[u8], stall: Duration) -> bool {
    if rustix::io::ioctl_fionbio(fd, true).is_err() {
        return false;
    }
    let mut deadline = Instant::now() + stall;
    while !bytes.is_empty() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        let Ok(left) = Timespec::try_from(left) else {
            return false;
        };
        let mut fds = [PollFd::new(fd, PollFlags::OUT)];
        match poll(&mut fds, Some(&left)) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(_) => return false,
        }
        match rustix::io::write(fd, bytes) {
            Ok(written) if written > 0 => {
                bytes = &bytes[written..];
                deadline = Instant::now() + stall;
            }
            Ok(_) | Err(Errno::AGAIN | Errno::INTR) => {}
            Err(_) => return false,
        }
    }
    true
}

/// The best text type an offer advertised so far and its types of images, the
/// user data of every offer.
///
/// It holds the types exactly as the offer spelled them, because the copying
/// application may compare the type a paste asks for byte by byte against the
/// ones it advertised.
#[derive(Default)]
pub(crate) struct BestMime {
    /// The text type with its rank in [`TEXT_MIMES`].
    text: Mutex<Option<(usize, String)>>,
    images: Mutex<Vec<String>>,
}

impl BestMime {
    /// Returns a record of an offer that advertised no type yet.
    fn new() -> BestMime {
        BestMime::default()
    }

    /// Records that the offer advertised `mime`.
    pub(crate) fn advertise(&self, mime: &str) {
        let Some(rank) = TEXT_MIMES
            .iter()
            .position(|text| text.eq_ignore_ascii_case(mime))
        else {
            let is_image = mime.get(..6);
            let is_image = is_image.is_some_and(|start| start.eq_ignore_ascii_case("image/"));
            let mut images = lock(&self.images);
            if is_image && mime.len() <= LONGEST_NAME && images.len() < IMAGES {
                images.push(mime.to_owned());
            }
            return;
        };
        let mut best = lock(&self.text);
        if best.as_ref().is_none_or(|(kept, _)| rank < *kept) {
            *best = Some((rank, mime.to_owned()));
        }
    }

    /// Returns the best text type advertised, spelled as the offer spelled
    /// it, or `None` when the offer advertised no text type.
    pub(crate) fn get(&self) -> Option<String> {
        lock(&self.text).as_ref().map(|(_, mime)| mime.clone())
    }

    /// Returns the first of `types` that is an advertised type of an image, spelled as the
    /// offer spelled it.
    pub(crate) fn image(&self, types: &[&str]) -> Option<String> {
        let images = lock(&self.images);
        let mut found = types
            .iter()
            .filter_map(|wanted| images.iter().find(|one| one.eq_ignore_ascii_case(wanted)));
        found.next().cloned()
    }
}

/// Locks `mutex`, carrying on past a poisoned lock.
///
/// Nothing panics while it holds one of the clipboard's locks, so the data
/// behind a poisoned lock is still whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One seat and its selections.
struct Seat {
    /// The registry name of the seat's global, which its removal refers to.
    name: u32,
    /// The seat.
    seat: wl_seat::WlSeat,
    /// The seat's data-control device.
    device: Device,
    /// What was copied last.
    copied: Held,
    /// What was selected last.
    selected: Held,
    /// Whether the compositor said what was selected last, which it does at the
    /// start if it keeps that.
    keeps_selected: bool,
}

/// One selection of a seat.
#[derive(Default)]
struct Held {
    /// The seat's current selection, when it has one.
    offer: Option<Offer>,
    /// The source this clipboard set as the seat's selection, while it is.
    source: Option<Source>,
}

impl Seat {
    /// Returns the selection that `slot` names.
    fn held(&self, slot: Slot) -> &Held {
        match slot {
            Slot::Copied => &self.copied,
            Slot::Selected => &self.selected,
        }
    }

    /// Returns the selection that `slot` names, to change it.
    fn held_mut(&mut self, slot: Slot) -> &mut Held {
        match slot {
            Slot::Copied => &mut self.copied,
            Slot::Selected => &mut self.selected,
        }
    }

    /// Destroys the seat's protocol objects.
    fn destroy(self) {
        self.device.destroy();
        for held in [self.copied, self.selected] {
            if let Some(offer) = held.offer {
                offer.destroy();
            }
            if let Some(source) = held.source {
                source.destroy();
            }
        }
        if self.seat.version() >= SEAT_VERSION {
            self.seat.release();
        }
    }
}

/// The dispatch thread's state.
struct State {
    /// The bound data-control manager, for the devices of new seats.
    manager: Manager,
    /// The seats, shared with the clipboard.
    seats: Arc<Mutex<Vec<Seat>>>,
    /// Whether the clipboard was dropped, which stops the dispatch thread.
    stopped: bool,
}

impl State {
    /// Binds the seat global `name` and gets its data-control device.
    fn add_seat(
        &self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        queue: &QueueHandle<State>,
    ) {
        let seat: wl_seat::WlSeat = registry.bind(name, version.min(SEAT_VERSION), queue, ());
        let device = self.manager.get_device(&seat, name, queue);
        lock(&self.seats).push(Seat {
            name,
            seat,
            device,
            copied: Held::default(),
            selected: Held::default(),
            keeps_selected: false,
        });
    }

    /// Forgets the seat whose global is `name`, if there is one.
    fn remove_seat(&self, name: u32) {
        let mut seats = lock(&self.seats);
        if let Some(index) = seats.iter().position(|seat| seat.name == name) {
            seats.swap_remove(index).destroy();
        }
    }

    /// Records `offer` as what `slot` names of the seat whose global is `name`.
    fn selection(&self, name: u32, slot: Slot, offer: Option<Offer>) {
        let mut seats = lock(&self.seats);
        match seats.iter_mut().find(|seat| seat.name == name) {
            Some(seat) => {
                seat.keeps_selected |= slot == Slot::Selected;
                if let Some(previous) = std::mem::replace(&mut seat.held_mut(slot).offer, offer) {
                    previous.destroy();
                }
            }
            None => {
                if let Some(offer) = offer {
                    offer.destroy();
                }
            }
        }
    }

    /// Destroys `source`, which another selection replaced, and drops its
    /// text.
    fn cancelled(&self, source: Source) {
        for seat in lock(&self.seats).iter_mut() {
            for held in [&mut seat.copied, &mut seat.selected] {
                if held.source.as_ref() == Some(&source) {
                    held.source = None;
                }
            }
        }
        source.destroy();
    }
}

/// The data-control manager the compositor offers.
#[derive(Clone)]
enum Manager {
    /// The standard `ext-data-control-v1` manager.
    Ext(ext_data_control_manager_v1::ExtDataControlManagerV1),
    /// The older `wlr-data-control-unstable-v1` manager.
    Wlr(zwlr_data_control_manager_v1::ZwlrDataControlManagerV1),
}

impl Manager {
    /// Gets the data-control device of `seat`, whose global is `name`.
    fn get_device(&self, seat: &wl_seat::WlSeat, name: u32, queue: &QueueHandle<State>) -> Device {
        match self {
            Manager::Ext(manager) => Device::Ext(manager.get_data_device(seat, queue, name)),
            Manager::Wlr(manager) => Device::Wlr(manager.get_data_device(seat, queue, name)),
        }
    }

    /// Creates a source that serves `content` under each of its types.
    fn create_source(&self, content: Arc<Content>, queue: &QueueHandle<State>) -> Source {
        let types = content.types();
        let source = match self {
            Manager::Ext(manager) => Source::Ext(manager.create_data_source(queue, content)),
            Manager::Wlr(manager) => Source::Wlr(manager.create_data_source(queue, content)),
        };
        for mime in types {
            match &source {
                Source::Ext(source) => source.offer(mime.into()),
                Source::Wlr(source) => source.offer(mime.into()),
            }
        }
        source
    }
}

/// A seat's data-control device.
enum Device {
    /// A device of the `ext` protocol.
    Ext(ext_data_control_device_v1::ExtDataControlDeviceV1),
    /// A device of the `wlr` protocol.
    Wlr(zwlr_data_control_device_v1::ZwlrDataControlDeviceV1),
}

impl Device {
    /// Makes `source` the selection of the seat that `slot` names.
    fn set_selection(&self, source: &Source, slot: Slot) {
        match (self, source, slot) {
            (Device::Ext(device), Source::Ext(source), Slot::Copied) => {
                device.set_selection(Some(source));
            }
            (Device::Ext(device), Source::Ext(source), Slot::Selected) => {
                device.set_primary_selection(Some(source));
            }
            (Device::Wlr(device), Source::Wlr(source), Slot::Copied) => {
                device.set_selection(Some(source));
            }
            (Device::Wlr(device), Source::Wlr(source), Slot::Selected) => {
                device.set_primary_selection(Some(source));
            }
            _ => {}
        }
    }

    /// Destroys the device.
    fn destroy(&self) {
        match self {
            Device::Ext(device) => device.destroy(),
            Device::Wlr(device) => device.destroy(),
        }
    }
}

/// A selection another client, or this clipboard, offers.
enum Offer {
    /// An offer of the `ext` protocol.
    Ext(ext_data_control_offer_v1::ExtDataControlOfferV1),
    /// An offer of the `wlr` protocol.
    Wlr(zwlr_data_control_offer_v1::ZwlrDataControlOfferV1),
}

impl Offer {
    /// Returns the types that the offer advertised.
    fn types(&self) -> Option<&BestMime> {
        match self {
            Offer::Ext(offer) => offer.data(),
            Offer::Wlr(offer) => offer.data(),
        }
    }

    /// Asks the offering client to write the selection as `mime` to `fd`.
    fn receive(&self, mime: &str, fd: &impl AsFd) {
        match self {
            Offer::Ext(offer) => offer.receive(mime.into(), fd.as_fd()),
            Offer::Wlr(offer) => offer.receive(mime.into(), fd.as_fd()),
        }
    }

    /// Destroys the offer.
    fn destroy(&self) {
        match self {
            Offer::Ext(offer) => offer.destroy(),
            Offer::Wlr(offer) => offer.destroy(),
        }
    }
}

/// A selection this clipboard offers.
///
/// Its user data holds the content it serves.
#[derive(PartialEq)]
enum Source {
    /// A source of the `ext` protocol.
    Ext(ext_data_control_source_v1::ExtDataControlSourceV1),
    /// A source of the `wlr` protocol.
    Wlr(zwlr_data_control_source_v1::ZwlrDataControlSourceV1),
}

impl Source {
    /// Returns the content the source serves.
    fn content(&self) -> Option<&Content> {
        match self {
            Source::Ext(source) => source.data::<Arc<Content>>(),
            Source::Wlr(source) => source.data::<Arc<Content>>(),
        }
        .map(|content| &**content)
    }

    /// Destroys the source.
    fn destroy(&self) {
        match self {
            Source::Ext(source) => source.destroy(),
            Source::Wlr(source) => source.destroy(),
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

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.stopped = true;
    }
}

/// Implements the dispatch of one data-control protocol, whose four
/// interfaces have the same events in both protocols.
macro_rules! dispatch_data_control {
    (
        $variant:ident,
        $manager:ident::$Manager:ident,
        $device:ident::$Device:ident,
        $offer:ident::$Offer:ident,
        $source:ident::$Source:ident $(,)?
    ) => {
        impl Dispatch<$manager::$Manager, ()> for State {
            fn event(
                _: &mut Self,
                _: &$manager::$Manager,
                _: $manager::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<$device::$Device, u32> for State {
            fn event(
                state: &mut Self,
                _: &$device::$Device,
                event: $device::Event,
                seat: &u32,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $device::Event::Selection { id } => {
                        state.selection(*seat, Slot::Copied, id.map(Offer::$variant));
                    }
                    $device::Event::PrimarySelection { id } => {
                        state.selection(*seat, Slot::Selected, id.map(Offer::$variant));
                    }
                    $device::Event::Finished => state.remove_seat(*seat),
                    _ => {}
                }
            }

            event_created_child!(State, $device::$Device, [
                $device::EVT_DATA_OFFER_OPCODE => ($offer::$Offer, BestMime::new()),
            ]);
        }

        impl Dispatch<$offer::$Offer, BestMime> for State {
            fn event(
                _: &mut Self,
                _: &$offer::$Offer,
                event: $offer::Event,
                best: &BestMime,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offer::Event::Offer { mime_type } = event {
                    best.advertise(&mime_type);
                }
            }
        }

        impl Dispatch<$source::$Source, Arc<Content>> for State {
            fn event(
                state: &mut Self,
                source: &$source::$Source,
                event: $source::Event,
                content: &Arc<Content>,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $source::Event::Send { mime_type, fd } => serve_as(mime_type, content, fd),
                    $source::Event::Cancelled => state.cancelled(Source::$variant(source.clone())),
                    _ => {}
                }
            }
        }
    };
}

dispatch_data_control!(
    Ext,
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_device_v1::ExtDataControlDeviceV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
    ext_data_control_source_v1::ExtDataControlSourceV1,
);

dispatch_data_control!(
    Wlr,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
);

#[cfg(test)]
#[path = "wayland_tests.rs"]
mod tests;
