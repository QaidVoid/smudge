//! An X11 server in a thread of the test, which keeps the pixels that it hears of and
//! does what a test asks of it.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Write as _;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::io::IoSliceMut;
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};
use smudge_core::geometry::PixelRect;
use x11rb::protocol::xinput;
use x11rb::protocol::xproto::{
    self, ConfigureNotifyEvent, Depth, ExposeEvent, Format, GetInputFocusReply, GetPropertyReply,
    GetSelectionOwnerReply, ImageOrder, InternAtomReply, QueryExtensionReply, Screen, Setup,
    VisualClass, Visualtype, Window,
};
use x11rb::protocol::{Request, bigreq, present, randr, shm, sync};
use x11rb::rust_connection::{DefaultStream, RustConnection};
use x11rb::x11_utils::{
    BigRequests, ExtInfoProvider, ExtensionInformation, Serialize, parse_request_header,
};

/// The root window.
pub(super) const ROOT: Window = 0x100;

/// The extensions of the server, with the numbers of their first request, event and
/// error.
const EXTENSIONS: [(&str, u8, u8, u8); 6] = [
    (shm::X11_EXTENSION_NAME, 130, 65, 128),
    (present::X11_EXTENSION_NAME, 131, 0, 0),
    (sync::X11_EXTENSION_NAME, 132, 83, 134),
    (bigreq::X11_EXTENSION_NAME, 133, 0, 0),
    (xinput::X11_EXTENSION_NAME, 135, 66, 136),
    (randr::X11_EXTENSION_NAME, 140, 89, 147),
];

/// When a server tells that the refresh is there which it was asked for.
#[derive(Clone, Copy)]
pub(super) enum Tells {
    /// At once, whichever refresh that is.
    AtOnce,
    /// So long after the refresh came.
    After(Duration),
    /// When the one before starts, as Xwayland does.
    Ahead,
    Never,
}

/// What a server does not do with the memory of an app.
#[derive(Clone, Copy)]
pub(super) enum Refuses {
    /// Read it at all.
    Memory,
    /// The same, but the app hears of it only after its first frame.
    MemoryAfterAFrame,
    /// Show a picture from it.
    Pictures,
}

/// The errors for memory that the server cannot read, and for a picture in it.
const NO_ACCESS: [u8; 11] = [0, 10, 0, 0, 0, 0, 0, 0, 6, 0, 130];
const NO_MATCH: [u8; 11] = [0, 8, 0, 0, 0, 0, 0, 0, 3, 0, 130];

/// The number of the refresh that a server starts with.
const FIRST_REFRESH: u64 = 1000;

/// The part of the graphics card that drives the monitor, and the mode of it.
const DRIVES: u32 = 0x40;
const MODE: u32 = 0x41;

/// What a server is like.
#[derive(Clone)]
pub(super) struct Kind {
    /// The version of the shared memory, if the server has any.
    pub(super) shm: Option<(u16, u16)>,
    /// Whether it cannot read the memory that it is given.
    pub(super) refuses: Option<Refuses>,
    /// Whether it says that it read shared memory only when the test lets it.
    pub(super) holds_answers: bool,
    /// Whether it tells when the next frame is due.
    pub(super) paces: bool,
    pub(super) tells: Tells,
    /// How often the monitor shows a new picture in a second. Without it the server
    /// tells of no monitor.
    pub(super) rate: Option<u32>,
    /// The most units of four bytes in a request.
    pub(super) longest: u16,
    /// The bits of a pixel in an image, the depth of the root window, the class of its
    /// colors and their masks.
    pub(super) bits: u8,
    pub(super) depth: u8,
    pub(super) class: VisualClass,
    pub(super) masks: [u32; 3],
    pub(super) order: ImageOrder,
    /// The text of the resources.
    pub(super) resources: Vec<u8>,
}

impl Default for Kind {
    fn default() -> Kind {
        Kind {
            shm: Some((1, 2)),
            refuses: None,
            holds_answers: false,
            paces: true,
            tells: Tells::AtOnce,
            rate: None,
            longest: u16::MAX,
            bits: 32,
            depth: 24,
            class: VisualClass::TRUE_COLOR,
            masks: [0xff_0000, 0xff00, 0xff],
            order: ImageOrder::LSB_FIRST,
            resources: Vec::new(),
        }
    }
}

