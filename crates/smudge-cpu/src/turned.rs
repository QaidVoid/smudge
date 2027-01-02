//! Drawing under a transform.
//!
//! A shape keeps its own coordinates, and each pixel looks up where its center
//! lies in them. How much of the pixel is covered comes from the distance to
//! the edges there, measured in pixels, so an edge is as smooth at every angle.
//! As without a transform, a pixel depends on nothing but its position, and any
//! part of the surface can be drawn by itself.

use std::ops::Range;
use std::sync::Arc;

use smudge_core::brush::Brush;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{GlyphRun, PaintOp, Shift};
use smudge_core::path::PathPaint;
use smudge_core::style::Edges;
use smudge_core::transform::Affine;

use crate::draw::{
    Canvas, GlyphMasks, GlyphPlacement, ShadowShape, Shape, blend_image, deviation, premultiply,
    sample_bilinear,
};
use crate::glyph_cache::{self, Pixels};
use crate::gradients::PlacedShade;
use crate::inset::SoftHole;
use crate::renderer::ShownGlow;

/// A transform as the operations inside of it are drawn.
#[derive(Copy, Clone)]
pub(crate) struct Turn {
    /// Leads from the coordinates inside of the transform, after the open places
    /// and offsets, to physical pixels.
    pub(crate) map: Affine,
    /// Leads back.
    pub(crate) back: Affine,
}

impl Turn {
    /// Returns the transform, or `None` when it flattens what it draws.
    pub(crate) fn new(map: Affine) -> Option<Turn> {
        map.inverse().map(|back| Turn { map, back })
    }

    /// Returns the pixels of a surface that `rect` can reach.
    pub(crate) fn area(&self, rect: Rect, width: u32, height: u32) -> Option<PixelRect> {
        let rect = (!rect.is_empty()).then(|| self.map.rect(rect))?;
        PixelRect::from_logical(rect, 1.0, width, height)
    }

    /// Returns a rectangle around where the pixels of `clip` lie for operations
    /// drawn at `offset`, with room for the rounding.
    #[inline(never)]
    pub(crate) fn near(&self, clip: Option<PixelRect>, offset: Shift) -> Rect {
        let clip = clip.unwrap_or_default();
        let at = offset.point(Point::default());
        let area = self.back.rect(Rect::new(
            clip.x as f32 - 2.0,
            clip.y as f32 - 2.0,
            (clip.x + clip.width) as f32 + 2.0,
            (clip.y + clip.height) as f32 + 2.0,
        ));
        area.translated(Point { x: -at.x, y: -at.y })
    }
}

/// A rounded rectangle under a transform.
#[derive(Copy, Clone)]
pub(crate) struct TurnedShape {
    shape: Shape,
    back: Affine,
    /// How far one pixel reaches across and down in the coordinates of the shape.
    pixel: (f32, f32),
}

/// One row of pixels across a shape.
#[derive(Copy, Clone)]
struct TurnedRow<'a> {
    shape: &'a TurnedShape,
    /// Where the left edge of the surface lies in this row, from the top left
    /// corner of the shape.
    start: (f64, f64),
}

impl TurnedShape {
    pub(crate) fn new(rect: Rect, radii: Corners, turn: &Turn) -> Option<TurnedShape> {
        Some(TurnedShape::of(Shape::new(rect, radii, 1.0)?, turn))
    }

    fn of(shape: Shape, turn: &Turn) -> TurnedShape {
        let back = turn.back;
        TurnedShape {
            shape,
            back,
            pixel: (back.xx.hypot(back.yx), back.xy.hypot(back.yy)),
        }
    }

    fn row(&self, y: u32) -> TurnedRow<'_> {
        let back = self.back;
        let down = f64::from(y) + 0.5;
        let at = |right: f32, below: f32, from: f32, corner: f32| {
            f64::from(right) * 0.5 + f64::from(below) * down + f64::from(from) - f64::from(corner)
        };
        TurnedRow {
            shape: self,
            start: (
                at(back.xx, back.yx, back.dx, self.shape.x0),
                at(back.xy, back.yy, back.dy, self.shape.y0),
            ),
        }
    }

    /// Returns how much of each pixel in row `y` the shape covers.
    pub(crate) fn coverage(&self, y: u32) -> impl Fn(u32) -> f32 {
        let row = self.row(y);
        move |x| row.coverage(x)
    }
}

