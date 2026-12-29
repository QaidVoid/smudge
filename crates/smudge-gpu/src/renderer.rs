//! The GPU renderer that encodes a display list into a vello scene and
//! renders it to an owned texture.

use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::sync::{Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use futures_executor::block_on;
use smudge_core::app::FrameOutput;
use smudge_core::renderer::Renderer;
use vello::RenderParams;
use vello::wgpu;
use vello::wgpu::{
    Adapter, Device, DeviceType, Extent3d, Instance, InstanceDescriptor, Limits, MapMode,
    PipelineCache, PollType, Queue, RequestAdapterOptions, TexelCopyBufferInfo, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor,
};

use crate::encoder::{Encoder, peniko_color};
use crate::{GpuError, pipeline_cache};

/// Returns the device limits a renderer's device should be created with.
///
/// Vello's internal storage buffers can outgrow the default limits of 128
/// MiB for one storage binding and 256 MiB for one buffer on large scenes,
/// and a device created with the defaults then fails validation. The
/// request raises both to what the adapter offers and leaves every other
/// limit at its default. A device for [`GpuRenderer::new`] or
/// [`GpuSurface::new`](crate::GpuSurface::new) should be requested with
/// these limits.
pub fn device_limits(adapter: &Adapter) -> Limits {
    let offered = adapter.limits();
    Limits {
        max_storage_buffer_binding_size: offered.max_storage_buffer_binding_size,
        max_buffer_size: offered.max_buffer_size,
        ..Limits::default()
    }
}

/// Creates the wgpu instance a renderer's adapter should come from.
///
/// Only the primary backends are compiled in: Vulkan, Metal and DX12. The
/// renderer needs compute shaders, which the OpenGL backend serves poorly,
/// and leaving that backend out saves 670 KB of a stripped binary. A machine
/// without a primary backend is better served by the CPU renderer, so a
/// request on it finds no adapter. The instance also enables the primary
/// backends alone, so an application whose own wgpu dependency compiles
/// OpenGL back in still does not load the OpenGL and EGL drivers here. The
/// `WGPU_BACKEND` environment variable still picks the backends when it is
/// set.
pub fn instance() -> Instance {
    /// Some drivers do not load safely from two threads at once.
    static LOADING: Mutex<()> = Mutex::new(());
    let mut descriptor = InstanceDescriptor::new_without_display_handle_from_env();
    if std::env::var_os("WGPU_BACKEND").is_none() {
        descriptor.backends = wgpu::Backends::PRIMARY;
    }
    let _loading = LOADING.lock().unwrap_or_else(PoisonError::into_inner);
    Instance::new(descriptor)
}

/// The vello options both renderers are created with.
///
/// Only area antialiasing is compiled, because it is the only mode the
/// renderers draw with. Compiling all three modes, vello's default, cost
/// 950 ms of CPU and 49 MB at startup on a GTX 1060; area alone cost 580 ms
/// and 42 MB. The pipeline cache, when the device supports one, keeps the
/// compiled pipelines in the user's cache between runs.
pub(crate) fn vello_options(cache: Option<&PipelineCache>) -> vello::RendererOptions {
    vello::RendererOptions {
        antialiasing_support: vello::AaSupport::area_only(),
        pipeline_cache: cache.cloned(),
        ..vello::RendererOptions::default()
    }
}

/// Returns the features a renderer's device should be created with.
///
/// The device gets [`wgpu::Features::PIPELINE_CACHE`] when the adapter
/// offers it, so that [`GpuRenderer::new`] and
/// [`GpuSurface::new`](crate::GpuSurface::new) can keep vello's compiled
/// pipelines in the user's pipeline cache between runs. On
/// the backends without wgpu's application cache, and on adapters that do
/// not offer the feature, the device is created with no features, exactly as
/// before the cache existed.
pub fn device_features(adapter: &Adapter) -> wgpu::Features {
    let mut features = wgpu::Features::empty();
    if adapter.features().contains(wgpu::Features::PIPELINE_CACHE) {
        features.insert(wgpu::Features::PIPELINE_CACHE);
    }
    features
}

/// How many bytes one row of a readback buffer is aligned to.
///
/// wgpu requires the row stride of a texture copy to be a multiple of this.
const ROW_ALIGNMENT: u32 = 256;

/// A renderer that draws every frame on a GPU through vello.
///
/// The renderer owns one texture of its configured size and repaints the
/// whole texture on every [`Renderer::render`] call. Damage is ignored: the
/// GPU path redraws the full frame, so [`FrameOutput::damage`] and
/// [`FrameOutput::full`] carry no meaning for it. [`FrameOutput::clear_color`]
/// becomes the color the frame is cleared with, and [`FrameOutput::scale`]
/// scales the logical display list coordinates into physical pixels.
///
/// To draw onto a window instead, use [`GpuSurface`], which presents through
/// a wgpu surface.
///
/// # Panics
///
/// Rendering panics when the device cannot run the vello pipelines, which
/// means the device cannot run the shaders vello needs. That is a broken
/// device state rather than input a caller can provoke.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), smudge_gpu::GpuError> {
/// use smudge_core::app::FrameOutput;
/// use smudge_core::geometry::{Color, Corners, Rect};
/// use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
/// use smudge_core::renderer::Renderer;
/// use smudge_gpu::{GpuRenderer, device_limits, instance, wgpu};
/// use futures_executor::block_on;
///
/// let adapter = block_on(instance().request_adapter(&wgpu::RequestAdapterOptions::default()))
///     .ok();
/// let Some(adapter) = adapter else {
///     return Ok(());
/// };
/// // This example requests no pipeline cache feature, so running it writes
/// // no cache file. An application asks for `device_features` too.
/// let device = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
///     required_limits: device_limits(&adapter),
///     memory_hints: wgpu::MemoryHints::MemoryUsage,
///     ..Default::default()
/// }))
/// .ok();
/// let Some((device, queue)) = device else {
///     return Ok(());
/// };
/// let mut renderer = GpuRenderer::new(device, queue, 64, 64)?;
/// let mut list = DisplayList::new();
/// list.push_op(PaintOp::FillRect {
///     rect: Rect::new(0.0, 0.0, 64.0, 64.0),
///     radius: Corners::ZERO,
///     brush: Color::BLACK.into(),
/// });
/// list.finish();
/// renderer.render(&FrameOutput {
///     list: &list,
///     externals: &ExternalTable::default(),
///     damage: &[],
///     full: true,
///     clear_color: Color::WHITE,
///     scale: 1.0,
/// });
/// let pixels = renderer.read_pixels()?;
/// assert_eq!(pixels.len(), 64 * 64 * 4);
/// # Ok(())
/// # }
/// ```
///
/// [`FrameOutput`]: smudge_core::app::FrameOutput
/// [`GpuSurface`]: crate::GpuSurface
pub struct GpuRenderer {
    /// The device the texture and the pipelines live on.
    device: Device,
    /// The queue renders are submitted to.
    queue: Queue,
    /// The width of the texture in physical pixels.
    width: u32,
    /// The height of the texture in physical pixels.
    height: u32,
    /// The texture vello renders into and its view.
    target: (Texture, TextureView),
    /// The vello renderer, which holds the compiled pipelines.
    renderer: vello::Renderer,
    /// The scene encoder of the current frame, reused across frames.
    encoder: Encoder,
}

/// The adapter a GPU renderer draws on, as plain strings a report can carry.
///
/// [`GpuRenderer::adapter_summary`] reads it from the adapter its device was
/// created from. A caller that requests adapters itself builds one from
/// wgpu's own adapter info with [`AdapterSummary::of`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterSummary {
    /// The adapter's name, as its driver reports it.
    pub name: String,
    /// The graphics backend the device runs on, in the backend's own lower
    /// case name: `vulkan`, `metal`, `dx12`, `gl`, `webgpu` or `noop`.
    pub backend: &'static str,
    /// The kind of device: `discrete-gpu`, `integrated-gpu`, `virtual-gpu`,
    /// `cpu` or `other`.
    pub device_type: &'static str,
}

