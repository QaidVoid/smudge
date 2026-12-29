//! Rasterization of color glyphs into premultiplied RGBA images.
//!
//! A glyph's color forms are tried in order: COLRv1, COLRv0, then a color
//! bitmap (CBDT or sbix). A form whose data fails to parse or to paint is
//! skipped, and a glyph with no form left is drawn from its outline by the
//! caller. Each image is rasterized once at the cache key's size, slant and
//! subpixel phase, so it depends on nothing a frame's damage changes.

use std::{collections::HashSet, io::Cursor};

use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapGlyph, BitmapStrikes, Origin};
use skrifa::color::{
    Brush, ColorGlyphFormat, ColorPainter, ColorStop, CompositeMode, Extend, Transform as Matrix,
};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider, OutlineGlyphCollection};
use smudge_core::geometry::Color;
use tiny_skia::{
    BlendMode, FillRule, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap,
    PixmapPaint, RadialGradient, Rect, Shader, SpreadMode, SweepGradient, Transform,
};

/// The palette index COLR uses for the text's own color.
const FOREGROUND_INDEX: u16 = 0xFFFF;

/// A bitmap or color glyph rasterized at one size, slant and subpixel phase.
pub(crate) struct GlyphImage {
    /// Coverage bytes or premultiplied RGBA, row-major with no padding.
    pub(crate) data: Vec<u8>,
    /// The image width in pixels.
    pub(crate) width: u32,
    /// The image height in pixels.
    pub(crate) height: u32,
    /// Distance from the glyph's x origin to the image's left edge.
    pub(crate) left: i32,
    /// Distance from the glyph's baseline y to the image's top edge.
    pub(crate) top: i32,
    /// Whether data holds one coverage byte per pixel.
    pub(crate) coverage: bool,
    /// Whether the paint used the foreground color, so the image depends on
    /// it.
    pub(crate) foreground: bool,
    /// Whether the glyph is made of curves, and not of pixels.
    pub(crate) scalable: bool,
}

/// Where a glyph is drawn: its size and slant, and the subpixel shift of its
/// origin, all in physical pixels.
#[derive(Copy, Clone)]
pub(crate) struct Placement {
    /// The font size in physical pixels.
    pub(crate) size: f32,
    /// Whether the unquantized physical size was a whole ppem.
    pub(crate) native_ppem: bool,
    /// The first whole ppem at or above the unrounded mask request.
    pub(crate) mask_cutoff: u16,
    /// How far a point moves right per pixel it sits above the baseline.
    pub(crate) slope: f32,
    /// The fraction of a pixel the origin sits right of its whole pixel.
    pub(crate) shift: f32,
    /// The map that the glyph is drawn through instead of the shift, from the
    /// physical pixels around its origin, or `None` when it is upright.
    pub(crate) turn: Option<Transform>,
    /// The widest or tallest image that is rasterized.
    pub(crate) max_dimension: u32,
}

/// The font, face, glyph and strike that identify one bitmap decode.
pub(crate) type BitmapKey = ((u64, u32), u32, BitmapFormat, usize);

/// Rasterizes the first drawable color or bitmap form of `glyph` that parses and paints, or
/// returns `None` when the glyph has none and is drawn from its outline.
///
/// A paint that names the foreground entry uses `foreground`, at the
/// entry's own alpha.
pub(crate) fn rasterize(
    font: &FontRef<'_>,
    glyph: GlyphId,
    coords: &[NormalizedCoord],
    placement: Placement,
    foreground: Color,
    face: (u64, u32),
    rejected: &mut HashSet<BitmapKey>,
) -> Option<GlyphImage> {
    let location = LocationRef::new(coords);
    [ColorGlyphFormat::ColrV1, ColorGlyphFormat::ColrV0]
        .into_iter()
        .find_map(|format| colr(font, glyph, format, location, placement, foreground))
        .or_else(|| {
            let mut strike =
                |coverage| bitmap(font, glyph, location, placement, face, rejected, coverage);
            match placement.turn {
                None => strike(false).or_else(|| strike(true)),
                Some(_) => None,
            }
        })
}

