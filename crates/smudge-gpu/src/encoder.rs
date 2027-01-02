//! Encoding a display list into a vello scene, shared by the offscreen
//! renderer and the surface presenter.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::Arc;

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{GlyphId, MetadataProvider};
use smudge_core::app::FrameOutput;
use smudge_core::brush::{Brush, Extend, GradientShape};
use smudge_core::filter::Margin;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{
    DisplayItem, EMBOLDEN_MITER_LIMIT, ExternalTable, FontBlob, GlyphRun, PaintOp, Shift,
};
use smudge_core::path::{
    FillRule, LineCap, LineJoin, Path, PathPaint, Segment, Stroke as PathStroke,
};
use smudge_core::style::Edges;
use smudge_core::transform::Affine as Turn;
use smudge_cpu::glows::Glows;

use crate::color_cache::ColorCache;
use crate::filter::Filters;
use crate::view::Views;
use vello::kurbo::{
    Affine, BezPath, Cap, CubicBez, Diagonal2, Join, ParamCurve, Point as KurboPoint,
    Rect as KurboRect, RoundedRect, RoundedRectRadii, Shape as _, Stroke as KurboStroke, Vec2,
};
use vello::peniko::{
    self, BlendMode, Blob, Color as PenikoColor, Compose, Fill, FontData, ImageAlphaType,
    ImageBrush, ImageData, ImageFormat, ImageQuality,
};
use vello::{AaConfig, FontEmbolden, Glyph, RenderParams, Scene};

/// How many frames in a row a font can go unused before the encoder releases
/// it.
///
/// Vello keeps an unused glyph for as many frames. A font that returns gets a
/// new identity, which by then costs few glyphs vello still held.
const FONT_FRAMES: u64 = 64;

/// A vello scene with the font data of the runs encoded into it.
///
/// The font cache is required for more than saving a copy: vello keys its
/// glyph cache by the font data identity, so a fresh blob per frame would
/// re-upload and re-rasterize every glyph each frame. A font the last
/// [`FONT_FRAMES`] frames did not use is released.
pub(crate) struct Encoder {
    /// The scene of the current frame, reused across frames.
    scene: Scene,
    /// The font data handed to vello, keyed by the paint operation's font id
    /// and face index, or `None` for a face that does not parse, each with
    /// the generation that last used it.
    fonts: HashMap<(u64, u32), (Option<FontData>, u64)>,
    /// Which glyphs vello may draw from fonts with color tables.
    colors: ColorCache,
    /// The images handed to vello.
    images: ImageCache,
    /// The masks of blurred strokes, which are drawn as images.
    glows: Glows,
    /// Scratch for the outline of a border ring or a path, reused across
    /// operations.
    ring: BezPath,
    /// Scratch for the current display list's clips and offsets.
    visibility: Visibility,
    /// The textures the app's GPU views draw into.
    views: Views,
    /// The filtered pictures of the frame.
    filters: Filters,
    /// The scene that is set aside while a filtered picture is encoded.
    around: Scene,
}

impl Encoder {
    /// Creates an empty encoder for a device whose textures may be
    /// `max_texture_side` pixels on a side.
    pub(crate) fn new(max_texture_side: u32) -> Encoder {
        Encoder {
            scene: Scene::new(),
            fonts: HashMap::new(),
            colors: ColorCache::default(),
            images: ImageCache {
                brushes: HashMap::new(),
                generation: 0,
                max_side: max_texture_side.clamp(1, ATLAS_SIDE),
            },
            glows: Glows::default(),
            ring: BezPath::new(),
            visibility: Visibility::default(),
            views: Views::default(),
            filters: Filters::default(),
            around: Scene::new(),
        }
    }

