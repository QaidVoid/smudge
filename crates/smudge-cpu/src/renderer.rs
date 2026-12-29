//! The renderer that keeps a surface between frames and repaints only the
//! damaged rectangles of each one.

use smudge_core::app::FrameOutput;
use smudge_core::filter::Margin;
use smudge_core::geometry::{Color, PixelRect, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayItem, FrameKey, PaintOp, PixelMove, Shift};
use smudge_core::renderer::Renderer;
use smudge_core::transform::Affine;
use tiny_skia::Pixmap;

use crate::draw::{
    Canvas, From, GlyphMasks, Layers, RasterPlan, Step, Surface, Walked, hides, walk,
};
use crate::filters::{Filters, Pictures};
use crate::glows::Glows;
use crate::glyph_cache::GlyphCache;
use crate::paths::PathScratch;
#[cfg(not(target_family = "wasm"))]
use crate::pixels::to_bgra;
use crate::turned::Turn;
use crate::xrgb::to_words;

#[cfg(not(target_family = "wasm"))]
#[path = "parallel.rs"]
mod parallel;

#[cfg(not(target_family = "wasm"))]
#[path = "spare.rs"]
mod spare;

/// A renderer that keeps a premultiplied RGBA surface between frames and
/// repaints only the damaged rectangles of each frame.
///
/// Every frame leaves the surface equal to a full repaint of the display list.
/// Each damaged rectangle is redrawn in place, from the clear color or from an
/// opaque fill that hides it, and every other pixel is left untouched. A pixel's value depends only on its position and
/// the operations covering it, so redrawing a rectangle gives the same bytes a
/// full repaint would.
///
/// On native targets, dropping a renderer can leave its pixel buffer in a
/// single spare slot shared by all threads. The buffer can stay there until
/// the next uncontended surface request or until the process exits. A request
/// for the same dimensions zeroes every pixel to transparent black before
/// reuse. A different size discards the spare. The 8 MiB limit applies only
/// to the spare buffer's capacity, not to the process's resident memory.
///
/// Alpha masks and color glyph images stay in a bounded cache between
/// frames. A resident glyph does not rasterize again. A glyph that ages
/// out is rasterized again when it is drawn.
///
/// The raster plan, group layers and path scratch are reused across frames.
/// A thread rasterizes a path into a buffer as large as the part of the
/// path's bounds on the surface. After 64 paints without a path every such
/// buffer has been released, also those of threads that no longer paint, and
/// after 64 paints with smaller paths it holds no more than they need.
/// The pixels of a large path of which a small part is drawn a second time are
/// kept beside it while the path stays the same. All of them take no more memory
/// than the surface, and go after 64 paints that do not draw them.
/// On native targets, damage of at least 500,000 physical pixels can use
/// up to four threads, including the caller. External images always draw on
/// the caller. When they are inside opacity groups or clips that need pixel
/// coverage, or under later drawing in the damage, the entire repaint stays
/// serial. Complex overlapping damage can also stay serial when it cannot
/// be partitioned or replayed without changing the result. WebAssembly
/// always renders on the caller.
///
/// # Examples
///
/// ```
/// use smudge_core::app::FrameOutput;
/// use smudge_core::geometry::{Color, PixelRect};
/// use smudge_core::paint::{DisplayList, ExternalTable};
/// use smudge_cpu::CpuRenderer;
///
/// let mut renderer = CpuRenderer::new(4, 4);
/// let list = DisplayList::new();
/// let damage = [PixelRect {
///     x: 0,
///     y: 0,
///     width: 4,
///     height: 4,
/// }];
///
/// renderer.render(&FrameOutput {
///     list: &list,
///     externals: &ExternalTable::default(),
///     damage: &damage,
///     full: true,
///     clear_color: Color::WHITE,
///     scale: 1.0,
/// });
///
/// assert_eq!(renderer.pixels().len(), 4 * 4 * 4);
/// assert_eq!(&renderer.pixels()[..4], &[255, 255, 255, 255]);
/// ```
pub struct CpuRenderer {
    /// The surface that survives between frames, or `None` when the surface
    /// has no pixel.
    pixmap: Option<Pixmap>,
    /// The state that survives between frames besides the surface.
    painter: Painter,
    /// The key of the frame that the surface holds, when it is known.
    held: Option<FrameKey>,
    /// The rectangles that the last frame drew.
    drawn: Vec<PixelRect>,
}

