//! Frames of a window on macOS that shows what is behind it.
//!
//! The presentation library drops the alpha of its pixels there, so these frames
//! go to a layer of the window as images of their own.

use std::ptr;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_quartz_core::{CALayer, CATransaction};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::backend::winit::Window;
use crate::error::{BackendError, PlatformError};

/// A layer over the whole content of a window and the frame it shows.
pub(crate) struct LayerSurface {
    view: Retained<NSView>,
    layer: Retained<CALayer>,
    colors: CFRetained<CGColorSpace>,
    /// The frame, as `0xAARRGGBB` with the colors multiplied by the alpha. It
    /// stays between presents, so a frame draws only what changed.
    pixels: Vec<u32>,
    /// The size of the frame in physical pixels.
    size: (u32, u32),
    /// Whether the layer shows a frame of this size.
    shown: bool,
}

impl LayerSurface {
    /// Adds a layer to `window` for frames of `size` physical pixels.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Backend`] outside the main thread and when the
    /// window or the system lacks something a layer needs.
    pub(crate) fn new(window: &Window, size: (u32, u32)) -> Result<LayerSurface, PlatformError> {
        let _on_main_thread =
            MainThreadMarker::new().ok_or_else(|| failed("this is not the main thread"))?;
        let handle = window
            .window_handle()
            .map_err(|_| failed("the window has no handle"))?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err(failed("the window has no view"));
        };
        // SAFETY: The handle that the window lends holds a valid `NSView`, the
        // window outlives this borrow, and the marker above proves that this is the
        // main thread, the only one that may use a view.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        view.setWantsLayer(true);
        let root = view
            .layer()
            .ok_or_else(|| failed("the view has no layer"))?;
        let colors =
            CGColorSpace::new_device_rgb().ok_or_else(|| failed("there is no color space"))?;
        // The contents of the view's own layer belong to the view.
        let layer = CALayer::new();
        layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
        layer.setGeometryFlipped(true);
        root.addSublayer(&layer);
        let mut surface = LayerSurface {
            view: view.retain(),
            layer,
            colors,
            pixels: Vec::new(),
            size: (0, 0),
            shown: false,
        };
        surface.resize(size);
        Ok(surface)
    }

    /// Takes the size of the next frames, which forgets the last one.
    pub(crate) fn resize(&mut self, (width, height): (u32, u32)) {
        self.pixels.clear();
        self.pixels.resize(width as usize * height as usize, 0);
        self.size = (width, height);
        self.shown = false;
    }

    /// Returns the pixels to draw into, and how many presents ago they were shown,
    /// or 0 when they never were.
    pub(crate) fn buffer(&mut self) -> (&mut [u32], u8) {
        (&mut self.pixels, u8::from(self.shown))
    }

    /// Shows the pixels, with `scale` physical pixels to a logical one.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Backend`] when the system makes no image of them.
    pub(crate) fn present(&mut self, scale: f64) -> Result<(), PlatformError> {
        let (width, height) = self.size;
        let data = CFData::from_bytes(bytemuck::cast_slice(&self.pixels));
        let provider = CGDataProvider::with_cf_data(Some(&data))
            .ok_or_else(|| failed("the system took no pixels"))?;
        // SAFETY: `decode` may be null, which leaves the samples as they are. The
        // provider holds `height` rows of `width` words, as `resize` made them, and
        // the other arguments describe such words.
        let image = unsafe {
            CGImage::new(
                width as usize,
                height as usize,
                8,
                32,
                width as usize * 4,
                Some(&self.colors),
                CGBitmapInfo(
                    CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
                ),
                Some(&provider),
                ptr::null(),
                false,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        }
        .ok_or_else(|| failed("the system made no image"))?;

        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.layer.setContentsScale(scale);
        self.layer.setFrame(CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(f64::from(width) / scale, f64::from(height) / scale),
        ));
        // SAFETY: The contents of a layer may be a `CGImage`, and this is one.
        unsafe { self.layer.setContents(Some(image.as_ref())) };
        CATransaction::commit();
        // The system keeps the shadow it once made for the shape of the content.
        if !self.shown
            && let Some(window) = self.view.window()
        {
            window.invalidateShadow();
        }
        self.shown = true;
        Ok(())
    }
}

impl Drop for LayerSurface {
    fn drop(&mut self) {
        self.layer.removeFromSuperlayer();
    }
}

fn failed(why: &'static str) -> PlatformError {
    BackendError::new("the layer of a transparent window failed", why).into()
}
