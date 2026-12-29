//! Presenting frames on a wgpu surface, one full redraw at a time.
//!
//! Vello renders through a compute pass into a storage texture, and a
//! surface texture cannot be bound as a storage texture on most backends.
//! This module therefore renders the frame into an intermediate RGBA8
//! texture of the surface's size and copies it onto the surface texture with
//! a blit pipeline.

use std::cell::{OnceCell, RefCell};
use std::error::Error;
use std::fmt;
use std::rc::Rc;

use smudge_core::app::FrameOutput;
use vello::RenderParams;
use vello::wgpu::util::{TextureBlitter, TextureBlitterBuilder};
use vello::wgpu::{
    self, Adapter, BlendComponent, BlendFactor, BlendOperation, BlendState,
    CommandEncoderDescriptor, CompositeAlphaMode, CurrentSurfaceTexture, Device, ErrorFilter,
    Extent3d, PresentMode, Queue, Surface, SurfaceColorSpace, SurfaceConfiguration, SurfaceTexture,
    Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor,
};

use crate::encoder::{Encoder, peniko_color};
use crate::pipeline_cache::ready_now;
use crate::renderer::AdapterSummary;

/// The surface formats the blit pattern supports: the intermediate texture is
/// always RGBA8 and the blit converts while it samples.
pub(crate) fn is_vello_format(format: &TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm
    )
}

/// Returns the first of `formats` the presenter can render into, keeping the
/// surface's own preference order.
fn pick_format(formats: &[TextureFormat]) -> Option<TextureFormat> {
    formats.iter().copied().find(is_vello_format)
}

/// A failure in GPU renderer setup, presentation, or pixel readback.
#[derive(Debug)]
#[non_exhaustive]
pub enum GpuError {
    /// The surface offered no format the presenter can render into.
    UnsupportedFormat,
    /// The surface cannot let what is behind it show through.
    UnsupportedTransparency,
    /// The texture has a shape, a usage or a format that no frame can be drawn
    /// into.
    UnsupportedTexture,
    /// The device refused the commands of a frame.
    Device(wgpu::Error),
    /// The target has a zero width or height.
    ZeroExtent {
        /// The target width in physical pixels.
        width: u32,
        /// The target height in physical pixels.
        height: u32,
    },
    /// The target is larger than the device can texture.
    SurfaceTooLarge {
        /// The width of the surface in physical pixels.
        width: u32,
        /// The height of the surface in physical pixels.
        height: u32,
        /// The largest side length the device supports.
        limit: u32,
    },
    /// The window surface or the device was lost.
    ///
    /// The window must be rebuilt with a new surface to keep presenting.
    SurfaceLost,
    /// Vello could not initialize or render on the device.
    Render(vello::Error),
    /// The backend cannot report errors synchronously for a readback.
    ReadbackUnavailable,
    /// The GPU reported an error while preparing or submitting a readback.
    ReadbackDevice(wgpu::Error),
    /// The device could not finish polling the readback submission.
    ReadbackPoll(wgpu::PollError),
    /// The backend panicked while polling, which can happen on device loss.
    ReadbackPollPanicked,
    /// The readback mapping callback was dropped without reporting a result.
    ReadbackReceive(std::sync::mpsc::RecvError),
    /// The readback buffer could not be mapped.
    ReadbackMap(wgpu::BufferAsyncError),
    /// The mapped readback buffer could not be accessed.
    ReadbackRange(wgpu::MapRangeError),
}

