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
#[cfg(all(
    feature = "_window",
    not(any(target_os = "android", target_os = "linux"))
))]
use std::sync::Arc;
use std::time::Duration;

#[cfg(all(feature = "_window", not(target_os = "android")))]
use futures_executor::block_on;
use smudge_core::app::FrameOutput;
use smudge_gpu::AdapterSummary;
use smudge_gpu::GpuSurface;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use smudge_gpu::wgpu;
use smudge_gpu::wgpu::{AdapterInfo, DeviceType};
#[cfg(all(feature = "_window", not(target_os = "android")))]
use smudge_gpu::{GpuDevice, GpuError};
use web_time::Instant;
#[cfg(all(
    feature = "_window",
    not(any(target_os = "android", target_os = "linux"))
))]
use winit::window::Window;

use super::present::{Attempt, PresentStats, present_skipped};
#[cfg(all(
    feature = "_window",
    not(any(target_os = "android", target_os = "linux"))
))]
use crate::backend::winit::SharedWindow;
use crate::error::PlatformError;
#[cfg(all(feature = "wayland", target_os = "linux"))]
use crate::wayland::Shown;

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

/// The window that a [`GpuPath`] draws.
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub(crate) enum Target {
    /// A window of the windowing library.
    #[cfg(not(target_os = "linux"))]
    Winit(Arc<Window>),
    /// A window on the Wayland connection of this crate.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    Wayland(Rc<Shown>),
    /// A window on the X11 connection of this crate.
    #[cfg(all(feature = "x11", target_os = "linux"))]
    X11(Rc<crate::x11::Shown>),
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
impl Target {
    /// Returns whether what is behind the window shows through it.
    fn is_see_through(&self) -> bool {
        match self {
            #[cfg(not(target_os = "linux"))]
            Target::Winit(_) => false,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Target::Wayland(shown) => shown.is_see_through(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Target::X11(shown) => shown.is_see_through(),
        }
    }
}

/// Creates a surface for `window` on `instance`, or says why there is none. The
/// surface keeps the window of the window system for as long as it lives.
#[cfg(all(feature = "_window", not(target_os = "android")))]
fn create_surface(
    instance: &wgpu::Instance,
    window: &Target,
) -> Result<wgpu::Surface<'static>, String> {
    let surface = match window {
        #[cfg(not(target_os = "linux"))]
        Target::Winit(window) => instance.create_surface(SharedWindow(Arc::clone(window))),
        #[cfg(all(feature = "wayland", target_os = "linux"))]
        Target::Wayland(shown) => {
            let surface = shown.handles().and_then(|surface| surface.upgrade());
            instance.create_surface(surface.ok_or("the window has no surface")?)
        }
        #[cfg(all(feature = "x11", target_os = "linux"))]
        Target::X11(shown) => {
            instance.create_surface(shown.for_driver().ok_or("the window is gone")?)
        }
    };
    surface.map_err(|error| format!("the window surface could not be created: {error}"))
}

/// Creates a surface for `window` on `instance` and requests an adapter that
/// can present to it, or says why there is none.
#[cfg(all(feature = "_window", not(target_os = "android")))]
fn connect(
    instance: &wgpu::Instance,
    window: &Target,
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
    /// The window whose frames are presented, notified before every present. It
    /// goes after the surface.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    window: Target,
    /// Whether the window does not show the last frame.
    #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
    behind: bool,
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
    /// The CPU path also draws a window that shows what is behind it where the
    /// adapter cannot, with `explicit` set or not, because the adapter still draws
    /// the other windows.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Renderer`] when `explicit` is set and the
    /// setup fails.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    pub(crate) fn new(
        window: Target,
        (width, height): (u32, u32),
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
            let surface = match create_surface(&shared.instance, &window) {
                Ok(surface) => surface,
                Err(error) => return fail(error),
            };
            if !shared.device.supports(&surface) {
                return fail(String::from(
                    "the GPU device of the other windows cannot present to the window",
                ));
            }
            return GpuPath::on(shared, surface, window, (width, height)).or_else(fail);
        }
        let instance = smudge_gpu::instance();
        let (surface, adapter) = match connect(&instance, &window) {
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
            memory_hints: wgpu::MemoryHints::MemoryUsage,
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
        GpuPath::on(shared, surface, window, (width, height)).or_else(fail)
    }

    /// Sets the path up for `window` on a device that exists, or says why the
    /// window cannot present with it. There is none for a window that shows what is
    /// behind it where the device cannot.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    fn on(
        shared: Rc<Shared>,
        surface: wgpu::Surface<'static>,
        window: Target,
        (width, height): (u32, u32),
    ) -> Result<Option<GpuPath>, String> {
        let surface = if window.is_see_through() {
            shared.device.transparent_surface(surface, width, height)
        } else {
            shared.device.surface(surface, width, height)
        };
        let surface = match surface {
            Ok(surface) => surface,
            Err(GpuError::UnsupportedTransparency) => return Ok(None),
            Err(error) => return Err(format!("the window cannot present GPU frames: {error}")),
        };
        Ok(Some(GpuPath {
            surface,
            window,
            #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
            behind: true,
            summary: shared.device.summary(),
            _shared: shared,
        }))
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
    /// stalls the window. A Wayland window of this crate gets all that belongs to
    /// the frame at that point, because the driver commits the surface. A frame
    /// that changed nothing presents nothing there, since the compositor keeps what
    /// it shows.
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
        #[cfg(all(feature = "x11", not(feature = "wayland"), target_os = "linux"))]
        let _ = driven;
        #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
        let driven = match &self.window {
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Target::Wayland(shown) => !shown.is_unanswered() && (driven || !self.behind),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Target::X11(shown) => {
                self.behind |= shown.take_lost();
                !self.behind
            }
        };
        if present_skipped(frame.damage, driven, false)
            && over.is_none_or(|over| over.damage.is_empty())
        {
            #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
            match &self.window {
                #[cfg(feature = "wayland")]
                Target::Wayland(shown) => {
                    shown.await_next_frame();
                    shown.commit();
                }
                #[cfg(feature = "x11")]
                Target::X11(shown) => shown.presented(),
            }
            return Ok(Attempt::Skipped);
        }
        let acquire_start = Instant::now();
        let texture = match self.surface.acquire() {
            Ok(Some(texture)) => texture,
            Ok(None) if self.surface.is_covered() => return Ok(Attempt::Covered),
            Ok(None) => {
                #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
                {
                    self.behind = true;
                }
                return Ok(Attempt::Missed);
            }
            Err(error) => {
                return Err(PlatformError::Renderer(format!(
                    "the GPU surface failed: {error}"
                )));
            }
        };
        let acquire = acquire_start.elapsed();
        #[cfg(all(feature = "_window", not(target_os = "android")))]
        match &self.window {
            #[cfg(not(target_os = "linux"))]
            Target::Winit(window) => window.pre_present_notify(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Target::Wayland(shown) => shown.prepare_present(frame.clear_color.is_opaque()),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Target::X11(_) => {}
        }
        let start = Instant::now();
        let drawn = match over {
            Some(over) => self.surface.draw_over(frame, over, texture),
            None => self.surface.draw(frame, texture),
        };
        drawn.map_err(|error| {
            PlatformError::Renderer(format!("the GPU renderer failed: {error}"))
        })?;
        #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
        {
            match &self.window {
                #[cfg(feature = "wayland")]
                Target::Wayland(shown) => shown.presented(),
                #[cfg(feature = "x11")]
                Target::X11(shown) => shown.presented(),
            }
            self.behind = false;
        }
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
        #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
        {
            self.behind = true;
        }
        self.surface.resize(width, height).map_err(|error| {
            PlatformError::Renderer(format!("the GPU surface could not be resized: {error}"))
        })
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
