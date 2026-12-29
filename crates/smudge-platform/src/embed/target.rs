//! The pixels a host lends, and what its buffers still show.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::PixelRect;
use smudge_core::paint::FrameKey;
use smudge_core::window::SurfaceId;
use smudge_cpu::{ChannelOrder, PixelRenderer};
#[cfg(feature = "gpu")]
use smudge_gpu::{GpuDevice, GpuError, TextureRenderer, wgpu::Texture};

use crate::present::{DamageHistory, Moves, key_of, missing_region};

/// How many pieces of damage discarded frames may leave before the next frame
/// repaints everything.
const MAX_CARRIED: usize = 64;

/// How the four bytes of a pixel are laid out, under the names display
/// servers give the formats on a little-endian machine.
///
/// The colors of the formats with alpha are multiplied by it. A surface whose
/// clear color is translucent needs one of those, because a format without
/// alpha loses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// Blue, green, red and a byte without meaning.
    Xrgb8888,
    /// Blue, green, red and alpha.
    Argb8888,
    /// Red, green, blue and a byte without meaning.
    Xbgr8888,
    /// Red, green, blue and alpha.
    Abgr8888,
}

/// The pixels of a buffer that a surface is drawn into.
pub struct PixelTarget<'a> {
    /// The bytes, which hold `stride * (height - 1) + width * 4` of them or
    /// more.
    pub pixels: &'a mut [u8],
    /// The number of pixels in a row.
    pub width: u32,
    /// The number of rows.
    pub height: u32,
    /// The number of bytes from the start of a row to the start of the next,
    /// a multiple of four.
    pub stride: u32,
    /// The layout of a pixel.
    pub format: PixelFormat,
    /// How many shown frames ago the buffer was drawn. One means that it holds
    /// the frame on the screen, two the frame before that, and zero that its
    /// contents are unknown.
    ///
    /// A buffer whose frame was discarded has unknown contents.
    pub age: u8,
}

/// Why a target cannot take the frame of a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BadTarget {
    /// The target has another size than the surface.
    Size {
        /// The width and height of the surface in physical pixels.
        surface: (u32, u32),
        /// The width and height of the target.
        target: (u32, u32),
    },
    /// The stride does not hold a row or is no multiple of four.
    Stride,
    /// The slice ends before the last row does.
    Length {
        /// How many bytes the target needs.
        needed: usize,
    },
    /// The texture has a shape, a usage or a format that no frame can be drawn
    /// into, as [`Embedded::render_gpu`](super::Embedded::render_gpu) tells.
    #[cfg(feature = "gpu")]
    Texture,
}

impl std::fmt::Display for BadTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            BadTarget::Size { surface, target } => write!(
                f,
                "the surface has {}x{} pixels and the target {}x{}",
                surface.0, surface.1, target.0, target.1
            ),
            BadTarget::Stride => {
                f.write_str("the stride must hold a row and be a multiple of four")
            }
            BadTarget::Length { needed } => {
                write!(f, "the target must hold {needed} bytes")
            }
            #[cfg(feature = "gpu")]
            BadTarget::Texture => f.write_str("the texture cannot take a frame"),
        }
    }
}

impl PixelTarget<'_> {
    /// Checks that the target can hold a surface of `size` physical pixels.
    pub(super) fn check(&self, size: (u32, u32)) -> Result<(), BadTarget> {
        let target = (self.width, self.height);
        if target != size {
            return Err(BadTarget::Size {
                surface: size,
                target,
            });
        }
        let row = u64::from(self.width) * 4;
        let stride = u64::from(self.stride);
        if stride < row || !stride.is_multiple_of(4) {
            return Err(BadTarget::Stride);
        }
        let needed = stride * u64::from(self.height.saturating_sub(1)) + row;
        let needed = usize::try_from(needed).unwrap_or(usize::MAX);
        if self.pixels.len() < needed {
            return Err(BadTarget::Length { needed });
        }
        Ok(())
    }
}

/// Checks that `texture` can take a frame of `size` physical pixels.
#[cfg(feature = "gpu")]
pub(super) fn check_texture(texture: &Texture, size: (u32, u32)) -> Result<(), BadTarget> {
    let target = (texture.width(), texture.height());
    if !TextureRenderer::supports(texture) {
        return Err(BadTarget::Texture);
    }
    if target != size {
        return Err(BadTarget::Size {
            surface: size,
            target,
        });
    }
    Ok(())
}

/// Names one render of a surface, so that its outcome cannot be taken for
/// that of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameToken {
    pub(super) surface: SurfaceId,
    render: u64,
}

/// What became of a rendered frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// The frame reached the screen.
    Shown,
    /// The frame never showed, for example because its page flip failed.
    Discarded,
}

/// What a render did.
#[derive(Debug)]
pub struct Rendered<'a> {
    /// The name of the render, for [`Embedded::presented`](super::Embedded::presented).
    pub token: FrameToken,
    /// What differs from the frame on the screen, in physical pixels of the
    /// target. It is empty when the screen shows the frame already.
    pub damage: &'a [PixelRect],
    /// What was drawn into the target, which covers `damage` and what the
    /// buffer missed since it was drawn last. This is what a copy of the
    /// target, such as a texture of its own, has to take over.
    pub written: &'a [PixelRect],
}