/// What a renderer keeps between frames besides the pixels it draws into.
pub(crate) struct Painter {
    /// The glyph masks that survive between frames.
    glyphs: GlyphCache,
    /// The masks of blurred strokes that survive between frames.
    glows: Glows,
    /// The ones that the frame being repainted draws, in paint order.
    shown: Vec<ShownGlow>,
    /// The display list's drawable operations and groups of the frame being
    /// repainted, with their buffers reused between frames.
    plan: RasterPlan,
    /// The scratch for work performed by the caller.
    scratch: Scratch,
    /// The scratch kept for spawned band workers.
    #[cfg(not(target_family = "wasm"))]
    workers: [Scratch; parallel::MAX_WORKERS - 1],
    /// The filtered pictures of the frame being repainted.
    filters: Filters,
    /// Visible external image operations collected in paint order.
    #[cfg(not(target_family = "wasm"))]
    external_tail: Vec<crate::draw::PlannedOp>,
}

/// The mask of a blurred stroke that a frame draws.
pub(crate) struct ShownGlow {
    /// Where the operation lies in memory, which tells it from the others of its
    /// display list.
    op: usize,
    /// The rectangle that the mask fills in the coordinates of the path.
    pub(crate) rect: Rect,
    pub(crate) mask: Image,
}

impl ShownGlow {
    /// Returns the one of `op` among the ones of its display list.
    pub(crate) fn of<'a>(op: &PaintOp, shown: &'a [ShownGlow]) -> Option<&'a ShownGlow> {
        let place = std::ptr::from_ref(op).addr();
        let found = shown.binary_search_by_key(&place, |glow| glow.op);
        found.ok().map(|at| &shown[at])
    }
}

/// Buffers that can be reused between paint regions and frames.
struct Scratch {
    layers: Layers,
    paths: PathScratch,
}

impl Scratch {
    /// Creates empty paint scratch for the caller or one worker.
    fn new() -> Self {
        Self {
            layers: Layers::new(),
            paths: PathScratch::default(),
        }
    }

    /// Ends a paint, releasing what recent paints did not need.
    fn settle(&mut self) {
        self.layers.settle();
        self.paths.settle();
    }
}

/// The final format of the caller's surface.
#[derive(Copy, Clone)]
pub(crate) enum Format {
    /// Preserve the premultiplied bytes computed while drawing.
    Rgba,
    /// Rewrite the painted pixels into window buffer words.
    Xrgb,
    /// The same words with the alpha above the colors.
    Argb,
    /// Swap the red and the blue channel and keep the alpha.
    #[cfg(not(target_family = "wasm"))]
    Bgra,
}

/// The extent of a surface and how its rows lie in the caller's pixels.
#[derive(Copy, Clone)]
pub(crate) struct Extent {
    /// The surface width in pixels.
    pub(crate) width: u32,
    /// The surface height in pixels.
    pub(crate) height: u32,
    /// How many pixels lie between the starts of two rows.
    pub(crate) row: u32,
}

impl Extent {
    /// Describes a surface whose rows follow each other without padding.
    pub(crate) fn packed(width: u32, height: u32) -> Extent {
        Extent {
            width,
            height,
            row: width,
        }
    }
}

impl Format {
    /// Converts `rect` on the canvas, relative to the start of its backing slice.
    fn finish(self, canvas: &mut Canvas<'_>, rect: PixelRect) {
        let local = PixelRect {
            x: rect.x - canvas.left,
            y: rect.y - canvas.top,
            ..rect
        };
        match self {
            Self::Rgba => {}
            Self::Xrgb => to_words(canvas.pixels, canvas.width, local, 0x00ff_ffff),
            Self::Argb => to_words(canvas.pixels, canvas.width, local, u32::MAX),
            #[cfg(not(target_family = "wasm"))]
            Self::Bgra => to_bgra(canvas.pixels, canvas.width, local),
        }
    }
}

impl Painter {
    /// Creates a painter with an empty glyph cache.
    pub(crate) fn new() -> Painter {
        Painter {
            glyphs: GlyphCache::new(),
            glows: Glows::default(),
            shown: Vec::new(),
            plan: RasterPlan::new(),
            scratch: Scratch::new(),
            filters: Filters::default(),
            #[cfg(not(target_family = "wasm"))]
            workers: std::array::from_fn(|_| Scratch::new()),
            #[cfg(not(target_family = "wasm"))]
            external_tail: Vec::new(),
        }
    }

