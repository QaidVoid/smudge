//! One reusable allocation for consecutive offscreen renderers of the same size.

use std::sync::Mutex;
use tiny_skia::{IntSize, Pixmap};

/// Fits a 1920 by 1080 RGBA surface without retaining larger display buffers.
const LIMIT: usize = 8 * 1024 * 1024;

/// Shared across threads so the idle budget is independent of the thread count.
pub(super) static SPARE: Spare = Spare(Mutex::new(None));

/// A renderer never waits for an idle allocation or holds the lock while clearing it.
#[derive(Default)]
pub(super) struct Spare(Mutex<Option<(IntSize, Vec<u8>)>>);

impl Spare {
    /// Takes the allocation out of circulation before making its pixels transparent.
    pub(super) fn take(&self, width: u32, height: u32) -> Option<Pixmap> {
        let (size, mut data) = self.0.try_lock().ok()?.take()?;
        if size.width() != width || size.height() != height {
            return None;
        }
        data.fill(0);
        Pixmap::from_vec(data, size)
    }

    /// Retains only the backing bytes and dimensions, never the renderer's caches.
    pub(super) fn offer(&self, pixmap: Pixmap) {
        let Some(size) = IntSize::from_wh(pixmap.width(), pixmap.height()) else {
            return;
        };
        let data = pixmap.take();
        if data.capacity() <= LIMIT
            && let Ok(mut slot) = self.0.try_lock()
            && slot.is_none()
        {
            *slot = Some((size, data));
        }
    }
}

#[cfg(test)]
#[path = "spare_tests.rs"]
mod tests;