/// Paints the COLR glyph of `format`, or returns `None` when there is none
/// or it fails to paint.
fn colr(
    font: &FontRef<'_>,
    glyph: GlyphId,
    format: ColorGlyphFormat,
    location: LocationRef<'_>,
    placement: Placement,
    foreground: Color,
) -> Option<GlyphImage> {
    let color = font.color_glyphs().get_with_format(glyph, format)?;
    let palettes = skrifa::color::ColorPalettes::new(font);
    let palette = palettes.get(0)?;
    let palette = palette.colors();
    let head = font.head().ok()?;
    let upem = f32::from(head.units_per_em());
    if upem <= 0.0 {
        return None;
    }
    let bounds = color
        .bounding_box(location, Size::unscaled())
        .unwrap_or(BoundingBox {
            x_min: f32::from(head.x_min()),
            y_min: f32::from(head.y_min()),
            x_max: f32::from(head.x_max()),
            y_max: f32::from(head.y_max()),
        });
    let empty = |low: f32, high: f32| !low.is_finite() || !high.is_finite() || low >= high;
    if empty(bounds.x_min, bounds.x_max) || empty(bounds.y_min, bounds.y_max) {
        return None;
    }
    let scale = placement.size / upem;
    let to_pixels = |x: f32, y: f32| {
        let mut at = tiny_skia::Point::from_xy(scale * x + placement.slope * scale * y, -scale * y);
        if let Some(turn) = &placement.turn {
            turn.map_point(&mut at);
        }
        (at.x, at.y)
    };
    let corners = [
        to_pixels(bounds.x_min, bounds.y_min),
        to_pixels(bounds.x_max, bounds.y_min),
        to_pixels(bounds.x_min, bounds.y_max),
        to_pixels(bounds.x_max, bounds.y_max),
    ];
    let (x_min, y_min, x_max, y_max) = corners.iter().fold(
        (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
        |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    );
    let frame = Frame::new(x_min, y_min, x_max, y_max, placement)?;
    let (left, top) = (frame.left as f32, frame.top as f32);
    let upright =
        |x: f32, y: f32| Transform::from_row(scale, 0.0, placement.slope * scale, -scale, x, y);
    let base = match placement.turn {
        None => upright(placement.shift - left, -top),
        Some(turn) => upright(0.0, 0.0)
            .post_concat(turn)
            .post_translate(-left, -top),
    };
    let mut painter = Painter {
        outlines: font.outline_glyphs(),
        location,
        palette,
        foreground,
        used_foreground: false,
        valid: true,
        transforms: vec![base],
        clips: Vec::new(),
        layers: vec![(
            Pixmap::new(frame.width, frame.height)?,
            CompositeMode::SrcOver,
        )],
    };
    color.paint(location, &mut painter).ok()?;
    if !painter.valid {
        return None;
    }
    let (pixmap, _) = painter.layers.into_iter().next()?;
    Some(GlyphImage {
        data: pixmap.take(),
        width: frame.width,
        height: frame.height,
        left: frame.left,
        top: frame.top,
        coverage: false,
        foreground: painter.used_foreground,
        scalable: true,
    })
}

/// The pixel rectangle an image covers relative to the glyph's origin.
struct Frame {
    /// Distance from the glyph's x origin to the left edge.
    left: i32,
    /// Distance from the baseline to the top edge.
    top: i32,
    /// The width in pixels.
    width: u32,
    /// The height in pixels.
    height: u32,
}

impl Frame {
    /// Covers the given extent relative to the origin, shifted by the
    /// placement's subpixel phase, with one pixel of slack on every side.
    ///
    /// Returns `None` when the extent is not finite, empty or wider or
    /// taller than the placement allows.
    fn new(x_min: f32, y_min: f32, x_max: f32, y_max: f32, placement: Placement) -> Option<Frame> {
        if ![x_min, y_min, x_max, y_max].iter().all(|v| v.is_finite()) {
            return None;
        }
        let left = (x_min + placement.shift).floor() - 1.0;
        let top = y_min.floor() - 1.0;
        let width = (x_max + placement.shift).ceil() + 1.0 - left;
        let height = y_max.ceil() + 1.0 - top;
        let limit = placement.max_dimension as f32;
        if width < 1.0 || height < 1.0 || width > limit || height > limit {
            return None;
        }
        Some(Frame {
            left: left as i32,
            top: top as i32,
            width: width as u32,
            height: height as u32,
        })
    }
}

/// Returns whether `brush` is a gradient no renderer can draw: one with a
/// coordinate, radius or angle that is not finite, a negative radius, or a
/// `transform` into its space that is not finite or flattens it. A paint
/// with such a brush fails, so the glyph falls back to its next form.
fn malformed(brush: &Brush<'_>, transform: Transform) -> bool {
    let finite = |values: &[f32]| values.iter().all(|value| value.is_finite());
    let geometry = match brush {
        Brush::Solid { .. } => return false,
        Brush::LinearGradient { p0, p1, .. } => finite(&[p0.x, p0.y, p1.x, p1.y]),
        Brush::RadialGradient { c0, r0, c1, r1, .. } => {
            finite(&[c0.x, c0.y, *r0, c1.x, c1.y, *r1]) && *r0 >= 0.0 && *r1 >= 0.0
        }
        Brush::SweepGradient {
            c0,
            start_angle,
            end_angle,
            ..
        } => finite(&[c0.x, c0.y, *start_angle, *end_angle]),
    };
    let (a, b, c, d) = (transform.sx, transform.ky, transform.kx, transform.sy);
    let determinant = a * d - b * c;
    !geometry
        || !finite(&[a, b, c, d, transform.tx, transform.ty])
        || !determinant.is_finite()
        || determinant == 0.0
}

/// Paints a COLR glyph into a stack of tiny-skia layers.
struct Painter<'a> {
    /// The outlines that clips and fills draw.
    outlines: OutlineGlyphCollection<'a>,
    /// The variable instance the outlines are drawn at.
    location: LocationRef<'a>,
    /// The entries of palette 0.
    palette: &'a [skrifa::color::Color],
    /// The color the foreground entry stands for.
    foreground: Color,
    /// Whether any brush used the foreground entry.
    used_foreground: bool,
    /// Cleared when a brush carries an alpha or stop offset that is negative
    /// or not finite, which fails the paint.
    valid: bool,
    /// The transforms pushed so far, the first mapping glyph space to the
    /// image.
    transforms: Vec<Transform>,
    /// The clips pushed so far, each already narrowed by those below it.
    clips: Vec<Mask>,
    /// The layers being drawn, each with the mode it merges down with. The
    /// first is the image.
    layers: Vec<(Pixmap, CompositeMode)>,
}

