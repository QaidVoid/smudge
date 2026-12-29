//! A host draws an app into textures of its own device. Every test skips with a
//! printed reason if the machine has no GPU.

#![cfg(all(
    feature = "embed",
    feature = "gpu",
    not(any(target_arch = "wasm32", target_os = "android"))
))]

use std::time::Instant;

use futures_executor::block_on;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::{SurfaceId, WindowAttributes};
use smudge_gpu::{GpuDevice, wgpu};
use smudge_platform::embed::{
    BadTarget, EmbedError, Embedded, PixelFormat, PixelTarget, Presentation,
};

const SIZE: Size = Size {
    width: 64.0,
    height: 32.0,
};
const WHOLE: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: 64,
    height: 32,
};

struct Host {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shared: GpuDevice,
}

impl Host {
    fn open() -> Option<Host> {
        let instance = smudge_gpu::instance();
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .inspect_err(|error| eprintln!("skipping: no GPU adapter: {error}"))
            .ok()?;
        let wanted = wgpu::DeviceDescriptor {
            required_limits: smudge_gpu::device_limits(&adapter),
            ..wgpu::DeviceDescriptor::default()
        };
        let (device, queue) = block_on(adapter.request_device(&wanted))
            .inspect_err(|error| eprintln!("skipping: no GPU device: {error}"))
            .ok()?;
        // Vulkan's validation layer, which debug builds load where it is
        // installed, crashes when one thread destroys a device while another
        // thread uses a different one. So the device lives until the process
        // ends.
        std::mem::forget(device.clone());
        let shared = GpuDevice::new(&adapter, device.clone(), queue.clone());
        Some(Host {
            device,
            queue,
            shared: shared.expect("the renderer starts"),
        })
    }

    fn texture(&self, width: u32, height: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    /// Reads a texture of 64 by 32 pixels, whose rows need no padding.
    fn read(&self, texture: &wgpu::Texture) -> Vec<u8> {
        let bytes = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64 * 32 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut command = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        command.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &bytes,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(64 * 4),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([command.finish()]);
        bytes.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the GPU finishes");
        let read = bytes.slice(..).get_mapped_range().expect("it is mapped");
        read.to_vec()
    }
}

/// A translucent bar that grows with `width` on a transparent surface.
fn bar(width: RwSignal<f32>) -> impl IntoElement {
    let bar = panel()
        .width(move || px(width.get()))
        .height(px(16.0))
        .background(Color::rgba(200, 100, 0, 128));
    panel().child(bar)
}

fn embed<E: IntoElement + 'static>(build: impl FnOnce() -> E + 'static) -> (Embedded, SurfaceId) {
    let attributes = WindowAttributes::new().clear_color(Color::TRANSPARENT);
    let mut app = Embedded::new(Instant::now, [], attributes, build);
    let root = app.surfaces().next().expect("the app has a surface");
    app.configure(root, SIZE, 1.0);
    (app, root)
}

/// Draws a frame of its own memory, with every pixel.
fn on_the_cpu(app: &mut Embedded, root: SurfaceId) -> (Vec<u8>, Vec<PixelRect>) {
    let mut pixels = vec![0; 64 * 32 * 4];
    let frame = app.render_cpu(
        root,
        &mut PixelTarget {
            pixels: &mut pixels,
            width: 64,
            height: 32,
            stride: 64 * 4,
            format: PixelFormat::Abgr8888,
            age: 0,
        },
    );
    let frame = frame.expect("the target fits");
    let (token, damage) = (frame.token, frame.damage.to_vec());
    app.presented(token, Presentation::Shown);
    (pixels, damage)
}

fn assert_close(one: &[u8], other: &[u8]) {
    let far = one.iter().zip(other).filter(|(a, b)| a.abs_diff(**b) > 2);
    assert_eq!((one.len(), far.count()), (other.len(), 0));
}

