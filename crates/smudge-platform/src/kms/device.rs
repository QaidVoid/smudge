//! One monitor of a graphics card, with the two buffers that take turns on it.

use std::cell::RefCell;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use drm::ClientCapability;
use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::atomic::AtomicModeReq;
use drm::control::connector::{self, State};
use drm::control::dumbbuffer::DumbBuffer;
use drm::control::{
    AtomicCommitFlags, ClipRect, Device as _, Event, ModeTypeFlags, PageFlipFlags, PlaneType,
    ResourceHandle, crtc, framebuffer, plane, property,
};
use drm::{Device as _, DriverCapability};
use smudge_core::geometry::PixelRect;
use smudge_core::window::Capability;

use super::Mode;
use super::cursor::Picture;

/// A monitor that is connected.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Monitor {
    /// What the kernel calls its connector, such as `HDMI-A-1`.
    pub(super) name: String,
    /// The modes it offers, best first.
    pub(super) modes: Vec<Mode>,
    /// Which of them the monitor prefers.
    pub(super) preferred: usize,
    /// Its width and height, if it tells.
    pub(super) millimetres: Option<(u32, u32)>,
}

impl Monitor {
    /// Returns the place of the mode that `wanted` asks for, or of the preferred one.
    pub(super) fn choose(&self, wanted: Option<Mode>) -> usize {
        let fits = |mode: &Mode, wanted: Mode| {
            (mode.width, mode.height) == (wanted.width, wanted.height)
                && wanted.refresh.is_none_or(|rate| Some(rate) == mode.refresh)
        };
        let known = |wanted| self.modes.iter().position(|mode| fits(mode, wanted));
        wanted.and_then(known).unwrap_or(self.preferred)
    }

    /// Returns how many pixels of `mode` make a logical one: two where the monitor has
    /// at least twice the density that apps are drawn for. A television often tells the
    /// ratio of its sides in place of its size, which counts as nothing known.
    pub(super) fn scale(&self, mode: Mode) -> f32 {
        const RATIOS: [(u32, u32); 4] = [(160, 90), (160, 100), (16, 9), (16, 10)];
        const DENSE: f32 = 192.0;
        let Some(size) = self.millimetres.filter(|size| !RATIOS.contains(size)) else {
            return 1.0;
        };
        let density = |pixels: u32, length: u32| pixels as f32 * 25.4 / length as f32;
        let dense = density(mode.width, size.0) >= DENSE && density(mode.height, size.1) >= DENSE;
        if dense { 2.0 } else { 1.0 }
    }
}

/// A graphics card whose first two buffers take turns on one monitor.
///
/// A buffer is named by its place, 0 or 1. Every method works on the monitor that
/// [`Card::open`] chose last.
pub(super) trait Card {
    /// Becomes the one that decides what the card shows.
    ///
    /// # Errors
    ///
    /// Returns an error while another program is.
    fn take_control(&self) -> io::Result<()>;

    /// Lets another program decide what the card shows.
    fn drop_control(&self);

    /// Returns what tells of [`Card::take_flips`].
    fn fd(&self) -> BorrowedFd<'_>;

    /// Returns the monitors that are connected.
    fn monitors(&self) -> io::Result<Vec<Monitor>>;

    /// Creates the two buffers for `mode`, a place in the modes of `monitor`, and lets go
    /// of those before. The monitor shows nothing of them yet.
    fn open(&self, monitor: &Monitor, mode: usize) -> io::Result<()>;

    /// Lends the bytes of a buffer, and the number of them in a row, to `edit`.
    fn edit(&self, buffer: usize, edit: &mut dyn FnMut(&mut [u8], usize)) -> io::Result<()>;

    /// Sets the mode, and shows a buffer when it returns.
    fn set_mode(&self, buffer: usize) -> io::Result<()>;

    /// Shows a buffer from the next refresh on, which [`Card::take_flips`] then tells.
    /// `clips` is where it differs from the one on the screen, and nothing means that
    /// it may differ everywhere.
    fn flip(&self, buffer: usize, clips: Option<&[PixelRect]>) -> io::Result<()>;