impl Painter<'_> {
    /// Returns the transform from glyph space to image pixels.
    fn transform(&self) -> Transform {
        self.transforms
            .last()
            .copied()
            .unwrap_or_else(Transform::identity)
    }

    /// Returns the straight-alpha color of a palette entry at `alpha`.
    fn color(&mut self, index: u16, alpha: f32) -> tiny_skia::Color {
        if !alpha.is_finite() || alpha < 0.0 {
            self.valid = false;
        }
        let entry = (index != FOREGROUND_INDEX)
            .then(|| self.palette.get(usize::from(index)))
            .flatten();
        let (r, g, b, a) = match entry {
            Some(entry) => (entry.red, entry.green, entry.blue, entry.alpha),
            None => {
                self.used_foreground = true;
                let color = self.foreground;
                (color.r, color.g, color.b, color.a)
            }
        };
        let mut color = tiny_skia::Color::from_rgba8(r, g, b, a);
        if alpha.is_finite() {
            color.apply_opacity(alpha.clamp(0.0, 1.0));
        }
        color
    }

    /// Converts color stops to tiny-skia's, resolving their palette entries.
    fn stops(&mut self, stops: &[ColorStop]) -> Vec<GradientStop> {
        if stops.iter().any(|stop| !stop.offset.is_finite()) {
            self.valid = false;
        }
        stops
            .iter()
            .map(|stop| GradientStop::new(stop.offset, self.color(stop.palette_index, stop.alpha)))
            .collect()
    }

    /// Builds the shader `brush` describes in glyph space, mapped to pixels
    /// by `transform`, or `None` for a degenerate gradient, which draws
    /// nothing.
    ///
    /// skrifa hands over sweep angles turned clockwise for a space whose y
    /// grows down, while glyph space has y growing up, so a sweep is built
    /// in glyph space mirrored about its center's y. Its angles then turn
    /// counter-clockwise in glyph space, as the font defines them.
    fn shader(&mut self, brush: Brush<'_>, transform: Transform) -> Option<Shader<'static>> {
        let spread = |extend: Extend| match extend {
            Extend::Repeat => SpreadMode::Repeat,
            Extend::Reflect => SpreadMode::Reflect,
            _ => SpreadMode::Pad,
        };
        let point = |p: skrifa::raw::types::Point<f32>| tiny_skia::Point::from_xy(p.x, p.y);
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Some(Shader::SolidColor(self.color(palette_index, alpha))),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let stops = self.stops(color_stops);
                LinearGradient::new(point(p0), point(p1), stops, spread(extend), transform)
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let stops = self.stops(color_stops);
                RadialGradient::new(
                    point(c0),
                    r0,
                    point(c1),
                    r1,
                    stops,
                    spread(extend),
                    transform,
                )
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                let stops = self.stops(color_stops);
                let mirror = Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, 2.0 * c0.y);
                SweepGradient::new(
                    point(c0),
                    start_angle,
                    end_angle,
                    stops,
                    spread(extend),
                    transform.pre_concat(mirror),
                )
            }
        }
    }

    /// Reads the outline in font units. An empty path is valid paint, but
    /// a missing or unreadable outline rejects this color form.
    fn outline(&self, glyph: GlyphId) -> Result<Option<tiny_skia::Path>, ()> {
        let outline = self.outlines.get(glyph).ok_or(())?;
        let mut pen = SkiaPen(PathBuilder::new());
        let settings = DrawSettings::unhinted(Size::unscaled(), self.location);
        outline.draw(settings, &mut pen).map_err(|_| ())?;
        Ok(pen.0.finish())
    }

    /// Pushes the current clip narrowed to `path` in glyph space, or a clip
    /// that hides everything when the path is missing.
    fn push_mask(&mut self, path: Option<&tiny_skia::Path>) {
        let (width, height) = self.size();
        let transform = self.transform();
        let mask = match (self.clips.last(), path) {
            (Some(clip), Some(path)) => {
                let mut mask = clip.clone();
                mask.intersect_path(path, FillRule::Winding, true, transform);
                Some(mask)
            }
            (None, Some(path)) => Mask::new(width, height).map(|mut mask| {
                mask.fill_path(path, FillRule::Winding, true, transform);
                mask
            }),
            _ => Mask::new(width, height),
        };
        if let Some(mask) = mask {
            self.clips.push(mask);
        }
    }

    /// Returns the image size in pixels.
    fn size(&self) -> (u32, u32) {
        self.layers
            .first()
            .map_or((1, 1), |(pixmap, _)| (pixmap.width(), pixmap.height()))
    }

    /// Fills `path`, mapped by `path_transform`, with `shader` into the top
    /// layer, inside the current clip.
    fn paint_path(&mut self, path: &tiny_skia::Path, path_transform: Transform, shader: Shader) {
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        let Some((pixmap, _)) = self.layers.last_mut() else {
            return;
        };
        pixmap.fill_path(
            path,
            &paint,
            FillRule::Winding,
            path_transform,
            self.clips.last(),
        );
    }
}