#[test]
fn a_texture_shows_what_the_memory_of_the_host_shows() {
    let Some(host) = Host::open() else { return };
    let width = RwSignal::new(20.0);
    let shared = width.clone();
    let (mut app, root) = embed(move || bar(shared));
    app.set_gpu(Some(host.shared.clone()));
    let texture = host.texture(64, 32);
    let mut frames = Vec::new();
    for wide in [20.0, 30.0] {
        width.set(wide);
        app.advance();
        let frame = app.render_gpu(root, &texture).expect("the texture fits");
        assert_eq!(frame.written, [WHOLE]);
        assert!(!frame.damage.is_empty());
        let token = frame.token;
        app.presented(token, Presentation::Shown);
        let drawn = host.read(&texture);
        let (pixels, damage) = on_the_cpu(&mut app, root);
        assert_close(&drawn, &pixels);
        assert!(damage.is_empty(), "the texture showed it already");
        frames.push(drawn);
    }
    assert_ne!(frames[0], frames[1]);
}

#[test]
fn a_discarded_frame_is_damage_of_the_next_one() {
    let Some(host) = Host::open() else { return };
    let width = RwSignal::new(20.0);
    let shared = width.clone();
    let (mut app, root) = embed(move || bar(shared));
    app.set_gpu(Some(host.shared.clone()));
    on_the_cpu(&mut app, root);
    width.set(30.0);
    app.advance();
    let texture = host.texture(64, 32);
    let frame = app.render_gpu(root, &texture).expect("the texture fits");
    let (token, damage) = (frame.token, frame.damage.to_vec());
    assert!(!damage.is_empty());
    app.presented(token, Presentation::Discarded);
    assert!(app.needs_render(root));
    assert_eq!(on_the_cpu(&mut app, root).1, damage);
}

#[test]
fn a_texture_without_a_device_or_of_another_size_is_an_error() {
    let Some(host) = Host::open() else { return };
    let (mut app, root) = embed(|| bar(RwSignal::new(20.0)));
    let texture = host.texture(64, 32);
    let error = |app: &mut Embedded, texture: &wgpu::Texture| {
        let drawn = app.render_gpu(root, texture);
        drawn.map(|_| ()).expect_err("nothing can be drawn")
    };
    assert_eq!(error(&mut app, &texture), EmbedError::NoDevice);
    app.set_gpu(Some(host.shared.clone()));
    let small = host.texture(32, 32);
    let bad = error(&mut app, &small);
    assert!(matches!(bad, EmbedError::BadTarget(BadTarget::Size { .. })));
    app.configure(root, Size::new(0.0, 0.0), 1.0);
    assert_eq!(error(&mut app, &texture), EmbedError::NotConfigured);
}

#[test]
fn a_refused_frame_is_due_again() {
    let Some(host) = Host::open() else { return };
    let (mut app, root) = embed(|| bar(RwSignal::new(20.0)));
    app.set_gpu(Some(host.shared.clone()));
    let gone = host.texture(64, 32);
    gone.destroy();
    let drawn = app.render_gpu(root, &gone).map(|_| ());
    assert_eq!(drawn, Err(EmbedError::Refused));
    assert!(app.needs_render(root));
    let texture = host.texture(64, 32);
    let frame = app.render_gpu(root, &texture).expect("the device is well");
    assert_eq!(frame.damage, [WHOLE]);
}

#[test]
fn an_app_goes_on_with_another_device_after_the_first_is_lost() {
    let Some(first) = Host::open() else { return };
    let Some(second) = Host::open() else { return };
    let (mut app, root) = embed(|| bar(RwSignal::new(20.0)));
    app.set_gpu(Some(first.shared.clone()));
    let texture = first.texture(64, 32);
    let token = app
        .render_gpu(root, &texture)
        .expect("the texture fits")
        .token;
    app.presented(token, Presentation::Shown);
    first.device.destroy();
    app.target_changed(root);
    let drawn = app.render_gpu(root, &texture).map(|_| ());
    assert_eq!(drawn, Err(EmbedError::DeviceLost));
    app.set_gpu(Some(second.shared.clone()));
    assert!(app.needs_render(root));
    let texture = second.texture(64, 32);
    let frame = app.render_gpu(root, &texture).expect("the texture fits");
    assert_eq!(frame.damage, [WHOLE]);
    let drawn = second.read(&texture);
    assert_close(&drawn, &on_the_cpu(&mut app, root).0);
}
