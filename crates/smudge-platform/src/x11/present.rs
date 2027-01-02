//! Frames of the CPU renderer in an X11 window.

use std::io;
use std::num::NonZeroU32;
use std::os::fd::AsFd;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::PixelRect;
use web_time::Instant;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::shm::{ConnectionExt as _, Seg};
use x11rb::protocol::xproto::{ConnectionExt as _, Drawable, Gcontext, ImageFormat, Window};

use super::Shell;
use super::look::Look;
use super::pace::PATIENCE;
use super::window::Shown;
use crate::error::{BackendError, PlatformError};
use crate::present::{Attempt, CpuFrames, FrameCause, PresentStats, PresentedFrame};
use crate::shm::{OutgoingBuffer, blank};

/// The bytes of a request that carries pixels, without the pixels.
const HEADER: usize = 28;

/// What a window shows, which the server does not keep for it.
pub(super) struct Picture {
    size: (u32, u32),
    /// One word `0xAARRGGBB` for each pixel.
    pixels: Vec<u32>,
    /// Whether the pixels are those of a frame.
    drawn: bool,
    /// The same pixels in memory that the server reads, where it can.
    segment: Option<Segment>,
}

/// Memory that the server reads the pixels from.
struct Segment {
    id: Seg,
    memory: OutgoingBuffer,
    /// How many times the server was asked to read it and has not said that it did.
    reads: u32,
    /// When it was asked while it read nothing.
    since: Instant,
}

impl Picture {
    /// Creates the picture of a window with `size` physical pixels, which shows
    /// nothing yet.
    fn new(shell: &Shell, look: &Look, size: (u32, u32)) -> Result<Picture, PlatformError> {
        let is_shared = shell.shares.get() && look.layout.is_direct() && size.0 > 0 && size.1 > 0;
        let segment = is_shared.then(|| Segment::new(shell, size)).flatten();
        Ok(Picture {
            size,
            pixels: blank(size)?,
            drawn: false,
            segment,
        })
    }

    /// Returns whether the server still reads the shared pixels.
    fn is_held(&self) -> bool {
        self.segment
            .as_ref()
            .is_some_and(|segment| segment.memory.is_held())
    }

    fn whole(&self) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            width: self.size.0,
            height: self.size.1,
        }
    }

    /// Shows the part `rect` of the picture in `window`.
    fn put(&mut self, shell: &Shell, look: &Look, window: Window, gc: Gcontext, rect: PixelRect) {
        let Some(rect) = self.whole().intersect(rect) else {
            return;
        };
        let Some(segment) = &mut self.segment else {
            put_strips(shell, look, (window, gc), &self.pixels, self.size.0, rect);
            return;
        };
        let sent = shell.connection.shm_put_image(
            window,
            gc,
            self.size.0 as u16,
            self.size.1 as u16,
            rect.x as u16,
            rect.y as u16,
            rect.width as u16,
            rect.height as u16,
            rect.x as i16,
            rect.y as i16,
            look.depth,
            ImageFormat::Z_PIXMAP.into(),
            true,
            segment.id,
            0,
        );
        if sent.is_ok() {
            if segment.reads == 0 {
                segment.since = Instant::now();
            }
            segment.reads += 1;
            segment.memory.hold();
        }
    }

    /// Lets go of the memory that the server cannot read.
    fn unshare(&mut self, shell: &Shell) {
        if let Some(segment) = self.segment.take() {
            segment.detach(shell);
        }
    }
}

impl Segment {
    /// Shares memory for `size` pixels with the server, unless the system has none.
    /// The server answers with an error if it cannot read it, which ends all sharing.
    fn new(shell: &Shell, size: (u32, u32)) -> Option<Segment> {
        let memory = OutgoingBuffer::new(size.0, size.1).ok()?;
        let handle = memory.as_fd().try_clone_to_owned().ok()?;
        let id = shell.connection.generate_id().ok()?;
        shell.connection.shm_attach_fd(id, handle, true).ok()?;
        Some(Segment {
            id,
            memory,
            reads: 0,
            since: Instant::now(),
        })
    }