impl ColorPainter for Painter<'_> {
    fn push_transform(&mut self, transform: Matrix) {
        let next = self.transform().pre_concat(Transform::from_row(
            transform.xx,
            transform.yx,
            transform.xy,
            transform.yy,
            transform.dx,
            transform.dy,
        ));
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        match self.outline(glyph) {
            Ok(path) => self.push_mask(path.as_ref()),
            Err(()) => self.valid = false,
        }
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let path = Rect::from_ltrb(
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        )
        .map(PathBuilder::from_rect);
        self.push_mask(path.as_ref());
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let transform = self.transform();
        if malformed(&brush, transform) {
            self.valid = false;
            return;
        }
        let Some(shader) = self.shader(brush, transform) else {
            return;
        };
        let (width, height) = self.size();
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, width as f32, height as f32) {
            self.paint_path(&PathBuilder::from_rect(rect), Transform::identity(), shader);
        }
    }

    fn fill_glyph(&mut self, glyph: GlyphId, brush_transform: Option<Matrix>, brush: Brush<'_>) {
        let path = match self.outline(glyph) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(()) => {
                self.valid = false;
                return;
            }
        };
        let transform = self.transform();
        // tiny-skia maps a shader by the path's transform as well, so the
        // brush only carries its own transform here.
        let brush_transform = brush_transform.map_or_else(Transform::identity, |t| {
            Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy)
        });
        if malformed(&brush, transform.pre_concat(brush_transform)) {
            self.valid = false;
            return;
        }
        if let Some(shader) = self.shader(brush, brush_transform) {
            self.paint_path(&path, transform, shader);
        }
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        let (width, height) = self.size();
        if let Some(pixmap) = Pixmap::new(width, height) {
            self.layers.push((pixmap, composite_mode));
        }
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let Some((layer, mode)) = self.layers.pop() else {
            return;
        };
        let paint = PixmapPaint {
            blend_mode: blend_mode(mode),
            ..PixmapPaint::default()
        };
        if let Some((below, _)) = self.layers.last_mut() {
            below.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
        }
    }
}

