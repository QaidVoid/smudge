//! Tests for drawing into textures of the caller.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_executor::block_on;
use smudge_core::geometry::{Color, Corners, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use vello::wgpu::{
    BufferDescriptor, BufferUsages, CommandEncoderDescriptor, DeviceDescriptor, Extent3d, MapMode,
    PollType, RequestAdapterOptions, TexelCopyBufferInfo, TexelCopyBufferLayout, TextureDescriptor,
};

use super::*;

const SIDE: u32 = 64;

struct Gpu {
    adapter: vello::wgpu::Adapter,
    shared: GpuDevice,
    /// How many errors reached the handler of the device's owner.
    leaked: Arc<AtomicUsize>,
}

impl Gpu {
    /// Opens a device without a window, or says why the test is skipped.
    fn open() -> Option<Gpu> {
        let instance = crate::instance();
        let adapter = block_on(instance.request_adapter(&RequestAdapterOptions::default()))
            .inspect_err(|error| eprintln!("skipping: no GPU adapter: {error}"))
            .ok()?;
        Gpu::on(adapter)
    }

    fn on(adapter: vello::wgpu::Adapter) -> Option<Gpu> {
        let wanted = DeviceDescriptor {
            required_limits: crate::device_limits(&adapter),
            ..DeviceDescriptor::default()
        };
        let (device, queue) = block_on(adapter.request_device(&wanted))
            .inspect_err(|error| eprintln!("skipping: no GPU device: {error}"))
            .ok()?;
        crate::renderer::tests::keep(&device);
        let leaked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&leaked);
        device.on_uncaptured_error(Arc::new(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        let shared = GpuDevice::new(&adapter, device, queue).expect("the renderer starts");
        Some(Gpu {
            adapter,
            shared,
            leaked,
        })
    }

    fn texture(&self, change: impl FnOnce(&mut TextureDescriptor<'_>)) -> Texture {
        let mut wanted = TextureDescriptor {
            label: None,
            size: Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        };
        change(&mut wanted);
        self.shared.device.create_texture(&wanted)
    }

    fn pixel(&self, texture: &Texture, x: u32, y: u32) -> [u8; 4] {
        let device = &self.shared.device;
        let bytes = device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(SIDE * 4 * SIDE),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut command = device.create_command_encoder(&CommandEncoderDescriptor::default());
        command.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &bytes,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE * 4),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.shared.queue.submit([command.finish()]);
        bytes.slice(..).map_async(MapMode::Read, |_| {});
        device
            .poll(PollType::wait_indefinitely())
            .expect("the GPU finishes");
        let at = ((y * SIDE + x) * 4) as usize;
        let read = bytes.slice(..).get_mapped_range().expect("it is mapped");
        read[at..at + 4].try_into().expect("four bytes")
    }

    fn leaked(&self) -> usize {
        self.leaked.load(Ordering::Relaxed)
    }
}

/// Draws a square of half red into the top left of `texture`.
fn draw(renderer: &mut TextureRenderer, texture: &Texture) -> Result<(), GpuError> {
    let mut list = DisplayList::new();
    list.extend_ops(&[PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 32.0, 32.0),
        brush: Color::rgba(255, 0, 0, 128).into(),
        radius: Corners::ZERO,
    }]);
    list.finish();
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: true,
        clear_color: Color::TRANSPARENT,
        scale: 1.0,
    };
    renderer.render(&frame, texture)
}

#[test]
fn both_formats_get_colors_multiplied_by_their_alpha() {
    let Some(gpu) = Gpu::open() else { return };
    let mut renderer = TextureRenderer::new(&gpu.shared);
    let rgba = gpu.texture(|_| {});
    let bgra = gpu.texture(|wanted| wanted.format = TextureFormat::Bgra8Unorm);
    draw(&mut renderer, &rgba).expect("the texture is drawn");
    draw(&mut renderer, &bgra).expect("the texture is drawn");
    let [red, green, blue, alpha] = gpu.pixel(&rgba, 8, 8);
    assert!(red.abs_diff(128) <= 1 && alpha.abs_diff(128) <= 1);
    assert_eq!([green, blue], [0, 0]);
    assert_eq!(gpu.pixel(&bgra, 8, 8), [blue, green, red, alpha]);
    assert_eq!(gpu.pixel(&rgba, 48, 48), [0; 4]);
    assert_eq!(gpu.leaked(), 0);
}

#[test]
fn a_texture_that_cannot_be_drawn_into_is_refused() {
    let Some(gpu) = Gpu::open() else { return };
    let mut renderer = TextureRenderer::new(&gpu.shared);
    let bad = [
        gpu.texture(|wanted| {
            wanted.sample_count = 4;
            wanted.usage = TextureUsages::RENDER_ATTACHMENT;
        }),
        gpu.texture(|wanted| wanted.size.depth_or_array_layers = 2),
        gpu.texture(|wanted| wanted.usage = TextureUsages::COPY_SRC),
        gpu.texture(|wanted| wanted.format = TextureFormat::Rgba8UnormSrgb),
    ];
    for texture in bad {
        let drawn = draw(&mut renderer, &texture);
        assert!(matches!(drawn, Err(GpuError::UnsupportedTexture)));
    }
    assert_eq!(gpu.leaked(), 0);
}

#[test]
fn a_destroyed_texture_and_one_of_another_device_are_errors_and_the_next_frame_is_drawn() {
    let Some(gpu) = Gpu::open() else { return };
    let Some(other) = Gpu::on(gpu.adapter.clone()) else {
        return;
    };
    let mut renderer = TextureRenderer::new(&gpu.shared);
    let gone = gpu.texture(|_| {});
    gone.destroy();
    for texture in [gone, other.texture(|_| {})] {
        let drawn = draw(&mut renderer, &texture);
        assert!(matches!(drawn, Err(GpuError::Device(_))), "{drawn:?}");
    }
    let good = gpu.texture(|_| {});
    draw(&mut renderer, &good).expect("the device is well");
    assert!(gpu.pixel(&good, 8, 8)[0] > 0);
    assert_eq!((gpu.leaked(), other.leaked()), (0, 0));
}

#[test]
fn a_lost_device_is_an_error_for_every_frame() {
    let Some(gpu) = Gpu::open() else { return };
    let mut renderer = TextureRenderer::new(&gpu.shared);
    let texture = gpu.texture(|_| {});
    draw(&mut renderer, &texture).expect("the texture is drawn");
    gpu.shared.device.destroy();
    for _ in 0..3 {
        let drawn = draw(&mut renderer, &texture);
        assert!(matches!(drawn, Err(GpuError::SurfaceLost)), "{drawn:?}");
    }
    assert_eq!(gpu.leaked(), 0);
}