impl fmt::Display for GpuError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GpuError::UnsupportedFormat => write!(
                formatter,
                "the window surface offers no format the GPU renderer supports"
            ),
            GpuError::UnsupportedTransparency => {
                write!(formatter, "the window surface lets nothing show through")
            }
            GpuError::UnsupportedTexture => {
                write!(formatter, "the texture cannot take a frame")
            }
            GpuError::Device(error) => write!(formatter, "the GPU refused a frame: {error}"),
            GpuError::ZeroExtent { width, height } => {
                write!(formatter, "a {width}x{height} GPU target has a zero extent")
            }
            GpuError::SurfaceTooLarge {
                width,
                height,
                limit,
            } => write!(
                formatter,
                "a {width}x{height} surface exceeds the device's texture limit of {limit}"
            ),
            GpuError::SurfaceLost => {
                write!(formatter, "the window surface or the device was lost")
            }
            GpuError::Render(error) => write!(formatter, "the vello renderer failed: {error}"),
            GpuError::ReadbackUnavailable => {
                write!(
                    formatter,
                    "the GPU backend does not support synchronous readback"
                )
            }
            GpuError::ReadbackDevice(error) => write!(formatter, "GPU readback failed: {error}"),
            GpuError::ReadbackPoll(error) => {
                write!(formatter, "polling GPU readback failed: {error}")
            }
            GpuError::ReadbackPollPanicked => {
                write!(formatter, "the GPU backend panicked while polling readback")
            }
            GpuError::ReadbackReceive(error) => {
                write!(
                    formatter,
                    "receiving the GPU readback result failed: {error}"
                )
            }
            GpuError::ReadbackMap(error) => {
                write!(formatter, "mapping the GPU readback buffer failed: {error}")
            }
            GpuError::ReadbackRange(error) => {
                write!(
                    formatter,
                    "accessing the mapped GPU readback buffer failed: {error}"
                )
            }
        }
    }
}

impl Error for GpuError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            GpuError::Render(error) => Some(error),
            GpuError::Device(error) | GpuError::ReadbackDevice(error) => Some(error),
            GpuError::ReadbackPoll(error) => Some(error),
            GpuError::ReadbackReceive(error) => Some(error),
            GpuError::ReadbackMap(error) => Some(error),
            GpuError::ReadbackRange(error) => Some(error),
            GpuError::UnsupportedFormat
            | GpuError::UnsupportedTransparency
            | GpuError::UnsupportedTexture
            | GpuError::ZeroExtent { .. }
            | GpuError::SurfaceTooLarge { .. }
            | GpuError::SurfaceLost
            | GpuError::ReadbackUnavailable
            | GpuError::ReadbackPollPanicked => None,
        }
    }
}

/// A device and the renderer on it, which the surfaces of several windows
/// share.
///
/// Compiled pipelines and cached images are the bulk of what a renderer
/// holds, so windows that share one add little to it. A clone names the same
/// device and renderer.
#[derive(Clone)]
pub struct GpuDevice {
    /// The adapter the device came from.
    adapter: Adapter,
    /// The device the textures and the pipelines live on.
    pub(crate) device: Device,
    /// The queue draws are submitted to.
    pub(crate) queue: Queue,
    /// The vello renderer, which holds the compiled pipelines.
    renderer: Rc<RefCell<vello::Renderer>>,
    /// What copies a frame to a texture of the caller, for RGBA and for BGRA.
    blitters: Rc<[OnceCell<TextureBlitter>; 2]>,
}

impl GpuDevice {
    /// Creates the renderer on `device`.
    ///
    /// Request the device with [`device_limits`](crate::device_limits) and
    /// [`device_features`](crate::device_features), and with
    /// [`wgpu::MemoryHints::MemoryUsage`], for the reasons [`GpuSurface::new`]
    /// gives.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::Render`] when Vello reports an initialization
    /// error.
    pub fn new(adapter: &Adapter, device: Device, queue: Queue) -> Result<GpuDevice, GpuError> {
        let cache = crate::pipeline_cache::open(&device);
        let renderer =
            vello::Renderer::new(&device, crate::renderer::vello_options(cache.as_ref()))
                .map_err(GpuError::Render)?;
        if let Some(cache) = &cache {
            crate::pipeline_cache::save(&device, cache);
        }
        Ok(GpuDevice {
            adapter: adapter.clone(),
            device,
            queue,
            renderer: Rc::new(RefCell::new(renderer)),
            blitters: Rc::default(),
        })
    }

