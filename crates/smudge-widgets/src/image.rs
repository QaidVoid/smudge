//! An image that stretches over its rectangle.
//!
//! The pixels travel as [`Image`], which the application builds from RGBA
//! data it decoded off the UI thread. The widget paints no image while its
//! source is empty, so an image that is still decoding holds a `None` until
//! the pixels arrive. The style's background and border paint as they do on
//! a panel, the image fills the content box inside the padding, and the
//! style's corner radii, set with [`corner_radius`](Element::corner_radius)
//! or [`corner_radii`](Element::corner_radii), round both.

use smudge_core::element::{Element, Value};
use smudge_core::geometry::{Corners, Size};
use smudge_core::image::Image;
use smudge_core::paint::PaintOp;
use smudge_core::theme::ColorValue;
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget};

/// Creates an image that stretches its source over the rectangle its style
/// gives it.
///
/// Without a fixed size it measures as the image's pixel size divided by the
/// window's scale factor, so one image pixel is one logical pixel. With one
/// axis fixed the other keeps the image's aspect ratio, and with both fixed
/// the image stretches. A container that stretches its children, as a
/// column does across its width by default, fixes that axis too, so the
/// image scales to it; give the container any `align_items` but stretch to
/// keep the image's pixel size. The image fills the content box, inside any
/// padding and border, and the style's corner radii round it, each corner
/// by its own radius.
/// An empty source paints no image, only the style's background and border.
///
/// The source can be bound to a signal:
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_widgets::image;
///
/// let source = RwSignal::new(None);
/// let picture = image(move || source.get());
/// ```
#[track_caller]
pub fn image(source: impl Into<Value<Option<Image>>>) -> Element<ImageView> {
    Element::new(ImageView {
        source: None,
        tint: None,
    })
    .bind(SourceKey, source.into(), set_source)
}

/// The key of an image's source binding.
struct SourceKey;

struct TintKey;

/// Color treatment for an [`image`] element.
pub trait ImageExt: Sized {
    /// Replaces the source's color with `color`, keeping its alpha coverage.
    ///
    /// The image's alpha multiplies the tint's alpha. Theme tokens resolve
    /// at paint time, so switching themes recolors the same decoded pixels
    /// without layout or decoding again. A reactive color change repaints
    /// only. Without a tint, the image keeps its original colors.
    ///
    /// ```
    /// use smudge_core::theme::ColorToken;
    /// use smudge_widgets::{ImageExt, image};
    ///
    /// let icon = image(None).tint(ColorToken::ACCENT);
    /// ```
    fn tint(self, color: impl Into<Value<ColorValue>>) -> Self;
}

impl ImageExt for Element<ImageView> {
    fn tint(self, color: impl Into<Value<ColorValue>>) -> Self {
        self.bind(TintKey, color.into(), |view, color| {
            if view.tint == Some(color) {
                return Dirty::Clean;
            }
            view.tint = Some(color);
            Dirty::Paint
        })
    }
}

/// The widget behind [`image`]: it paints a panel's background and border,
/// then one image stretched over its content box.
///
/// Build one with [`image`], which binds its source. The widget measures as
/// the source's pixel size over the scale factor, so a source that appears,
/// disappears or changes pixel size lays the node out again, and a swap
/// between sources of the same size only repaints it.
pub struct ImageView {
    /// The pixels to draw, or `None` while there is nothing to show.
    source: Option<Image>,
    tint: Option<ColorValue>,
}

/// Replaces the image, and relays the node out when the replacement changes
/// what the widget measures.
///
/// The widget measures as the image's pixel size, so a source that appears,
/// disappears or changes pixel size must relay the node out: a paint-only
/// update would leave the node's rectangle stale. A swap between images of
/// the same size changes no layout answer, so it repaints alone.
fn set_source(view: &mut ImageView, source: Option<Image>) -> Dirty {
    let resized = match (&view.source, &source) {
        (None, None) => false,
        (Some(old), Some(new)) => old.width() != new.width() || old.height() != new.height(),
        _ => true,
    };
    if view.source == source {
        return Dirty::Clean;
    }
    view.source = source;
    if resized { Dirty::Layout } else { Dirty::Paint }
}

impl Widget for ImageView {
    /// Measures as the image's pixel size divided by the scale factor, so
    /// one image pixel is one logical pixel.
    ///
    /// When one axis of the content box is fixed, by the style or by a
    /// container that stretches the image, the other follows from the
    /// image's aspect ratio. When both are, the image stretches to them.
    ///
    /// The answer depends on the source and the input alone, so it is the
    /// same on every call with the same input, which the engine's caching
    /// relies on.
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let image = self.source.as_ref()?;
        let (width, height) = (image.width() as f32, image.height() as f32);
        Some(match (input.known_width, input.known_height) {
            (Some(known_width), Some(known_height)) => Size {
                width: known_width,
                height: known_height,
            },
            (Some(known_width), None) => Size {
                width: known_width,
                height: known_width * height / width,
            },
            (None, Some(known_height)) => Size {
                width: known_height * width / height,
                height: known_height,
            },
            (None, None) => Size {
                width: width / input.scale,
                height: height / input.scale,
            },
        })
    }

    /// Paints the style's background and border the way a panel does, then
    /// the image stretched over the content box.
    ///
    /// The image's corners are the style's corner radius shrunk by the
    /// border and padding next to them, so they stay concentric with the
    /// outer corners.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let Some(image) = &self.source else {
            return;
        };
        let radius = cx.style.paint.corner_radius.resolve(cx.theme);
        let left = cx.content.x0 - cx.rect.x0;
        let top = cx.content.y0 - cx.rect.y0;
        let right = cx.rect.x1 - cx.content.x1;
        let bottom = cx.rect.y1 - cx.content.y1;
        let inner = |radius: f32, a: f32, b: f32| (radius - a.max(b)).max(0.0);
        out.push(PaintOp::Image {
            rect: cx.content,
            radius: Corners {
                top_left: inner(radius.top_left, left, top),
                top_right: inner(radius.top_right, right, top),
                bottom_right: inner(radius.bottom_right, right, bottom),
                bottom_left: inner(radius.bottom_left, left, bottom),
            },
            image: image.clone(),
            tint: self.tint.map(|color| color.resolve(cx.theme)),
        });
    }
}