    fn detach(&self, shell: &Shell) {
        let _ = shell.connection.shm_detach(self.id);
    }
}

/// Sends the part `rect` of `pixels`, which have `width` words in a row, in as many
/// requests as their greatest length asks for.
pub(super) fn put_strips(
    shell: &Shell,
    look: &Look,
    (target, gc): (Drawable, Gcontext),
    pixels: &[u32],
    width: u32,
    rect: PixelRect,
) {
    let connection = &shell.connection;
    let room = connection.maximum_request_bytes().saturating_sub(HEADER);
    let layout = look.layout;
    let columns = (room / layout.pixel()).saturating_sub(4).max(1);
    let columns = columns.min(rect.width as usize) as u32;
    let rows = (room / layout.row(columns as usize)).clamp(1, rect.height as usize) as u32;
    let mut data = Vec::new();
    for top in (0..rect.height).step_by(rows as usize) {
        for left in (0..rect.width).step_by(columns as usize) {
            let (x, y) = (rect.x + left, rect.y + top);
            let strip = (columns.min(rect.width - left), rows.min(rect.height - top));
            data.clear();
            for row in y..y + strip.1 {
                let start = row as usize * width as usize + x as usize;
                layout.write(&pixels[start..][..strip.0 as usize], &mut data);
            }
            let sent = connection.put_image(
                ImageFormat::Z_PIXMAP,
                target,
                gc,
                strip.0 as u16,
                strip.1 as u16,
                x as i16,
                y as i16,
                0,
                look.depth,
                &data,
            );
            if sent.is_err() {
                return;
            }
        }
    }
}

impl Shown {
    /// Shows the part `rect` of the last frame again, which the server lost.
    pub(super) fn repair(&self, rect: PixelRect) {
        let objects = self.objects.borrow();
        if let Some(objects) = objects.as_ref()
            && let Some(picture) = self.picture.borrow_mut().as_mut()
            && picture.drawn
        {
            picture.put(&self.shell, &self.look, objects.window, objects.gc, rect);
        }
    }

    /// Notes that the server has read the memory `segment` once.
    pub(super) fn read_from(&self, segment: Seg) {
        if let Some(picture) = self.picture.borrow_mut().as_mut()
            && let Some(own) = picture.segment.as_mut().filter(|own| own.id == segment)
        {
            own.reads = own.reads.saturating_sub(1);
            if own.reads == 0 {
                own.memory.release();
            }
        }
    }

    /// Returns whether the server still reads the memory of the last frame.
    pub(super) fn is_read(&self) -> bool {
        self.picture.borrow().as_ref().is_some_and(Picture::is_held)
    }

    /// Returns when the server must have read the memory of the last frame, if it
    /// still does.
    pub(super) fn read_until(&self) -> Option<Instant> {
        let picture = self.picture.borrow();
        let picture = picture.as_ref().filter(|picture| picture.is_held())?;
        Some(picture.segment.as_ref()?.since + PATIENCE)
    }

    /// Sends the pixels themselves from now on, starting with all of the last frame.
    pub(super) fn stop_sharing(&self) {
        if let Some(picture) = self.picture.borrow_mut().as_mut() {
            picture.unshare(&self.shell);
        }
        self.repair(PixelRect {
            x: 0,
            y: 0,
            width: u32::MAX,
            height: u32::MAX,
        });
    }

    /// Lets go of the last frame.
    pub(super) fn drop_picture(&self) {
        if let Some(mut picture) = self.picture.take() {
            picture.unshare(&self.shell);
        }
    }
}