    /// Has the GPU views of `frames` that need it draw into their textures
    /// with `device` and `queue`, before the frame is encoded and
    /// `renderer` composites them. Views outside the `width` by `height`
    /// physical surface or their clips are skipped. Then the filters of the
    /// first frame draw their pictures.
    ///
    /// # Errors
    ///
    /// Returns the error of vello when it cannot draw a picture.
    pub(crate) fn prepare_views(
        &mut self,
        device: &vello::wgpu::Device,
        queue: &vello::wgpu::Queue,
        renderer: &mut vello::Renderer,
        frames: &[&FrameOutput<'_>],
        width: u32,
        height: u32,
    ) -> Result<(), vello::Error> {
        self.views.prepare(
            device,
            queue,
            renderer,
            frames,
            self.images.max_side,
            (width, height),
        );
        match frames {
            [frame, ..] => self.prepare_filters(device, queue, renderer, frame, (width, height)),
            [] => Ok(()),
        }
    }

    /// Lets the textures go that are too large to stay for the next frame, once
    /// `renderer` drew the scene.
    pub(crate) fn settle(&mut self, renderer: &mut vello::Renderer) {
        self.filters.settle(renderer);
    }

    /// Releases the textures of the GPU views from `renderer`, before the
    /// encoder goes and the renderer stays.
    pub(crate) fn release_views(&mut self, renderer: &mut vello::Renderer) {
        self.views.release(renderer);
        self.filters.release(renderer);
    }

    /// Replaces the scene's contents with `frame`'s display list, for a
    /// surface of `width` by `height` physical pixels.
    ///
    /// An operation outside the surface or its clips is left out of the scene.
    /// Vello converts every outline it gets, visible or not, and packs every
    /// image into one atlas, where it skips the images that no longer fit.
    pub(crate) fn encode(&mut self, frame: &FrameOutput<'_>, width: u32, height: u32) {
        self.scene.reset();
        // Images the last two frames did not use leave the cache at the
        // start of the third frame after their last use. That releases only
        // this cache's reference: vello's atlas keeps its own until it
        // needs the space for another image.
        self.images.generation += 1;
        let generation = self.images.generation;
        self.images
            .brushes
            .retain(|_, (_, stamp)| generation - *stamp <= 2);
        self.glows.begin();
        self.fonts
            .retain(|_, (_, stamp)| generation - *stamp <= FONT_FRAMES);
        self.visibility.reset(frame.scale, (width, height));
        let margin = Margin::new(frame.scale).pixels;
        self.replay(
            frame.list.items(),
            frame.externals,
            Some((0, margin, margin)),
        );
    }

    /// Adds a gradient outside of the surface to a scene without any gradient,
    /// image or text.
    ///
    /// Vello drops the texture of its image atlas in a frame that has none of
    /// them, and still takes the images in it for uploaded afterwards, so they
    /// would never show again.
    pub(crate) fn keep_atlas(&mut self) {
        if !self.scene.encoding().resources.patches.is_empty() {
            return;
        }
        let gradient = peniko::Gradient::new_linear((0.0, 0.0), (1.0, 0.0))
            .with_stops([PenikoColor::BLACK, PenikoColor::WHITE]);
        let outside = vello::kurbo::Rect::new(-2.0, -2.0, -1.0, -1.0);
        self.scene
            .fill(Fill::NonZero, Affine::IDENTITY, &gradient, None, &outside);
    }

    /// Adds `frame`'s display list to the scene over what it already
    /// holds, for a surface of `width` by `height` physical pixels, as a
    /// list drawn over another one, such as the devtools overlay, needs.
    ///
    /// Opacity layers cover the physical surface. Each enclosing clip
    /// supplies its own edge coverage when the layers are composited.
    pub(crate) fn append(&mut self, frame: &FrameOutput<'_>, width: u32, height: u32) {
        self.visibility.reset(frame.scale, (width, height));
        self.replay(frame.list.items(), frame.externals, None);
    }

    /// Draws and filters the pictures of `frame`'s filters, which the next
    /// [`Encoder::encode`] shows, on a surface of `width` by `height` physical
    /// pixels.
    fn prepare_filters(
        &mut self,
        device: &vello::wgpu::Device,
        queue: &vello::wgpu::Queue,
        renderer: &mut vello::Renderer,
        frame: &FrameOutput<'_>,
        (width, height): (u32, u32),
    ) -> Result<(), vello::Error> {
        let (items, scale) = (frame.list.items(), frame.scale);
        let Filters { scopes, parts, .. } = &mut self.filters;
        scopes.all.clear();
        if frame.list.has_filters() {
            scopes.find(items, scale, width, height);
        }
        let whole = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        scopes.parts(&[whole], (width, height), scale, parts);
        self.filters.settle(renderer);
        let margin = f64::from(Margin::new(scale).pixels);
        for at in 0..self.filters.parts.len() {
            let input = self.filters.parts[at].input;
            if input.area() == 0 {
                continue;
            }
            let side = self.images.max_side;
            let Some((target, width, height)) = self.filters.open(at, device, renderer, side)
            else {
                continue;
            };
            let target = target.clone();
            let scope = &self.filters.scopes.all[at];
            let corner =
                Affine::translate((margin - f64::from(input.x), margin - f64::from(input.y)));
            let items = &items[scope.items.clone()];
            let first = scope.items.start;
            let is_backdrop = scope.is_backdrop;
            self.visibility.reset(scale, (width, height));
            self.visibility.start(corner, scope.shift, scope.map);
            std::mem::swap(&mut self.scene, &mut self.around);
            self.scene.reset();
            self.replay(items, frame.externals, Some((first, input.x, input.y)));
            self.keep_atlas();
            let base_color = match is_backdrop {
                true => peniko_color(frame.clear_color),
                false => PenikoColor::TRANSPARENT,
            };
            let params = RenderParams {
                base_color,
                width,
                height,
                antialiasing_method: AaConfig::Area,
            };
            let drawn = renderer.render_to_texture(device, queue, &self.scene, &target, &params);
            std::mem::swap(&mut self.scene, &mut self.around);
            drawn?;
            self.filters.finish(at, device, queue, renderer);
        }
        Ok(())
    }

    /// Adds `items` to the scene from where the visibility starts. `pictures` has
    /// the place of the first item in the frame's list, and that of the corner of
    /// the scene among the filtered pictures, or is `None` for a list whose
    /// filters were not prepared, which draws as if it had none.
    fn replay(
        &mut self,
        items: &[DisplayItem],
        externals: &ExternalTable,
        pictures: Option<(usize, u32, u32)>,
    ) {
        let surface = self.visibility.visible;
        let mut groups = 0usize;
        let mut rest = items.iter().enumerate();
        while let Some((index, item)) = rest.next() {
            match item {
                DisplayItem::Op(op) => {
                    if !self.visibility.hides(ink(op)) {
                        encode_op(self, externals, op);
                    }
                }
                DisplayItem::PushClip(rect) => {
                    let clip = self.visibility.push_clip(*rect);
                    self.scene
                        .push_clip_layer(Fill::NonZero, self.visibility.transform(), &clip);
                }
                DisplayItem::PushRoundedClip { rect, radii } => {
                    let clip = self.visibility.push_clip(*rect);
                    self.scene.push_clip_layer(
                        Fill::NonZero,
                        self.visibility.transform(),
                        &clip.to_rounded_rect(kurbo_radii(*radii)),
                    );
                }
                DisplayItem::PopClip => {
                    if self.visibility.pop_clip() {
                        self.scene.pop_layer();
                    }
                }
                DisplayItem::PushOffset(delta) | DisplayItem::PushPlace(delta) => {
                    self.visibility.push_offset(*delta);
                }
                DisplayItem::PopOffset | DisplayItem::PopPlace => self.visibility.pop_offset(),
                DisplayItem::PushTransform(map) => self.visibility.push_transform(*map),
                DisplayItem::PopTransform => self.visibility.pop_transform(),
                DisplayItem::PushGroup(opacity) => {
                    groups += 1;
                    let opacity = if opacity.is_nan() {
                        1.0
                    } else {
                        opacity.clamp(0.0, 1.0)
                    };
                    self.scene.push_layer(
                        Fill::NonZero,
                        BlendMode::default(),
                        opacity,
                        Affine::IDENTITY,
                        &surface,
                    );
                }
                DisplayItem::PopGroup if groups > 0 => {
                    groups -= 1;
                    self.scene.pop_layer();
                }
                DisplayItem::PushFilter(_) | DisplayItem::Backdrop(_) => {
                    if let Some((first, left, top)) = pictures
                        && let Some(count) = self.draw_filtered(first + index, (left, top))
                        && count > 0
                    {
                        rest.nth(count - 1);
                    }
                }
                // An item added after this renderer draws nothing here.
                _ => {}
            }
        }
        for _ in 0..self.visibility.clips.len() + groups {
            self.scene.pop_layer();
        }
    }

    /// Draws the filtered picture that the item at `index` of the frame's list
    /// shows and returns how many items belong to it. `corner` is that of the
    /// scene among the filtered pictures. Returns `None` when the picture could
    /// not be filtered.
    fn draw_filtered(&mut self, index: usize, corner: (u32, u32)) -> Option<usize> {
        let mut scopes = self.filters.scopes.all.iter();
        let at = scopes.position(|scope| scope.start == index)?;
        if self.filters.parts[at].output.area() > 0 {
            let (image, area) = self.filters.picture(at)?;
            let place = Affine::translate((
                f64::from(area.x) - f64::from(corner.0),
                f64::from(area.y) - f64::from(corner.1),
            ));
            let shown = KurboRect::new(0.0, 0.0, f64::from(area.width), f64::from(area.height));
            let brush = ImageBrush::new(image.clone()).with_quality(ImageQuality::Low);
            self.scene.fill(Fill::NonZero, place, &brush, None, &shown);
        }
        Some(self.filters.scopes.all[at].items.end - index)
    }

    /// Returns the scene of the last [`Encoder::encode`] call, with the
    /// lists [`Encoder::append`] added over it since.
    pub(crate) fn scene(&self) -> &Scene {
        &self.scene
    }
}

/// Tracks rectangular visibility in physical pixels through one display list.
#[derive(Default)]
pub(crate) struct Visibility {
    scale: Affine,
    offset: Affine,
    offsets: Vec<Affine>,
    /// The physical surface.
    whole: KurboRect,
    visible: KurboRect,
    clips: Vec<KurboRect>,
    /// Half a physical pixel toward the origin, in the coordinates of the current
    /// scope.
    half: Vec2,
    /// What the open transforms changed, for their ends.
    turns: Vec<(Affine, KurboRect, Vec2, bool)>,
    /// Whether an open transform does more than to move.
    is_turned: bool,
}

/// Returns `map` as kurbo has it.
fn kurbo_map(map: Turn) -> Affine {
    let Turn {
        xx,
        xy,
        yx,
        yy,
        dx,
        dy,
    } = map;
    Affine::new([xx, xy, yx, yy, dx, dy].map(f64::from))
}

impl Visibility {
    /// Starts a display list at `scale` on the given physical surface.
    pub(crate) fn reset(&mut self, scale: f32, (width, height): (u32, u32)) {
        self.scale = Affine::scale(f64::from(scale));
        self.offset = Affine::IDENTITY;
        self.offsets.clear();
        self.whole = KurboRect::new(0.0, 0.0, f64::from(width), f64::from(height));
        self.visible = self.whole;
        self.clips.clear();
        self.half = Vec2::splat(-0.5 / f64::from(scale));
        self.turns.clear();
        self.is_turned = false;
    }

