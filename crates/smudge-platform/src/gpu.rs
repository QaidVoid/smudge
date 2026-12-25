//! The GPU presentation path: choosing an adapter and presenting frames on a
//! wgpu surface.
//!
//! The window opens with this path when the renderer choice asks for the GPU
//! and an adapter that is not a software rasterizer can present to it. The
//! frames are full redraws; the CPU path stays in charge of damage.

#[cfg(all(feature = "_window", not(target_os = "android")))]
use std::cell::RefCell;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use std::rc::{Rc, Weak};
#[cfg(all(feature = "_window", not(target_os = "android")))]
use std::sync::Arc;
use std::time::Duration;

#[cfg(all(feature = "_window", not(target_os = "android")))]
use futures_executor::block_on;
use smudge_core::app::FrameOutput;
use smudge_gpu::AdapterSummary;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use smudge_gpu::GpuDevice;
use smudge_gpu::GpuSurface;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use smudge_gpu::wgpu;
use smudge_gpu::wgpu::{AdapterInfo, DeviceType};
use web_time::Instant;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use winit::window::Window;

use super::present::{Attempt, PresentStats, present_skipped};
#[cfg(all(feature = "_window", not(target_os = "android")))]
use crate::backend::winit::SharedWindow;
use crate::error::PlatformError;

/// The names that mark a software rasterizer, matched case-insensitively
/// against the adapter's name and driver.
///
/// Some GL adapters do not report a device type of CPU: llvmpipe on the GL
/// backend of wgpu reports a name of `llvmpipe (...)` with a device type of
/// CPU on recent Mesa, and a device type of Other on older ones. The names
/// catch both, and the same rasterizers under their other names.
const SOFTWARE_MARKERS: [&str; 5] = [
    "llvmpipe",
    "softpipe",
    "lavapipe",
    "swiftshader",
    "microsoft basic render driver",
];

/// Returns whether `info` describes a software rasterizer.
///
/// This is the check the automatic renderer choice exists for: on a machine
/// without GPU passthrough, the adapter is a CPU rasterizer, and drawing on
/// it through a GPU renderer is slower than the CPU renderer.
pub(crate) fn adapter_is_software(info: &AdapterInfo) -> bool {
    if info.device_type == DeviceType::Cpu {
        return true;
    }
    let name = info.name.to_lowercase();
    let driver = info.driver.to_lowercase();
    SOFTWARE_MARKERS
        .iter()
        .any(|marker| name.contains(marker) || driver.contains(marker))
}

/// The device that the windows of a run share, and the instance their
/// surfaces come from. It lives as long as a window draws with it.
#[cfg(all(feature = "_window", not(target_os = "android")))]
struct Shared {
    instance: wgpu::Instance,
    device: GpuDevice,
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
thread_local! {
    /// The device of the windows open on this thread.
    static SHARED: RefCell<Weak<Shared>> = const { RefCell::new(Weak::new()) };
}

/// Creates a surface for `window` on `instance`, or says why there is none.
#[cfg(all(feature = "_window", not(target_os = "android")))]
fn create_surface(
    instance: &wgpu::Instance,
    window: &Arc<Window>,
) -> Result<wgpu::Surface<'static>, String> {
    instance
        .create_surface(Box::new(SharedWindow(Arc::clone(window))))
        .map_err(|error| format!("the window surface could not be created: {error}"))
}

/// Creates a surface for `window` on `instance` and requests an adapter that
/// can present to it, or says why there is none.
#[cfg(all(feature = "_window", not(target_os = "android")))]
fn connect(
    instance: &wgpu::Instance,
    window: &Arc<Window>,
) -> Result<(wgpu::Surface<'static>, wgpu::Adapter), String> {
    let surface = create_surface(instance, window)?;
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .map_err(|error| {
        format!("no Vulkan, Metal or DX12 adapter can present to the window: {error}")
    })?;
    Ok((surface, adapter))
}

/// The GPU presentation path of a window.
pub(crate) struct GpuPath {
    /// The presenter that draws the frames onto the surface.
    surface: GpuSurface,
    /// The window whose frames are presented, notified before every present.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    window: Arc<Window>,
    /// The adapter the surface presents through, read once at creation.
    summary: AdapterSummary,
    /// Keeps the device for the windows that open next.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    _shared: Rc<Shared>,
}

