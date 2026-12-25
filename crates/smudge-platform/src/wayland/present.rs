//! Frames of the CPU renderer on a Wayland surface.

use std::io;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::PixelRect;
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_shm::Format;
use wayland_client::protocol::wl_shm_pool::{self, WlShmPool};
use wayland_client::{Connection, Dispatch, QueueHandle};
use web_time::Instant;

use super::State;
use super::window::Shown;
use crate::error::{BackendError, PlatformError};
use crate::present::{
    Attempt, CpuFrames, DamageHistory, PresentStats, PresentedFrame, missing_region,
};
use crate::shm::OutgoingBuffer;

/// The most buffers a window keeps: one that shows, one that waits to show and
/// one to write.
const MAX_BUFFERS: usize = 3;

/// A buffer and what the compositor calls it.
struct Slot {
    memory: OutgoingBuffer,
    buffer: WlBuffer,
    /// Whether the compositor has let go of it since the last look.
    released: Arc<AtomicBool>,
    /// How many presents ago it was written, or zero for a new one.
    age: u8,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// Draws the frames of a window into memory of its own, and copies what a
/// buffer misses to the compositor.
pub(crate) struct ShmPresenter {
    shown: Rc<Shown>,
    /// The renderer.
    pub(crate) frames: CpuFrames,
    /// The last frame.
    pixels: Vec<u32>,
    /// Whether [`ShmPresenter::pixels`] holds a frame.
    drawn: bool,
    size: (u32, u32),
    slots: Vec<Slot>,
    /// What each of the last frames changed.
    history: DamageHistory,
    /// What the compositor shows is older than the last frame.
    behind: bool,
    /// Scratch for what a buffer misses.
    missing: Vec<PixelRect>,
    /// What keeps the handle of the window as another renderer would.
    #[cfg(test)]
    _keeper: Option<crate::raw_handle::tests::Keeper>,
}

impl ShmPresenter {
    /// Presents to the window `shown` at `size` physical pixels.
    pub(super) fn new(
        shown: &Rc<Shown>,
        size: (u32, u32),
        show_damage: bool,
    ) -> Result<ShmPresenter, PlatformError> {
        Ok(ShmPresenter {
            shown: Rc::clone(shown),
            pixels: blank(size)?,
            frames: CpuFrames::with_alpha(size.0, size.1, show_damage),
            drawn: false,
            size,
            slots: Vec::new(),
            history: DamageHistory::default(),
            behind: false,
            missing: Vec::new(),
            #[cfg(test)]
            _keeper: crate::raw_handle::tests::Keeper::of(
                shown.handles().and_then(|surface| surface.upgrade()),
            ),
        })
    }

    /// Takes the window's new extent.
    pub(crate) fn resize(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<(), PlatformError> {
        let size = (width.get(), height.get());
        if size != self.size {
            self.pixels = Vec::new();
            self.pixels = blank(size)?;
            self.slots.clear();
            self.size = size;
        }
        self.frames.resize(size.0, size.1);
        self.history.clear();
        self.drawn = false;
        Ok(())
    }

    /// Draws the frame and hands it to the compositor, which tells when to draw
    /// the next one. A frame that changed nothing waits for the same word, and
    /// hands over nothing, because the compositor keeps what it shows.
    pub(crate) fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        driven: bool,
    ) -> Result<Attempt<(PresentedFrame, Duration)>, PlatformError> {
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(Attempt::Skipped);
        }
        let shows = self.drawn && !self.behind;
        let answers = self.shown.is_unanswered();
        if !answers && self.frames.skips(frame, over, driven || shows) {
            self.shown.await_next_frame();
            self.shown.commit();
            return Ok(Attempt::Skipped);
        }
        let age = u8::from(self.drawn);
        let drawn = self.frames.draw(frame, over, age, &mut self.pixels);
        self.frames.presented(frame);
        self.drawn = true;
        let start = Instant::now();
        let free = self.free_slot().map_err(handing_over)?;
        let Some(free) = free else {
            self.remember(drawn.with_damage);
            self.behind = true;
            return Ok(Attempt::Missed);
        };
        let slot = &mut self.slots[free];
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: self.size.0,
            height: self.size.1,
        };
        let region = self.frames.region();
        let known = missing_region(
            slot.age,
            region,
            !drawn.with_damage,
            &self.history,
            &mut self.missing,
        );
        if !known {
            self.missing.clear();
            self.missing.push(whole);
        }
        slot.memory
            .write(&self.pixels, &self.missing)
            .map_err(handing_over)?;
        slot.memory.hold();
        let with_damage = drawn.with_damage && !self.behind;
        let changed = if with_damage { region } else { &[whole] };
        let opaque = frame.clear_color.is_opaque();
        self.shown.present(&slot.buffer, changed, opaque);
        let buffer_age = slot.age;
        self.remember(drawn.with_damage);
        self.slots[free].age = 1;
        self.behind = false;
        let bytes = self.missing.iter().map(|rect| u64::from(rect.height));
        Ok(Attempt::Presented((
            PresentedFrame {
                stats: PresentStats {
                    buffer_age,
                    with_damage,
                    bytes_copied: bytes.sum::<u64>() * u64::from(self.size.0) * 4,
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

    /// Notes the damage of the last frame, so that every buffer is one frame
    /// older.
    fn remember(&mut self, with_damage: bool) {
        self.history.push(self.frames.region(), !with_damage);
        for slot in &mut self.slots {
            if slot.age > 0 {
                slot.age = slot.age.saturating_add(1);
            }
        }
    }

    /// Returns the place of the newest buffer that the compositor does not
    /// read, which misses the least, or of another one if there may be more.
    fn free_slot(&mut self) -> io::Result<Option<usize>> {
        for slot in &mut self.slots {
            if slot.released.swap(false, Ordering::Relaxed) {
                slot.memory.release();
            }
        }
        let each = self.slots.iter().enumerate();
        let free = each
            .filter(|(_, slot)| !slot.memory.is_held())
            .min_by_key(|(_, slot)| slot.age);
        if let Some((at, _)) = free {
            return Ok(Some(at));
        }
        if self.slots.len() == MAX_BUFFERS {
            return Ok(None);
        }
        let memory = OutgoingBuffer::new(self.size.0, self.size.1)?;
        let released = Arc::new(AtomicBool::new(false));
        let shell = &self.shown.shell;
        let buffer = shell.buffer(&memory, self.size, Format::Argb8888, Arc::clone(&released));
        self.slots.push(Slot {
            memory,
            buffer,
            released,
            age: 0,
        });
        Ok(Some(self.slots.len() - 1))
    }
}

/// Returns memory for a frame of `size` physical pixels, which has to fit into a
/// buffer.
fn blank((width, height): (u32, u32)) -> Result<Vec<u32>, PlatformError> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels > i32::MAX as u64 / 4 {
        return Err(
            BackendError::new("the window is too large", format!("{width} x {height}")).into(),
        );
    }
    Ok(vec![0; pixels as usize])
}

/// Says that a frame did not reach the compositor because of `error`.
fn handing_over(error: io::Error) -> PlatformError {
    BackendError::new("the frame could not be handed over", error).into()
}

impl Dispatch<WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        released: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            released.store(true, Ordering::Relaxed);
        }
    }
}

impl Dispatch<WlShmPool, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlShmPool,
        _: wl_shm_pool::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