    /// Starts at `shift`, under `map` when there is one, which leads to physical
    /// pixels. `corner` moves those pixels.
    fn start(&mut self, corner: Affine, shift: Shift, map: Option<Turn>) {
        let at = shift.point(Point::default());
        let at = Affine::translate((f64::from(at.x), f64::from(at.y)));
        let to_pixels = map.map_or(self.scale, kurbo_map) * at;
        self.offset = self.scale.inverse() * corner * to_pixels;
        if map.is_some() {
            self.is_turned = true;
            self.tilt();
        }
    }

    /// Finds where the corner of a pixel lies from its center.
    fn tilt(&mut self) {
        let back = self.transform().inverse();
        self.half = back * KurboPoint::new(-0.5, -0.5) - back * KurboPoint::ZERO;
    }

    /// Starts a scope inside of `map`. One that `map` flattens shows nothing.
    pub(crate) fn push_transform(&mut self, map: Turn) {
        let before = (self.offset, self.visible, self.half, self.is_turned);
        self.turns.push(before);
        if map.inverse().is_none() {
            self.visible = KurboRect::ZERO;
            return;
        }
        self.is_turned |= map.moved().is_none();
        self.offset *= kurbo_map(map);
        if self.is_turned {
            self.tilt();
        }
    }

    /// Ends the last transform, if one is open.
    pub(crate) fn pop_transform(&mut self) {
        if let Some(before) = self.turns.pop() {
            (self.offset, self.visible, self.half, self.is_turned) = before;
        }
    }

    /// Maps the current offset scope's logical coordinates into physical pixels.
    fn transform(&self) -> Affine {
        self.scale * self.offset
    }

    /// Returns the surface in the coordinates of the current offset scope.
    fn surface(&self) -> Rect {
        let local = self.transform().inverse().transform_rect_bbox(self.whole);
        Rect::new(
            local.x0 as f32,
            local.y0 as f32,
            local.x1 as f32,
            local.y1 as f32,
        )
    }

    /// Clips the visible area to `rect` and returns the clip in local coordinates.
    pub(crate) fn push_clip(&mut self, rect: Rect) -> KurboRect {
        self.clips.push(self.visible);
        if rect.is_empty() {
            self.visible = KurboRect::ZERO;
            return KurboRect::ZERO;
        }
        let clip = kurbo_rect(rect);
        self.visible = self
            .visible
            .intersect(self.transform().transform_rect_bbox(clip));
        clip
    }

    /// Restores the previous visible area, returning whether a clip was open.
    pub(crate) fn pop_clip(&mut self) -> bool {
        let Some(visible) = self.clips.pop() else {
            return false;
        };
        self.visible = visible;
        true
    }

    /// Starts a scope translated by `delta` logical pixels.
    pub(crate) fn push_offset(&mut self, delta: Point) {
        self.offsets.push(self.offset);
        self.offset *= Affine::translate((f64::from(delta.x), f64::from(delta.y)));
    }

    /// Restores the translation from before the last offset, if one is open.
    pub(crate) fn pop_offset(&mut self) {
        self.offset = self.offsets.pop().unwrap_or(self.offset);
    }

    /// Returns the physical rectangle `rect` covers when it has positive
    /// area and intersects the visible area.
    pub(crate) fn shown(&self, rect: Rect) -> Option<KurboRect> {
        let finite = [rect.x0, rect.y0, rect.x1, rect.y1]
            .iter()
            .all(|edge| edge.is_finite());
        if !(finite && rect.width() > 0.0 && rect.height() > 0.0) {
            return None;
        }
        let drawn = self.transform().transform_rect_bbox(kurbo_rect(rect));
        let shown = drawn.intersect(self.visible);
        (shown.width() > 0.0 && shown.height() > 0.0).then_some(drawn)
    }

    /// Returns whether `ink`, everything an operation can draw in the
    /// coordinates of the current offset scope, lies outside the visible area.
    ///
    /// The ink reaches one physical pixel further for antialiasing. A
    /// rectangle that is empty or not finite proves nothing, so it is not
    /// hidden.
    fn hides(&self, ink: Rect) -> bool {
        let (width, height) = (ink.width(), ink.height());
        if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite()) {
            return false;
        }
        let visible = self.visible;
        if self.is_turned {
            let drawn = self.transform().transform_rect_bbox(kurbo_rect(ink));
            let shown = drawn.inflate(1.0, 1.0).intersect(visible);
            return shown.width() <= 0.0 || shown.height() <= 0.0;
        }
        let scale = self.scale.as_coeffs()[0];
        let by = self.offset.translation();
        (f64::from(ink.x1) + by.x) * scale + 1.0 <= visible.x0
            || (f64::from(ink.y1) + by.y) * scale + 1.0 <= visible.y0
            || (f64::from(ink.x0) + by.x) * scale - 1.0 >= visible.x1
            || (f64::from(ink.y0) + by.y) * scale - 1.0 >= visible.y1
            || visible.width() <= 0.0
            || visible.height() <= 0.0
    }
}

/// Returns the rectangle that holds everything `op` draws.
fn ink(op: &PaintOp) -> Rect {
    #[cfg(test)]
    if let Some(ink) = tests::INK.get() {
        return ink(op);
    }
    op.bounds()
}

