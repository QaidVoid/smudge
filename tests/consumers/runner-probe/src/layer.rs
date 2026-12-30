//! Pixels with alpha as the image of a layer, which the library that presents
//! the frames of the CPU renderer has no way for on macOS.

use std::error::Error;
use std::ptr;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_quartz_core::{CALayer, CATransaction};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Fills `window` with the color `word`, whose highest byte is the alpha.
pub fn fill(window: &Window, word: u32, straight: bool) -> Result<(), Box<dyn Error>> {
    let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        return Err("the window has no view".into());
    };
    // SAFETY: The window owns the view and lives longer than this borrow, and
    // the event loop that made it runs on the main thread, as this does.
    let view: &NSObject = unsafe { handle.ns_view.cast().as_ref() };
    // SAFETY: `setWantsLayer:` takes one boolean and returns nothing.
    let () = unsafe { msg_send![view, setWantsLayer: true] };
    // SAFETY: `layer` takes nothing and returns a layer or nil.
    let root: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
    let root = root.ok_or("the view has no layer")?;

    let size = window.inner_size();
    let (width, height) = (size.width as usize, size.height as usize);
    let bytes = word.to_le_bytes().repeat(width * height);
    let provider = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&bytes)));
    let alpha = if straight {
        CGImageAlphaInfo::First
    } else {
        CGImageAlphaInfo::PremultipliedFirst
    };
    // SAFETY: A null `decode` means that the samples are not remapped.
    let image = unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            CGColorSpace::new_device_rgb().as_deref(),
            CGBitmapInfo(alpha.0 | CGImageByteOrderInfo::Order32Little.0),
            provider.as_deref(),
            ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .ok_or("the system made no image")?;

    let scale = window.scale_factor();
    let points = size.to_logical::<f64>(scale);
    let layer = CALayer::new();
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    layer.setFrame(CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(points.width, points.height),
    ));
    layer.setContentsScale(scale);
    // SAFETY: The contents of a layer may be an image of this kind.
    unsafe { layer.setContents(Some(image.as_ref())) };
    root.addSublayer(&layer);
    CATransaction::commit();
    Ok(())
}