/// The frames of one surface: what its targets show, and the render whose
/// outcome is open.
#[derive(Default)]
pub(crate) struct Frames {
    size: (u32, u32),
    /// The frames that were shown.
    history: DamageHistory,
    /// How many renders there were, which names the last one.
    renders: u64,
    /// Whether the outcome of the last render is open.
    open: bool,
    /// Whether the last render was discarded, so its damage counts on.
    discarded: bool,
    /// Whether nothing is known of any target.
    reset: bool,
    /// What the last render changed since the last shown frame.
    damage: Vec<PixelRect>,
    /// Whether that is everything.
    full: bool,
    /// What the last render drew.
    written: Vec<PixelRect>,
    /// The key of the last render, if it had one.
    key: Option<FrameKey>,
    /// How the last render came from the frame before it.
    moves: Moves,
    /// What a target copies instead of drawing it.
    repairs: Moves,
    /// What draws the surface into the textures of the host.
    #[cfg(feature = "gpu")]
    textures: Option<TextureRenderer>,
}

impl Frames {
    /// Starts the frames of a surface of `size` physical pixels.
    pub(crate) fn new(size: (u32, u32)) -> Frames {
        Frames {
            size,
            reset: true,
            ..Frames::default()
        }
    }

    /// Takes the surface's new size.
    pub(crate) fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
        self.reset();
    }

    /// Forgets what the targets show, so the next frame repaints everything.
    pub(crate) fn reset(&mut self) {
        self.reset = true;
        self.open = false;
    }

    /// Draws `frame` into `target`, which passed its check.
    pub(crate) fn draw(
        &mut self,
        frame: &FrameOutput<'_>,
        target: &mut PixelTarget<'_>,
        renderer: &mut PixelRenderer,
    ) {
        let known = self.begin(frame.damage, frame.full, target.age);
        self.key = key_of(frame);
        self.moves.set(frame);
        if self.written.is_empty() {
            return;
        }
        let age = if known { target.age } else { 0 };
        let moved = self.repairs.find(age, frame, &self.history, &self.written);
        let (damage, copies) = match &self.repairs {
            repairs if moved => (&repairs.raster, &repairs.copies[..]),
            _ => (&self.written, &[][..]),
        };
        let order = match target.format {
            PixelFormat::Xrgb8888 | PixelFormat::Argb8888 => ChannelOrder::Bgra,
            PixelFormat::Xbgr8888 | PixelFormat::Abgr8888 => ChannelOrder::Rgba,
        };
        let drawn = renderer.render_into_copied(
            &FrameOutput { damage, ..*frame },
            target.pixels,
            self.size,
            target.stride,
            order,
            copies,
        );
        drawn.expect("the target passed its check, and the frame is one of its surface");
    }

    /// Draws all of `frame` into `texture`, whose size is that of the surface.
    ///
    /// # Errors
    ///
    /// Returns what the GPU refused. The render then counts as discarded.
    #[cfg(feature = "gpu")]
    pub(crate) fn draw_gpu(
        &mut self,
        frame: &FrameOutput<'_>,
        texture: &Texture,
        device: &GpuDevice,
    ) -> Result<(), GpuError> {
        self.begin(frame.damage, frame.full, 0);
        self.key = key_of(frame);
        self.moves.set(frame);
        let textures = &mut self.textures;
        let drawn = textures
            .get_or_insert_with(|| TextureRenderer::new(device))
            .render(frame, texture);
        if drawn.is_err() {
            self.open = false;
            self.discarded = true;
        }
        drawn
    }

    /// Lets go of what draws on the GPU.
    #[cfg(feature = "gpu")]
    pub(crate) fn leave_gpu(&mut self) {
        self.textures = None;
    }

    /// Opens a render that changes `damage`, or everything when `full`, decides
    /// what a target of `age` needs, and returns whether that is less than
    /// everything because the age tells what the target holds.
    ///
    /// A render nobody reported may or may not be on the screen, so the ages
    /// the host counts say nothing after it.
    fn begin(&mut self, damage: &[PixelRect], full: bool, age: u8) -> bool {
        let unreported = std::mem::replace(&mut self.open, true);
        if !unreported && !self.discarded {
            self.damage.clear();
            self.full = false;
        }
        let reset = std::mem::take(&mut self.reset);
        if reset {
            self.history.clear();
        }
        self.discarded = false;
        self.renders += 1;
        for &rect in damage {
            if !self.damage.contains(&rect) {
                self.damage.push(rect);
            }
        }
        self.full |= full || reset || self.damage.len() > MAX_CARRIED;
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: self.size.0,
            height: self.size.1,
        };
        if self.full {
            self.damage.clear();
            self.damage.push(whole);
        }
        let age = if unreported { 0 } else { age };
        let known = missing_region(
            age,
            &self.damage,
            self.full,
            &self.history,
            &mut self.written,
        );
        if !known {
            self.written.clear();
            self.written.push(whole);
        }
        known
    }

    /// Describes the last render, which was one of `surface`.
    pub(crate) fn rendered(&self, surface: SurfaceId) -> Rendered<'_> {
        Rendered {
            token: FrameToken {
                surface,
                render: self.renders,
            },
            damage: &self.damage,
            written: &self.written,
        }
    }

    /// Takes the outcome of the render `token` names, and returns whether what
    /// it changed is still to be shown. A render that changed nothing and one
    /// that another render followed leave everything as it was.
    pub(crate) fn presented(&mut self, token: FrameToken, outcome: Presentation) -> bool {
        if !self.open || token.render != self.renders {
            return false;
        }
        self.open = false;
        if self.damage.is_empty() {
            return false;
        }
        self.discarded = outcome == Presentation::Discarded;
        if !self.discarded {
            self.history
                .push_moved(&self.damage, self.full, self.key, &mut self.moves);
        }
        self.discarded
    }
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