    /// Clears and repaints the damage and reports how many threads painted it.
    /// `limit` overrides automatic worker selection when supplied.
    ///
    /// # Panics
    ///
    /// Panics when a damaged rectangle reaches outside the surface, which
    /// means the frame was produced for a surface of a different size.
    pub(crate) fn paint(
        &mut self,
        pixels: &mut [u8],
        extent: Extent,
        frame: &FrameOutput<'_>,
        format: Format,
        limit: Option<usize>,
    ) -> usize {
        let filters = match frame.list.has_filters() {
            true => self.prepare_filters(frame, extent),
            false => Filters::default(),
        };
        let threads = self.paint_damage(pixels, extent, frame, format, limit, &filters);
        if frame.list.has_filters() {
            self.filters = filters;
        }
        self.scratch.settle();
        self.filters.settle(frame.list.has_filters());
        #[cfg(not(target_family = "wasm"))]
        for worker in &mut self.workers {
            worker.settle();
        }
        threads
    }

    /// Finds or makes the masks of the blurred strokes that the damage shows.
    ///
    /// `items` start at `from` on a surface of the size of `surface`.
    fn prepare_glows(
        &mut self,
        items: &[DisplayItem],
        damage: &[PixelRect],
        surface: Surface,
        from: From<'_>,
    ) {
        self.shown.clear();
        self.glows.begin();
        let blurred = |item: &DisplayItem| match item {
            DisplayItem::Op(PaintOp::Path(paint)) => paint
                .stroke
                .as_ref()
                .is_some_and(|stroke| stroke.deviation().is_some()),
            _ => false,
        };
        if !items.iter().any(blurred) {
            return;
        }
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: surface.width,
            height: surface.height,
        };
        let [right, bottom] = [surface.width, surface.height].map(|side| side as f32);
        let mut turn = None;
        walk(
            |item| {
                if let Walked::Turn(next) = item {
                    turn = next;
                } else if let Walked::Op {
                    op, area, offset, ..
                } = item
                    && let PaintOp::Path(paint) = op
                    && (damage.iter()).any(|rect| rect.intersect(area).is_some())
                {
                    let Point { x, y } = offset.point(Point::default());
                    let (right, bottom) = (right / surface.scale, bottom / surface.scale);
                    let around = match &turn {
                        None => Rect::new(-x, -y, right - x, bottom - y),
                        Some(turn) => turn.near(Some(whole), offset),
                    };
                    let glow = self.glows.draw(paint, surface.scale, around);
                    self.shown.extend(glow.map(|(rect, mask)| ShownGlow {
                        op: std::ptr::from_ref(op).addr(),
                        rect,
                        mask,
                    }));
                }
            },
            &mut self.plan.clips,
            &mut self.plan.offsets,
            items,
            surface,
            whole,
            from,
        );
    }

    /// Draws and filters the pictures of the frame's filters, as far as the damage
    /// shows them.
    #[cold]
    #[inline(never)]
    fn prepare_filters(&mut self, frame: &FrameOutput<'_>, extent: Extent) -> Filters {
        let mut filters = std::mem::take(&mut self.filters);
        let (items, scale) = (frame.list.items(), frame.scale);
        let Extent { width, height, .. } = extent;
        filters.margin = Margin::new(scale).pixels;
        filters.scopes.find(items, scale, width, height);
        let Filters { scopes, parts, .. } = &mut filters;
        scopes.parts(frame.damage, (width, height), scale, parts);
        let margin = Margin::new(scale);
        let surface = Surface {
            scale,
            width: width + 2 * margin.pixels,
            height: height + 2 * margin.pixels,
        };
        for at in 0..filters.parts.len() {
            let input = filters.parts[at].input;
            if input.area() == 0 {
                filters.pictures.push(Vec::new());
                continue;
            }
            let mut pixels = filters.take(input);
            let scope = &filters.scopes.all[at];
            let mut offset = scope.shift;
            let to_margin = |length| Point {
                x: length,
                y: length,
            };
            let turn = scope.map.and_then(|map| {
                Turn::new(map.then(Affine::translation(to_margin(margin.pixels as f32))))
            });
            if turn.is_none() {
                offset.push_place(to_margin(margin.length));
            }
            let from = From {
                first: scope.items.start,
                offset,
                turn,
                scopes: &filters.scopes.all,
                parts: &filters.parts,
                margin: 0,
            };
            let items = &items[scope.items.clone()];
            self.prepare_glows(items, &[input], surface, from);
            self.plan.build(items, surface, input, from);
            let Scratch { layers, paths } = &mut self.scratch;
            let mut canvas = Canvas {
                width: input.width,
                left: input.x,
                top: input.y,
                ..serial_canvas(
                    &mut pixels,
                    input.width,
                    surface,
                    frame,
                    &mut self.glyphs,
                    paths,
                    &self.shown,
                )
            };
            let pictures = Pictures {
                filters: &filters,
                margin: 0,
            };
            if filters.scopes.all[at].is_backdrop {
                canvas.clear(input, frame.clear_color);
            }
            replay(&mut canvas, layers, items, &self.plan, input, pictures);
            filters.finish(at, pixels);
        }
        filters
    }

    /// Repaints the damage for [`Painter::paint`], leaving the layer
    /// buffers it used in the scratch.
    fn paint_damage(
        &mut self,
        pixels: &mut [u8],
        Extent { width, height, row }: Extent,
        frame: &FrameOutput<'_>,
        format: Format,
        limit: Option<usize>,
        filters: &Filters,
    ) -> usize {
        for rect in frame.damage {
            assert!(
                inside_surface(*rect, width, height),
                "damage {rect:?} reaches outside the {width}x{height} surface, \
                 so the frame was produced for a different surface size"
            );
        }
        if pixels.is_empty() || frame.damage.is_empty() {
            return 1;
        }
        let surface = Surface {
            width,
            height,
            scale: frame.scale,
        };
        #[cfg(not(target_family = "wasm"))]
        let bands = parallel::Bands::new(surface, frame.damage, limit);
        #[cfg(not(target_family = "wasm"))]
        let parallel = bands.is_some();
        #[cfg(target_family = "wasm")]
        let parallel = {
            let _ = limit;
            false
        };
        let items = frame.list.items();
        let pictures = Pictures {
            filters,
            margin: filters.margin,
        };
        let from = From {
            scopes: &filters.scopes.all,
            parts: &filters.parts,
            margin: filters.margin,
            ..From::default()
        };
        self.prepare_glows(items, frame.damage, surface, from);
        if !parallel
            && !frame.list.has_filters()
            && let [rect] = frame.damage
            && !items.iter().any(|item| {
                matches!(
                    item,
                    DisplayItem::PushGroup(_)
                        | DisplayItem::PushTransform(_)
                        | DisplayItem::PopGroup
                        | DisplayItem::PushRoundedClip { .. }
                )
            })
        {
            let mut canvas = serial_canvas(
                pixels,
                row,
                surface,
                frame,
                &mut self.glyphs,
                &mut self.scratch.paths,
                &self.shown,
            );
            paint_single(
                &mut canvas,
                &mut self.scratch.layers,
                &mut self.plan.clips,
                &mut self.plan.offsets,
                frame,
                *rect,
                height,
            );
            format.finish(&mut canvas, *rect);
            return 1;
        }

        let whole = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        self.plan.build(items, surface, whole, from);
        #[cfg(not(target_family = "wasm"))]
        if let Some(bands) = bands
            && let Some(workers) =
                self.paint_bands(pixels, row, surface, frame, format, (bands, pictures))
        {
            return workers;
        }

        let mut canvas = serial_canvas(
            pixels,
            row,
            surface,
            frame,
            &mut self.glyphs,
            &mut self.scratch.paths,
            &self.shown,
        );
        for &rect in frame.damage {
            paint_rect(
                &mut canvas,
                &mut self.scratch.layers,
                items,
                frame.clear_color,
                &self.plan,
                rect,
                pictures,
            );
            format.finish(&mut canvas, rect);
        }
        1
    }
}

