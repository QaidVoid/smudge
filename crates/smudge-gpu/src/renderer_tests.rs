//! Tests for the backends the renderer is built with and the memory it takes.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::Color;
use smudge_core::paint::{DisplayList, ExternalTable};
use smudge_core::renderer::Renderer;
use vello::wgpu::{Backends, Device, Instance};

use super::GpuRenderer;

/// Keeps `device` until the process ends.
///
/// Vulkan's validation layer, which debug builds load where it is installed,
/// crashes when one thread destroys a device while another thread uses a
/// different one. So no test of this crate lets its device go.
pub(crate) fn keep(device: &Device) {
    std::mem::forget(device.clone());
}

/// A renderer without a window, whose device lives until the process ends.
pub(crate) fn headless(width: u32, height: u32) -> Option<GpuRenderer> {
    GpuRenderer::headless(width, height).inspect(|renderer| keep(&renderer.device))
}

#[test]
fn only_the_primary_backends_are_compiled() {
    let compiled = Instance::enabled_backend_features();
    assert!(
        !compiled.intersects(Backends::GL),
        "a dependency compiled the OpenGL backend back in: {compiled:?}"
    );
    assert!(Backends::PRIMARY.contains(compiled), "{compiled:?}");
}

#[test]
fn a_renderer_reserves_little_more_memory_than_it_uses() {
    let Some(mut renderer) = headless(320, 200) else {
        eprintln!("skipping: no GPU adapter or device");
        return;
    };
    let mut list = DisplayList::new();
    list.finish();
    renderer.render(&FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    let Some(memory) = renderer.device.generate_allocator_report() else {
        eprintln!("skipping: the backend does not tell what it reserves");
        return;
    };
    let (used, reserved) = (memory.total_allocated_bytes, memory.total_reserved_bytes);
    assert!(used > 0, "a frame needs memory");
    assert!(reserved < 2 * used, "{reserved} bytes for {used}");
}