impl AdapterSummary {
    /// Reads the summary out of the info of an adapter.
    pub fn of(info: &wgpu::AdapterInfo) -> AdapterSummary {
        AdapterSummary {
            name: info.name.clone(),
            backend: info.backend.to_str(),
            device_type: match info.device_type {
                DeviceType::DiscreteGpu => "discrete-gpu",
                DeviceType::IntegratedGpu => "integrated-gpu",
                DeviceType::VirtualGpu => "virtual-gpu",
                DeviceType::Cpu => "cpu",
                DeviceType::Other => "other",
            },
        }
    }
}

/// How long the stages of one frame took on the processor.
#[derive(Clone, Copy, Debug)]
pub struct FrameStages {
    /// Preparing the views that other GPU code draws.
    pub views: Duration,
    /// Converting the display list, with its shapes, text and images, into the
    /// scene.
    pub encode: Duration,
    /// Preparing the scene for the device, uploading it and submitting the
    /// work.
    pub submit: Duration,
}

impl GpuRenderer {
    /// Creates a renderer for a device, drawing onto a texture of `width` by
    /// `height` physical pixels.
    ///
    /// Request the device with [`device_limits`] and
    /// [`device_features`]: with the default limits a large scene fails
    /// validation, which wgpu reports as a panic, and without
    /// [`wgpu::Features::PIPELINE_CACHE`] vello's pipelines are compiled on
    /// every start instead of loaded from the user's pipeline cache. With
    /// [`wgpu::MemoryHints::MemoryUsage`] wgpu reserves little more memory than
    /// the renderer uses.
    ///
    /// # Errors
    ///
    /// Returns [`GpuError::ZeroExtent`] when `width` or `height` is zero,
    /// [`GpuError::SurfaceTooLarge`] when either exceeds the device's
    /// `max_texture_dimension_2d` limit, or [`GpuError::Render`] when
    /// Vello reports an initialization error.
    pub fn new(device: Device, queue: Queue, width: u32, height: u32) -> Result<Self, GpuError> {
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
        let cache = pipeline_cache::open(&device);
        let renderer = vello::Renderer::new(&device, vello_options(cache.as_ref()))
            .map_err(GpuError::Render)?;
        if let Some(cache) = &cache {
            pipeline_cache::save(&device, cache);
        }
        let target = create_target(&device, width, height);
        Ok(Self {
            device,
            queue,
            width,
            height,
            target,
            renderer,
            encoder: Encoder::new(limit),
        })
    }