/// The tiny-skia blend mode that merges a layer as `mode` asks.
fn blend_mode(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

/// Builds a tiny-skia path from an outline in font units.
struct SkiaPen(PathBuilder);

impl OutlinePen for SkiaPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

/// Tries strikes in physical-size order until one can be drawn. Masks
/// may stand in for a drawable outline only at their native sizes.
fn bitmap(
    font: &FontRef<'_>,
    glyph: GlyphId,
    location: LocationRef<'_>,
    placement: Placement,
    face: (u64, u32),
    rejected: &mut HashSet<BitmapKey>,
    coverage: bool,
) -> Option<GlyphImage> {
    let available = if coverage {
        [
            BitmapStrikes::with_format(font, BitmapFormat::Cbdt),
            BitmapStrikes::with_format(font, BitmapFormat::Ebdt),
        ]
    } else {
        [
            BitmapStrikes::with_format(font, BitmapFormat::Sbix),
            BitmapStrikes::with_format(font, BitmapFormat::Cbdt),
        ]
    };
    let target = if coverage {
        f32::from(placement.mask_cutoff)
    } else {
        placement.size
    };
    let native =
        |b: &BitmapGlyph<'_>| placement.native_ppem && b.ppem_x == target && b.ppem_y == target;
    let priority = |format| u8::from(!coverage && format == BitmapFormat::Cbdt);
    let mut strikes: Vec<(BitmapFormat, usize, BitmapGlyph<'_>)> = Vec::new();
    for table in available.iter().flatten() {
        let Some(format) = table.format() else {
            continue;
        };
        for (i, strike) in table.iter().enumerate() {
            let Some(b) = strike.get(glyph).filter(|b| {
                b.ppem_y.is_finite()
                    && b.ppem_y > 0.0
                    && (!coverage || (b.ppem_x.is_finite() && b.ppem_x > 0.0))
                    && matches!(b.data, BitmapData::Mask(_)) == coverage
            }) else {
                continue;
            };
            let at = strikes.partition_point(|(a_format, _, a)| {
                priority(*a_format)
                    .cmp(&priority(format))
                    .then_with(|| (coverage && native(&b)).cmp(&(coverage && native(a))))
                    .then_with(|| strike_order(target, a.ppem_y, b.ppem_y))
                    .then_with(|| {
                        if coverage {
                            strike_order(target, a.ppem_x, b.ppem_x)
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .is_le()
            });
            strikes.insert(at, (format, i, b));
        }
    }
    let only_native = coverage
        && strikes.iter().any(|(_, _, b)| !native(b))
        && font.outline_glyphs().get(glyph).is_some_and(|outline| {
            let mut pen = SkiaPen(PathBuilder::new());
            outline
                .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
                .is_ok()
                && pen
                    .0
                    .finish()
                    .is_some_and(|path| path.bounds().width() > 0.0 && path.bounds().height() > 0.0)
        });
    let baseline_adjusted = strikes
        .iter()
        .any(|(format, _, _)| *format == BitmapFormat::Sbix)
        && font
            .localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME)
            .any(|name| name.chars().eq("AppleColorEmoji".chars()));
    for (format, strike, bitmap) in strikes {
        if only_native && !native(&bitmap) {
            continue;
        }
        let key = (face, glyph.to_u32(), format, strike);
        if rejected.contains(&key) {
            continue;
        }
        let Some(pixels) = decode_bitmap(&bitmap, placement.max_dimension) else {
            if rejected.len() >= 8192 {
                rejected.clear();
            }
            rejected.insert(key);
            continue;
        };
        let baseline_adjusted = baseline_adjusted && format == BitmapFormat::Sbix;
        let image = if coverage {
            place_bitmap::<1>(font, &bitmap, &pixels, placement, baseline_adjusted)
        } else {
            place_bitmap::<4>(font, &bitmap, &pixels, placement, baseline_adjusted)
        };
        if image.is_some() {
            return image;
        }
    }
    None
}

/// Orders nearest sizes at or above the target ahead of smaller ones.
fn strike_order(target: f32, a: f32, b: f32) -> std::cmp::Ordering {
    (a < target).cmp(&(b < target)).then_with(|| {
        if a < target {
            b.total_cmp(&a)
        } else {
            a.total_cmp(&b)
        }
    })
}

/// Decodes a strike independently of its scaling and placement.
fn decode_bitmap(bitmap: &BitmapGlyph<'_>, limit: u32) -> Option<Vec<u8>> {
    let (width, height) = (bitmap.width, bitmap.height);
    if width == 0 || height == 0 || width > limit || height > limit {
        return None;
    }
    match &bitmap.data {
        BitmapData::Mask(mask) => mask.decode(width, height).ok(),
        BitmapData::Png(data) => decode_png(data, width, height),
        BitmapData::Bgra(data) if data.len() == width as usize * height as usize * 4 => Some(
            data.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[b, g, r, a]| [r, g, b, a])
                .collect(),
        ),
        _ => None,
    }
}

/// Places the decoded strike about the glyph's baseline.
fn place_bitmap<const CHANNELS: usize>(
    font: &FontRef<'_>,
    bitmap: &BitmapGlyph<'_>,
    pixels: &[u8],
    placement: Placement,
    baseline_adjusted: bool,
) -> Option<GlyphImage> {
    let (width, height) = (bitmap.width, bitmap.height);
    let upem = f32::from(font.head().ok()?.units_per_em());
    let units = if upem > 0.0 {
        placement.size / upem
    } else {
        0.0
    };
    let scale_y = placement.size / bitmap.ppem_y;
    let scale_x = if CHANNELS == 1 {
        placement.size / bitmap.ppem_x
    } else {
        scale_y
    };
    let (outer_x, outer_y) = if baseline_adjusted {
        (0.0, placement.size / 8.0)
    } else {
        (bitmap.bearing_x * units, -bitmap.bearing_y * units)
    };
    let left = outer_x + scale_x * bitmap.inner_bearing_x;
    let mut top = outer_y - scale_y * bitmap.inner_bearing_y;
    if bitmap.placement_origin == Origin::BottomLeft {
        top -= scale_y * height as f32;
    }
    resample::<CHANNELS>(
        pixels,
        width,
        height,
        left,
        top,
        [scale_x, scale_y],
        placement,
    )
}

/// Decodes a PNG into premultiplied RGBA8 of exactly `width` by `height`.
///
/// The PNG is expanded to alpha and 16-bit channels are stripped, and
/// anything that is then not 8-bit RGBA fails, as it does on the GPU.
fn decode_png(data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut reader = png_reader(data, width, height)?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    if info.width != width || info.height != height {
        return None;
    }
    pixels.truncate(width as usize * height as usize * 4);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Some(pixels)
}

/// Reads the header of a PNG that must be `width` by `height` 8-bit RGBA
/// after expanding to alpha and stripping 16-bit channels, or `None` when it
/// claims anything else, before any pixel buffer is allocated.
fn png_reader(data: &[u8], width: u32, height: u32) -> Option<png::Reader<Cursor<&[u8]>>> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let reader = decoder.read_info().ok()?;
    let fits = (reader.info().width, reader.info().height) == (width, height)
        && reader.output_color_type() == (png::ColorType::Rgba, png::BitDepth::Eight);
    fits.then_some(reader)
}

/// Resamples a coverage or premultiplied `width` by `height` bitmap whose top left
/// corner sits at `(left, top)` from the glyph's origin and whose pixels are
/// `scale` physical pixels wide and tall, slanted and shifted as `placement` asks.
///
/// Each image pixel averages the bitmap over a box at least one bitmap pixel
/// wide around the point it maps to, weighted by how much of each bitmap
/// pixel the box covers. Shrinking averages every covered bitmap pixel, and
/// enlarging interpolates between neighbors.
fn resample<const CHANNELS: usize>(
    pixels: &[u8],
    width: u32,
    height: u32,
    left: f32,
    top: f32,
    scale: [f32; 2],
    placement: Placement,
) -> Option<GlyphImage> {
    if scale
        .into_iter()
        .any(|axis| !axis.is_finite() || axis <= 0.0)
    {
        return None;
    }
    let [scale_x, scale_y] = scale;
    let [half_x, half_y] = scale.map(|axis| (0.5 / axis).max(0.5));
    let (reach_x, reach_y) = (half_x * scale_x, half_y * scale_y);
    let (w, h) = (width as f32 * scale_x, height as f32 * scale_y);
    let slant = |y: f32| -placement.slope * y;
    let (top_shift, bottom_shift) = (slant(top - reach_y), slant(top + h + reach_y));
    let frame = Frame::new(
        left - reach_x + top_shift.min(bottom_shift),
        top - reach_y,
        left + w + reach_x + top_shift.max(bottom_shift),
        top + h + reach_y,
        placement,
    )?;
    let mut data = vec![0u8; frame.width as usize * frame.height as usize * CHANNELS];
    let weights = |center: f32, half: f32, count: u32, out: &mut Vec<(u32, f32)>| {
        out.clear();
        let (from, to) = (center - half, center + half);
        let first = from.floor().max(0.0) as u32;
        let last = (to.ceil().max(0.0) as u32).min(count);
        for index in first..last {
            let overlap = (to.min(index as f32 + 1.0) - from.max(index as f32)).max(0.0);
            if overlap > 0.0 {
                out.push((index, overlap));
            }
        }
    };
    let area = (2.0 * half_x) * (2.0 * half_y);
    let (mut columns, mut rows) = (Vec::new(), Vec::new());
    for row in 0..frame.height {
        let y = (frame.top + row as i32) as f32 + 0.5;
        weights((y - top) / scale_y, half_y, height, &mut rows);
        if rows.is_empty() {
            continue;
        }
        let shift = slant(y);
        for column in 0..frame.width {
            let x = (frame.left + column as i32) as f32 + 0.5 - placement.shift - shift;
            weights((x - left) / scale_x, half_x, width, &mut columns);
            let mut sum = [0.0f32; CHANNELS];
            for &(v, wy) in &rows {
                for &(u, wx) in &columns {
                    let at = (v as usize * width as usize + u as usize) * CHANNELS;
                    let weight = wx * wy;
                    for (total, &channel) in sum.iter_mut().zip(&pixels[at..at + CHANNELS]) {
                        *total += f32::from(channel) * weight;
                    }
                }
            }
            let at = (row as usize * frame.width as usize + column as usize) * CHANNELS;
            for (out, total) in data[at..at + CHANNELS].iter_mut().zip(sum) {
                *out = (total / area + 0.5).min(255.0) as u8;
            }
        }
    }
    Some(GlyphImage {
        data,
        width: frame.width,
        height: frame.height,
        left: frame.left,
        top: frame.top,
        coverage: CHANNELS == 1,
        foreground: false,
        scalable: false,
    })
}

#[cfg(test)]
#[path = "color_glyph_tests.rs"]
mod tests;
