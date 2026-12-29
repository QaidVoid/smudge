//! Tests for the textures of GPU views in a renderer that outlives them.

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Size};
use smudge_core::style::px;
use vello::wgpu;

use super::*;
use crate::encoder::Encoder;

#[test]
fn an_encoder_that_goes_leaves_no_view_texture_in_the_renderer() {
    let instance = crate::instance();
    let connected = futures_executor::block_on(async {
        let options = wgpu::RequestAdapterOptions::default();
        let adapter = instance.request_adapter(&options).await.ok()?;
        let wanted = wgpu::DeviceDescriptor {
            required_limits: crate::device_limits(&adapter),
            ..Default::default()
        };
        adapter.request_device(&wanted).await.ok()
    });
    let Some((device, queue)) = connected else {
        println!("skipped: no GPU adapter");
        return;
    };
    crate::renderer::tests::keep(&device);
    let options = crate::renderer::vello_options(None);
    let mut renderer = vello::Renderer::new(&device, options).expect("the renderer starts");
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(40.0, 30.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || gpu_view(|_| {}).width(px(40.0)).height(px(30.0)),
    );
    let textures = || {
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the device answers");
        let report = instance.generate_report().expect("a native backend");
        report.hub.textures.num_allocated
    };
    let before = textures();
    let mut encoder = Encoder::new(1024);
    let frame = app.frame();
    encoder
        .prepare_views(&device, &queue, &mut renderer, &[&frame], 40, 30)
        .expect("the device draws");
    assert_eq!(textures(), before + 1);
    encoder.release_views(&mut renderer);
    drop(encoder);
    assert_eq!(textures(), before);
}
