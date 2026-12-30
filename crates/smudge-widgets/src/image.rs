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
use smudge_core::geometry::{Corners, Rect, Size};
use smudge_core::image::Image;
use smudge_core::paint::PaintOp;
use smudge_core::theme::ColorValue;
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget};
use smudge_core::window;

/// Creates an image that stretches its source over the rectangle its style
/// gives it.
///
/// Without a fixed size it measures as the image's [`natural size`](Image::natural_size)
/// divided by the window's scale factor. With one axis fixed the other keeps
/// the natural aspect ratio, and with both fixed the image stretches. A
/// container that stretches its children, as a column does across its width
/// by default, fixes that axis too. To keep the image's natural size with
/// neither axis fixed, set `align_items` to an alignment other than stretch.
/// The image fills the content box, inside any padding and border, and the
/// style's corner radii round it, each corner by its own radius.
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
        natural: None,
        drawn: None,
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

/// The sizes of an [`image`] whose source is decoded at the size it is drawn
/// at.
///
/// ```
/// use smudge_core::image::Image;
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_widgets::{ImageSizeExt, image};
///
/// let pixels = RwSignal::new(None::<Image>);
/// let photo = image(move || pixels.get())
///     .natural_size(|| Some((4000, 3000)))
///     .on_drawn_size(|width, height| println!("{width} by {height}"));
/// ```
pub trait ImageSizeExt: Sized {
    /// Measures the element as an image of `size` in physical pixels, whatever
    /// the size of its source is and also without one. While `size` returns
    /// `None`, the element measures as an empty one.
    fn natural_size(self, size: impl Fn() -> Option<(u32, u32)> + 'static) -> Self;

    /// Calls `report` with the width and the height that the image is drawn
    /// over, in physical pixels and rounded up. It hears of the first size, and
    /// again when the content box or the scale of the window changes. An empty
    /// content box is not reported. The call runs during layout, so it must
    /// not change what the element measures by itself.
    fn on_drawn_size(self, report: impl FnMut(u32, u32) + 'static) -> Self;
}

struct NaturalSizeKey;

struct DrawnSizeKey;

struct ScaleKey;

impl ImageSizeExt for Element<ImageView> {
    fn natural_size(self, size: impl Fn() -> Option<(u32, u32)> + 'static) -> Self {
        self.bind(NaturalSizeKey, size, |view, size| {
            if view.natural.replace(size) == Some(size) {
                return Dirty::Clean;
            }
            Dirty::Layout
        })
    }

    fn on_drawn_size(self, report: impl FnMut(u32, u32) + 'static) -> Self {
        let report: Box<dyn FnMut(u32, u32)> = Box::new(report);
        self.bind(DrawnSizeKey, Value::Static(report), |view, report| {
            view.drawn = Some(Drawn {
                report,
                content: Size::default(),
                scale: 1.0,
                told: (0, 0),
            });
            Dirty::Clean
        })
        .bind(ScaleKey, window::scale, |view, scale| {
            if let Some(drawn) = &mut view.drawn {
                drawn.scale = scale;
                drawn.tell();
            }
            Dirty::Clean
        })
    }
}

/// Tells how large the image is drawn.
struct Drawn {
    report: Box<dyn FnMut(u32, u32)>,
    content: Size,
    scale: f32,
    told: (u32, u32),
}

impl Drawn {
    fn tell(&mut self) {
        let side = |side: f32| (side * self.scale - ROUNDING).ceil().max(0.0) as u32;
        let size = (side(self.content.width), side(self.content.height));
        if size.0 != 0 && size.1 != 0 && size != self.told {
            self.told = size;
            (self.report)(size.0, size.1);
        }
    }
}

/// How far rounding can push a side of a whole number of pixels past it.
const ROUNDING: f32 = 0.01;

/// The widget behind [`image`]: it paints a panel's background and border,
/// then one image stretched over its content box.
///
/// Build one with [`image`], which binds its source. The widget measures as
/// the source's natural size over the scale factor. A source that appears,
/// disappears or changes natural size triggers layout. A swap between
/// images of the same natural size only repaints the widget. Like the app it
/// belongs to, it stays on the thread that built it.
pub struct ImageView {
    /// The pixels to draw, or `None` while there is nothing to show.
    source: Option<Image>,
    tint: Option<ColorValue>,
    /// The natural size that [`ImageSizeExt::natural_size`] tells.
    natural: Option<Option<(u32, u32)>>,
    drawn: Option<Drawn>,
}

/// Replaces the image, and relays the node out when the replacement changes
/// what the widget measures.
fn set_source(view: &mut ImageView, source: Option<Image>) -> Dirty {
    let resized = view.natural.is_none()
        && match (&view.source, &source) {
            (None, None) => false,
            (Some(old), Some(new)) => old.natural_size() != new.natural_size(),
            _ => true,
        };
    if view.source == source {
        return Dirty::Clean;
    }
    view.source = source;
    if resized { Dirty::Layout } else { Dirty::Paint }
}

impl Widget for ImageView {
    /// Measures as the image's natural size divided by the scale factor.
    ///
    /// When one axis of the content box is fixed, by the style or by a
    /// container that stretches the image, the other follows from the
    /// image's natural aspect ratio. When both are, the image stretches to them.
    ///
    /// The answer depends on the source and the input alone, so it is the
    /// same on every call with the same input, which the engine's caching
    /// relies on.
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let (width, height) = match self.natural {
            Some(size) => size?,
            None => self.source.as_ref()?.natural_size(),
        };
        let (width, height) = (width as f32, height as f32);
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

    fn laid_out(&mut self, _rect: Rect, content: Rect) {
        if let Some(drawn) = &mut self.drawn {
            drawn.content = content.size();
            drawn.tell();
        }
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
        let radius = cx.corner_radii();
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