    /// Returns what copies a frame to a texture of the caller and multiplies its
    /// colors by their alpha.
    pub(crate) fn blitter(&self, is_bgra: bool) -> &TextureBlitter {
        let format = if is_bgra {
            TextureFormat::Bgra8Unorm
        } else {
            TextureFormat::Rgba8Unorm
        };
        self.blitters[usize::from(is_bgra)].get_or_init(|| blitter(&self.device, format, true))
    }

    /// Draws `frame`, and `over` on top of it when there is one, into `target`,
    /// which [`create_target`] made with this size.
    pub(crate) fn render(
        &self,
        encoder: &mut Encoder,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        target: &TextureView,
        (width, height): (u32, u32),
    ) -> Result<(), GpuError> {
        let GpuDevice { device, queue, .. } = self;
        let renderer = &mut *self.renderer.borrow_mut();
        let params = RenderParams {
            base_color: peniko_color(frame.clear_color),
            width,
            height,
            antialiasing_method: vello::AaConfig::Area,
        };
        match over {
            Some(over) => {
                encoder.prepare_views(device, queue, renderer, &[frame, over], width, height)
            }
            None => encoder.prepare_views(device, queue, renderer, &[frame], width, height),
        }
        .map_err(GpuError::Render)?;
        encoder.encode(frame, width, height);
        if let Some(over) = over {
            encoder.append(over, width, height);
        }
        encoder.keep_atlas();
        renderer
            .render_to_texture(device, queue, encoder.scene(), target, &params)
            .map_err(GpuError::Render)?;
        encoder.settle(renderer);
        Ok(())
    }

    /// Gives back what `encoder`, which goes now, holds of the renderer.
    pub(crate) fn release(&self, encoder: &mut Encoder) {
        if let Ok(mut renderer) = self.renderer.try_borrow_mut() {
            encoder.release_views(&mut renderer);
        }
    }

    /// Returns what the adapter calls itself.
    pub fn summary(&self) -> AdapterSummary {
        AdapterSummary::of(&self.adapter.get_info())
    }

    /// Returns whether the device can present to `surface`.
    pub fn supports(&self, surface: &Surface<'_>) -> bool {
        self.adapter.is_surface_supported(surface)
    }

    /// Configures `surface` and returns a presenter for it that shares this
    /// device and renderer. The surface has to come from the instance the
    /// adapter came from.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::ZeroExtent`] when `width` or `height` is zero,
    /// [`GpuError::SurfaceTooLarge`] when either exceeds the device's
    /// `max_texture_dimension_2d` limit, or [`GpuError::UnsupportedFormat`]
    /// when the surface offers no supported format, or [`GpuError::SurfaceLost`]
    /// when the window system of the surface is gone.
    ///
    /// # Panics
    ///
    /// Panics if a texture acquired from `surface` is still alive, because
    /// wgpu cannot reconfigure a surface while one of its textures is out.
    pub fn surface(
        &self,
        surface: Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<GpuSurface, GpuError> {
        self.present_to(surface, (width, height), false)
    }

    /// Configures `surface` as [`GpuDevice::surface`] does, for a window that
    /// shows what is behind it where a frame is not opaque. The window system
    /// gets colors that are multiplied by their alpha.
    ///
    /// # Errors
    ///
    /// The same as [`GpuDevice::surface`], and
    /// [`GpuError::UnsupportedTransparency`] when the surface takes no such
    /// colors.
    ///
    /// # Panics
    ///
    /// The same as [`GpuDevice::surface`].
    pub fn transparent_surface(
        &self,
        surface: Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<GpuSurface, GpuError> {
        self.present_to(surface, (width, height), true)
    }

    fn present_to(
        &self,
        surface: Surface<'static>,
        (width, height): (u32, u32),
        transparent: bool,
    ) -> Result<GpuSurface, GpuError> {
        let limit = check_extent(&self.device, width, height)?;
        let capabilities = surface.get_capabilities(&self.adapter);
        let multiplied = CompositeAlphaMode::PreMultiplied;
        if transparent && !capabilities.alpha_modes.contains(&multiplied) {
            return Err(GpuError::UnsupportedTransparency);
        }
        let format = pick_format(&capabilities.formats).ok_or(GpuError::UnsupportedFormat)?;
        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: if transparent {
                multiplied
            } else {
                CompositeAlphaMode::Auto
            },
            view_formats: Vec::new(),
        };
        configure(&surface, &self.device, &config)?;
        Ok(GpuSurface {
            surface,
            config,
            encoder: Encoder::new(limit),
            blitter: blitter(&self.device, format, transparent),
            target: create_target(&self.device, width, height),
            shared: self.clone(),
            reconfigure: false,
            covered: false,
        })
    }
}

/// Configures `surface`, which fails once its window system is gone. Without the
/// scope the device would panic then.
fn configure(
    surface: &Surface<'_>,
    device: &Device,
    config: &SurfaceConfiguration,
) -> Result<(), GpuError> {
    let scope = device.push_error_scope(ErrorFilter::Validation);
    surface.configure(device, config);
    match ready_now(scope.pop()).flatten() {
        Some(_) => Err(GpuError::SurfaceLost),
        None => Ok(()),
    }
}

/// Returns what copies a rendered texture onto a surface of `format`.
///
/// Vello writes colors that are not multiplied by their alpha, so the copy to a
/// `transparent` surface multiplies them.
fn blitter(device: &Device, format: TextureFormat, transparent: bool) -> TextureBlitter {
    let blitter = TextureBlitterBuilder::new(device, format);
    if !transparent {
        return blitter.build();
    }
    let multiplied = BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::SrcAlpha,
            dst_factor: BlendFactor::Zero,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent::REPLACE,
    };
    blitter.blend_state(multiplied).build()
}

