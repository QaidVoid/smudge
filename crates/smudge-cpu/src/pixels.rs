//! Drawing into pixels somebody else laid out.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::PixelRect;
use smudge_core::paint::PixelMove;

use crate::renderer::{Extent, Format, Painter, copy_moves, inside_surface};

/// The order of the four bytes of a pixel in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelOrder {
    /// Red, green, blue, alpha.
    Rgba,
    /// Blue, green, red, alpha.
    Bgra,
}

/// Why the caller's pixels cannot take a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PixelsError {
    /// The stride does not hold a row or is no multiple of four.
    Stride,
    /// The slice ends before the last row does.
    Length {
        /// How many bytes the surface needs.
        needed: u64,
    },
    /// This damaged rectangle reaches outside the surface, so the frame was
    /// made for a surface of another size.
    Damage(PixelRect),
}

impl std::fmt::Display for PixelsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PixelsError::Stride => {
                f.write_str("the stride must hold a row and be a multiple of four")
            }
            PixelsError::Length { needed } => {
                write!(f, "the pixels must hold {needed} bytes")
            }
            PixelsError::Damage(rect) => write!(f, "{rect:?} reaches outside the surface"),
        }
    }
}

impl std::error::Error for PixelsError {}

/// Repaints the damaged part of each frame straight into the caller's pixels,
/// whose rows can lie apart and whose size can differ from frame to frame.
///
/// The renderer keeps nothing of a surface, only its glyph masks and scratch
/// buffers, so one of them serves any number of surfaces.
///
/// ```
/// use smudge_core::app::FrameOutput;
/// use smudge_core::geometry::{Color, PixelRect};
/// use smudge_core::paint::{DisplayList, ExternalTable};
/// use smudge_cpu::{ChannelOrder, PixelRenderer};
///
/// let mut pixels = vec![0; 32];
/// PixelRenderer::new().render_into(
///     &FrameOutput {
///         list: &DisplayList::new(),
///         externals: &ExternalTable::default(),
///         damage: &[PixelRect { x: 0, y: 0, width: 2, height: 2 }],
///         full: true,
///         clear_color: Color::rgb(10, 20, 30),
///         scale: 1.0,
///     },
///     &mut pixels,
///     (2, 2),
///     16,
///     ChannelOrder::Bgra,
/// )?;
///
/// assert_eq!(pixels[..8], [30, 20, 10, 255, 30, 20, 10, 255]);
/// assert_eq!(pixels[8..16], [0; 8]);
/// # Ok::<(), smudge_cpu::PixelsError>(())
/// ```
pub struct PixelRenderer {
    /// The state that survives between frames.
    painter: Painter,
}

impl Default for PixelRenderer {
    fn default() -> PixelRenderer {
        PixelRenderer::new()
    }
}

impl PixelRenderer {
    /// Creates a renderer with an empty glyph cache.
    pub fn new() -> PixelRenderer {
        PixelRenderer {
            painter: Painter::new(),
        }
    }

    /// Repaints the damaged rectangles of `frame` into `pixels`, which hold a
    /// surface of `size` physical pixels.
    ///
    /// A pixel takes four bytes in `order`, with its colors multiplied by its
    /// alpha. `stride` is the number of bytes between the starts of two rows,
    /// a multiple of four. Every pixel inside a rectangle of
    /// [`FrameOutput::damage`] ends up as a full repaint of the frame gives
    /// it. Every other byte is left alone.
    ///
    /// # Errors
    ///
    /// Returns the reason and writes nothing when `stride` is not a multiple
    /// of four or shorter than a row, when `pixels` ends before the last row
    /// does, or when a damaged rectangle reaches outside the surface.
    pub fn render_into(
        &mut self,
        frame: &FrameOutput<'_>,
        pixels: &mut [u8],
        size: (u32, u32),
        stride: u32,
        order: ChannelOrder,
    ) -> Result<(), PixelsError> {
        self.render_into_copied(frame, pixels, size, stride, order, &[])
    }

    /// Moves the pixels of `copies` within `pixels`, one after the other, and
    /// draws the damage of `frame` after that, as [`PixelRenderer::render_into`]
    /// does.
    ///
    /// # Errors
    ///
    /// The same as [`PixelRenderer::render_into`], also for a copy that reads
    /// or writes outside the surface.
    #[doc(hidden)]
    pub fn render_into_copied(
        &mut self,
        frame: &FrameOutput<'_>,
        pixels: &mut [u8],
        (width, height): (u32, u32),
        stride: u32,
        order: ChannelOrder,
        copies: &[PixelMove],
    ) -> Result<(), PixelsError> {
        let row = u64::from(width) * 4;
        if !stride.is_multiple_of(4) || u64::from(stride) < row {
            return Err(PixelsError::Stride);
        }
        let needed = match (width, height) {
            (0, _) | (_, 0) => 0,
            _ => u64::from(stride) * u64::from(height - 1) + row,
        };
        if (pixels.len() as u64) < needed {
            return Err(PixelsError::Length { needed });
        }
        let mut damage = frame.damage.iter();
        if let Some(rect) = damage.find(|rect| !inside_surface(**rect, width, height)) {
            return Err(PixelsError::Damage(*rect));
        }
        let mut copied = copies.iter().flat_map(|copy| {
            let source = copy.source;
            let moved = PixelRect {
                x: source.x.wrapping_add_signed(copy.dx),
                y: source.y.wrapping_add_signed(copy.dy),
                ..source
            };
            [source, moved]
        });
        if let Some(rect) = copied.find(|rect| !inside_surface(*rect, width, height)) {
            return Err(PixelsError::Damage(rect));
        }
        if needed == 0 {
            return Ok(());
        }
        copy_moves(pixels, stride / 4, copies);
        let extent = Extent {
            width,
            height,
            row: stride / 4,
        };
        let format = match order {
            ChannelOrder::Rgba => Format::Rgba,
            ChannelOrder::Bgra => Format::Bgra,
        };
        self.painter.paint(pixels, extent, frame, format, None);
        Ok(())
    }
}

/// Swaps the red and the blue channel of the pixels in `rect`, whose rows
/// start `row` pixels apart.
pub(crate) fn to_bgra(pixels: &mut [u8], row: u32, rect: PixelRect) {
    let (all, _) = pixels.as_chunks_mut::<4>();
    for y in rect.y..rect.y + rect.height {
        let start = y as usize * row as usize + rect.x as usize;
        for pixel in &mut all[start..start + rect.width as usize] {
            let word = u32::from_le_bytes(*pixel);
            let swapped = word & 0xff00_ff00 | (word & 0xff) << 16 | word >> 16 & 0xff;
            *pixel = swapped.to_le_bytes();
        }
    }
}

#[cfg(test)]
#[path = "pixels_tests.rs"]
mod tests;