/// The pixels of a window as somebody sees them, one word `0xRRGGBB` each.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Screenful {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixels: Vec<u32>,
}

/// A picture that arrived in a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Put {
    pub(super) rect: PixelRect,
    /// Whether it came through shared memory.
    pub(super) shared: bool,
}

/// What the server keeps.
#[derive(Default)]
pub(super) struct Kept {
    /// The windows that are there, in the order they came.
    pub(super) windows: Vec<(Window, Screenful)>,
    pub(super) mapped: HashSet<Window>,
    /// The last picture of each window that went.
    pub(super) gone: Vec<Screenful>,
    pub(super) puts: Vec<Put>,
    /// How many of them came before the end of the last frame. The app asks for the
    /// next refresh after all parts of a frame.
    pub(super) drawn: usize,
    pub(super) frames: usize,
    /// Whether the app has yet to hear that the server cannot read its memory.
    refused: bool,
    /// The memory that it reads, with a copy of what each answer waits for.
    memory: HashMap<u32, File>,
    waiting: Vec<(shm::CompletionEvent, Vec<u8>)>,
    /// Whether memory changed that it was asked to read and had not finished with.
    pub(super) torn: bool,
    /// The last value of each counter.
    pub(super) counters: HashMap<u32, i64>,
    atoms: Vec<Vec<u8>>,
    sequence: u16,
}

/// The test's side of the server.
#[derive(Clone)]
pub(super) struct Server {
    kind: Kind,
    kept: Arc<Mutex<Kept>>,
    stream: Arc<UnixStream>,
    started: Instant,
    serves: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl ExtInfoProvider for Kind {
    fn get_from_major_opcode(&self, major: u8) -> Option<(&str, ExtensionInformation)> {
        let found = EXTENSIONS.iter().find(|one| one.1 == major)?;
        let info = ExtensionInformation {
            major_opcode: found.1,
            first_event: found.2,
            first_error: found.3,
        };
        Some((found.0, info))
    }

    fn get_from_event_code(&self, _: u8) -> Option<(&str, ExtensionInformation)> {
        None
    }

    fn get_from_error_code(&self, _: u8) -> Option<(&str, ExtensionInformation)> {
        None
    }
}

impl Kind {
    fn setup(&self) -> Setup {
        let visual = Visualtype {
            visual_id: 0x21,
            class: self.class,
            bits_per_rgb_value: 8,
            colormap_entries: 256,
            red_mask: self.masks[0],
            green_mask: self.masks[1],
            blue_mask: self.masks[2],
        };
        Setup {
            status: 1,
            protocol_major_version: 11,
            protocol_minor_version: 0,
            length: 0,
            release_number: 1,
            resource_id_base: 0x20_0000,
            resource_id_mask: 0x1f_ffff,
            motion_buffer_size: 0,
            maximum_request_length: self.longest,
            image_byte_order: self.order,
            bitmap_format_bit_order: self.order,
            bitmap_format_scanline_unit: 32,
            bitmap_format_scanline_pad: 32,
            min_keycode: 8,
            max_keycode: 255,
            vendor: Vec::new(),
            pixmap_formats: vec![Format {
                depth: self.depth,
                bits_per_pixel: self.bits,
                scanline_pad: 32,
            }],
            roots: vec![Screen {
                root: ROOT,
                default_colormap: 0x20,
                white_pixel: 0xff_ffff,
                black_pixel: 0,
                current_input_masks: Default::default(),
                width_in_pixels: 1280,
                height_in_pixels: 720,
                width_in_millimeters: 338,
                height_in_millimeters: 190,
                min_installed_maps: 1,
                max_installed_maps: 1,
                root_visual: 0x21,
                backing_stores: Default::default(),
                save_unders: false,
                root_depth: self.depth,
                allowed_depths: vec![Depth {
                    depth: self.depth,
                    visuals: vec![visual],
                }],
            }],
        }
    }

    fn has(&self, extension: &[u8]) -> Option<&'static (&'static str, u8, u8, u8)> {
        let found = EXTENSIONS
            .iter()
            .find(|one| one.0.as_bytes() == extension)?;
        let missing = found.0 == shm::X11_EXTENSION_NAME && self.shm.is_none()
            || found.0 == present::X11_EXTENSION_NAME && !self.paces
            || found.0 == randr::X11_EXTENSION_NAME && self.rate.is_none()
            || found.0 == bigreq::X11_EXTENSION_NAME && self.longest < u16::MAX;
        (!missing).then_some(found)
    }