/// Checks that `device` can present a target of `width` by `height`, and
/// returns the largest side it supports.
pub(crate) fn check_extent(device: &Device, width: u32, height: u32) -> Result<u32, GpuError> {
    if width == 0 || height == 0 {
        return Err(GpuError::ZeroExtent { width, height });
    }
    let limit = device.limits().max_texture_dimension_2d;
    if width > limit || height > limit {
        return Err(GpuError::SurfaceTooLarge {
            width,
            height,
            limit,
        });
    }
    Ok(limit)
}

/// A GPU presenter that draws every frame onto a wgpu surface.
///
/// The presenter renders the frame's whole display list on every
/// [`GpuSurface::draw`] call, whatever its damage says: the GPU path redraws
/// the full frame. It owns the surface's configuration and hands out surface
/// textures through [`GpuSurface::acquire`], so a caller can time the wait
/// for a texture separately from the draw.
///
/// The surface is configured with the first format in the adapter's
/// capability order that the presenter supports, with FIFO present mode, a
/// latency of two frames, and automatic alpha composition unless it comes from
/// [`GpuDevice::transparent_surface`].
///
/// The renderer may be shared with other surfaces, so a presenter stays on the
/// thread that made it.
pub struct GpuSurface {
    /// The device and the renderer, which other surfaces can share.
    shared: GpuDevice,
    /// The surface the frames present to.
    surface: Surface<'static>,
    /// The configuration the surface is presented under.
    config: SurfaceConfiguration,
    /// The scene encoder of the current frame, reused across frames.
    encoder: Encoder,
    /// The pipeline that copies the rendered texture onto the surface.
    blitter: TextureBlitter,
    /// The intermediate texture vello renders into and its view.
    target: (Texture, TextureView),
    /// Whether the next [`GpuSurface::acquire`] must reconfigure the surface
    /// first, set when a texture came back suboptimal. That texture must be
    /// dropped before a reconfigure, and wgpu rejects a configure while one
    /// is alive.
    reconfigure: bool,
    /// Whether the last [`GpuSurface::acquire`] found the window covered.
    covered: bool,
}