    /// Tells a card that shows a copy which parts of a buffer were written.
    fn flush(&self, buffer: usize, written: &[PixelRect]);

    /// Returns whether a flip was completed since the last call. Never waits.
    fn take_flips(&self) -> io::Result<bool>;

    /// Returns whether [`Card::flip`] passes its clips on.
    fn takes_clips(&self) -> bool;

    /// Shows `picture` as the cursor, or none. A card that cannot returns an error.
    fn set_cursor(&self, picture: Option<&Picture>) -> io::Result<()>;

    /// Moves the top left corner of the cursor.
    fn move_cursor(&self, x: i32, y: i32) -> io::Result<()>;
}

/// Returns what an app can do on a display of `card`.
pub(super) fn capabilities(card: &dyn Card) -> Vec<Capability> {
    let mut all = vec![Capability::Toplevel];
    if card.takes_clips() {
        all.push(Capability::AtomicDamage);
    }
    all
}

/// What the kernel calls the property for the parts that a frame changed.
const CLIPS: &str = "FB_DAMAGE_CLIPS";

/// The descriptor of a card.
pub(super) struct Node(OwnedFd);

impl AsFd for Node {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl drm::Device for Node {}
impl drm::control::Device for Node {}

/// A card that the kernel drives.
pub(super) struct KernelCard {
    node: Node,
    /// Whether the card takes a whole change at once.
    atomic: bool,
    /// Whether it takes what a frame changed.
    clips: bool,
    output: RefCell<Option<Output>>,
}

/// What is set up for one monitor.
struct Output {
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: drm::control::Mode,
    buffers: [Buffer; 2],
    /// How to change everything at once, on a card that can.
    plane: Option<Plane>,
    /// Whether the card wants to hear what was written.
    flushes: bool,
    cursor: Option<DumbBuffer>,
}

struct Buffer {
    memory: DumbBuffer,
    frame: framebuffer::Handle,
}

/// The plane that shows the buffers, and what the kernel calls the settings.
struct Plane {
    handle: plane::Handle,
    frame: property::Handle,
    crtc: property::Handle,
    /// Where the picture comes from and where it goes, which stays as it is.
    fixed: Vec<(property::Handle, u64)>,
    clips: Option<property::Handle>,
    connector_crtc: property::Handle,
    mode: property::Handle,
    active: property::Handle,
}

impl KernelCard {
    /// Takes the card behind `node`.
    ///
    /// # Errors
    ///
    /// Returns the error of a node that shows nothing on a monitor.
    pub(super) fn new(node: OwnedFd) -> io::Result<KernelCard> {
        let node = Node(node);
        if node.get_driver_capability(DriverCapability::DumbBuffer)? == 0 {
            return Err(io::Error::other("the card has no plain buffers"));
        }
        let atomic = node
            .set_client_capability(ClientCapability::Atomic, true)
            .is_ok();
        let mut card = KernelCard {
            node,
            atomic,
            clips: false,
            output: RefCell::default(),
        };
        card.clips = atomic
            && card.node.plane_handles()?.into_iter().any(|plane| {
                let known = card.properties(plane);
                known.is_ok_and(|known| named(&known, CLIPS).is_ok())
            });
        Ok(card)
    }

    fn connected(&self) -> io::Result<Vec<connector::Info>> {
        let mut found = Vec::new();
        for handle in self.node.resource_handles()?.connectors() {
            let info = self.node.get_connector(*handle, true)?;
            if info.state() == State::Connected && !info.modes().is_empty() {
                found.push(info);
            }
        }
        Ok(found)
    }

    /// Returns the part of the card that drives `connector`: the one that does already,
    /// or one that can.
    fn crtc_for(&self, connector: &connector::Info) -> io::Result<crtc::Handle> {
        let resources = self.node.resource_handles()?;
        let current = connector.current_encoder();
        let current = current.and_then(|encoder| self.node.get_encoder(encoder).ok()?.crtc());
        if let Some(crtc) = current {
            return Ok(crtc);
        }
        for encoder in connector.encoders() {
            let possible = self.node.get_encoder(*encoder)?.possible_crtcs();
            if let Some(crtc) = resources.filter_crtcs(possible).first() {
                return Ok(*crtc);
            }
        }
        Err(io::Error::other("nothing drives the monitor"))
    }