impl TurnedRow<'_> {
    /// Returns where the center of the pixel in column `x` lies, from the top
    /// left corner of the shape.
    fn at(&self, x: u32) -> (f32, f32) {
        let (back, x) = (&self.shape.back, f64::from(x));
        (
            (self.start.0 + f64::from(back.xx) * x) as f32,
            (self.start.1 + f64::from(back.xy) * x) as f32,
        )
    }

    fn coverage(&self, x: u32) -> f32 {
        let (x, y) = self.at(x);
        let TurnedShape { shape, back, pixel } = self.shape;
        let (width, height) = (shape.x1 - shape.x0, shape.y1 - shape.y0);
        let side = |at: f32, length: f32, pixel: f32| {
            let half = |to: f32| (to / pixel).clamp(-0.5, 0.5);
            (half(at) + half(length - at)).max(0.0)
        };
        let sides = side(x, width, pixel.0) * side(y, height, pixel.1);
        if sides == 0.0 {
            return 0.0;
        }
        let (radius, vertical) = (&shape.radius, &shape.vertical);
        let corners = [
            (x, y, radius.top_left, vertical.top_left),
            (width - x, y, radius.top_right, vertical.top_right),
            (
                width - x,
                height - y,
                radius.bottom_right,
                vertical.bottom_right,
            ),
            (x, height - y, radius.bottom_left, vertical.bottom_left),
        ];
        let mut covered = sides;
        for (index, (across, down, wide, high)) in corners.into_iter().enumerate() {
            if across >= wide || down >= high {
                continue;
            }
            let (along, below) = ((wide - across) / wide, (high - down) / high);
            let from = along.hypot(below);
            let mirrored = |flip: bool| if flip { 1.0 } else { -1.0 };
            let slope = (
                along / (wide * from) * mirrored(index == 1 || index == 2),
                below / (high * from) * mirrored(index >= 2),
            );
            let steep = (slope.0 * back.xx + slope.1 * back.xy)
                .hypot(slope.0 * back.yx + slope.1 * back.yy);
            covered = covered.min((0.5 - (from - 1.0) / steep).clamp(0.0, 1.0));
        }
        covered
    }

    /// Returns a run of pixels that the shape covers whole, between the rows and
    /// the columns that a corner reaches into.
    fn steady(&self) -> Range<u32> {
        let TurnedShape { shape, back, pixel } = self.shape;
        let mut run = (0.0, f64::MAX);
        for (start, step, length, corners, pixel) in [
            (
                self.start.0,
                back.xx,
                shape.x1 - shape.x0,
                &shape.radius,
                pixel.0,
            ),
            (
                self.start.1,
                back.xy,
                shape.y1 - shape.y0,
                &shape.vertical,
                pixel.1,
            ),
        ] {
            let Corners {
                top_left,
                top_right,
                bottom_right,
                bottom_left,
            } = *corners;
            let corner = top_left.max(top_right).max(bottom_right).max(bottom_left);
            let low = f64::from(corner + pixel * 0.5);
            let high = f64::from(length) - low;
            let ends = match f64::from(step) {
                _ if low > high => return 0..0,
                0.0 if start >= low && start <= high => continue,
                0.0 => return 0..0,
                step => ((low - start) / step, (high - start) / step),
            };
            run.0 = ends.0.min(ends.1).max(run.0);
            run.1 = ends.0.max(ends.1).min(run.1);
        }
        let (start, end) = (run.0.ceil() as u32, run.1.floor() as u32);
        start.saturating_add(1)..end
    }
}

/// The colors that an operation takes its pixels from.
struct Ink {
    even: [u8; 4],
    shade: Option<PlacedShade>,
}

impl Ink {
    fn new(brush: &Brush, offset: Shift, turn: &Turn) -> Ink {
        let gradient = brush.gradient();
        Ink {
            even: opaque(brush.stand_in()),
            shade: gradient.map(|gradient| PlacedShade::turned(gradient, offset, turn.back)),
        }
    }

    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        (self.shade.as_ref()).map_or(self.even, |shade| shade.pixel(x, y))
    }
}