    /// Creates a renderer on a GPU adapter chosen without a window, so tests
    /// and offscreen uses need no surface.
    ///
    /// The adapter comes from [`instance`], whose backends the
    /// `WGPU_BACKEND` variable picks when it is set, exactly as the window
    /// path does. That lets a machine pin the backend without a rebuild, for
    /// example to measure a software rasterizer.
    ///
    /// Returns `None` when no adapter or device is available, or when
    /// [`GpuRenderer::new`] returns an error, including for a zero or oversized
    /// target. The device uses [`device_limits`] and [`device_features`],
    /// which allow 8192 pixels on each side, the adapter's maximum storage
    /// buffer binding size, and the application pipeline cache where the
    /// adapter offers one.
    pub fn headless(width: u32, height: u32) -> Option<GpuRenderer> {
        if width == 0 || height == 0 {
            return None;
        }
        // The environment override matches the window path, so one set of
        // variables picks the backend for both.
        let adapter =
            block_on(instance().request_adapter(&RequestAdapterOptions::default())).ok()?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: device_limits(&adapter),
            required_features: device_features(&adapter),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .ok()?;
        Self::new(device, queue, width, height).ok()
    }

    /// Returns the adapter the renderer draws on, as plain strings.
    ///
    /// The renderer keeps no adapter of its own: wgpu reports the adapter its
    /// device was created from, and that is the adapter every render runs on.
    pub fn adapter_summary(&self) -> AdapterSummary {
        AdapterSummary::of(&self.device.adapter_info())
    }