/// Borrows the cache and scratch for painting the whole surface on the caller.
fn serial_canvas<'a>(
    pixels: &'a mut [u8],
    row: u32,
    surface: Surface,
    frame: &FrameOutput<'a>,
    glyphs: &'a mut GlyphCache,
    paths: &'a mut PathScratch,
    glows: &'a [ShownGlow],
) -> Canvas<'a> {
    Canvas {
        pixels,
        width: row,
        left: 0,
        top: 0,
        surface: (surface.width, surface.height),
        scale: surface.scale,
        glyphs: GlyphMasks::Live(glyphs),
        externals: Some(frame.externals),
        paths,
        glows,
        turn: None,
    }
}

/// Acquires a transparent surface, discarding any idle buffer of a different size.
fn surface(width: u32, height: u32) -> Option<Pixmap> {
    #[cfg(not(target_family = "wasm"))]
    if let Some(pixmap) = spare::SPARE.take(width, height) {
        return Some(pixmap);
    }
    Pixmap::new(width, height)
}

#[cfg(not(target_family = "wasm"))]
impl Drop for CpuRenderer {
    fn drop(&mut self) {
        if let Some(pixmap) = self.pixmap.take() {
            spare::SPARE.offer(pixmap);
        }
    }
}

/// Moves the pixels of `copies` within a surface whose rows hold `row` pixels.
pub(crate) fn copy_moves(pixels: &mut [u8], row: u32, copies: &[PixelMove]) {
    for copy in copies {
        let PixelRect {
            x,
            y,
            width,
            height,
        } = copy.source;
        let at = |x: u32, y: u32| (y as usize * row as usize + x as usize) * 4;
        let mut copy_row = |line: u32| {
            let from = at(x, y + line);
            let to = at(
                x.wrapping_add_signed(copy.dx),
                (y + line).wrapping_add_signed(copy.dy),
            );
            pixels.copy_within(from..from + width as usize * 4, to);
        };
        if copy.dy > 0 {
            (0..height).rev().for_each(&mut copy_row);
        } else {
            (0..height).for_each(&mut copy_row);
        }
    }
}