    /// Returns the word `0xRRGGBB` that somebody sees for the bytes of a pixel.
    fn seen(&self, bytes: &[u8]) -> u32 {
        let little = self.order == ImageOrder::LSB_FIRST;
        let each = bytes.iter().enumerate();
        let pixel = each.fold(0_u32, |pixel, (at, byte)| {
            let at = if little { at } else { bytes.len() - 1 - at };
            pixel | u32::from(*byte) << (8 * at)
        });
        self.masks.iter().fold(0, |seen, mask| {
            let most = mask >> mask.trailing_zeros();
            let value = (pixel & mask) >> mask.trailing_zeros();
            (seen << 8) | ((value * 255 + most / 2) / most)
        })
    }
}

impl Server {
    /// Starts a server and returns the connection of the app to it.
    pub(super) fn start(kind: Kind) -> (Server, RustConnection) {
        let (own, app) = UnixStream::pair().expect("a socket pair");
        let (stream, _) = DefaultStream::from_unix_stream(app).expect("a stream");
        let connection =
            RustConnection::for_connected_stream(stream, kind.setup()).expect("a connection");
        let server = Server {
            kind,
            kept: Arc::default(),
            stream: Arc::new(own),
            started: Instant::now(),
            serves: Arc::default(),
        };
        let own = server.clone();
        let serves = thread::spawn(move || own.serve());
        server.serves.lock().expect("nobody else").replace(serves);
        (server, connection)
    }

