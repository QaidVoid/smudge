//! The monitors of a [`Wayland`] session: how they are set up, and what they
//! show.

use std::fs;
use std::os::fd::AsFd;

use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1,
    zwlr_output_configuration_v1::{self as configuration, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self as head, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self as manager, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::ZwlrOutputModeV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use super::{Wayland, in_time};

/// What a monitor shows, in its own pixels.
#[derive(PartialEq)]
pub(crate) struct Picture {
    pub(crate) size: (u32, u32),
    /// The blue, green and red of each pixel, row by row.
    pub(crate) pixels: Vec<[u8; 3]>,
}

impl Picture {
    /// Returns the smallest part with every pixel that is `wanted`, as its left,
    /// top, right and bottom edge.
    pub(crate) fn bounds(&self, wanted: impl Fn([u8; 3]) -> bool) -> Option<[u32; 4]> {
        let found = self.pixels.iter().enumerate();
        let found = found.filter(|(_, pixel)| wanted(**pixel));
        found.fold(None, |bounds, (at, _)| {
            let (x, y) = (at as u32 % self.size.0, at as u32 / self.size.0);
            let [left, top, right, bottom] = bounds.unwrap_or([x, y, x, y]);
            Some([left.min(x), top, right.max(x + 1), bottom.max(y + 1)])
        })
    }
}

/// What the compositor says about its monitors.
#[derive(Default)]
struct Desk {
    heads: Vec<ZwlrOutputHeadV1>,
    serial: u32,
    /// Whether the last wish for other monitors came true.
    arranged: Option<bool>,
    /// The size, the bytes of a row and the format that a picture needs.
    asked: Option<(u32, u32, u32, Format)>,
    /// Whether the last picture was taken.
    taken: Option<bool>,
}

impl Wayland {
    /// Gives every monitor `size` pixels and `scale`, side by side.
    pub(crate) fn arrange(&self, size: (u32, u32), scale: f64) {
        let mut queue = self.connection.new_event_queue();
        let handle = queue.handle();
        let mut desk = Desk::default();
        let manager: ZwlrOutputManagerV1 = self
            .globals
            .bind(&handle, 1..=1, ())
            .expect("the compositor lets monitors be set up");
        self.ask(&mut queue, &mut desk);
        let wish = manager.create_configuration(desk.serial, &handle, ());
        for (at, head) in desk.heads.iter().enumerate() {
            let wish = wish.enable_head(head, &handle, ());
            wish.set_custom_mode(size.0 as i32, size.1 as i32, 0);
            wish.set_position(at as i32 * size.0 as i32, 0);
            wish.set_scale(scale);
        }
        wish.apply();
        self.ask(&mut queue, &mut desk);
        wish.destroy();
        manager.stop();
        assert_eq!(desk.arranged, Some(true), "no monitors of {size:?}");
    }

    /// Turns on the first `count` monitors and turns off the others.
    pub(crate) fn turn_on(&self, count: usize) {
        let mut queue = self.connection.new_event_queue();
        let handle = queue.handle();
        let mut desk = Desk::default();
        let manager: ZwlrOutputManagerV1 = self
            .globals
            .bind(&handle, 1..=1, ())
            .expect("the compositor lets monitors be set up");
        self.ask(&mut queue, &mut desk);
        let wish = manager.create_configuration(desk.serial, &handle, ());
        for (at, head) in desk.heads.iter().enumerate() {
            if at < count {
                wish.enable_head(head, &handle, ());
            } else {
                wish.disable_head(head);
            }
        }
        wish.apply();
        self.ask(&mut queue, &mut desk);
        wish.destroy();
        manager.stop();
        assert_eq!(desk.arranged, Some(true), "not {count} monitors");
    }

    /// Returns what each monitor shows, without the cursor.
    pub(crate) fn pictures(&self) -> Vec<Picture> {
        let globals = self.globals.contents().clone_list();
        let outputs = globals.iter().filter(|one| one.interface == "wl_output");
        let mut queue = self.connection.new_event_queue();
        let handle = queue.handle();
        outputs
            .map(|output| {
                let output: WlOutput = self.globals.registry().bind(output.name, 1, &handle, ());
                self.picture(&mut queue, &output)
            })
            .collect()
    }

    fn picture(&self, queue: &mut EventQueue<Desk>, output: &WlOutput) -> Picture {
        let handle = queue.handle();
        let mut desk = Desk::default();
        let missing = "the compositor shows what is on its monitors";
        let copies: ZwlrScreencopyManagerV1 = self.globals.bind(&handle, 1..=1, ()).expect(missing);
        let shm: WlShm = self.globals.bind(&handle, 1..=1, ()).expect(missing);
        let copy = copies.capture_output(0, output, &handle, ());
        self.ask(queue, &mut desk);
        let (width, height, stride, format) = desk.asked.expect("a picture of four bytes a pixel");
        let length = stride * height;
        let path = self.dir.join("picture");
        let file = fs::File::create_new(&path).expect("the directory is writable");
        file.set_len(length.into())
            .expect("the directory has space");
        let file = fs::File::options().read(true).write(true).open(&path);
        let file = file.expect("it was just made");
        let pool = shm.create_pool(file.as_fd(), length as i32, &handle, ());
        let (across, down) = (width as i32, height as i32);
        let buffer = pool.create_buffer(0, across, down, stride as i32, format, &handle, ());
        copy.copy(&buffer);
        while desk.taken.is_none() {
            in_time(&self.connection, || queue.blocking_dispatch(&mut desk))
                .expect("the compositor takes a picture");
        }
        assert_eq!(desk.taken, Some(true), "no picture of {width} by {height}");
        copy.destroy();
        buffer.destroy();
        pool.destroy();
        let bytes = fs::read(&path).expect("it was just written");
        fs::remove_file(&path).expect("it was just read");
        let rows = bytes.chunks_exact(stride as usize);
        let pixels = rows.flat_map(|row| row[..4 * width as usize].as_chunks::<4>().0);
        let is_red_first = matches!(format, Format::Xbgr8888 | Format::Abgr8888);
        Picture {
            size: (width, height),
            pixels: pixels
                .map(|&[first, green, last, _]| match is_red_first {
                    true => [last, green, first],
                    false => [first, green, last],
                })
                .collect(),
        }
    }

    fn ask(&self, queue: &mut EventQueue<Desk>, desk: &mut Desk) {
        in_time(&self.connection, || queue.roundtrip(desk))
            .expect("the compositor answers about its monitors");
    }
}

delegate_noop!(Desk: ignore WlBuffer);
delegate_noop!(Desk: ignore WlOutput);
delegate_noop!(Desk: ignore WlShm);
delegate_noop!(Desk: WlShmPool);
delegate_noop!(Desk: ZwlrScreencopyManagerV1);
delegate_noop!(Desk: ZwlrOutputConfigurationHeadV1);
delegate_noop!(Desk: ignore ZwlrOutputModeV1);

impl Dispatch<ZwlrOutputManagerV1, ()> for Desk {
    fn event(
        desk: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::Head { head } => desk.heads.push(head),
            manager::Event::Done { serial } => desk.serial = serial,
            _ => {}
        }
    }

    event_created_child!(Desk, ZwlrOutputManagerV1, [
        manager::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for Desk {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputHeadV1,
        _: head::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Desk, ZwlrOutputHeadV1, [
        head::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for Desk {
    fn event(
        desk: &mut Self,
        _: &ZwlrOutputConfigurationV1,
        event: configuration::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        desk.arranged = Some(matches!(event, configuration::Event::Succeeded));
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for Desk {
    fn event(
        desk: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: frame::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            frame::Event::Buffer {
                format:
                    WEnum::Value(
                        format @ (Format::Xrgb8888
                        | Format::Argb8888
                        | Format::Xbgr8888
                        | Format::Abgr8888),
                    ),
                width,
                height,
                stride,
            } => desk.asked = Some((width, height, stride, format)),
            frame::Event::Ready { .. } => desk.taken = Some(true),
            frame::Event::Failed => desk.taken = Some(false),
            _ => {}
        }
    }
}