/// Encodes one paint operation.
///
/// Image tinting isolates the cached image before applying source-in,
/// so the tint cannot replace the backdrop. Its layer bounds extend one
/// physical pixel past the image to avoid clipping fractional edges again.
fn encode_op(encoder: &mut Encoder, externals: &ExternalTable, op: &PaintOp) {
    let Encoder {
        scene,
        fonts,
        colors,
        ring,
        images,
        glows,
        views,
        visibility,
        ..
    } = encoder;
    let transform = visibility.transform();
    let scale = visibility.scale.as_coeffs()[0] as f32;
    let half = visibility.half;
    let back = visibility.is_turned.then(|| transform.inverse());
    let paint = |brush: &Brush| (turned_brush(brush, back), from_centers(brush, half));
    match *op {
        PaintOp::FillRect {
            rect,
            radius,
            ref brush,
        } => fill(scene, transform, paint(brush), rect, radius),
        PaintOp::Shadow {
            rect,
            radius,
            blur,
            color,
        } => shadow(scene, (transform, half), rect, radius, blur, color),
        PaintOp::InnerShadow {
            rect,
            radius,
            hole,
            hole_radius,
            blur,
            color,
        } => {
            if rect.is_empty() {
                return;
            }
            let radius = fitted(rect, radius);
            let bounds = RoundedRect::from_rect(kurbo_rect(rect), kurbo_radii(radius));
            scene.push_layer(Fill::NonZero, BlendMode::default(), 1.0, transform, &bounds);
            let paint = (peniko_color(color).into(), None);
            fill(scene, transform, paint, rect, Corners::ZERO);
            if !hole.is_empty() {
                let area = kurbo_rect(rect);
                scene.push_layer(Fill::NonZero, Compose::DestOut, 1.0, transform, &area);
                let place = (transform, half);
                shadow(scene, place, hole, hole_radius, blur, Color::BLACK);
                scene.pop_layer();
            }
            scene.pop_layer();
        }
        PaintOp::StrokeRect {
            rect,
            radius,
            width,
            ref brush,
        } => {
            if !width.is_finite() || width <= 0.0 {
                return;
            }
            border(
                scene,
                ring,
                transform,
                paint(brush),
                rect,
                radius,
                Edges::all(width),
            );
        }
        PaintOp::StrokeSides {
            rect,
            radius,
            widths,
            ref brush,
        } => {
            let side = |width: f32| {
                if width.is_finite() && width > 0.0 {
                    width
                } else {
                    0.0
                }
            };
            let widths = Edges {
                top: side(widths.top),
                right: side(widths.right),
                bottom: side(widths.bottom),
                left: side(widths.left),
            };
            if widths == Edges::all(0.0) {
                return;
            }
            border(scene, ring, transform, paint(brush), rect, radius, widths);
        }
        PaintOp::Glyphs {
            origin,
            ref brush,
            ref run,
        } => {
            let color = brush.stand_in();
            if color.a == 0 || !run.size.is_finite() || run.size <= 0.0 {
                return;
            }
            let Some(font) = font_data(fonts, images.generation, &run.font) else {
                return;
            };
            let (embolden, skew) = run.synthesis();
            let embolden = f64::from(embolden);
            let slant =
                (skew != 0.0).then(|| Affine::skew(f64::from(skew).to_radians().tan(), 0.0));
            let (own, laid) = paint(brush);
            if colors.plain(&run.font) {
                scene
                    .draw_glyphs(font)
                    .transform(transform)
                    .font_size(run.size)
                    .normalized_coords(&run.coords)
                    .font_embolden(
                        FontEmbolden::new(Diagonal2::new(embolden, embolden))
                            .with_miter_limit(f64::from(EMBOLDEN_MITER_LIMIT)),
                    )
                    .glyph_transform(slant)
                    .brush(&own)
                    .brush_transform(laid)
                    .draw(
                        Fill::NonZero,
                        run.glyphs.iter().map(|glyph| Glyph {
                            id: glyph.id,
                            x: origin.x + glyph.x,
                            y: origin.y + glyph.y,
                        }),
                    );
                return;
            }
            let physical = run.size * scale;
            let shear = Affine::skew(-f64::from(skew).to_radians().tan(), 0.0);
            for glyph in &run.glyphs {
                let (x, y) = (origin.x + glyph.x, origin.y + glyph.y);
                let place = transform * Affine::translate((f64::from(x), f64::from(y)));
                let placement = place * shear * Affine::scale(f64::from(run.size));
                if !colors.draw(scene, run, color, glyph, physical, placement) {
                    let placed = place * Affine::FLIP_Y * slant.unwrap_or(Affine::IDENTITY);
                    let own = (&own, laid.map(|laid| placed.inverse() * transform * laid));
                    outline_glyph(scene, ring, placed, run, own, glyph.id, embolden);
                }
            }
        }
        PaintOp::Image {
            rect,
            radius,
            ref image,
            tint,
        } => {
            if let Some(drawn) = visibility.shown(rect) {
                let brush = images.brush(image, drawn.width(), drawn.height());
                if let Some(tint) = tint {
                    let bounds = drawn.inflate(1.0, 1.0);
                    draw_tinted(scene, bounds, tint, |scene| {
                        draw_brush(scene, transform, rect, radius, brush);
                    });
                } else {
                    draw_brush(scene, transform, rect, radius, brush);
                }
            }
        }
        PaintOp::External { rect, radius, id } => {
            let Some(drawn) = visibility.shown(rect) else {
                return;
            };
            let Some(content) = externals.get(id) else {
                return;
            };
            if let Some(image) = views.image(content.id) {
                draw_brush(
                    scene,
                    transform,
                    rect,
                    radius,
                    &ImageBrush::new(image.clone()),
                );
            } else if let Some(image) = &content.fallback {
                let brush = images.brush(image, drawn.width(), drawn.height());
                draw_brush(scene, transform, rect, radius, brush);
            }
        }
        PaintOp::Path(ref paint) => {
            draw_path(scene, ring, (transform, back), paint, half);
            if let Some(stroke) = &paint.stroke
                && visibility.shown(paint.bounds()).is_some()
                && let Some((rect, mask)) = glows.draw(paint, scale, visibility.surface())
                && let Some(drawn) = visibility.shown(rect)
            {
                let (width, height) = (f64::from(mask.width()), f64::from(mask.height()));
                let brush = images.brush(&mask, width, height);
                let glow =
                    |scene: &mut Scene| draw_brush(scene, transform, rect, Corners::ZERO, brush);
                match stroke.brush.color() {
                    Some(color) => draw_tinted(scene, drawn.inflate(1.0, 1.0), color, glow),
                    None => glow(scene),
                }
            }
        }
        // An operation added after this renderer draws nothing here.
        _ => {}
    }
}

/// Draws a tinted image in an isolated layer, using only its coverage.
pub(crate) fn draw_tinted(
    scene: &mut Scene,
    bounds: KurboRect,
    tint: Color,
    source: impl FnOnce(&mut Scene),
) {
    let tint = (&peniko_color(tint).into(), None);
    draw_masked(scene, Affine::IDENTITY, bounds, tint, source);
}

/// Fills `bounds` with a brush in an isolated layer, using the coverage of what
/// `source` draws there.
fn draw_masked(
    scene: &mut Scene,
    transform: Affine,
    bounds: KurboRect,
    (brush, place): (&peniko::Brush, Option<Affine>),
    source: impl FnOnce(&mut Scene),
) {
    scene.push_layer(Fill::NonZero, BlendMode::default(), 1.0, transform, &bounds);
    source(scene);
    scene.push_layer(Fill::NonZero, Compose::SrcIn, 1.0, transform, &bounds);
    scene.fill(Fill::NonZero, transform, brush, place, &bounds);
    scene.pop_layer();
    scene.pop_layer();
}

/// Draws `brush` stretched over `rect`, rounded by `radius`.
fn draw_brush(
    scene: &mut Scene,
    transform: Affine,
    rect: Rect,
    radius: Corners,
    brush: &ImageBrush,
) {
    let sx = f64::from(rect.width()) / f64::from(brush.image.width);
    let sy = f64::from(rect.height()) / f64::from(brush.image.height);
    let placement = Affine::translate((f64::from(rect.x0), f64::from(rect.y0)))
        * Affine::scale_non_uniform(sx, sy);
    if radius == Corners::ZERO {
        scene.draw_image(brush, transform * placement);
    } else {
        scene.fill(
            Fill::NonZero,
            transform,
            brush,
            Some(placement),
            &rounded(rect, radius),
        );
    }
}