    /// Returns what the server keeps.
    pub(super) fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().expect("the server goes on")
    }

    /// Waits until the server has read all that the app said before it went.
    pub(super) fn finish(&self) {
        let serves = self.serves.lock().expect("nobody else").take();
        serves
            .expect("a server")
            .join()
            .expect("the server goes on");
    }

    /// Closes the connection, as a server does that is killed.
    pub(super) fn kill(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    /// Lets the server say that it has read the memory of every picture until now.
    pub(super) fn finish_reading(&self) {
        let mut kept = self.kept();
        let waiting = std::mem::take(&mut kept.waiting);
        for (answer, copy) in waiting {
            self.finish_with(&mut kept, answer, &copy);
        }
    }

    /// Gives the first window another size, as somebody does who drags its edge, and
    /// says the `value` that a window manager waits for.
    pub(super) fn resize(&self, width: u16, height: u16) {
        let mut kept = self.kept();
        let (window, screenful) = kept.windows.first_mut().expect("a window");
        let window = *window;
        *screenful = Screenful {
            width: width.into(),
            height: height.into(),
            pixels: vec![0; usize::from(width) * usize::from(height)],
        };
        let event = ConfigureNotifyEvent {
            response_type: xproto::CONFIGURE_NOTIFY_EVENT,
            event: window,
            window,
            width,
            height,
            ..ConfigureNotifyEvent::default()
        };
        self.say(&mut kept, &event.serialize());
    }

    /// Forgets the pixels in `rect` of the first window, and says so.
    pub(super) fn cover_and_uncover(&self, rect: PixelRect) {
        let mut kept = self.kept();
        let (window, screenful) = kept.windows.first_mut().expect("a window");
        for y in rect.y..rect.y + rect.height {
            let start = y as usize * screenful.width + rect.x as usize;
            screenful.pixels[start..][..rect.width as usize].fill(0x12_3456);
        }
        let event = ExposeEvent {
            response_type: xproto::EXPOSE_EVENT,
            sequence: 0,
            window: *window,
            x: rect.x as u16,
            y: rect.y as u16,
            width: rect.width as u16,
            height: rect.height as u16,
            count: 0,
        };
        self.say(&mut kept, &event.serialize());
    }

    /// Sends an event to the app.
    pub(super) fn say(&self, kept: &mut Kept, event: &[u8]) {
        let mut event = event.to_vec();
        event[2..4].copy_from_slice(&kept.sequence.to_ne_bytes());
        event.resize(event.len().max(32), 0);
        let _ = (&*self.stream).write_all(&event);
    }

    /// Answers the request that came last.
    fn answer(&self, kept: &mut Kept, reply: &[u8]) {
        self.say(kept, reply);
    }

    /// Handles requests until the app is gone.
    fn serve(&self) {
        let (mut bytes, mut files) = (Vec::new(), Vec::new());
        let big = if self.kind.longest == u16::MAX {
            BigRequests::Enabled
        } else {
            BigRequests::NotEnabled
        };
        loop {
            let mut used = 0;
            while let Some(length) = request_length(&bytes[used..]) {
                if bytes.len() - used < length {
                    break;
                }
                assert!(
                    self.kind.longest == u16::MAX || length <= usize::from(self.kind.longest) * 4,
                    "a request is too long"
                );
                let request = &bytes[used..][..length];
                let (header, body) = parse_request_header(request, big).expect("a header");
                let request = Request::parse(header, body, &mut files, &self.kind);
                let mut kept = self.kept();
                kept.sequence = kept.sequence.wrapping_add(1);
                if let Ok(request) = request {
                    self.handle(&mut kept, request);
                }
                used += length;
            }
            bytes.drain(..used);
            if !receive(&self.stream, &mut bytes, &mut files) {
                return;
            }
        }
    }

    fn handle(&self, kept: &mut Kept, request: Request<'_>) {
        let kind = &self.kind;
        match request {
            Request::QueryExtension(request) => {
                let found = kind.has(&request.name);
                let (_, major_opcode, first_event, first_error) =
                    found.copied().unwrap_or_default();
                let reply = QueryExtensionReply {
                    present: found.is_some(),
                    major_opcode,
                    first_event,
                    first_error,
                    ..Default::default()
                };
                self.answer(kept, &reply.serialize());
            }
            Request::BigreqEnable(_) => {
                let reply = bigreq::EnableReply {
                    maximum_request_length: 0x3f_ffff,
                    ..Default::default()
                };
                self.answer(kept, &reply.serialize());
            }
            Request::InternAtom(request) => {
                let at = kept.atoms.iter().position(|atom| *atom == *request.name);
                let at = at.unwrap_or_else(|| {
                    kept.atoms.push(request.name.to_vec());
                    kept.atoms.len() - 1
                });
                let reply = InternAtomReply {
                    atom: at as u32 + 100,
                    ..Default::default()
                };
                self.answer(kept, &reply.serialize());
            }
            Request::GetInputFocus(_) => {
                self.answer(kept, &GetInputFocusReply::default().serialize());
            }
            Request::GetSelectionOwner(_) => {
                self.answer(kept, &GetSelectionOwnerReply::default().serialize());
            }
            Request::GetProperty(request) => {
                let is_resources =
                    request.property == u32::from(xproto::AtomEnum::RESOURCE_MANAGER);
                let value = if is_resources {
                    kind.resources.clone()
                } else {
                    Vec::new()
                };
                let reply = GetPropertyReply {
                    format: 8,
                    length: value.len().div_ceil(4) as u32,
                    value_len: value.len() as u32,
                    value,
                    ..Default::default()
                };
                let mut reply = reply.serialize();
                reply.resize(reply.len().next_multiple_of(4), 0);
                self.answer(kept, &reply);
            }
            Request::XinputXIQueryVersion(request) => {
                let reply = xinput::XIQueryVersionReply {
                    major_version: request.major_version,
                    minor_version: request.minor_version,
                    ..Default::default()
                };
                self.answer(kept, &reply.serialize());
            }
            Request::ShmQueryVersion(_) => {
                let (major_version, minor_version) = kind.shm.expect("the extension is there");
                let reply = shm::QueryVersionReply {
                    major_version,
                    minor_version,
                    ..Default::default()
                };
                self.answer(kept, &reply.serialize());
            }
            Request::ShmAttachFd(request) => {
                match kind.refuses {
                    Some(Refuses::Memory) => return self.answer(kept, &NO_ACCESS),
                    Some(Refuses::MemoryAfterAFrame) => {
                        kept.refused = true;
                        return;
                    }
                    Some(Refuses::Pictures) | None => {}
                }
                let file: OwnedFd = request.shm_fd;
                kept.memory.insert(request.shmseg, File::from(file));
            }
            Request::ShmPutImage(request) => self.put_shared(kept, &request),
            Request::PutImage(request) => {
                let (width, height) = (request.width.into(), request.height.into());
                let rect = PixelRect {
                    x: request.dst_x as u32,
                    y: request.dst_y as u32,
                    width,
                    height,
                };
                self.show(kept, request.drawable, rect, false, |row, bytes| {
                    let length = (bytes * width as usize).next_multiple_of(4);
                    request.data[row * length..][..bytes * width as usize].to_vec()
                });
            }
            Request::PresentNotifyMSC(request) => {
                kept.drawn = kept.puts.len();
                kept.frames += 1;
                if std::mem::take(&mut kept.refused) {
                    self.answer(kept, &NO_ACCESS);
                }
                self.tell_refresh(kept, &request);
            }
            Request::RandrQueryVersion(_) => {
                let reply = randr::QueryVersionReply {
                    major_version: 1,
                    minor_version: 5,
                    ..Default::default()
                };
                self.answer(kept, &reply.serialize());
            }
            Request::RandrGetMonitors(_) => {
                let monitor = randr::MonitorInfo {
                    name: 1,
                    width: 1280,
                    height: 720,
                    outputs: vec![DRIVES],
                    ..Default::default()
                };
                let reply = randr::GetMonitorsReply {
                    n_outputs: 1,
                    monitors: vec![monitor],
                    ..Default::default()
                };
                self.answer(kept, &whole(reply.serialize()));
            }
            Request::RandrGetScreenResourcesCurrent(_) => {
                let mode = randr::ModeInfo {
                    id: MODE,
                    dot_clock: kind.rate.unwrap_or_default() * 1_000_000,
                    htotal: 1000,
                    vtotal: 1000,
                    ..Default::default()
                };
                let reply = randr::GetScreenResourcesCurrentReply {
                    crtcs: vec![DRIVES],
                    modes: vec![mode],
                    ..Default::default()
                };
                self.answer(kept, &whole(reply.serialize()));
            }
            Request::RandrGetCrtcInfo(_) => {
                let reply = randr::GetCrtcInfoReply {
                    mode: MODE,
                    outputs: vec![DRIVES],
                    ..Default::default()
                };
                self.answer(kept, &whole(reply.serialize()));
            }
            Request::GetAtomName(_) => {
                let reply = xproto::GetAtomNameReply {
                    name: b"TEST".to_vec(),
                    ..Default::default()
                };
                self.answer(kept, &whole(reply.serialize()));
            }
            Request::SyncSetCounter(request) => {
                let value = i64::from(request.value.hi) << 32 | i64::from(request.value.lo);
                kept.counters.insert(request.counter, value);
            }
            Request::CreateWindow(request) => {
                let (width, height) = (request.width.into(), request.height.into());
                let pixels = vec![0; width * height];
                let screenful = Screenful {
                    width,
                    height,
                    pixels,
                };
                kept.windows.push((request.wid, screenful));
            }
            Request::MapWindow(request) => {
                kept.mapped.insert(request.window);
            }
            Request::DestroyWindow(request) => {
                let at = kept.windows.iter().position(|one| one.0 == request.window);
                if let Some(at) = at {
                    let (window, screenful) = kept.windows.remove(at);
                    kept.mapped.remove(&window);
                    kept.gone.push(screenful);
                }
            }
            _ => {}
        }
    }

    /// Tells of the refresh that `request` asks for when it is time.
    fn tell_refresh(&self, kept: &mut Kept, request: &present::NotifyMSCRequest) {
        let every = Duration::from_secs(1) / self.kind.rate.unwrap_or(60);
        let passed = self.started.elapsed();
        let now = passed.div_duration_f64(every) as u64 + FIRST_REFRESH;
        let next = request.target_msc.max(now + 1);
        let start = |refresh: u64| every * (refresh - FIRST_REFRESH) as u32;
        let (msc, at) = match self.kind.tells {
            Tells::AtOnce => (now, passed),
            Tells::After(late) => (next, start(next) + late),
            Tells::Ahead => (next - 1, start(next - 1)),
            Tells::Never => return,
        };
        let event = present::CompleteNotifyEvent {
            response_type: xproto::GE_GENERIC_EVENT,
            extension: 131,
            event_type: present::COMPLETE_NOTIFY_EVENT,
            kind: present::CompleteKind::NOTIFY_MSC,
            length: 2,
            window: request.window,
            serial: request.serial,
            msc,
            ..Default::default()
        };
        let event = event.serialize();
        let left = at.saturating_sub(passed);
        if left.is_zero() {
            return self.say(kept, &event);
        }
        let server = self.clone();
        thread::spawn(move || {
            thread::sleep(left);
            server.say(&mut server.kept(), &event);
        });
    }

    fn put_shared(&self, kept: &mut Kept, request: &shm::PutImageRequest) {
        let Some(memory) = kept.memory.get(&request.shmseg) else {
            return;
        };
        if matches!(self.kind.refuses, Some(Refuses::Pictures)) {
            return self.answer(kept, &NO_MATCH);
        }
        let total = usize::from(request.total_width) * usize::from(request.total_height) * 4;
        let mut copy = vec![0; total];
        memory
            .read_exact_at(&mut copy, request.offset.into())
            .expect("the memory has all pixels");
        let answer = shm::CompletionEvent {
            response_type: 65,
            drawable: request.drawable,
            shmseg: request.shmseg,
            ..Default::default()
        };
        let rect = PixelRect {
            x: request.src_x.into(),
            y: request.src_y.into(),
            width: request.src_width.into(),
            height: request.src_height.into(),
        };
        let stride = usize::from(request.total_width) * 4;
        self.show(kept, request.drawable, rect, true, |row, bytes| {
            let start = (rect.y as usize + row) * stride + rect.x as usize * bytes;
            copy[start..][..rect.width as usize * bytes].to_vec()
        });
        if self.kind.holds_answers {
            kept.waiting.push((answer, copy));
        } else if request.send_event {
            self.say(kept, &answer.serialize());
        }
    }

    fn finish_with(&self, kept: &mut Kept, answer: shm::CompletionEvent, copy: &[u8]) {
        if let Some(memory) = kept.memory.get(&answer.shmseg) {
            let mut now = vec![0; copy.len()];
            let _ = memory.read_exact_at(&mut now, 0);
            kept.torn |= now != copy;
        }
        self.say(kept, &answer.serialize());
    }

    /// Shows a picture at `rect` of `window`, whose rows `read` gives.
    fn show(
        &self,
        kept: &mut Kept,
        window: Window,
        rect: PixelRect,
        shared: bool,
        read: impl Fn(usize, usize) -> Vec<u8>,
    ) {
        kept.puts.push(Put { rect, shared });
        let bytes = usize::from(self.kind.bits) / 8;
        let mut windows = kept.windows.iter_mut();
        let Some((_, screenful)) = windows.find(|one| one.0 == window) else {
            return;
        };
        for row in 0..rect.height as usize {
            let line = read(row, bytes);
            for (column, pixel) in line.chunks_exact(bytes).enumerate() {
                let (x, y) = (rect.x as usize + column, rect.y as usize + row);
                if x < screenful.width && y < screenful.height {
                    screenful.pixels[y * screenful.width + x] = self.kind.seen(pixel);
                }
            }
        }
    }
}