impl CpuRenderer {
    /// Creates a renderer for a surface of `width` by `height` physical pixels.
    ///
    /// The surface starts empty. A surface with a zero extent holds no pixels,
    /// and [`CpuRenderer::width`], [`CpuRenderer::height`],
    /// [`CpuRenderer::pixels`] and [`CpuRenderer::encode_png`] then report an
    /// empty surface.
    pub fn new(width: u32, height: u32) -> CpuRenderer {
        CpuRenderer {
            pixmap: surface(width, height),
            painter: Painter::new(),
            held: None,
            drawn: Vec::new(),
        }
    }

    /// Replaces the surface with one of `width` by `height` physical pixels.
    ///
    /// The contents are undefined until the next frame that damages the whole
    /// surface, so callers resize only when they also force a full repaint.
    /// The glyph cache survives a resize, because a mask depends on the glyph
    /// and its size but not on the surface.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.pixmap = surface(width, height);
        self.held = None;
    }

    /// Repaints the damaged rectangles of `frame` into the surface.
    ///
    /// Each rectangle of [`FrameOutput::damage`] is rendered separately, so the
    /// pixels outside every rectangle keep the value the previous frame left
    /// them with. The damage already covers everything that changed, so
    /// rendering it produces the same surface a full repaint of the frame would.
    ///
    /// Only the damage is read. [`FrameOutput::full`] does not clear the
    /// surface by itself, and a full frame from the app already damages the
    /// whole surface.
    ///
    /// # Panics
    ///
    /// Panics when a damaged rectangle reaches outside the renderer's surface,
    /// which means the frame was produced for a surface of a different size.
    /// That is a broken invariant of the caller, not input from outside the
    /// library.
    pub fn render(&mut self, frame: &FrameOutput<'_>) {
        self.render_internal(frame, None);
    }

    /// Draws `frame` like [`CpuRenderer::render`], and moves pixels that the
    /// surface already holds where the frame [scrolls](smudge_core::paint::DisplayList::moves).
    ///
    /// The renderer keeps the key of the frame that its surface holds. Where the
    /// key of `frame` follows it, the surface ends up as a full repaint would
    /// leave it. Where it does not, because a frame was never drawn or the output
    /// has no key, the whole surface is drawn again. A frame without damage
    /// draws nothing.
    ///
    /// # Panics
    ///
    /// Panics as [`CpuRenderer::render`] does.
    pub fn render_moved(&mut self, frame: &FrameOutput<'_>) {
        let (width, height) = (self.width(), self.height());
        let fits = |rect: PixelRect| inside_surface(rect, width, height);
        if let Some(moves) = frame.moves_from(self.held)
            && frame.damage.iter().all(|rect| fits(*rect))
        {
            let pixels = self.pixmap.as_mut().map_or(&mut [][..], Pixmap::data_mut);
            copy_moves(pixels, width, &moves.copies);
            let raster = FrameOutput {
                damage: &moves.raster,
                ..*frame
            };
            self.render_internal(&raster, None);
            self.held = Some(moves.to);
            return;
        }
        let next = match (self.held, frame.key()) {
            (Some(held), Some(key)) => key == held || key.follows(held),
            _ => false,
        };
        let held = if frame.damage.is_empty() {
            self.held
        } else {
            frame.key()
        };
        if next || frame.damage.is_empty() {
            self.render(frame);
        } else {
            let whole = PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            };
            self.render(&FrameOutput {
                damage: &[whole],
                ..*frame
            });
        }
        self.held = held;
    }

    /// Returns the key of the frame that the surface holds, when it is known.
    #[doc(hidden)]
    pub fn held(&self) -> Option<FrameKey> {
        self.held
    }

    /// Returns the rectangles that the last frame drew, without what it moved.
    #[doc(hidden)]
    pub fn drawn(&self) -> &[PixelRect] {
        &self.drawn
    }

    /// Repaints with an explicit worker limit and returns the number of paint
    /// threads used, including the caller. A limit below two forces serial
    /// drawing. Limits above four are capped at four. Damage and ordering
    /// constraints still apply, and WebAssembly always returns one.
    ///
    /// This testing and benchmarking entry point does not query available
    /// parallelism. Use [`Self::render`] for automatic selection.
    ///
    /// # Panics
    ///
    /// Panics if the damage reaches outside the surface, as in [`Self::render`].
    #[doc(hidden)]
    pub fn render_with_workers(&mut self, frame: &FrameOutput<'_>, limit: usize) -> usize {
        self.render_internal(frame, Some(limit))
    }

    /// Repaints the surface with automatic or explicit worker selection.
    ///
    /// On the web only [`CpuRenderer::render_moved`] keeps the key of the frame,
    /// because the window there needs none and would load the code for it.
    fn render_internal(&mut self, frame: &FrameOutput<'_>, limit: Option<usize>) -> usize {
        let (width, height) = (self.width(), self.height());
        let pixels = self.pixmap.as_mut().map_or(&mut [][..], Pixmap::data_mut);
        let threads = self.painter.paint(
            pixels,
            Extent::packed(width, height),
            frame,
            Format::Rgba,
            limit,
        );
        self.drawn.clear();
        self.drawn.extend_from_slice(frame.damage);
        if cfg!(target_arch = "wasm32") {
            self.held = None;
        } else if !frame.damage.is_empty() {
            let whole = PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            };
            let all = frame.damage.contains(&whole);
            self.held = frame.key().filter(|key| {
                all || self
                    .held
                    .is_some_and(|held| *key == held || key.follows(held))
            });
        }
        threads
    }

    /// Returns the surface width in physical pixels.
    pub fn width(&self) -> u32 {
        self.pixmap.as_ref().map_or(0, Pixmap::width)
    }

    /// Returns the surface height in physical pixels.
    pub fn height(&self) -> u32 {
        self.pixmap.as_ref().map_or(0, Pixmap::height)
    }

    /// Returns the surface as premultiplied RGBA8 pixels, row-major with no
    /// padding between rows.
    ///
    /// The slice is empty when the surface has no pixel.
    pub fn pixels(&self) -> &[u8] {
        self.pixmap.as_ref().map_or(&[], Pixmap::data)
    }

    /// Encodes the surface as a PNG image.
    ///
    /// The result is empty when the surface has no pixel, because an image
    /// cannot have a zero extent.
    ///
    /// # Panics
    ///
    /// Panics when the PNG encoder fails. Encoding into memory cannot fail, so
    /// this reports a broken invariant of the encoder rather than anything a
    /// caller can provoke.
    pub fn encode_png(&self) -> Vec<u8> {
        let Some(pixmap) = &self.pixmap else {
            return Vec::new();
        };
        pixmap
            .encode_png()
            .expect("encoding a surface into memory cannot fail")
    }
}