impl GpuSurface {
    /// Configures `surface` for `adapter` and returns a presenter for it.
    ///
    /// Request the device with [`device_limits`](crate::device_limits) and
    /// [`device_features`](crate::device_features): with the default limits a
    /// large scene fails validation, which wgpu reports as a panic, and
    /// without [`wgpu::Features::PIPELINE_CACHE`] vello's pipelines are
    /// compiled on every start instead of loaded from the user's pipeline
    /// cache. With [`wgpu::MemoryHints::MemoryUsage`] wgpu reserves little more
    /// memory than the renderer uses.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::ZeroExtent`] when `width` or `height` is zero,
    /// [`GpuError::SurfaceTooLarge`] when either exceeds the device's
    /// `max_texture_dimension_2d` limit, [`GpuError::UnsupportedFormat`]
    /// when the surface offers no supported format, [`GpuError::SurfaceLost`]
    /// when the window system of the surface is gone, or [`GpuError::Render`]
    /// when Vello reports an initialization error.
    ///
    /// # Panics
    ///
    /// Panics if a texture acquired from `surface` is still alive, because
    /// wgpu cannot reconfigure a surface while one of its textures is out.
    pub fn new(
        surface: Surface<'static>,
        adapter: &Adapter,
        device: Device,
        queue: Queue,
        width: u32,
        height: u32,
    ) -> Result<GpuSurface, GpuError> {
        check_extent(&device, width, height)?;
        GpuDevice::new(adapter, device, queue)?.surface(surface, width, height)
    }

    /// Reconfigures the surface and the intermediate texture for a new size.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::SurfaceTooLarge`] when `width` or `height`
    /// exceeds the device's `max_texture_dimension_2d` limit. The presenter
    /// keeps its old size in that case. Returns [`GpuError::SurfaceLost`] when
    /// the window system of the surface is gone.
    ///
    /// # Panics
    ///
    /// Panics when `width` or `height` is zero, which cannot present: the
    /// caller keeps the surface at its last size while the window has no
    /// extent. Also panics, inside wgpu, when a texture from
    /// [`GpuSurface::acquire`] is still alive, because a surface cannot be
    /// reconfigured while one of its textures is out.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        assert!(
            width > 0 && height > 0,
            "a resized surface must keep a positive extent"
        );
        check_extent(&self.shared.device, width, height)?;
        self.config.width = width;
        self.config.height = height;
        configure(&self.surface, &self.shared.device, &self.config)?;
        self.reconfigure = false;
        self.target = create_target(&self.shared.device, width, height);
        Ok(())
    }

    /// Returns the width the surface presents at, in physical pixels.
    pub fn width(&self) -> u32 {
        self.config.width
    }

    /// Returns the height the surface presents at, in physical pixels.
    pub fn height(&self) -> u32 {
        self.config.height
    }

    /// Waits for the next surface texture to draw onto.
    ///
    /// Draw or drop the returned texture before the next
    /// [`GpuSurface::resize`], which cannot reconfigure the surface while it
    /// is out. A surface that went out of date is reconfigured and asked once
    /// more.
    /// Returns `Ok(None)` when the frame must be skipped: the surface is
    /// still out of date, is temporarily out of textures, or is covered.
    /// Returns [`GpuError::SurfaceLost`] when the surface cannot present
    /// anymore.
    ///
    /// A skipped frame never reaches the screen, so a caller that draws only
    /// on changes has to draw it again later. [`GpuSurface::is_covered`]
    /// says whether to wait for the window to show first.
    pub fn acquire(&mut self) -> Result<Option<SurfaceTexture>, GpuError> {
        // No surface texture of the last frame is alive here: a drawn one was
        // handed to the queue, a skipped one was dropped, so a reconfigure is
        // safe now.
        acquire_with(
            &mut self.reconfigure,
            &mut self.covered,
            || configure(&self.surface, &self.shared.device, &self.config),
            || match self.surface.get_current_texture() {
                CurrentSurfaceTexture::Success(texture) => Ok((texture, false)),
                CurrentSurfaceTexture::Suboptimal(texture) => Ok((texture, true)),
                missing => Err(missing),
            },
        )
    }

    /// Returns whether the last [`GpuSurface::acquire`] returned no texture
    /// because the window was covered.
    ///
    /// A covered window has nothing to show a frame on until the window
    /// system reports it visible again, so asking again before that is
    /// wasted. Any other skipped frame is worth asking for again shortly.
    pub fn is_covered(&self) -> bool {
        self.covered
    }

    /// Renders `frame` onto `texture` and presents it.
    ///
    /// The whole display list is drawn and the whole surface is presented,
    /// whatever [`FrameOutput::damage`] holds. The draw reaches the screen
    /// asynchronously: the submission is queued when `draw` returns.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::Render`] when the device rejects the vello render,
    /// which means it cannot run the shaders vello needs or has become
    /// unusable. Nothing is presented then.
    pub fn draw(
        &mut self,
        frame: &FrameOutput<'_>,
        texture: SurfaceTexture,
    ) -> Result<(), GpuError> {
        self.draw_layers(frame, None, texture)
    }

    /// Renders `frame` and then `over` on top of it onto `texture`, and
    /// presents the result, as [`GpuSurface::draw`] does for one frame.
    ///
    /// `over` is drawn with no clear, so only what its list paints covers
    /// `frame`. Its clear color is ignored. The two lists share the scene,
    /// so a frame drawn this way costs one render, as one frame does.
    ///
    /// # Errors
    ///
    /// The same as [`GpuSurface::draw`].
    pub fn draw_over(
        &mut self,
        frame: &FrameOutput<'_>,
        over: &FrameOutput<'_>,
        texture: SurfaceTexture,
    ) -> Result<(), GpuError> {
        self.draw_layers(frame, Some(over), texture)
    }

    /// Renders `frame`, and `over` on top of it when there is one, onto
    /// `texture`, and presents the result.
    fn draw_layers(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        texture: SurfaceTexture,
    ) -> Result<(), GpuError> {
        let size = (self.config.width, self.config.height);
        let GpuSurface {
            shared,
            encoder,
            blitter,
            target,
            ..
        } = self;
        shared.render(encoder, frame, over, &target.1, size)?;
        let GpuDevice { device, queue, .. } = &*shared;
        let surface_view = texture
            .texture
            .create_view(&TextureViewDescriptor::default());
        let mut command = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("smudge present"),
        });
        blitter.copy(device, &mut command, &target.1, &surface_view);
        queue.submit([command.finish()]);
        queue.present(texture);
        Ok(())
    }
}