/// Returns `reply` with its length in it, as one that is longer than 32 bytes has it.
fn whole(reply: impl AsRef<[u8]>) -> Vec<u8> {
    let mut reply = reply.as_ref().to_vec();
    reply.resize(reply.len().next_multiple_of(4).max(32), 0);
    let more = (reply.len() - 32) as u32 / 4;
    reply[4..8].copy_from_slice(&more.to_ne_bytes());
    reply
}

/// Returns the bytes of the request that `bytes` starts with.
fn request_length(bytes: &[u8]) -> Option<usize> {
    let short = u16::from_ne_bytes(bytes.get(2..4)?.try_into().ok()?);
    if short > 0 {
        return Some(usize::from(short) * 4);
    }
    let long = u32::from_ne_bytes(bytes.get(4..8)?.try_into().ok()?);
    Some(long as usize * 4)
}

/// Appends what the app sent, and returns whether it is still there.
fn receive(
    stream: &UnixStream,
    bytes: &mut Vec<u8>,
    files: &mut Vec<x11rb::utils::RawFdContainer>,
) -> bool {
    let mut read = vec![0; 1 << 16];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(16))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut into = [IoSliceMut::new(&mut read)];
    let Ok(got) = recvmsg(stream, &mut into, &mut control, RecvFlags::empty()) else {
        return false;
    };
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(sent) = message {
            files.extend(sent);
        }
    }
    bytes.extend_from_slice(&read[..got.bytes]);
    got.bytes > 0
}