/// Returns `true` when every pixel of `rect` lies inside a surface of `width`
/// by `height` pixels.
pub(crate) fn inside_surface(rect: PixelRect, width: u32, height: u32) -> bool {
    let right = u64::from(rect.x) + u64::from(rect.width);
    let bottom = u64::from(rect.y) + u64::from(rect.height);
    right <= u64::from(width) && bottom <= u64::from(height)
}

/// Clears `rect`, unless the first operation hides it all, and repaints every
/// planned operation that reaches into it,
/// drawing each group into a layer of `layers` over the part of the group
/// inside `rect` and blending it at the group's opacity, and each clip with
/// partly covered pixels through its clip shape's coverage.
fn paint_rect(
    canvas: &mut Canvas<'_>,
    layers: &mut Layers,
    items: &[DisplayItem],
    clear: Color,
    plan: &RasterPlan,
    rect: PixelRect,
    pictures: Pictures<'_>,
) {
    if !hides(items, canvas.scale, rect) {
        canvas.clear(rect, clear);
    }
    replay(canvas, layers, items, plan, rect, pictures);
}

/// Draws every planned operation that reaches into `rect` over what is there.
fn replay(
    canvas: &mut Canvas<'_>,
    layers: &mut Layers,
    items: &[DisplayItem],
    plan: &RasterPlan,
    rect: PixelRect,
    pictures: Pictures<'_>,
) {
    canvas.turn = None;
    for step in plan.steps() {
        match *step {
            Step::Op(planned) => {
                if let Some(part) = planned.area.intersect(rect) {
                    let DisplayItem::Op(op) = &items[planned.index] else {
                        unreachable!("a planned index is an operation item");
                    };
                    layers.draw(canvas, op, part, planned.offset);
                }
            }
            Step::Open { opacity, extent } => {
                layers.open(extent.and_then(|extent| extent.intersect(rect)), opacity);
            }
            Step::Coverage { clip, extent } => {
                layers.open_coverage(
                    &plan.coverage()[clip],
                    extent.and_then(|extent| extent.intersect(rect)),
                );
            }
            Step::Turn(turn) => canvas.turn = plan.turn(turn),
            Step::Picture { scope, area } => {
                if let Some(part) = area.intersect(rect) {
                    let (pixels, region) = pictures.get(scope);
                    layers.picture(canvas, pixels, region, part);
                }
            }
            Step::Cut { cut, extent } => {
                let extent = extent.and_then(|extent| extent.intersect(rect));
                layers.open_cut(&plan.cuts()[cut], extent);
            }
            Step::Close => layers.close(canvas),
        }
    }
}