impl GpuPath {
    /// Sets the GPU path up for `window`.
    ///
    /// A window that opens while another draws on the GPU shares its device
    /// and renderer, and has no GPU path when that device cannot present to
    /// it, because a run never holds two devices. Otherwise the adapter
    /// comes from [`smudge_gpu::instance`], which has the
    /// Vulkan, Metal and DX12 backends only. With `explicit` set, this is the
    /// caller's chosen renderer, and any failure fails the run. Otherwise the
    /// choice is automatic, and every failure of this function returns `None`
    /// for the CPU path: no surface or adapter, a software rasterizer, a
    /// device that cannot be created, a surface without a supported format,
    /// or a window larger than the device's texture limit.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Renderer`] when `explicit` is set and the
    /// setup fails.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    pub(crate) fn new(
        window: &Arc<Window>,
        width: u32,
        height: u32,
        explicit: bool,
    ) -> Result<Option<GpuPath>, PlatformError> {
        let fail = |message: String| {
            if explicit {
                Err(PlatformError::Renderer(message))
            } else {
                Ok(None)
            }
        };
        if width == 0 || height == 0 {
            return fail(String::from(
                "a window without pixels cannot present GPU frames",
            ));
        }
        let shared = SHARED.with_borrow(Weak::upgrade);
        if let Some(shared) = shared {
            let surface = match create_surface(&shared.instance, window) {
                Ok(surface) => surface,
                Err(error) => return fail(error),
            };
            if !shared.device.supports(&surface) {
                return fail(String::from(
                    "the GPU device of the other windows cannot present to the window",
                ));
            }
            return match GpuPath::on(shared, surface, window, width, height) {
                Ok(path) => Ok(Some(path)),
                Err(error) => fail(error),
            };
        }
        let instance = smudge_gpu::instance();
        let (surface, adapter) = match connect(&instance, window) {
            Ok(connected) => connected,
            Err(error) => return fail(error),
        };
        // The automatic choice inspects the adapter before anything is built
        // on it, so a software rasterizer costs nothing but the request.
        if !explicit && adapter_is_software(&adapter.get_info()) {
            return Ok(None);
        }
        let (device, queue) = match block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: smudge_gpu::device_limits(&adapter),
            required_features: smudge_gpu::device_features(&adapter),
            ..Default::default()
        })) {
            Ok(device) => device,
            Err(error) => {
                return fail(format!("the adapter could not provide a device: {error}"));
            }
        };
        let device = match GpuDevice::new(&adapter, device, queue) {
            Ok(device) => device,
            Err(error) => return fail(format!("the window cannot present GPU frames: {error}")),
        };
        let shared = Rc::new(Shared { instance, device });
        SHARED.set(Rc::downgrade(&shared));
        match GpuPath::on(shared, surface, window, width, height) {
            Ok(path) => Ok(Some(path)),
            Err(error) => fail(error),
        }
    }

    /// Sets the path up for `window` on a device that exists, or says why the
    /// window cannot present with it.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    fn on(
        shared: Rc<Shared>,
        surface: wgpu::Surface<'static>,
        window: &Arc<Window>,
        width: u32,
        height: u32,
    ) -> Result<GpuPath, String> {
        let surface = shared
            .device
            .surface(surface, width, height)
            .map_err(|error| format!("the window cannot present GPU frames: {error}"))?;
        Ok(GpuPath {
            surface,
            window: Arc::clone(window),
            summary: shared.device.summary(),
            _shared: shared,
        })
    }

    /// Returns the adapter the path presents through, read once at creation.
    pub(crate) fn adapter_summary(&self) -> AdapterSummary {
        self.summary.clone()
    }

    /// Renders `frame` onto the surface and presents it.
    ///
    /// A frame whose damage is empty while the app draws frames on its own
    /// changed nothing, so it is not presented, exactly as on the CPU path. Every
    /// presented frame is a full redraw: [`PresentStats::buffer_age`] stays
    /// at its unknown value, [`PresentStats::with_damage`] is off, and
    /// [`PresentStats::bytes_copied`] reports nothing because the GPU copies
    /// no pixmap. [`PresentStats::raster`] holds the whole draw, whose
    /// submission reaches the GPU asynchronously. One render draws `over` on
    /// top of `frame`, so that time includes `over`, and the overlay's own time
    /// beside the statistics is zero.
    ///
    /// Before the draw that ends in the present, the window is told that a
    /// frame is about to show. That is the order winit needs on Wayland: it
    /// schedules a frame callback that paces the next redraw, and presenting
    /// without it lets frames outrun the compositor until a blocked present
    /// stalls the window.
    ///
    /// Returns [`Attempt::Skipped`] for a frame skipped as on the CPU path,
    /// and [`Attempt::Missed`] or [`Attempt::Covered`] when the surface had no
    /// texture to give. The window then still owes the frame, and the caller
    /// asks again with `driven` off, so that nothing skips it.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Renderer`] when the surface or the device was
    /// lost, or the device rejected the render.
    pub(crate) fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        driven: bool,
    ) -> Result<Attempt<(PresentStats, Duration)>, PlatformError> {
        if present_skipped(frame.damage, driven, false)
            && over.is_none_or(|over| over.damage.is_empty())
        {
            return Ok(Attempt::Skipped);
        }
        let acquire_start = Instant::now();
        let texture = match self.surface.acquire() {
            Ok(Some(texture)) => texture,
            Ok(None) if self.surface.is_covered() => return Ok(Attempt::Covered),
            Ok(None) => return Ok(Attempt::Missed),
            Err(error) => {
                return Err(PlatformError::Renderer(format!(
                    "the GPU surface failed: {error}"
                )));
            }
        };
        let acquire = acquire_start.elapsed();
        #[cfg(all(feature = "_window", not(target_os = "android")))]
        self.window.pre_present_notify();
        let start = Instant::now();
        let drawn = match over {
            Some(over) => self.surface.draw_over(frame, over, texture),
            None => self.surface.draw(frame, texture),
        };
        drawn.map_err(|error| {
            PlatformError::Renderer(format!("the GPU renderer failed: {error}"))
        })?;
        let raster = start.elapsed();
        Ok(Attempt::Presented((
            PresentStats {
                buffer_age: 0,
                with_damage: false,
                bytes_copied: 0,
                surface_width: self.surface.width(),
                surface_height: self.surface.height(),
                raster,
                acquire,
                present: Duration::ZERO,
                renderer: "gpu",
            },
            Duration::ZERO,
        )))
    }

    /// Resizes the surface and the presenter to the window's new extent.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Renderer`] when the new extent exceeds the
    /// device's texture limit. The run fails, because the renderer choice is
    /// fixed when the window opens.
    pub(crate) fn resize(&mut self, width: u32, height: u32) -> Result<(), PlatformError> {
        self.surface.resize(width, height).map_err(|error| {
            PlatformError::Renderer(format!("the GPU surface could not be resized: {error}"))
        })
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