    /// Returns the rendered frame as straight-alpha RGBA8 pixels, row-major
    /// with no padding between rows, which is the layout vello writes.
    /// Blocks until the copy and mapping are complete. This requires a
    /// backend that can report GPU errors synchronously.
    ///
    /// # Errors
    ///
    /// Returns a [`GpuError`] if the GPU cannot complete the readback, including
    /// device loss, polling failures, or failures to receive or access the
    /// mapped buffer. Returns [`GpuError::ReadbackUnavailable`] when the
    /// backend does not support synchronous readback.
    pub fn read_pixels(&self) -> Result<Vec<u8>, GpuError> {
        let oom = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (texture, _) = &self.target;
        let stride = self.stride();
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("smudge readback"),
            size: u64::from(stride) * u64::from(self.height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("smudge readback"),
            });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(self.height),
                },
            },
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        let submission_index = self.queue.submit([encoder.finish()]);

        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let errors = [validation.pop(), internal.pop(), oom.pop()];
        let mut context = Context::from_waker(Waker::noop());
        for error in errors {
            match pin!(error).poll(&mut context) {
                Poll::Ready(None) => {}
                Poll::Ready(Some(error)) => return Err(GpuError::ReadbackDevice(error)),
                Poll::Pending => return Err(GpuError::ReadbackUnavailable),
            }
        }

        let device = &self.device;
        catch_unwind(AssertUnwindSafe(|| {
            device.poll(PollType::Wait {
                submission_index: Some(submission_index),
                timeout: None,
            })
        }))
        .map_err(|_| GpuError::ReadbackPollPanicked)?
        .map_err(GpuError::ReadbackPoll)?;
        receiver
            .recv()
            .map_err(GpuError::ReadbackReceive)?
            .map_err(GpuError::ReadbackMap)?;

        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(GpuError::ReadbackRange)?;
        let mut pixels = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        for row in 0..self.height {
            let start = row as usize * stride as usize;
            pixels.extend_from_slice(&mapped[start..start + self.width as usize * 4]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }

    /// Blocks until the GPU has executed every render submitted so far.
    ///
    /// A render returns once its work is submitted, so a caller that times a
    /// frame calls this to count the GPU's execution and not only the
    /// submission.
    ///
    /// # Panics
    ///
    /// Panics when the device is lost, which is a broken device state rather
    /// than input a caller can provoke.
    pub fn wait(&self) {
        self.device
            .poll(PollType::wait_indefinitely())
            .expect("the device was lost while waiting for renders");
    }

    /// Draws `frame` like [`Renderer::render`] and returns how long each stage
    /// took on the processor.
    ///
    /// Only this call reads the clock. It returns once the frame is submitted,
    /// so the time the device needs is in none of the stages.
    /// [`GpuRenderer::wait`] waits for that.
    ///
    /// # Panics
    ///
    /// Panics when the device rejects the frame, and on targets without a
    /// system clock, such as `wasm32-unknown-unknown`.
    pub fn render_timed(&mut self, frame: &FrameOutput<'_>) -> FrameStages {
        let mut stages = [Duration::ZERO; 3];
        let mut ended = stages.iter_mut();
        let mut started = Instant::now();
        self.draw(frame, || {
            let now = Instant::now();
            if let Some(stage) = ended.next() {
                *stage = now - started;
            }
            started = now;
        });
        let [views, encode, submit] = stages;
        FrameStages {
            views,
            encode,
            submit,
        }
    }

    /// Draws `frame` and calls `stage_done` after each stage of
    /// [`FrameStages`], in the order of its fields.
    fn draw(&mut self, frame: &FrameOutput<'_>, mut stage_done: impl FnMut()) {
        let params = RenderParams {
            base_color: peniko_color(frame.clear_color),
            width: self.width,
            height: self.height,
            antialiasing_method: vello::AaConfig::Area,
        };
        let GpuRenderer {
            device,
            queue,
            renderer,
            encoder,
            target: (_, view),
            ..
        } = self;
        encoder
            .prepare_views(
                device,
                queue,
                renderer,
                &[frame],
                params.width,
                params.height,
            )
            .expect("the device rejected a vello render");
        stage_done();
        encoder.encode(frame, params.width, params.height);
        encoder.keep_atlas();
        stage_done();
        renderer
            .render_to_texture(device, queue, encoder.scene(), view, &params)
            .expect("the device rejected a vello render");
        encoder.settle(renderer);
        stage_done();
    }

    /// Returns the distance in bytes between the start of two consecutive
    /// rows of a readback buffer.
    fn stride(&self) -> u32 {
        (self.width * 4).next_multiple_of(ROW_ALIGNMENT)
    }
}

impl Renderer for GpuRenderer {
    fn render(&mut self, frame: &FrameOutput<'_>) {
        self.draw(frame, || {});
    }
}

/// Creates the texture vello renders into.
fn create_target(device: &Device, width: u32, height: u32) -> (Texture, TextureView) {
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
        usage: TextureUsages::STORAGE_BINDING | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    (texture, view)
}

#[cfg(test)]
#[path = "renderer_tests.rs"]
pub(crate) mod tests;