    fn properties(
        &self,
        of: impl ResourceHandle,
    ) -> io::Result<Vec<(String, property::Handle, u64)>> {
        let values = self.node.get_properties(of)?;
        let mut all = Vec::new();
        for (handle, value) in &values {
            let info = self.node.get_property(*handle)?;
            all.push((info.name().to_string_lossy().into_owned(), *handle, *value));
        }
        Ok(all)
    }

    fn plane_for(
        &self,
        crtc: crtc::Handle,
        connector: connector::Handle,
        size: (u32, u32),
    ) -> io::Result<Plane> {
        let resources = self.node.resource_handles()?;
        for handle in self.node.plane_handles()? {
            let possible = self.node.get_plane(handle)?.possible_crtcs();
            if !resources.filter_crtcs(possible).contains(&crtc) {
                continue;
            }
            let of_plane = self.properties(handle)?;
            let primary = u64::from(PlaneType::Primary as u32);
            let is_primary = of_plane
                .iter()
                .any(|(name, _, value)| name == "type" && *value == primary);
            if !is_primary {
                continue;
            }
            let (of_connector, of_crtc) = (self.properties(connector)?, self.properties(crtc)?);
            let (width, height) = (u64::from(size.0), u64::from(size.1));
            let fixed = [
                ("SRC_X", 0),
                ("SRC_Y", 0),
                ("SRC_W", width << 16),
                ("SRC_H", height << 16),
                ("CRTC_X", 0),
                ("CRTC_Y", 0),
                ("CRTC_W", width),
                ("CRTC_H", height),
            ];
            let fixed = fixed
                .into_iter()
                .map(|(name, value)| Ok((named(&of_plane, name)?, value)));
            return Ok(Plane {
                handle,
                frame: named(&of_plane, "FB_ID")?,
                crtc: named(&of_plane, "CRTC_ID")?,
                fixed: fixed.collect::<io::Result<_>>()?,
                clips: named(&of_plane, CLIPS).ok(),
                connector_crtc: named(&of_connector, "CRTC_ID")?,
                mode: named(&of_crtc, "MODE_ID")?,
                active: named(&of_crtc, "ACTIVE")?,
            });
        }
        Err(io::Error::other("no plane shows a picture"))
    }

    fn buffer(&self, size: (u32, u32)) -> io::Result<Buffer> {
        let memory = self
            .node
            .create_dumb_buffer(size, DrmFourcc::Xrgb8888, 32)?;
        match self.node.add_framebuffer(&memory, 24, 32) {
            Ok(frame) => Ok(Buffer { memory, frame }),
            Err(error) => {
                let _ = self.node.destroy_dumb_buffer(memory);
                Err(error)
            }
        }
    }

    fn drop_buffer(&self, buffer: Buffer) {
        let _ = self.node.destroy_framebuffer(buffer.frame);
        let _ = self.node.destroy_dumb_buffer(buffer.memory);
    }

    /// Lets go of what is set up for a monitor.
    fn close(&self) {
        if let Some(output) = self.output.take() {
            if let Some(cursor) = output.cursor {
                let _ = self.show_cursor(output.crtc, None);
                let _ = self.node.destroy_dumb_buffer(cursor);
            }
            for buffer in output.buffers {
                self.drop_buffer(buffer);
            }
        }
    }

    #[expect(
        deprecated,
        reason = "it works on every card, also beside atomic changes"
    )]
    fn show_cursor(&self, crtc: crtc::Handle, picture: Option<&DumbBuffer>) -> io::Result<()> {
        self.node.set_cursor(crtc, picture)
    }

    fn with<T>(&self, does: impl FnOnce(&mut Output) -> io::Result<T>) -> io::Result<T> {
        let mut output = self.output.borrow_mut();
        does(output.as_mut().ok_or(io::ErrorKind::NotConnected)?)
    }
}

impl Drop for KernelCard {
    fn drop(&mut self) {
        self.close();
    }
}