/// Clears `rect`, unless the first operation hides it all, and repaints every
/// operation that reaches into it, walking
/// the display list once with `rect` as the clip it repaints.
///
/// A clip whose pixels need coverage opens a layer of `layers` for the
/// operations inside it, and a walk of a list that leaves such a clip open
/// hands over no close for it, so the layers still open at the end are
/// closed here.
fn paint_single(
    canvas: &mut Canvas<'_>,
    layers: &mut Layers,
    clips: &mut Vec<(Option<PixelRect>, bool)>,
    offsets: &mut Vec<Shift>,
    frame: &FrameOutput<'_>,
    rect: PixelRect,
    height: u32,
) {
    let width = canvas.surface.0;
    let scale = frame.scale;
    let items = frame.list.items();
    if !hides(items, scale, rect) {
        canvas.clear(rect, frame.clear_color);
    }
    let mut depth = 0usize;
    walk(
        |item| match item {
            Walked::Op {
                op, area, offset, ..
            } => layers.draw(canvas, op, area, offset),
            Walked::Coverage(clip) => {
                depth += 1;
                layers.open_coverage(&clip, Some(rect));
            }
            Walked::Close => {
                depth -= 1;
                layers.close(canvas);
            }
            Walked::Open(_) | Walked::Turn(_) | Walked::Cut(_) | Walked::Picture { .. } => {}
        },
        clips,
        offsets,
        items,
        Surface {
            scale,
            width,
            height,
        },
        rect,
        From::default(),
    );
    for _ in 0..depth {
        layers.close(canvas);
    }
}

impl Renderer for CpuRenderer {
    fn render(&mut self, frame: &FrameOutput<'_>) {
        CpuRenderer::render(self, frame);
    }
}

#[cfg(test)]
#[path = "renderer_tests.rs"]
mod tests;