/// Draws the frames of a window into memory of its own, and shows what changed.
pub(crate) struct X11Presenter {
    shown: Rc<Shown>,
    /// The renderer.
    pub(crate) frames: CpuFrames,
    size: (u32, u32),
    /// Whether the window shows something older than the last frame.
    behind: bool,
}

impl X11Presenter {
    /// Presents to the window `shown` at `size` physical pixels.
    pub(super) fn new(
        shown: &Rc<Shown>,
        size: (u32, u32),
        show_damage: bool,
    ) -> Result<X11Presenter, PlatformError> {
        shown.drop_picture();
        let picture = Picture::new(&shown.shell, &shown.look, size)?;
        shown.picture.replace(Some(picture));
        let frames = match shown.look.depth {
            32 => CpuFrames::with_alpha,
            _ => CpuFrames::new,
        };
        Ok(X11Presenter {
            shown: Rc::clone(shown),
            frames: frames(size.0, size.1, show_damage),
            size,
            behind: false,
        })
    }

    /// Takes the window's new extent.
    pub(crate) fn resize(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<(), PlatformError> {
        let size = (width.get(), height.get());
        let shown = &self.shown;
        if size != self.size {
            shown.drop_picture();
            let picture = Picture::new(&shown.shell, &shown.look, size)?;
            shown.picture.replace(Some(picture));
            self.size = size;
        } else if let Some(picture) = shown.picture.borrow_mut().as_mut() {
            picture.drawn = false;
        }
        self.frames.resize(size.0, size.1);
        Ok(())
    }

    /// Draws the frame, and sends what it changed to the server, which tells when to
    /// draw the next one. A frame that changed nothing waits for the same word.
    pub(crate) fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        cause: FrameCause,
    ) -> Result<Attempt<(PresentedFrame, Duration)>, PlatformError> {
        let shown = &self.shown;
        let mut picture = shown.picture.borrow_mut();
        let Some(picture) = picture
            .as_mut()
            .filter(|_| self.size.0 > 0 && self.size.1 > 0)
        else {
            return Ok(Attempt::Skipped);
        };
        let shows = picture.drawn && !self.behind;
        if self.frames.skips(frame, over, cause.skips_unchanged(shows)) {
            shown.await_next_frame();
            shown.answer_resize();
            return Ok(Attempt::Skipped);
        }
        let age = u8::from(picture.drawn);
        let drawn = self.frames.draw(frame, over, age, &mut picture.pixels);
        self.frames.presented(frame);
        picture.drawn = true;
        if picture.is_held() {
            self.behind = true;
            return Ok(Attempt::Missed);
        }
        let start = Instant::now();
        let whole = [picture.whole()];
        let with_damage = drawn.with_damage && !self.behind;
        let changed = if with_damage {
            self.frames.region()
        } else {
            &whole
        };
        if let Some(segment) = &mut picture.segment {
            segment
                .memory
                .write(&picture.pixels, changed)
                .map_err(handing_over)?;
        }
        if let Some(objects) = shown.objects.borrow().as_ref() {
            for &rect in changed {
                picture.put(&shown.shell, &shown.look, objects.window, objects.gc, rect);
            }
        }
        shown.await_next_frame();
        shown.answer_resize();
        self.behind = false;
        let bytes = changed.iter().map(|rect| rect.area()).sum::<u64>() * 4;
        Ok(Attempt::Presented((
            PresentedFrame {
                stats: PresentStats {
                    buffer_age: age,
                    with_damage,
                    bytes_copied: drawn.bytes_copied + bytes,
                    surface_width: self.size.0,
                    surface_height: self.size.1,
                    raster: drawn.raster,
                    acquire: Duration::ZERO,
                    present: drawn.copy + start.elapsed(),
                    renderer: "cpu",
                },
                coverage: drawn.coverage,
            },
            drawn.overlay,
        )))
    }
}

/// Says that a frame did not reach the server because of `error`.
fn handing_over(error: io::Error) -> PlatformError {
    BackendError::new("the frame could not be handed over", error).into()
}