fn named(all: &[(String, property::Handle, u64)], name: &str) -> io::Result<property::Handle> {
    let found = all.iter().find(|(known, ..)| known == name);
    let missing = || io::Error::other(format!("the card has no {name}"));
    found.map(|(_, handle, _)| *handle).ok_or_else(missing)
}

impl Plane {
    /// Returns the change that shows `frame`.
    fn shows(&self, frame: framebuffer::Handle) -> AtomicModeReq {
        let mut change = AtomicModeReq::new();
        change.add_property(
            self.handle,
            self.frame,
            property::Value::Framebuffer(Some(frame)),
        );
        change
    }
}

impl Card for KernelCard {
    fn take_control(&self) -> io::Result<()> {
        self.node.acquire_master_lock()
    }

    fn drop_control(&self) {
        let _ = self.node.release_master_lock();
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.node.as_fd()
    }

    fn monitors(&self) -> io::Result<Vec<Monitor>> {
        let connected = self.connected()?;
        Ok(connected.iter().map(describe).collect())
    }

    fn open(&self, monitor: &Monitor, mode: usize) -> io::Result<()> {
        self.close();
        let connected = self.connected()?;
        let info = connected.iter().find(|info| name(info) == monitor.name);
        let info = info.ok_or(io::ErrorKind::NotConnected)?;
        let mode = *info.modes().get(mode).ok_or(io::ErrorKind::NotFound)?;
        let size = (u32::from(mode.size().0), u32::from(mode.size().1));
        let crtc = self.crtc_for(info)?;
        let plane = self
            .atomic
            .then(|| self.plane_for(crtc, info.handle(), size))
            .transpose()?;
        let first = self.buffer(size)?;
        let second = match self.buffer(size) {
            Ok(second) => second,
            Err(error) => {
                self.drop_buffer(first);
                return Err(error);
            }
        };
        self.output.replace(Some(Output {
            connector: info.handle(),
            crtc,
            mode,
            buffers: [first, second],
            flushes: plane.is_none(),
            plane,
            cursor: None,
        }));
        Ok(())
    }

    fn edit(&self, buffer: usize, edit: &mut dyn FnMut(&mut [u8], usize)) -> io::Result<()> {
        self.with(|output| {
            let memory = &mut output.buffers[buffer].memory;
            let pitch = memory.pitch() as usize;
            edit(&mut self.node.map_dumb_buffer(memory)?, pitch);
            Ok(())
        })
    }

    fn set_mode(&self, buffer: usize) -> io::Result<()> {
        self.with(|output| {
            let frame = output.buffers[buffer].frame;
            let Some(plane) = &output.plane else {
                let (crtc, mode) = (output.crtc, Some(output.mode));
                return self
                    .node
                    .set_crtc(crtc, Some(frame), (0, 0), &[output.connector], mode);
            };
            let crtc = property::Value::CRTC(Some(output.crtc));
            let mode = self.node.create_property_blob(&output.mode)?;
            let mut change = plane.shows(frame);
            change.add_property(plane.handle, plane.crtc, crtc);
            for (property, value) in &plane.fixed {
                change.add_raw_property(plane.handle.into(), *property, *value);
            }
            change.add_property(output.connector, plane.connector_crtc, crtc);
            change.add_property(output.crtc, plane.mode, mode);
            change.add_property(output.crtc, plane.active, property::Value::Boolean(true));
            let done = self
                .node
                .atomic_commit(AtomicCommitFlags::ALLOW_MODESET, change);
            let _ = self.node.destroy_property_blob(mode.into());
            done
        })
    }

    fn flip(&self, buffer: usize, clips: Option<&[PixelRect]>) -> io::Result<()> {
        self.with(|output| {
            let frame = output.buffers[buffer].frame;
            let Some(plane) = &output.plane else {
                let told = PageFlipFlags::EVENT;
                return self.node.page_flip(output.crtc, frame, told, None);
            };
            let mut change = plane.shows(frame);
            let blob = match (plane.clips, clips) {
                (Some(property), Some(clips)) => {
                    let sides = |rect: &PixelRect| {
                        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
                        [rect.x, rect.y, right, bottom].map(u32::cast_signed)
                    };
                    let clips: Vec<[i32; 4]> = clips.iter().map(sides).collect();
                    let blob = self.node.create_property_blob(&*clips)?;
                    change.add_property(plane.handle, property, blob);
                    Some(blob)
                }
                (Some(property), None) => {
                    change.add_raw_property(plane.handle.into(), property, 0);
                    None
                }
                _ => None,
            };
            let flags = AtomicCommitFlags::NONBLOCK | AtomicCommitFlags::PAGE_FLIP_EVENT;
            let done = self.node.atomic_commit(flags, change);
            if let Some(blob) = blob {
                let _ = self.node.destroy_property_blob(blob.into());
            }
            done
        })
    }