impl Drop for GpuSurface {
    fn drop(&mut self) {
        self.shared.release(&mut self.encoder);
    }
}

/// Asks `current` for a texture, once more after a `configure` when the
/// surface went out of date.
///
/// `current` gives a texture with whether it is suboptimal, or the answer
/// that held none. A suboptimal one no longer matches the configuration, most
/// often after a resize, so it sets `reconfigure`, and the next call
/// configures the surface first, once that texture is gone. `covered` says
/// after every call whether that call found the window covered.
fn acquire_with<T>(
    reconfigure: &mut bool,
    covered: &mut bool,
    configure: impl Fn() -> Result<(), GpuError>,
    current: impl Fn() -> Result<(T, bool), CurrentSurfaceTexture>,
) -> Result<Option<T>, GpuError> {
    if std::mem::take(reconfigure) {
        configure()?;
    }
    let mut answer = current();
    if let Err(CurrentSurfaceTexture::Outdated) = answer {
        configure()?;
        answer = current();
    }
    *covered = matches!(answer, Err(CurrentSurfaceTexture::Occluded));
    match answer {
        Ok((texture, suboptimal)) => {
            *reconfigure = suboptimal;
            Ok(Some(texture))
        }
        Err(
            CurrentSurfaceTexture::Timeout
            | CurrentSurfaceTexture::Outdated
            | CurrentSurfaceTexture::Occluded,
        ) => Ok(None),
        Err(_) => Err(GpuError::SurfaceLost),
    }
}

/// Creates the intermediate texture vello renders into.
///
/// The caller keeps the extent above zero, because a surface without pixels
/// has nothing to present and wgpu rejects empty textures.
pub(crate) fn create_target(device: &Device, width: u32, height: u32) -> (Texture, TextureView) {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("smudge gpu surface"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    (texture, view)
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