/// Fills and strokes `paint`, the fill first, but for a blurred stroke.
fn draw_path(
    scene: &mut Scene,
    path: &mut BezPath,
    (transform, back): (Affine, Option<Affine>),
    paint: &PathPaint,
    half: Vec2,
) {
    if !paint.path.is_drawable() {
        return;
    }
    kurbo_path(&paint.path, path);
    let path = &*path;
    if let Some(brush) = &paint.fill {
        let rule = match paint.fill_rule {
            FillRule::EvenOdd => Fill::EvenOdd,
            _ => Fill::NonZero,
        };
        let place = from_centers(brush, half);
        scene.fill(rule, transform, &turned_brush(brush, back), place, path);
    }
    let sharp = |stroke: &&PathStroke| stroke.draws() && stroke.deviation().is_none();
    if let Some(stroke) = paint.stroke.as_ref().filter(sharp) {
        scene.stroke(
            &kurbo_stroke(stroke, &paint.path),
            transform,
            &turned_brush(&stroke.brush, back),
            from_centers(&stroke.brush, half),
            path,
        );
    }
}

/// Moves a gradient by `half` a pixel, so that each pixel takes the color at its
/// center. The scene takes the one at its corner.
fn from_centers(brush: &Brush, half: Vec2) -> Option<Affine> {
    brush.gradient().map(|_| Affine::translate(half))
}

/// Returns `brush` as the scene takes it under a transform, from which `back`
/// leads. The scene maps both ends of a line and keeps its colors at right angles
/// to it, which a skewed line does not have. The far end therefore moves along
/// its color to where the line is at right angles.
fn turned_brush(brush: &Brush, back: Option<Affine>) -> peniko::Brush {
    let mut brush = peniko_brush(brush);
    if let Some(back) = back
        && let peniko::Brush::Gradient(gradient) = &mut brush
        && let peniko::GradientKind::Linear(line) = &mut gradient.kind
    {
        let [xx, xy, yx, yy, ..] = back.as_coeffs();
        let along = line.end - line.start;
        let across = Vec2::new(xx * along.x + xy * along.y, yx * along.x + yy * along.y);
        let step = across * (along.hypot2() / across.hypot2());
        let step = Vec2::new(xx * step.x + yx * step.y, xy * step.x + yy * step.y);
        if step.is_finite() {
            line.end = line.start + step;
        }
    }
    brush
}

/// Returns `brush` as the scene takes it. That counts the first stop as the
/// start wherever it lies, so its color also gets a stop there, and it counts
/// directions from the right, so one before the start of a conic gradient has
/// to repeat. Of several colors at the end it would take the first for what lies
/// beyond, so all but the last move before it.
fn peniko_brush(brush: &Brush) -> peniko::Brush {
    let point = |at: Point| KurboPoint::new(f64::from(at.x), f64::from(at.y));
    let Some(gradient) = brush.gradient() else {
        return peniko_color(brush.color().unwrap_or(Color::TRANSPARENT)).into();
    };
    let mut shape = match gradient.shape() {
        GradientShape::Linear { start, end } => {
            peniko::Gradient::new_linear(point(start), point(end))
        }
        GradientShape::Radial { center, radius } => {
            peniko::Gradient::new_radial(point(center), radius)
        }
        GradientShape::Conic { center, angle } => {
            peniko::Gradient::new_sweep(point(center), angle, angle + TAU)
        }
        _ => return peniko_color(Color::TRANSPARENT).into(),
    };
    let extend = match (gradient.shape(), gradient.extend()) {
        (GradientShape::Conic { .. }, _) | (_, Extend::Repeat) => peniko::Extend::Repeat,
        (_, Extend::Reflect) => peniko::Extend::Reflect,
        _ => peniko::Extend::Pad,
    };
    let stops = gradient.stops();
    let first = stops.first().map(|stop| (0.0, stop.color));
    let stops = stops.iter().enumerate().map(|(at, stop)| {
        let ends = at + 1 == stops.len();
        let offset = if ends { 1.0 } else { 1.0_f32.next_down() };
        (stop.offset.min(offset), stop.color)
    });
    let stops = first.into_iter().chain(stops);
    let stops = stops.map(|(offset, color)| peniko::ColorStop::from((offset, peniko_color(color))));
    shape.stops.extend(stops);
    shape.with_extend(extend).into()
}

/// Writes `path` into `bez` as kurbo's path type, replacing what it held.
fn kurbo_path(path: &Path, bez: &mut BezPath) {
    let point = |point: smudge_core::geometry::Point| {
        KurboPoint::new(f64::from(point.x), f64::from(point.y))
    };
    bez.truncate(0);
    for segment in path.segments() {
        match *segment {
            Segment::MoveTo(to) => bez.move_to(point(to)),
            Segment::LineTo(to) => bez.line_to(point(to)),
            Segment::QuadTo(control, to) => bez.quad_to(point(control), point(to)),
            Segment::CubicTo(first, second, to) => {
                bez.curve_to(point(first), point(second), point(to));
            }
            Segment::Close => bez.close_path(),
            // A segment added after this renderer draws nothing here.
            _ => {}
        }
    }
}

/// Converts a stroke to kurbo's stroke style.
fn kurbo_stroke(stroke: &PathStroke, path: &Path) -> KurboStroke {
    let mut style = KurboStroke::new(f64::from(stroke.width))
        .with_miter_limit(f64::from(stroke.effective_miter_limit()))
        .with_join(match stroke.join {
            LineJoin::Round => Join::Round,
            LineJoin::Bevel => Join::Bevel,
            _ => Join::Miter,
        })
        .with_caps(match stroke.cap {
            LineCap::Round => Cap::Round,
            LineCap::Square => Cap::Square,
            _ => Cap::Butt,
        });
    if let Some(dash) = &stroke.dash
        && let Some(pattern) = dash.pattern(path)
    {
        style = style.with_dashes(f64::from(dash.start()), pattern.map(f64::from));
    }
    style
}

/// Returns `rect` with `radius` as kurbo's rounded rectangle, with a
/// negative radius drawn square as the CPU renderer draws it.
fn rounded(rect: Rect, radius: Corners) -> RoundedRect {
    let square = |r: f32| r.max(0.0);
    let radius = Corners {
        top_left: square(radius.top_left),
        top_right: square(radius.top_right),
        bottom_right: square(radius.bottom_right),
        bottom_left: square(radius.bottom_left),
    };
    RoundedRect::from_rect(kurbo_rect(rect), kurbo_radii(radius))
}

/// The longest side vello's image atlas can hold.
///
/// Vello packs every image of a frame into one atlas texture that grows to
/// at most this many pixels on a side, and skips an image that does not fit.
const ATLAS_SIDE: u32 = 8192;

/// The images handed to vello, kept across frames.
///
/// A brush is kept because vello keys its atlas by the blob's identity, and
/// a fresh blob per frame would upload every image again each frame.
struct ImageCache {
    /// The brushes, keyed by the smudge image's id and the longer side of
    /// the brush, each stamped with the generation it was last used at.
    brushes: HashMap<(u64, u32), (ImageBrush, u64)>,
    /// How many frames the encoder has encoded, for the stamps.
    generation: u64,
    /// The longest side an image is handed to vello at, because vello skips
    /// an image its atlas cannot hold.
    max_side: u32,
}