    fn flush(&self, buffer: usize, written: &[PixelRect]) {
        let _ = self.with(|output| {
            if output.flushes {
                let side = |side: u32| u16::try_from(side).unwrap_or(u16::MAX);
                let clip = |rect: &PixelRect| {
                    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
                    ClipRect::new(side(rect.x), side(rect.y), side(right), side(bottom))
                };
                let clips: Vec<ClipRect> = written.iter().map(clip).collect();
                let frame = output.buffers[buffer].frame;
                output.flushes = self.node.dirty_framebuffer(frame, &clips).is_ok();
            }
            Ok(())
        });
    }

    fn take_flips(&self) -> io::Result<bool> {
        let events = match self.node.receive_events() {
            Ok(events) => events,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        };
        let flips = events.filter(|event| matches!(event, Event::PageFlip(_)));
        Ok(flips.count() > 0)
    }

    fn takes_clips(&self) -> bool {
        self.clips
    }

    fn set_cursor(&self, picture: Option<&Picture>) -> io::Result<()> {
        let side = |capability| {
            let side = self.node.get_driver_capability(capability);
            side.ok().filter(|side| *side > 0).unwrap_or(64) as u32
        };
        let size = (
            side(DriverCapability::CursorWidth),
            side(DriverCapability::CursorHeight),
        );
        self.with(|output| {
            let Some(picture) = picture else {
                return self.show_cursor(output.crtc, None);
            };
            if picture.size.0 > size.0 || picture.size.1 > size.1 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let mut memory = self
                .node
                .create_dumb_buffer(size, DrmFourcc::Argb8888, 32)?;
            let pitch = memory.pitch() as usize;
            let filled = self.node.map_dumb_buffer(&mut memory).map(|mut bytes| {
                bytes.fill(0);
                let rows = picture.pixels.chunks_exact(picture.size.0 as usize);
                for (row, into) in rows.zip(bytes.chunks_exact_mut(pitch)) {
                    put(row, into);
                }
            });
            let shown = filled.and_then(|()| self.show_cursor(output.crtc, Some(&memory)));
            let old = match shown {
                Ok(()) => output.cursor.replace(memory),
                Err(_) => Some(memory),
            };
            if let Some(old) = old {
                let _ = self.node.destroy_dumb_buffer(old);
            }
            shown
        })
    }

    #[expect(
        deprecated,
        reason = "it works on every card, also beside atomic changes"
    )]
    fn move_cursor(&self, x: i32, y: i32) -> io::Result<()> {
        self.with(|output| self.node.move_cursor(output.crtc, (x, y)))
    }
}

/// Writes a row of pixels as the card reads them.
pub(super) fn put(row: &[u32], into: &mut [u8]) {
    let (into, _) = into.as_chunks_mut::<4>();
    for (into, pixel) in into.iter_mut().zip(row) {
        *into = pixel.to_le_bytes();
    }
}

fn name(info: &connector::Info) -> String {
    format!("{}-{}", info.interface().as_str(), info.interface_id())
}

fn describe(info: &connector::Info) -> Monitor {
    let modes = info.modes().iter();
    let preferred = |mode: &drm::control::Mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED);
    Monitor {
        name: name(info),
        preferred: modes.clone().position(preferred).unwrap_or(0),
        modes: modes
            .map(|mode| Mode {
                width: mode.size().0.into(),
                height: mode.size().1.into(),
                refresh: Some(mode.vrefresh()).filter(|rate| *rate > 0),
            })
            .collect(),
        millimetres: info.size().filter(|size| size.0 > 0 && size.1 > 0),
    }
}