/// The pixels of a canvas, apart from what else it borrows.
struct Sheet<'a> {
    pixels: &'a mut [u8],
    width: u32,
    left: u32,
    top: u32,
}

impl Sheet<'_> {
    /// Blends what `pixel` gives for each pixel of `area`: a premultiplied color
    /// and how much of it shows. The runs that `whole` covers get its color, or
    /// nothing when it has none.
    fn blend(
        &mut self,
        area: PixelRect,
        whole: Option<(&TurnedShape, Option<[u8; 4]>)>,
        pixel: &dyn Fn(u32, u32) -> ([u8; 4], u32),
    ) {
        for y in area.y..area.y + area.height {
            let run = whole.map_or(0..0, |(shape, _)| shape.row(y).steady());
            let start = ((y - self.top) * self.width + area.x - self.left) as usize * 4;
            let row = &mut self.pixels[start..start + area.width as usize * 4];
            for (x, target) in (area.x..).zip(row.as_chunks_mut::<4>().0) {
                if run.contains(&x) {
                    if let Some((_, Some(color))) = whole {
                        *target = color;
                    }
                    continue;
                }
                let (color, alpha) = pixel(x, y);
                if alpha != 0 {
                    blend_image(target, color, alpha);
                }
            }
        }
    }
}

impl Canvas<'_> {
    /// Draws `op` as [`Canvas::draw`] does, under a transform.
    #[cold]
    #[inline(never)]
    pub(crate) fn draw_turned(&mut self, op: &PaintOp, area: PixelRect, offset: Shift, turn: Turn) {
        let side = |width: f32| {
            if width.is_finite() && width > 0.0 {
                width
            } else {
                0.0
            }
        };
        match *op {
            PaintOp::FillRect {
                rect,
                radius,
                ref brush,
            } => {
                if let Some(shape) = TurnedShape::new(offset.rect(rect), radius, &turn) {
                    self.fill_turned(area, &shape, None, (brush, offset), &turn);
                }
            }
            PaintOp::Shadow {
                rect,
                radius,
                blur,
                color,
            } => self.shadow_turned(area, offset.rect(rect), (radius, blur), color, &turn),
            PaintOp::InnerShadow {
                rect,
                radius,
                hole,
                hole_radius,
                blur,
                color,
            } => {
                let outer = (offset.rect(rect), radius);
                let hole = (offset.rect(hole), Corners::all(hole_radius));
                self.inner_shadow_turned(area, outer, hole, blur, color, &turn);
            }
            PaintOp::StrokeRect {
                rect,
                radius,
                width,
                ref brush,
            } => {
                let widths = Edges::all(side(width));
                self.ring_turned(area, (rect, radius, widths), (brush, offset), &turn);
            }
            PaintOp::StrokeSides {
                rect,
                radius,
                widths,
                ref brush,
            } => {
                let widths = Edges {
                    top: side(widths.top),
                    right: side(widths.right),
                    bottom: side(widths.bottom),
                    left: side(widths.left),
                };
                self.ring_turned(area, (rect, radius, widths), (brush, offset), &turn);
            }
            PaintOp::Glyphs {
                origin,
                ref brush,
                ref run,
            } => self.glyphs_turned(run, origin, area, (brush, offset), &turn),
            PaintOp::Image {
                rect,
                radius,
                ref image,
                tint,
            } => self.image_turned(area, (offset.rect(rect), radius), image, tint, &turn),
            PaintOp::Path(ref paint) => {
                let glow = ShownGlow::of(op, self.glows);
                if paint.fill.is_some() || glow.is_none() {
                    self.path_turned(paint, area, offset, &turn);
                }
                if let Some(ShownGlow { rect, mask, .. }) = glow {
                    let stroke = paint.stroke.as_ref();
                    let color = stroke.and_then(|stroke| stroke.brush.color());
                    let shape = (offset.rect(*rect), Corners::ZERO);
                    self.image_turned(area, shape, mask, color, &turn);
                }
            }
            PaintOp::External { rect, radius, id } => {
                let content = self.externals.and_then(|table| table.get(id));
                if let Some(image) = content.and_then(|content| content.fallback.as_ref()) {
                    self.image_turned(area, (offset.rect(rect), radius), image, None, &turn);
                }
            }
            _ => {}
        }
    }

    fn sheet(&mut self) -> Sheet<'_> {
        Sheet {
            pixels: self.pixels,
            width: self.width,
            left: self.left,
            top: self.top,
        }
    }

    /// Fills `outer` without what `inner` covers.
    fn fill_turned(
        &mut self,
        area: PixelRect,
        outer: &TurnedShape,
        inner: Option<&TurnedShape>,
        (brush, offset): (&Brush, Shift),
        turn: &Turn,
    ) {
        let ink = Ink::new(brush, offset, turn);
        let whole = match (inner, &ink) {
            (Some(inner), _) => Some((inner, None)),
            (None, Ink { even, shade: None }) if even[3] == 255 => Some((outer, Some(*even))),
            _ => None,
        };
        self.sheet().blend(area, whole, &|x, y| {
            let hole = inner.map_or(0.0, |inner| inner.row(y).coverage(x));
            let part = (outer.row(y).coverage(x) - hole).max(0.0);
            match (part * 255.0 + 0.5) as u32 {
                0 => ([0; 4], 0),
                part => (ink.at(x, y), part),
            }
        });
    }

    fn ring_turned(
        &mut self,
        area: PixelRect,
        (rect, radius, widths): (Rect, Corners, Edges<f32>),
        (brush, offset): (&Brush, Shift),
        turn: &Turn,
    ) {
        if widths == Edges::all(0.0) {
            return;
        }
        let Some(outer) = TurnedShape::new(offset.rect(rect), radius, turn) else {
            return;
        };
        let inner = outer.shape.inset(widths);
        let inner = inner.map(|inner| TurnedShape::of(inner, turn));
        self.fill_turned(area, &outer, inner.as_ref(), (brush, offset), turn);
    }

    fn shadow_turned(
        &mut self,
        area: PixelRect,
        rect: Rect,
        (radius, blur): (f32, f32),
        color: Color,
        turn: &Turn,
    ) {
        let Some(outer) = TurnedShape::new(rect, Corners::all(radius), turn) else {
            return;
        };
        if !blur.is_finite() || blur <= 0.0 {
            let brush = Brush::from(color);
            self.fill_turned(area, &outer, None, (&brush, Shift::default()), turn);
            return;
        }
        let shape = &outer.shape;
        let (width, height) = (shape.x1 - shape.x0, shape.y1 - shape.y0);
        let deviation = (blur * 0.5).max(1e-5);
        let shadow = ShadowShape::new(width, height, shape.radius.top_left, deviation);
        let color = opaque(color);
        self.sheet().blend(area, None, &|x, y| {
            let (x, y) = outer.row(y).at(x);
            let part = shadow.coverage((x - width * 0.5).abs(), (y - height * 0.5).abs());
            (color, (part * 255.0 + 0.5) as u32)
        });
    }

    fn inner_shadow_turned(
        &mut self,
        area: PixelRect,
        (rect, radius): (Rect, Corners),
        (hole, hole_radius): (Rect, Corners),
        blur: f32,
        color: Color,
        turn: &Turn,
    ) {
        let Some(outer) = TurnedShape::new(rect, radius, turn) else {
            return;
        };
        let hole = Shape::new(hole, hole_radius, 1.0);
        let deviation = deviation(blur);
        let soft = hole.as_ref().filter(|_| deviation > 0.0);
        let soft = soft.map(|hole| SoftHole::new(hole, deviation));
        let sharp = hole.filter(|_| soft.is_none());
        let sharp = sharp.map(|hole| TurnedShape::of(hole, turn));
        let color = opaque(color);
        self.sheet().blend(area, None, &|x, y| {
            let row = outer.row(y);
            let mut part = row.coverage(x);
            if part <= 0.0 {
                return (color, 0);
            }
            if let Some(soft) = &soft {
                let (across, down) = row.at(x);
                part *= soft.left(outer.shape.x0 + across, outer.shape.y0 + down);
            } else if let Some(sharp) = &sharp {
                part *= 1.0 - sharp.row(y).coverage(x);
            }
            (color, (part * 255.0 + 0.5) as u32)
        });
    }

    fn image_turned(
        &mut self,
        area: PixelRect,
        (rect, radius): (Rect, Corners),
        image: &Image,
        tint: Option<Color>,
        turn: &Turn,
    ) {
        let (across, down) = (image.width(), image.height());
        let Some(shape) = TurnedShape::new(rect, radius, turn).filter(|_| across > 0 && down > 0)
        else {
            return;
        };
        let to_source = (
            across as f32 / (shape.shape.x1 - shape.shape.x0),
            down as f32 / (shape.shape.y1 - shape.shape.y0),
        );
        self.sheet().blend(area, None, &|x, y| {
            let row = shape.row(y);
            let part = (row.coverage(x) * 255.0 + 0.5) as u32;
            if part == 0 {
                return ([0; 4], 0);
            }
            let (x, y) = row.at(x);
            let (u, v) = (x * to_source.0 - 0.5, y * to_source.1 - 0.5);
            let sample = sample_bilinear(image.pixels(), across, down, u, v);
            (tinted(sample, tint), part)
        });
    }

    /// Draws a path into a buffer for the pixels that its bounds reach, whose
    /// place depends on nothing but the path and the transform.
    fn path_turned(&mut self, paint: &Arc<PathPaint>, area: PixelRect, offset: Shift, turn: &Turn) {
        if !paint.path.is_drawable() {
            return;
        }
        let (width, height) = self.surface;
        let bounds = turn.area(offset.rect(paint.bounds()), width, height);
        let Some((bounds, area)) =
            bounds.and_then(|bounds| Some((bounds, area.intersect(bounds)?)))
        else {
            return;
        };
        let map = Affine::translation(offset.point(Point::default()))
            .then(turn.map)
            .then(Affine::translation(Point {
                x: -(bounds.x as f32),
                y: -(bounds.y as f32),
            }));
        let stroke = paint.stroke.as_ref();
        let stroke = stroke.filter(|stroke| stroke.draws() && stroke.deviation().is_none());
        for (fill, stroke) in [(paint.fill.as_ref(), None), (None, stroke)] {
            let Some(brush) = fill.or(stroke.map(|stroke| &stroke.brush)) else {
                continue;
            };
            if !self.rasterize_through(paint, (fill, stroke), bounds, skia(map)) {
                continue;
            }
            let ink = Ink::new(brush, offset, turn);
            let Canvas {
                pixels,
                width,
                left,
                top,
                paths,
                ..
            } = self;
            let mut sheet = Sheet {
                pixels,
                width: *width,
                left: *left,
                top: *top,
            };
            let drawn = paths.pixels();
            sheet.blend(area, None, &|x, y| {
                let at = ((y - bounds.y) * bounds.width + x - bounds.x) as usize;
                match drawn[at] {
                    [_, _, _, 0] => ([0; 4], 0),
                    _ if ink.shade.is_none() => (drawn[at], 255),
                    [.., alpha] => (ink.at(x, y), u32::from(alpha)),
                }
            });
        }
    }

    /// Draws a run of text. Each glyph has the form that it has without the
    /// transform. One made of curves is rasterized through the transform at its
    /// exact place, and one made of pixels is drawn like an image.
    fn glyphs_turned(
        &mut self,
        run: &GlyphRun,
        origin: Point,
        area: PixelRect,
        (brush, offset): (&Brush, Shift),
        turn: &Turn,
    ) {
        let (ink, scale) = (brush.stand_in(), self.scale);
        let Some(placement) = GlyphPlacement::new(run, origin, ink, scale, offset) else {
            return;
        };
        let instance = match &mut self.glyphs {
            GlyphMasks::Live(cache) => Some(cache.instance(&run.coords)),
            #[cfg(not(target_family = "wasm"))]
            GlyphMasks::Resident(cache) => cache.resident_instance(&run.coords),
        };
        let Some(instance) = instance else { return };
        let paint = Ink::new(brush, offset, turn);
        let shrunk = Affine::scaling(scale.recip());
        let Canvas {
            pixels,
            width,
            left,
            top,
            surface,
            glyphs,
            ..
        } = self;
        let mut sheet = Sheet {
            pixels,
            width: *width,
            left: *left,
            top: *top,
        };
        for glyph in run.glyphs.iter() {
            let at = offset.point(Point {
                x: origin.x + glyph.x,
                y: origin.y + glyph.y,
            });
            let map = shrunk.then(Affine::translation(at)).then(turn.map);
            let key = placement.key(glyph.id, 0, instance);
            let entry = match glyphs {
                GlyphMasks::Live(cache) => cache.entry(key, &run.font, &run.coords, ink),
                #[cfg(not(target_family = "wasm"))]
                GlyphMasks::Resident(cache) => cache.resident_entry(key, ink),
            };
            let Some(entry) = entry.filter(|entry| entry.width() > 0 && entry.height() > 0) else {
                continue;
            };
            let reach = Rect::new(
                entry.left() as f32,
                entry.top() as f32,
                (entry.left() + entry.width() as i32) as f32,
                (entry.top() + entry.height() as i32) as f32,
            );
            let local = Turn::new(map);
            let part = local.and_then(|local| {
                let part = local.area(reach, surface.0, surface.1)?.intersect(area)?;
                Some((local, part))
            });
            let Some((local, part)) = part else {
                continue;
            };
            if entry.is_scalable() {
                let turned = glyph_cache::turned(key, &run.font, &run.coords, ink, skia(map));
                let Some((mask, left, top)) = turned else {
                    continue;
                };
                let place = PixelRect::from_logical(
                    Rect::new(
                        left,
                        top,
                        left + mask.width() as f32,
                        top + mask.height() as f32,
                    ),
                    1.0,
                    surface.0,
                    surface.1,
                );
                let Some(part) = place.and_then(|place| place.intersect(area)) else {
                    continue;
                };
                let index = |x: u32, y: u32| {
                    let (x, y) = (x as i32 - left as i32, y as i32 - top as i32);
                    y as usize * mask.width() as usize + x as usize
                };
                let colors = mask.data().as_chunks::<4>().0;
                sheet.blend(part, None, &|x, y| {
                    let at = index(x, y);
                    if mask.pixels() == Pixels::Color {
                        return (colors[at], u32::from(ink.a));
                    }
                    match u32::from(mask.data()[at]) {
                        0 => ([0; 4], 0),
                        alpha => (paint.at(x, y), alpha),
                    }
                });
                continue;
            }
            let Some(shape) = TurnedShape::new(reach, Corners::ZERO, &local) else {
                continue;
            };
            let (alpha, colors);
            let samples = if entry.pixels() == Pixels::Color {
                alpha = u32::from(ink.a);
                entry.data()
            } else {
                alpha = 255;
                let tint = opaque(ink);
                let shaded = |part: &u8| tint.map(|channel| premultiply(channel, u32::from(*part)));
                colors = entry.data().iter().flat_map(shaded).collect::<Vec<u8>>();
                &colors[..]
            };
            sheet.blend(part, None, &|x, y| {
                let row = shape.row(y);
                let (across, down) = row.at(x);
                let sample = sample_bilinear(
                    samples,
                    entry.width(),
                    entry.height(),
                    across - 0.5,
                    down - 0.5,
                );
                (sample, (row.coverage(x) * alpha as f32 + 0.5) as u32)
            });
        }
    }
}

/// Returns `color` premultiplied by its alpha.
fn opaque(color: Color) -> [u8; 4] {
    let part = |channel| premultiply(channel, u32::from(color.a));
    [part(color.r), part(color.g), part(color.b), color.a]
}

/// Returns `sample` in the color of `tint`, if there is one.
fn tinted(sample: [u8; 4], tint: Option<Color>) -> [u8; 4] {
    let Some(tint) = tint else {
        return sample;
    };
    opaque(Color {
        a: premultiply(sample[3], u32::from(tint.a)),
        ..tint
    })
}

fn skia(map: Affine) -> tiny_skia::Transform {
    tiny_skia::Transform::from_row(map.xx, map.xy, map.yx, map.yy, map.dx, map.dy)
}