impl ImageCache {
    /// Returns the vello image for `image` drawn over `drawn_width` by
    /// `drawn_height` physical pixels, building it the first time and
    /// stamping the current generation on it.
    ///
    /// The stamp is what drops the entries an application stopped drawing:
    /// the encoder drops an image at the start of the third frame after the
    /// last frame that drew it. An image larger than [`fitted_side`] allows
    /// is handed over as a copy downscaled to fit, because one vello atlas
    /// holds every image of a frame and a full-size photo fills a quarter of
    /// it. The copy is made when its entry is built, so an image that leaves
    /// the cache and comes back is downscaled again. An image that fits
    /// shares its pixels with the blob rather than copying them.
    fn brush(
        &mut self,
        image: &smudge_core::image::Image,
        drawn_width: f64,
        drawn_height: f64,
    ) -> &ImageBrush {
        let (width, height) = (image.width(), image.height());
        let side = fitted_side(width, height, drawn_width, drawn_height, self.max_side);
        let entry = self.brushes.entry((image.id(), side)).or_insert_with(|| {
            let (to_width, to_height) = fitted_size(width, height, side);
            let id = blob_id(image, side);
            let data = if (to_width, to_height) == (width, height) {
                Blob::from_raw_parts(Arc::new(SharedPixels(image.clone())), id)
            } else {
                let pixels = downscale(image.pixels(), width, height, to_width, to_height);
                Blob::from_raw_parts(Arc::new(pixels), id)
            };
            let brush = ImageBrush::new(ImageData {
                data,
                format: ImageFormat::Rgba8,
                alpha_type: ImageAlphaType::AlphaPremultiplied,
                width: to_width,
                height: to_height,
            });
            (brush, 0)
        });
        entry.1 = self.generation;
        &entry.0
    }
}

/// Returns the identity vello knows `image` by when its longer side is `side`
/// pixels, which every encoder gives it, so that surfaces that share a
/// renderer share the upload.
///
/// The highest bit keeps it apart from the identities vello's own counter
/// gives the other images, and no side needs more than the lowest 17 bits.
fn blob_id(image: &smudge_core::image::Image, side: u32) -> u64 {
    const { assert!(ATLAS_SIDE <= 1 << 16) }
    1 << 63 | image.id() << 17 | u64::from(side)
}

/// Returns the longer side a `width` by `height` image is handed to vello
/// at when it is drawn over `drawn_width` by `drawn_height` physical pixels.
///
/// The side keeps at least one texel per drawn pixel on both axes, rounded
/// up to a power of two so a small change of the drawn size reuses the same
/// copy, and is capped at `max_side` and at the image's own longer side.
fn fitted_side(width: u32, height: u32, drawn_width: f64, drawn_height: f64, max_side: u32) -> u32 {
    let longer = width.max(height);
    let ratio = (drawn_width / f64::from(width)).max(drawn_height / f64::from(height));
    let needed = (f64::from(longer) * ratio).ceil();
    // A NaN fails the comparison and falls back to the full size.
    let bucket = if needed < f64::from(max_side) {
        (needed as u32).max(1).next_power_of_two()
    } else {
        max_side
    };
    bucket.min(max_side).min(longer)
}

