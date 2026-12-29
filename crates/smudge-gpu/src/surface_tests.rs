//! Tests for the surface presenter's format choice and for what it makes of
//! the surface's answers.

use std::cell::{Cell, RefCell};

use futures_executor::block_on;
use vello::wgpu::{
    self, CommandEncoderDescriptor, CurrentSurfaceTexture, Extent3d, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
};

use super::{GpuError, acquire_with, blitter, pick_format};

#[test]
fn the_first_supported_format_in_capability_order_wins() {
    let formats = [
        TextureFormat::Bgra8UnormSrgb,
        TextureFormat::Bgra8Unorm,
        TextureFormat::Rgba8Unorm,
    ];
    assert_eq!(pick_format(&formats), Some(TextureFormat::Bgra8Unorm));
}

#[test]
fn a_surface_with_only_unsupported_formats_has_no_pick() {
    let formats = [
        TextureFormat::Rgba16Float,
        TextureFormat::Bgra8UnormSrgb,
        TextureFormat::Rgba8UnormSrgb,
    ];
    assert_eq!(pick_format(&formats), None);
}

/// Acquires once from a surface that gives `answers` in turn, and returns the
/// result with how often the surface was configured.
fn acquire(
    reconfigure: &mut bool,
    covered: &mut bool,
    answers: Vec<Result<(u8, bool), CurrentSurfaceTexture>>,
) -> (Result<Option<u8>, GpuError>, u32) {
    let configured = Cell::new(0);
    let answers = RefCell::new(answers.into_iter());
    let acquired = acquire_with(
        reconfigure,
        covered,
        || {
            configured.set(configured.get() + 1);
            Ok(())
        },
        || answers.borrow_mut().next().expect("an answer is left"),
    );
    assert_eq!(answers.borrow().len(), 0, "every answer was asked for");
    (acquired, configured.get())
}

#[test]
fn a_surface_without_a_texture_says_whether_the_window_is_covered() {
    let mut reconfigure = false;
    let mut covered = false;
    for (answers, hidden, configures) in [
        (vec![Err(CurrentSurfaceTexture::Occluded)], true, 0),
        (vec![Err(CurrentSurfaceTexture::Timeout)], false, 0),
        (
            vec![
                Err(CurrentSurfaceTexture::Outdated),
                Err(CurrentSurfaceTexture::Outdated),
            ],
            false,
            1,
        ),
        (
            vec![
                Err(CurrentSurfaceTexture::Outdated),
                Err(CurrentSurfaceTexture::Occluded),
            ],
            true,
            1,
        ),
    ] {
        let (acquired, configured) = acquire(&mut reconfigure, &mut covered, answers);
        assert_eq!(acquired.expect("the surface still works"), None);
        assert_eq!(covered, hidden);
        assert_eq!(configured, configures);
        assert!(!reconfigure);
    }
}

#[test]
fn a_surface_that_cannot_present_anymore_is_an_error() {
    for answer in [
        CurrentSurfaceTexture::Lost,
        CurrentSurfaceTexture::Validation,
    ] {
        let mut covered = true;
        let (acquired, _) = acquire(&mut false, &mut covered, vec![Err(answer)]);
        assert!(matches!(acquired, Err(GpuError::SurfaceLost)));
        assert!(!covered, "an error keeps no older answer");
    }
}

#[test]
fn a_suboptimal_texture_is_drawn_and_reconfigures_the_next_time() {
    let (mut reconfigure, mut covered) = (false, true);
    let (acquired, configured) = acquire(&mut reconfigure, &mut covered, vec![Ok((1, true))]);
    assert_eq!(acquired.expect("the surface works"), Some(1));
    assert!(!covered);
    assert_eq!(configured, 0, "the texture is still out");
    let (acquired, configured) = acquire(&mut reconfigure, &mut covered, vec![Ok((2, false))]);
    assert_eq!(acquired.expect("the surface works"), Some(2));
    assert_eq!(configured, 1);
    let (_, configured) = acquire(&mut reconfigure, &mut covered, vec![Ok((3, false))]);
    assert_eq!(configured, 0, "it is configured once");
}

/// Copies a pixel onto a surface that is `transparent` or not, and returns what
/// arrives. Returns `None` without an adapter.
fn copy(pixel: [u8; 4], transparent: bool) -> Option<[u8; 4]> {
    let adapter = crate::instance().request_adapter(&wgpu::RequestAdapterOptions::default());
    let adapter = block_on(adapter).ok()?;
    let device = adapter.request_device(&wgpu::DeviceDescriptor::default());
    let (device, queue) = block_on(device).ok()?;
    crate::renderer::tests::keep(&device);
    let format = TextureFormat::Rgba8Unorm;
    let texture = |usage| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let source = texture(TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST);
    let target = texture(TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC);
    let row = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
        rows_per_image: None,
    };
    queue.write_texture(
        source.as_image_copy(),
        &pixel,
        wgpu::TexelCopyBufferLayout {
            bytes_per_row: Some(4),
            ..row
        },
        Extent3d::default(),
    );
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut commands = device.create_command_encoder(&CommandEncoderDescriptor::default());
    let view = TextureViewDescriptor::default();
    let (from, to) = (source.create_view(&view), target.create_view(&view));
    blitter(&device, format, transparent).copy(&device, &mut commands, &from, &to);
    let into = wgpu::TexelCopyBufferInfo {
        buffer: &read,
        layout: row,
    };
    commands.copy_texture_to_buffer(target.as_image_copy(), into, Extent3d::default());
    queue.submit([commands.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the copy ends");
    let bytes = read.slice(..4).get_mapped_range().expect("it is mapped");
    Some([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[test]
fn a_transparent_surface_gets_colors_that_are_multiplied_by_their_alpha() {
    let pixel = [255, 100, 0, 51];
    let Some(plain) = copy(pixel, false) else {
        println!("skipped: no adapter");
        return;
    };
    assert_eq!(plain, pixel);
    assert_eq!(copy(pixel, true), Some([51, 20, 0, 51]));
}
