//! Drawing frames into textures that somebody else owns.

use smudge_core::app::FrameOutput;
use vello::wgpu::{
    BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Device, Error, ErrorFilter, Texture,
    TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};

use crate::encoder::Encoder;
use crate::pipeline_cache::ready_now;
use crate::surface::{GpuDevice, GpuError, check_extent, create_target, is_vello_format};

/// Draws the frames of one surface into textures of the caller, such as those
/// of a game or a compositor.
///
/// Every frame is drawn whole, whatever its damage says, so a texture needs to
/// hold nothing of the frames before. The pixels arrive with their colors
/// multiplied by their alpha.
///
/// The renderer is that of the [`GpuDevice`], so one of these for each of many
/// surfaces costs a texture of the size of the surface, and no pipelines.
pub struct TextureRenderer {
    shared: GpuDevice,
    encoder: Encoder,
    /// What vello draws into, and its size.
    target: Option<(TextureView, (u32, u32))>,
}

impl TextureRenderer {
    /// Creates a renderer that draws with `device`.
    pub fn new(device: &GpuDevice) -> TextureRenderer {
        TextureRenderer {
            encoder: Encoder::new(device.device.limits().max_texture_dimension_2d),
            shared: device.clone(),
            target: None,
        }
    }

    /// Returns whether a frame can be drawn into `texture`: it has two
    /// dimensions, one layer, one sample for each pixel, the usage
    /// [`TextureUsages::RENDER_ATTACHMENT`], and the format
    /// [`TextureFormat::Rgba8Unorm`] or [`TextureFormat::Bgra8Unorm`].
    pub fn supports(texture: &Texture) -> bool {
        texture.dimension() == TextureDimension::D2
            && texture.depth_or_array_layers() == 1
            && texture.sample_count() == 1
            && texture.usage().contains(TextureUsages::RENDER_ATTACHMENT)
            && is_vello_format(&texture.format())
    }

    /// Draws `frame` into the first mip level of `texture`, whose size is that
    /// of the frame's surface in physical pixels.
    ///
    /// The commands are submitted when this returns, and the GPU carries them
    /// out later. A command that the caller submits to the same queue
    /// afterwards sees the finished frame.
    ///
    /// The texture has to come from the device that this renderer draws with.
    /// One of another device of the same instance is refused. A texture of
    /// another instance cannot be told apart, and wgpu may panic on it.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::UnsupportedTexture`] when
    /// [`TextureRenderer::supports`] says no, [`GpuError::ZeroExtent`] or
    /// [`GpuError::SurfaceTooLarge`] for a size that cannot be drawn,
    /// [`GpuError::Device`] when the device refuses the commands, as for a
    /// texture that was destroyed, [`GpuError::SurfaceLost`] when the device is
    /// lost, and [`GpuError::Render`] when vello fails. The contents of the
    /// texture are undefined after the last three. None of them reaches the
    /// handler for uncaptured errors of the device.
    pub fn render(&mut self, frame: &FrameOutput<'_>, texture: &Texture) -> Result<(), GpuError> {
        if !TextureRenderer::supports(texture) {
            return Err(GpuError::UnsupportedTexture);
        }
        let size = (texture.width(), texture.height());
        check_extent(&self.shared.device, size.0, size.1)?;
        let device = self.shared.device.clone();
        let drawn = caught(&device, || self.draw(frame, texture, size));
        if drawn.is_err() {
            self.target = None;
        }
        drawn?
    }

    fn draw(
        &mut self,
        frame: &FrameOutput<'_>,
        texture: &Texture,
        size: (u32, u32),
    ) -> Result<(), GpuError> {
        let device = &self.shared.device;
        let view = texture.create_view(&TextureViewDescriptor {
            mip_level_count: Some(1),
            ..TextureViewDescriptor::default()
        });
        let (target, _) = match self.target.take() {
            Some(target) if target.1 == size => self.target.insert(target),
            _ => {
                let (_, view) = create_target(device, size.0, size.1);
                self.target.insert((view, size))
            }
        };
        self.shared
            .render(&mut self.encoder, frame, None, target, size)?;
        let mut command = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("smudge texture"),
        });
        self.shared
            .blitter(texture.format() == TextureFormat::Bgra8Unorm)
            .copy(device, &mut command, target, &view);
        self.shared.queue.submit([command.finish()]);
        Ok(())
    }
}

impl Drop for TextureRenderer {
    fn drop(&mut self) {
        self.shared.release(&mut self.encoder);
    }
}

/// Runs `act` and returns what it did, or the first error that `device` reports
/// meanwhile.
///
/// # Errors
///
/// Returns [`GpuError::Device`] for a reported error, and
/// [`GpuError::SurfaceLost`] when the device is lost.
pub(crate) fn caught<T>(device: &Device, act: impl FnOnce() -> T) -> Result<T, GpuError> {
    let memory = device.push_error_scope(ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(ErrorFilter::Internal);
    let validation = device.push_error_scope(ErrorFilter::Validation);
    let done = act();
    let lost = is_lost(device);
    let errors: [Option<Error>; 3] =
        [validation, internal, memory].map(|scope| ready_now(scope.pop()).flatten());
    if lost {
        return Err(GpuError::SurfaceLost);
    }
    match errors.into_iter().flatten().next() {
        Some(error) => Err(GpuError::Device(error)),
        None => Ok(done),
    }
}

/// Returns whether `device` is lost.
///
/// A lost device drops every command without an error, and only its one
/// callback hears of the loss. That callback belongs to the owner of the
/// device, so this asks for a few bytes of memory instead, which a lost device
/// cannot give.
fn is_lost(device: &Device) -> bool {
    let probe = device.create_buffer(&BufferDescriptor {
        label: Some("smudge probe"),
        size: 4,
        usage: BufferUsages::MAP_WRITE | BufferUsages::COPY_SRC,
        mapped_at_creation: true,
    });
    probe.slice(..).get_mapped_range().is_err()
}

#[cfg(test)]
#[path = "texture_tests.rs"]
mod tests;