/// Returns the size a `width` by `height` image is handed to vello at: its
/// own when both sides fit within `max_side`, otherwise the size whose
/// longer side is `max_side` and whose shorter side keeps the aspect ratio,
/// rounded to the nearest pixel and never below one.
fn fitted_size(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    if width <= max_side && height <= max_side {
        return (width, height);
    }
    let scaled = |short: u32, long: u32| {
        let side = (u64::from(short) * u64::from(max_side) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(side).unwrap_or(max_side).clamp(1, max_side)
    };
    if width >= height {
        (max_side, scaled(height, width))
    } else {
        (scaled(width, height), max_side)
    }
}

/// Shrinks premultiplied RGBA8 pixels from `width` by `height` to `to_width`
/// by `to_height`, each no larger than the source, by averaging the block of
/// source pixels every target pixel covers.
///
/// Premultiplied channels average without weighting by alpha. The blocks
/// partition the source, so the work is one pass over its pixels, and the
/// returned buffer is the only allocation.
fn downscale(pixels: &[u8], width: u32, height: u32, to_width: u32, to_height: u32) -> Vec<u8> {
    let (width, height) = (u64::from(width), u64::from(height));
    let (to_width, to_height) = (u64::from(to_width), u64::from(to_height));
    let mut out = Vec::with_capacity((to_width * to_height * 4) as usize);
    for ty in 0..to_height {
        let (y0, y1) = (ty * height / to_height, (ty + 1) * height / to_height);
        for tx in 0..to_width {
            let (x0, x1) = (tx * width / to_width, (tx + 1) * width / to_width);
            let mut sums = [0u64; 4];
            for y in y0..y1 {
                let row = (y * width) as usize * 4;
                let block = &pixels[row + x0 as usize * 4..row + x1 as usize * 4];
                for pixel in block.as_chunks::<4>().0 {
                    for (sum, &channel) in sums.iter_mut().zip(pixel) {
                        *sum += u64::from(channel);
                    }
                }
            }
            let count = (x1 - x0) * (y1 - y0);
            out.extend(sums.map(|sum| ((sum + count / 2) / count) as u8));
        }
    }
    out
}

/// An image's pixels handed to vello as blob data, shared with the image
/// rather than copied.
struct SharedPixels(smudge_core::image::Image);

impl AsRef<[u8]> for SharedPixels {
    fn as_ref(&self) -> &[u8] {
        self.0.pixels()
    }
}

/// Fills the rounded `rect` with a brush, which lies where its own transform
/// puts it.
fn fill(
    scene: &mut Scene,
    transform: Affine,
    (brush, place): (peniko::Brush, Option<Affine>),
    rect: Rect,
    radius: Corners,
) {
    if rect.is_empty() {
        return;
    }
    if radius == Corners::ZERO {
        scene.fill(Fill::NonZero, transform, &brush, place, &kurbo_rect(rect));
    } else {
        let shape = RoundedRect::from_rect(kurbo_rect(rect), kurbo_radii(radius));
        scene.fill(Fill::NonZero, transform, &brush, place, &shape);
    }
}

/// Blurs a rounded rectangle, or fills it when its blur is invalid or zero.
///
/// The blur brush samples integer pixel coordinates, so its rectangle shifts by
/// `half` a physical pixel toward the origin to sample pixel centers instead. The
/// support geometry stays in place, independent of that brush phase.
fn shadow(
    scene: &mut Scene,
    (transform, half): (Affine, Vec2),
    rect: Rect,
    radius: f32,
    blur: f32,
    color: Color,
) {
    if ![rect.x0, rect.y0, rect.x1, rect.y1]
        .iter()
        .all(|edge| edge.is_finite())
        || rect.width() <= 0.0
        || rect.height() <= 0.0
    {
        return;
    }
    let radius = fitted(rect, Corners::all(radius));
    if !blur.is_finite() || blur <= 0.0 {
        fill(
            scene,
            transform,
            (peniko_color(color).into(), None),
            rect,
            radius,
        );
        return;
    }
    let rect = kurbo_rect(rect);
    let std_dev = f64::from(blur) / 2.0;
    let support = rect.inflate(2.5 * std_dev, 2.5 * std_dev);
    scene.draw_blurred_rounded_rect_in(
        &support,
        transform,
        rect + half,
        peniko_color(color),
        f64::from(radius.top_left),
        std_dev,
        false,
    );
}

/// Fills the border inside `rect` whose sides are `widths` thick.
///
/// The border is the area between the rectangle's outline and the inner
/// outline [`inset`] gives, which runs the other way round, filled with the
/// non-zero rule. That is the coverage the CPU renderer gives it, and the
/// edges the two outlines share, along a side of width zero, cancel instead
/// of drawing a line. A border that leaves no inner shape covers the
/// rectangle whole.
fn border(
    scene: &mut Scene,
    ring: &mut BezPath,
    transform: Affine,
    brush: (peniko::Brush, Option<Affine>),
    rect: Rect,
    radius: Corners,
    widths: Edges<f32>,
) {
    let outer_radius = fitted(rect, radius);
    let outer = outline(rect, outer_radius, outer_radius);
    let inner = inset(rect, outer_radius, widths);
    let Some(inner) = inner.and_then(|(inner, across, down)| outline(inner, across, down)) else {
        fill(scene, transform, brush, rect, radius);
        return;
    };
    let Some(mut outer) = outer else {
        return;
    };
    // Where an inner corner is cut from the outer corner's own quarter, the
    // outer corner is drawn in pieces at the same cuts, so the piece the two
    // share is the same cubic in both outlines and cancels exactly.
    for (outer, inner) in outer.iter_mut().zip(&inner) {
        if let (
            Bend::Curve {
                quarter, cuts: own, ..
            },
            Bend::Curve {
                quarter: cut,
                from,
                to,
                ..
            },
        ) = (outer, inner)
            && quarter == cut
        {
            *own = Some((*from, *to));
        }
    }
    ring.truncate(0);
    push_outline(ring, &outer, false);
    push_outline(ring, &inner, true);
    scene.fill(Fill::NonZero, transform, &brush.0, brush.1, &*ring);
}

/// Returns `radius` with each corner held between zero and half the shorter
/// side of `rect`, as the CPU renderer fits it.
fn fitted(rect: Rect, radius: Corners) -> Corners {
    let limit = (rect.width().min(rect.height()) / 2.0).max(0.0);
    let fit = |radius: f32| radius.max(0.0).min(limit);
    Corners {
        top_left: fit(radius.top_left),
        top_right: fit(radius.top_right),
        bottom_right: fit(radius.bottom_right),
        bottom_left: fit(radius.bottom_left),
    }
}

/// Returns `rect` shrunk by each side's width of `by`, with the horizontal
/// and the vertical radius of each inner corner, as the CPU renderer insets
/// it, or `None` when nothing remains.
///
/// Each inner corner is the quarter ellipse centered where the fitted outer
/// corner `radius` is centered: its horizontal radius is the outer radius
/// less the width of the side beside it, its vertical radius the outer
/// radius less the width of the side above or below it, and it is square
/// when either comes to zero or less. A non-finite extent counts as nothing
/// remaining, so the border of a broken rectangle fills the rectangle whole
/// instead of reaching vello as a ring.
fn inset(rect: Rect, radius: Corners, by: Edges<f32>) -> Option<(Rect, Corners, Corners)> {
    let rect = Rect::new(
        rect.x0 + by.left,
        rect.y0 + by.top,
        rect.x1 - by.right,
        rect.y1 - by.bottom,
    );
    if !(rect.width() > 0.0 && rect.height() > 0.0) {
        return None;
    }
    let corner = |radius: f32, across: f32, down: f32| {
        let (horizontal, vertical) = (radius - across, radius - down);
        if horizontal > 0.0 && vertical > 0.0 {
            (horizontal, vertical)
        } else {
            (0.0, 0.0)
        }
    };
    let top_left = corner(radius.top_left, by.left, by.top);
    let top_right = corner(radius.top_right, by.right, by.top);
    let bottom_right = corner(radius.bottom_right, by.right, by.bottom);
    let bottom_left = corner(radius.bottom_left, by.left, by.bottom);
    let across = Corners {
        top_left: top_left.0,
        top_right: top_right.0,
        bottom_right: bottom_right.0,
        bottom_left: bottom_left.0,
    };
    let down = Corners {
        top_left: top_left.1,
        top_right: top_right.1,
        bottom_right: bottom_right.1,
        bottom_left: bottom_left.1,
    };
    Some((rect, across, down))
}

/// How far a cubic's control points sit from the ends of the quarter circle
/// or ellipse it stands for, as a share of each radius.
const QUARTER_ARC: f64 = 0.552_284_749_830_793_6;

/// One corner of an outline, in the order a clockwise walk meets its ends.
#[derive(Clone, Copy)]
enum Bend {
    /// A square corner, at this point.
    Square(KurboPoint),
    /// The part of the corner's quarter curve, drawn clockwise as one cubic,
    /// that lies inside the rectangle.
    Curve {
        /// The whole quarter, clockwise on the screen.
        quarter: CubicBez,
        /// Where along the quarter the part inside the rectangle starts.
        from: f64,
        /// Where along the quarter the part inside the rectangle ends.
        to: f64,
        /// Two places between `from` and `to` to draw the part in three
        /// pieces at, so a piece matches another outline's part exactly.
        cuts: Option<(f64, f64)>,
    },
}

impl Bend {
    /// Where a walk in the given direction enters this corner.
    fn entry(self, reverse: bool) -> KurboPoint {
        match self {
            Bend::Square(point) => point,
            Bend::Curve {
                quarter, from, to, ..
            } => quarter.eval(if reverse { to } else { from }),
        }
    }
}

/// Returns the part of `0..=1` where the monotonic `along` stays between
/// `low` and `high`, or an empty range, whose start is past its end, when it
/// never does.
fn within(along: impl Fn(f64) -> f64, low: f64, high: f64) -> (f64, f64) {
    const SLACK: f64 = 1e-7;
    let (start, end) = (along(0.0), along(1.0));
    let rising = end >= start;
    let (least, most) = if rising { (start, end) } else { (end, start) };
    if most < low - SLACK || least > high + SLACK {
        return (1.0, 0.0);
    }
    // The parameter where `along` reaches `value`, which it crosses once.
    let crossing = |value: f64| {
        let (mut below, mut above) = (0.0, 1.0);
        for _ in 0..50 {
            let middle = (below + above) / 2.0;
            if (along(middle) < value) == rising {
                below = middle;
            } else {
                above = middle;
            }
        }
        (below + above) / 2.0
    };
    let (enter, leave) = if rising { (low, high) } else { (high, low) };
    let first = if (start - enter) * if rising { 1.0 } else { -1.0 } >= -SLACK {
        0.0
    } else {
        crossing(enter)
    };
    let last = if (leave - end) * if rising { 1.0 } else { -1.0 } >= -SLACK {
        1.0
    } else {
        crossing(leave)
    };
    (first, last)
}

/// Returns the four corners of `rect`, clockwise from the top left, whose
/// horizontal and vertical radii are `across` and `down`, or `None` when the
/// shape they leave is empty.
///
/// Each corner's quarter curve is centered its radii in from the corner, so
/// it meets the two sides beside it. Where a side is so wide that the curve
/// reaches past the side across from it, the curve stops at that side, so
/// the outline follows the shape inside the rectangle and inside every
/// corner's curve. When a corner's curve lies wholly outside the rectangle,
/// the corner covers it all and nothing is left. Every corner is cut from
/// the one cubic its whole quarter would be, so an inner corner that
/// follows an outer one along a side of width zero is the very same curve.
fn outline(rect: Rect, across: Corners, down: Corners) -> Option<[Bend; 4]> {
    let (x0, y0) = (f64::from(rect.x0), f64::from(rect.y0));
    let (x1, y1) = (f64::from(rect.x1), f64::from(rect.y1));
    // Each corner as its point, the point a clockwise walk reaches its curve
    // at, and the point it leaves at, given its radii.
    let corner = |point: (f64, f64),
                  radii: (f32, f32),
                  ends: &dyn Fn(f64, f64) -> ((f64, f64), (f64, f64))| {
        let (rx, ry) = (f64::from(radii.0), f64::from(radii.1));
        if rx <= 0.0 || ry <= 0.0 {
            return Some(Bend::Square(KurboPoint::new(point.0, point.1)));
        }
        let (reach, leave) = ends(rx, ry);
        let toward = |end: (f64, f64)| {
            KurboPoint::new(
                end.0 + QUARTER_ARC * (point.0 - end.0),
                end.1 + QUARTER_ARC * (point.1 - end.1),
            )
        };
        let quarter = CubicBez::new(
            KurboPoint::new(reach.0, reach.1),
            toward(reach),
            toward(leave),
            KurboPoint::new(leave.0, leave.1),
        );
        let (x_from, x_to) = within(|t| quarter.eval(t).x, x0, x1);
        let (y_from, y_to) = within(|t| quarter.eval(t).y, y0, y1);
        let (from, to) = (x_from.max(y_from), x_to.min(y_to));
        (from <= to).then_some(Bend::Curve {
            quarter,
            from,
            to,
            cuts: None,
        })
    };
    Some([
        corner((x0, y0), (across.top_left, down.top_left), &|rx, ry| {
            ((x0, y0 + ry), (x0 + rx, y0))
        })?,
        corner((x1, y0), (across.top_right, down.top_right), &|rx, ry| {
            ((x1 - rx, y0), (x1, y0 + ry))
        })?,
        corner(
            (x1, y1),
            (across.bottom_right, down.bottom_right),
            &|rx, ry| ((x1, y1 - ry), (x1 - rx, y1)),
        )?,
        corner(
            (x0, y1),
            (across.bottom_left, down.bottom_left),
            &|rx, ry| ((x0 + rx, y1), (x0, y1 - ry)),
        )?,
    ])
}

/// Appends the closed outline of `bends` to `path`, clockwise on the screen,
/// or counter-clockwise when `reverse` is set.
fn push_outline(path: &mut BezPath, bends: &[Bend; 4], reverse: bool) {
    let mut started = false;
    let mut visit = |path: &mut BezPath, bend: Bend| {
        let entry = bend.entry(reverse);
        if started {
            path.line_to(entry);
        } else {
            path.move_to(entry);
            started = true;
        }
        if let Bend::Curve {
            quarter,
            from,
            to,
            cuts,
        } = bend
        {
            let (first, second) = cuts.unwrap_or((to, to));
            let mut pieces = [(from, first), (first, second), (second, to)];
            if reverse {
                pieces.reverse();
            }
            for (start, end) in pieces {
                if end <= start {
                    continue;
                }
                let part = quarter.subsegment(start..end);
                if reverse {
                    path.curve_to(part.p2, part.p1, part.p0);
                } else {
                    path.curve_to(part.p1, part.p2, part.p3);
                }
            }
        }
    };
    if reverse {
        for &bend in bends.iter().rev() {
            visit(path, bend);
        }
    } else {
        for &bend in bends {
            visit(path, bend);
        }
    }
    path.close_path();
}

/// Fills the outline of `glyph` from `run` with a brush, moved by `placed` and
/// widened by `embolden` like vello's own outlines, for a glyph whose color
/// data vello must not read.
///
/// The outline is drawn into `path` from skrifa, unhinted at the run's size
/// and instance. With an embolden, the fill and a stroke twice as wide are
/// the mask of the brush, so their overlap does not blend twice.
fn outline_glyph(
    scene: &mut Scene,
    path: &mut BezPath,
    placed: Affine,
    run: &GlyphRun,
    (brush, place): (&peniko::Brush, Option<Affine>),
    glyph: u32,
    embolden: f64,
) {
    let Ok(face) = skrifa::FontRef::from_index((*run.font.data).as_ref(), run.font.index) else {
        return;
    };
    let Some(outline) = face.outline_glyphs().get(GlyphId::new(glyph)) else {
        return;
    };
    let location: Vec<NormalizedCoord> = run
        .coords
        .iter()
        .map(|&coord| NormalizedCoord::from_bits(coord))
        .collect();
    path.truncate(0);
    let settings = DrawSettings::unhinted(Size::new(run.size), LocationRef::new(&location));
    if outline.draw(settings, &mut BezPen(path)).is_err() || path.elements().is_empty() {
        return;
    }
    if embolden <= 0.0 {
        scene.fill(Fill::NonZero, placed, brush, place, &*path);
        return;
    }
    let reach = embolden * f64::from(EMBOLDEN_MITER_LIMIT);
    let bounds = path.bounding_box().inflate(reach, reach);
    draw_masked(scene, placed, bounds, (brush, place), |scene| {
        let ink = peniko_color(Color::BLACK);
        scene.fill(Fill::NonZero, placed, ink, None, &*path);
        scene.stroke(
            &KurboStroke::new(embolden * 2.0)
                .with_join(Join::Miter)
                .with_miter_limit(f64::from(EMBOLDEN_MITER_LIMIT)),
            placed,
            ink,
            None,
            &*path,
        );
    });
}

/// Collects a skrifa outline into a kurbo path.
pub(crate) struct BezPen<'a>(pub(crate) &'a mut BezPath);

