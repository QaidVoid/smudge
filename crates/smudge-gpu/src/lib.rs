//! Vello-based GPU renderer for the Smudge GUI library.
//!
//! The renderer replays a display list on a GPU through [vello], always
//! redrawing the whole surface. It presents the same operations as the CPU
//! renderer, so both backends can draw one display list interchangeably.
//! Offset scopes in the display list move the operations and clips they wrap.

mod color_cache;
mod color_painter;
mod encoder;
mod filter;
mod pipeline_cache;
mod renderer;
mod surface;
mod texture;
mod view;

pub use renderer::{
    AdapterSummary, FrameStages, GpuRenderer, device_features, device_limits, instance,
};
pub use surface::{GpuDevice, GpuError, GpuSurface};
pub use texture::TextureRenderer;
pub use view::{GpuFrame, GpuView, GpuViewExt, VIEW_FORMAT, gpu_view};

/// The wgpu that vello renders through, re-exported so a caller can build its
/// instances, adapters and surfaces against the same version the renderers
/// use.
///
/// This crate also depends on wgpu directly, at the version vello uses, only
/// to choose which backends are compiled: Vulkan, Metal and DX12.
pub use vello::wgpu;
