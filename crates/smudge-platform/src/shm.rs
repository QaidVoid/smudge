//! Memory that carries a window's pixels to a display server.
//!
//! The server receives the memory's descriptor and maps it. Common servers
//! map it for writing as well, and refuse memory that is sealed against that,
//! so another program can change these bytes at any time. They are therefore
//! never mapped here, only written with system calls, and the frame itself
//! stays in memory of its own.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use smudge_core::geometry::PixelRect;

use crate::error::{BackendError, PlatformError};

/// The memory of one window buffer, with one `0x00RRGGBB` entry in native
/// byte order per pixel and no gap between the rows.
///
/// Its size is sealed, so a server can read all of it for as long as it holds
/// the descriptor. A window of another size needs another buffer.
#[derive(Debug)]
pub(crate) struct OutgoingBuffer {
    /// The memory, which has no name in the file system.
    file: File,
    /// The size in bytes.
    #[cfg(any(feature = "wayland", test))]
    size: i32,
    /// The pixels in a row.
    width: u32,
    /// Whether the server may be reading the pixels.
    held: bool,
}

impl OutgoingBuffer {
    /// Creates a black buffer of `width` by `height` physical pixels, which
    /// the server does not hold.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`] when the size in bytes does not
    /// fit an `i32`, which is how the display protocol counts it, and the
    /// system's error when it gives no memory.
    pub(crate) fn new(width: u32, height: u32) -> io::Result<OutgoingBuffer> {
        let size = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .and_then(|bytes| i32::try_from(bytes).ok())
            .ok_or(io::ErrorKind::InvalidInput)?;
        let file = File::from(memfd_create(
            "smudge-window",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?);
        file.set_len(size.unsigned_abs().into())?;
        fcntl_add_seals(&file, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
        Ok(OutgoingBuffer {
            file,
            #[cfg(any(feature = "wayland", test))]
            size,
            width,
            held: false,
        })
    }

    /// Returns the size in bytes.
    #[cfg(any(feature = "wayland", test))]
    pub(crate) fn size(&self) -> i32 {
        self.size
    }

    /// Records that the server got the buffer to show, so its pixels stay as
    /// they are until [`OutgoingBuffer::release`].
    pub(crate) fn hold(&mut self) {
        self.held = true;
    }

    /// Records that the server does not read the buffer anymore.
    pub(crate) fn release(&mut self) {
        self.held = false;
    }

    /// Returns whether the server may be reading the buffer.
    pub(crate) fn is_held(&self) -> bool {
        self.held
    }

    /// Copies the rows that `damage` touches from `frame`, which holds every
    /// pixel of the window.
    ///
    /// Whole rows are copied, because each rectangle then takes one system
    /// call, whose cost outweighs that of the pixels beside the rectangle.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::ResourceBusy`] and copies nothing while the
    /// server holds the buffer. Any other error is the system's, for example
    /// when no memory is left, and leaves the pixels of `damage` unknown.
    ///
    /// # Panics
    ///
    /// Panics when `damage` reaches below the end of `frame`, which means the
    /// frame was produced for a window of another size.
    pub(crate) fn write(&mut self, frame: &[u32], damage: &[PixelRect]) -> io::Result<()> {
        if self.held {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let row = self.width as usize;
        for rect in damage {
            let start = rect.y as usize * row;
            let rows = &frame[start..][..rect.height as usize * row];
            self.file
                .write_all_at(bytemuck::cast_slice(rows), start as u64 * 4)?;
        }
        Ok(())
    }
}

impl AsFd for OutgoingBuffer {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

/// Returns memory for a frame of `size` physical pixels, which has to fit into a
/// buffer.
pub(crate) fn blank((width, height): (u32, u32)) -> Result<Vec<u32>, PlatformError> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels > i32::MAX as u64 / 4 {
        return Err(
            BackendError::new("the window is too large", format!("{width} x {height}")).into(),
        );
    }
    Ok(vec![0; pixels as usize])
}

#[cfg(test)]
#[path = "shm_tests.rs"]
mod tests;