impl OutlinePen for BezPen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(x), f64::from(y)),
        );
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(cx1), f64::from(cy1)),
            (f64::from(x), f64::from(y)),
        );
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}

/// Returns the vello font data for `blob`, creating it once per font file and
/// face, or `None` when the bytes hold no such face. The entry counts as used
/// in `generation`. The data keeps the identity of `blob`, so surfaces that
/// share a renderer share its glyphs.
///
/// The face is parsed once here because vello unwraps that parse, and a run
/// in a face that does not parse draws nothing, as on the CPU.
fn font_data<'a>(
    fonts: &'a mut HashMap<(u64, u32), (Option<FontData>, u64)>,
    generation: u64,
    blob: &FontBlob,
) -> Option<&'a FontData> {
    let (font, stamp) = fonts.entry((blob.id, blob.index)).or_insert_with(|| {
        let bytes: &[u8] = (*blob.data).as_ref();
        let font = skrifa::FontRef::from_index(bytes, blob.index)
            .is_ok()
            .then(|| FontData::new(Blob::from_raw_parts(blob.data.clone(), blob.id), blob.index));
        (font, generation)
    });
    *stamp = generation;
    font.as_ref()
}

/// Converts a straight-alpha sRGB byte color to vello's color type.
pub(crate) fn peniko_color(color: Color) -> PenikoColor {
    PenikoColor::from_rgba8(color.r, color.g, color.b, color.a)
}

/// Converts a rectangle to kurbo's coordinate type.
fn kurbo_rect(rect: Rect) -> KurboRect {
    KurboRect::new(
        f64::from(rect.x0),
        f64::from(rect.y0),
        f64::from(rect.x1),
        f64::from(rect.y1),
    )
}

/// Converts corner radii to kurbo's type, clamping negatives to zero.
fn kurbo_radii(radius: Corners) -> RoundedRectRadii {
    RoundedRectRadii::new(
        f64::from(radius.top_left.max(0.0)),
        f64::from(radius.top_right.max(0.0)),
        f64::from(radius.bottom_right.max(0.0)),
        f64::from(radius.bottom_left.max(0.0)),
    )
}

#[cfg(test)]
#[path = "encoder_tests.rs"]
mod tests;
