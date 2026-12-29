//! A headless desktop that the compositor's own window opens on.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_pointer::{Axis, ButtonState};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self as frame, ZwlrScreencopyFrameV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

#[path = "../../../../../crates/smudge-platform/tests/support/server.rs"]
#[allow(dead_code, reason = "other tests need the rest")]
pub mod server;

use server::Wayland;

/// A headless desktop with a mouse, a keyboard and a camera.
pub struct Host {
    session: Wayland,
    queue: EventQueue<Seen>,
    seen: Seen,
    output: WlOutput,
    camera: ZwlrScreencopyManagerV1,
    shm: WlShm,
    mouse: ZwlrVirtualPointerV1,
}

/// A picture of the desktop.
pub struct Picture {
    /// The blue, green, red and unused byte of each pixel, row by row from the
    /// top left without gaps.
    pub pixels: Vec<[u8; 4]>,
    /// The length of a row in pixels.
    pub width: i32,
}

#[derive(Default)]
struct Seen {
    /// The format, the width, the height and the stride of a picture.
    shape: Option<(wl_shm::Format, u32, u32, u32)>,
    is_ready: bool,
}

impl Host {
    /// Starts the desktop, or returns why it cannot.
    pub fn start(name: &str) -> Result<Host, String> {
        let needs = [
            ("zwlr_screencopy_manager_v1", 1),
            ("zwlr_virtual_pointer_manager_v1", 2),
        ];
        let session = Wayland::start(name, &needs)?;
        let mut host = session.client(&Command::new("true"));
        let connection = Connection::from_socket(connect(&mut host, None)).expect("it connects");
        let (globals, queue) = registry_queue_init::<Seen>(&connection).expect("it has globals");
        let handle = queue.handle();
        let output = globals.bind(&handle, 1..=1, ()).expect("an output");
        let mice: ZwlrVirtualPointerManagerV1 = globals.bind(&handle, 2..=2, ()).expect("mice");
        let mouse = mice.create_virtual_pointer_with_output(None, Some(&output), &handle, ());
        let host = Host {
            session,
            queue,
            seen: Seen::default(),
            camera: globals.bind(&handle, 1..=1, ()).expect("a camera"),
            shm: globals.bind(&handle, 1..=1, ()).expect("shared memory"),
            output,
            mouse,
        };
        host.point((5, 5));
        Ok(host)
    }

    /// Prepares a program that opens its windows here.
    pub fn program(&self, path: &str) -> Command {
        self.session.client(&Command::new(path))
    }

    /// Takes a picture of the first output.
    pub fn picture(&mut self) -> Picture {
        self.seen = Seen::default();
        let handle = self.queue.handle();
        let frame = self.camera.capture_output(0, &self.output, &handle, ());
        while self.seen.shape.is_none() {
            self.queue
                .blocking_dispatch(&mut self.seen)
                .expect("it answers");
        }
        let (format, width, height, stride) = self.seen.shape.expect("the picture has a shape");
        let size = (stride * height) as usize;
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("picture-{}", std::process::id()));
        let mut options = File::options();
        let options = options.read(true).write(true).create(true).truncate(true);
        let file = options.open(&path).expect("the file opens");
        std::fs::remove_file(&path).expect("the file loses its name");
        file.set_len(size as u64).expect("the file grows");
        let pool = self.shm.create_pool(file.as_fd(), size as i32, &handle, ());
        let [width, height, stride] = [width, height, stride].map(|side| side as i32);
        frame.copy(&pool.create_buffer(0, width, height, stride, format, &handle, ()));
        while !self.seen.is_ready {
            self.queue
                .blocking_dispatch(&mut self.seen)
                .expect("it answers");
        }
        let mut bytes = vec![0; size];
        file.read_exact_at(&mut bytes, 0)
            .expect("the picture is whole");
        Picture {
            pixels: bytes.as_chunks().0.to_vec(),
            width,
        }
    }

    /// Moves the mouse to a place on the first output.
    pub fn point(&self, (x, y): (i32, i32)) {
        self.mouse.motion_absolute(0, x as u32, y as u32, 1280, 720);
        self.end_of_event();
    }

    /// Presses and releases the left button.
    pub fn click(&self) {
        self.button(true);
        self.button(false);
    }

    /// Presses or releases the left button.
    pub fn button(&self, pressed: bool) {
        let state = match pressed {
            true => ButtonState::Pressed,
            false => ButtonState::Released,
        };
        self.mouse.button(0, 0x110, state);
        self.end_of_event();
    }

    /// Turns the wheel down by one step.
    pub fn scroll(&self) {
        self.mouse.axis_discrete(0, Axis::VerticalScroll, 15.0, 1);
        self.end_of_event();
    }

    /// Presses or releases the key that Linux numbers `code`.
    pub fn key(&self, code: u32, pressed: bool) {
        self.session.key(code, pressed);
    }

    fn end_of_event(&self) {
        self.mouse.frame();
        self.queue.flush().expect("the desktop listens");
    }
}

/// Connects to the display `name` in the private directory of a program, or to
/// the one that the program would use.
pub fn connect(program: &mut Command, name: Option<&str>) -> UnixStream {
    let read = |wanted: &str| {
        let mut set = program.get_envs().filter(|(name, _)| *name == wanted);
        set.next().and_then(|(_, value)| value).expect("it is set")
    };
    let dir = PathBuf::from(read("XDG_RUNTIME_DIR"));
    let name = name.map_or_else(|| read("WAYLAND_DISPLAY").to_owned(), Into::into);
    UnixStream::connect(dir.join(name)).expect("the display listens")
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for Seen {
    fn event(
        seen: &mut Seen,
        _: &ZwlrScreencopyFrameV1,
        event: frame::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Seen>,
    ) {
        match event {
            frame::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => seen.shape = Some((format, width, height, stride)),
            frame::Event::Ready { .. } => seen.is_ready = true,
            frame::Event::Failed => panic!("the picture failed"),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(
        _: &mut Seen,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Seen>,
    ) {
    }
}

delegate_noop!(Seen: ZwlrScreencopyManagerV1);
delegate_noop!(Seen: ZwlrVirtualPointerManagerV1);
delegate_noop!(Seen: ZwlrVirtualPointerV1);
delegate_noop!(Seen: WlShmPool);
delegate_noop!(Seen: ignore WlOutput);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ignore WlShm);
