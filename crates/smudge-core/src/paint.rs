//! Paint operations and the display list that renderers replay.
//!
//! Widgets emit [`PaintOp`]s in paint coordinates: logical window
//! coordinates with the scroll offsets of the enclosing scroll views left
//! out, so that scrolling moves existing operations instead of rebuilding
//! them (see [`crate::widget::Widget::paint`]). Outside a scrolled subtree
//! and outside the rows of a pinning column the two coincide. Y grows downwards and the origin is the top left of the
//! window. The frame collects the operations into one [`DisplayList`] in
//! paint order, and both renderers replay that list.
//!
//! A display list may carry [`DisplayItem::PushOffset`] scopes. Items inside a
//! scope are drawn translated by the offset, so a scrolled subtree can keep
//! its operations in its own coordinates while the window scrolls. A renderer
//! that replays a list must honor them. A [`DisplayItem::PushPlace`] scope
//! translates its items too, for a row whose own coordinates start at its top.
//!
//! A renderer skips items whose bounds miss the damaged area, so
//! [`PaintOp::bounds`] must cover every pixel an operation can change.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::app::FrameOutput;
use crate::brush::Brush;
use crate::filter::Filter;
use crate::geometry::{Color, Corners, PixelRect, Point, Rect};
use crate::moves;
use crate::style::Edges;
use crate::transform::Affine;
use crate::tree::WidgetId;

/// The bytes of one font file, shared by every glyph run that uses it.
///
/// Glyph runs carry the font as plain bytes so that paint operations never
/// depend on a particular shaping library. `id` identifies the data uniquely
/// for the lifetime of the process, which renderers use as a glyph cache key
/// without hashing the bytes. `index` selects one face inside a font file that
/// holds several.
#[derive(Clone)]
pub struct FontBlob {
    /// The unique identifier of the font data within this process.
    pub id: u64,
    /// The bytes of the font file.
    pub data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// The face to use when the file holds a collection of fonts.
    pub index: u32,
}

impl PartialEq for FontBlob {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.index == other.index
    }
}

impl std::fmt::Debug for FontBlob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontBlob")
            .field("id", &self.id)
            .field("index", &self.index)
            .field("len", &self.data.as_ref().as_ref().len())
            .finish()
    }
}

/// One glyph of a [`GlyphRun`], positioned from the origin that the run is
/// drawn at.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// The glyph identifier inside the run's font, as shaping produced it.
    pub id: u32,
    /// Horizontal position of the glyph's baseline origin.
    pub x: f32,
    /// Vertical position of the glyph's baseline origin.
    pub y: f32,
}

/// A shaped run of glyphs that all use one font and size.
///
/// The run says neither where it is drawn nor in which color, which
/// [`PaintOp::Glyphs`] does, so a text that moves or changes its color keeps
/// its runs. Glyph positions count from the origin of that operation, with
/// each glyph's `x` and `y` at its baseline origin. A renderer
/// rasterizes each glyph separately and blits it in the operation's color, or
/// in the colors of its font's color tables for a color glyph, so nothing else
/// about the text, such as clusters or line breaking, travels with the run.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    /// The font the glyph identifiers refer to.
    pub font: FontBlob,
    /// The font size in logical pixels.
    pub size: f32,
    /// The glyphs of the run, in paint order.
    pub glyphs: Vec<PositionedGlyph>,
    /// How far each glyph's outline is pushed outward, in logical pixels, to
    /// draw it heavier than its face, or zero to draw it as the face has it.
    ///
    /// Text carries it when it asks for a weight more than 200 above the
    /// weight of the face it got, and that face has no weight axis. A
    /// renderer widens each outline by this much on every side, with mitered
    /// corners reaching no more than [`EMBOLDEN_MITER_LIMIT`] times this
    /// distance past it, within the limits [`GlyphRun::synthesis`] sets.
    /// Color glyphs are not widened.
    pub embolden: f32,
    /// The slant of each glyph, in degrees, or zero to draw it upright.
    ///
    /// Text carries it when it asks for an italic or oblique style that no
    /// face of its family has. A positive angle leans the top of each glyph
    /// toward the right, shearing it about its baseline origin, within the
    /// limits [`GlyphRun::synthesis`] sets. Color glyphs are slanted too.
    pub skew: f32,
    /// The instance of a variable font the run draws at: one normalized
    /// coordinate per variation axis of the face, in the face's axis order,
    /// as the bits of a 2.14 fixed-point number from -1.0 to 1.0. Empty, or
    /// all zero, draws the face's default instance, as does a face with no
    /// variation axes.
    ///
    /// Text fills it in when it asks for a weight or an italic that a
    /// variable face reaches through its axes.
    pub coords: Vec<i16>,
    /// The rectangle, from the origin that the run is drawn at, that covers
    /// the ink of every glyph, emboldened and slanted, plus one logical pixel
    /// on every side for anti-aliasing.
    ///
    /// A renderer may rely on it as the area the run can change: ink outside
    /// it is not guaranteed to be drawn.
    pub ink_bounds: Rect,
}

/// Compares the fields. A run equals itself without a look at its glyphs, so
/// comparing operations that share their runs is cheap.
impl PartialEq for GlyphRun {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
            || (self.font == other.font
                && self.size == other.size
                && self.embolden == other.embolden
                && self.skew == other.skew
                && self.ink_bounds == other.ink_bounds
                && self.coords == other.coords
                && self.glyphs == other.glyphs)
    }
}

/// How far a mitered corner of an emboldened outline may reach past the
/// outline, as a multiple of [`GlyphRun::embolden`]. A sharper corner is
/// cut off.
pub const EMBOLDEN_MITER_LIMIT: f32 = 4.0;

/// The largest embolden a renderer draws, as a share of the font size.
pub const MAX_EMBOLDEN_SHARE: f32 = 1.0 / 12.0;

/// The largest embolden a renderer draws at any size, in logical pixels.
pub const MAX_EMBOLDEN: f32 = 32.0;

/// The steepest slant a renderer draws, in degrees either way.
pub const MAX_SKEW: f32 = 45.0;

impl GlyphRun {
    /// Returns the embolden and the slant a renderer draws the run with:
    /// [`GlyphRun::embolden`] held to at most [`MAX_EMBOLDEN_SHARE`] of the
    /// size and at most [`MAX_EMBOLDEN`], and [`GlyphRun::skew`] held to
    /// [`MAX_SKEW`] either way. An embolden that is negative or not finite,
    /// or a slant that is not finite, is zero.
    ///
    /// Text asks for more only above 1536 logical pixels, where its embolden
    /// is drawn at the cap. The limits bound what a run built by hand can
    /// cost a renderer, and keep the renderers drawing it alike.
    pub fn synthesis(&self) -> (f32, f32) {
        let largest = if self.size.is_finite() && self.size > 0.0 {
            (self.size * MAX_EMBOLDEN_SHARE).min(MAX_EMBOLDEN)
        } else {
            0.0
        };
        let embolden = if self.embolden.is_finite() {
            self.embolden.clamp(0.0, largest)
        } else {
            0.0
        };
        let skew = if self.skew.is_finite() {
            self.skew.clamp(-MAX_SKEW, MAX_SKEW)
        } else {
            0.0
        };
        (embolden, skew)
    }
}

/// A single drawing operation in paint coordinates, which leave out the
/// scroll offsets of enclosing views (see [`crate::widget::Widget::paint`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PaintOp {
    /// A filled rectangle with optional rounded corners.
    FillRect {
        /// Area the fill covers.
        rect: Rect,
        /// Corner radii of the filled shape.
        radius: Corners,
        /// What fills the shape. A gradient lies in the same coordinates.
        brush: Brush,
    },
    /// A Gaussian-blurred rounded rectangle, drawn beneath its caster.
    Shadow {
        /// The rectangle before blur, with offset and spread already applied.
        rect: Rect,
        /// One corner radius, clamped to zero and half the shorter side.
        radius: f32,
        /// The blur radius in logical pixels, twice the Gaussian standard
        /// deviation. Negative or nonfinite values draw without blur.
        blur: f32,
        /// Straight-alpha sRGB shadow color.
        color: Color,
    },
    /// A Gaussian-blurred shadow that the edge of a rounded rectangle casts
    /// into it. It covers all of `rect` but a blurred `hole`.
    InnerShadow {
        /// The area the shadow lies in, which it never leaves.
        rect: Rect,
        /// Corner radii of that area.
        radius: Corners,
        /// The rectangle that stays free before blur, with offset and spread
        /// already applied. An empty one leaves the whole area covered.
        hole: Rect,
        /// The corner radius of the hole, clamped to zero and half its shorter
        /// side.
        hole_radius: f32,
        /// The blur radius in logical pixels, as in [`PaintOp::Shadow`].
        blur: f32,
        /// Straight-alpha sRGB shadow color.
        color: Color,
    },
    /// A border drawn inside `rect`, so it never extends past the rectangle.
    StrokeRect {
        /// Outer edge of the border.
        rect: Rect,
        /// Corner radii of the border.
        radius: Corners,
        /// Border thickness in logical pixels, measured inwards from the edge
        /// of `rect`.
        width: f32,
        /// What the border is painted with. A gradient lies in the same
        /// coordinates.
        brush: Brush,
    },
    /// A border drawn inside `rect` with a width of its own on each side, so
    /// it never extends past the rectangle.
    ///
    /// The inner edge lies each side's width inside `rect`. Each inner
    /// corner is a quarter ellipse centered where the outer corner's circle
    /// is centered: its horizontal radius is the outer radius less the width
    /// of the side beside it, its vertical radius the outer radius less the
    /// width of the side above or below it, and it is square when either
    /// comes to zero or less. Four equal sides give quarter circles. Where a
    /// side is so wide that a corner's curve reaches past the inner side
    /// across from it, the curve stops there. The border never draws outside
    /// `rect`'s rounded outline. A side whose width is zero, negative or not
    /// finite draws nothing along it.
    StrokeSides {
        /// Outer edge of the border.
        rect: Rect,
        /// Corner radii of the border's outer edge.
        radius: Corners,
        /// The thickness of each side in logical pixels, measured inwards
        /// from that side of `rect`.
        widths: Edges<f32>,
        /// What the border is painted with. A gradient lies in the same
        /// coordinates.
        brush: Brush,
    },
    /// A shaped run of glyphs, painted in one font, size and brush.
    Glyphs {
        /// Where the run's glyph positions and its ink bounds count from.
        origin: Point,
        /// What the glyphs are painted with. A gradient lies in the same
        /// coordinates as `origin`, so it runs on from one run to the next.
        ///
        /// A color glyph, such as an emoji, keeps its font's own colors and
        /// uses this one only where the font paints in the text color, alpha
        /// included. Its other parts are not faded by this color's alpha. Of a
        /// gradient it takes [`Brush::stand_in`].
        brush: Brush,
        /// The glyphs, shared so that a frame in which only the place or the
        /// color of a text changed copies none of them.
        run: Arc<GlyphRun>,
    },
    /// A premultiplied RGBA image stretched over a rounded rectangle.
    Image {
        /// Area the image stretches over.
        rect: Rect,
        /// Corner radii of the rounded rectangle the image clips to.
        radius: Corners,
        /// The pixels to draw, shared with the element that shows them.
        image: crate::image::Image,
        /// Replaces the image's RGB with this straight-alpha sRGB color.
        /// The sampled image alpha multiplies the tint alpha. `None` keeps
        /// the image's own colors.
        tint: Option<Color>,
    },
    /// A path filled, stroked, or both, as its paint says.
    Path(Arc<crate::path::PathPaint>),
    /// Content the app draws itself, stretched over a rounded rectangle: a
    /// texture the GPU renderer has the app draw, or the image the app
    /// draws on the CPU for the CPU renderer.
    External {
        /// The rectangle the content covers.
        rect: Rect,
        /// The radius of each corner the content is rounded by.
        radius: Corners,
        /// The registration to look up in the frame's [`ExternalTable`].
        id: ExternalId,
    },
}

/// Content an app draws itself rather than through paint operations.
///
/// It stays in the frame's [`ExternalTable`] so the calling thread can draw
/// it without requiring the source to be thread-safe. [`PaintOp::External`]
/// carries only the registration ID.
///
/// A renderer that can draw the content through `source` does, and draws
/// it again whenever `generation` changes. Any other draws `fallback`, the
/// image the app keeps up on the CPU, or nothing without one.
#[non_exhaustive]
pub struct External {
    /// Tells the content apart from every other, for as long as it lives.
    pub id: u64,
    /// Changes whenever the content needs drawing again.
    pub generation: u64,
    /// The image a renderer that cannot draw `source` shows.
    pub fallback: Option<crate::image::Image>,
    /// What a renderer that understands it draws the content with, which
    /// that renderer recognizes by its type.
    pub source: Option<Rc<dyn std::any::Any>>,
}

impl External {
    /// Creates content `id`, at `generation`, drawn by `source` where a
    /// renderer understands it and as `fallback` elsewhere.
    pub fn new(
        id: u64,
        generation: u64,
        fallback: Option<crate::image::Image>,
        source: Option<Rc<dyn std::any::Any>>,
    ) -> External {
        External {
            id,
            generation,
            fallback,
            source,
        }
    }
}

impl PartialEq for External {
    /// Two contents are equal when they are the same content at the same
    /// generation, with the same fallback image.
    fn eq(&self, other: &External) -> bool {
        self.id == other.id
            && self.generation == other.generation
            && self.fallback.as_ref().map(crate::image::Image::id)
                == other.fallback.as_ref().map(crate::image::Image::id)
    }
}

impl std::fmt::Debug for External {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("External")
            .field("id", &self.id)
            .field("generation", &self.generation)
            .field(
                "fallback",
                &self.fallback.as_ref().map(crate::image::Image::id),
            )
            .field("source", &self.source.is_some())
            .finish()
    }
}

/// Identifies one registration of [`External`] content in an [`ExternalTable`].
///
/// Separate registrations get different IDs even when they share the same
/// [`External::id`]. Use the content ID, not this registration ID, to cache
/// the renderer's resources for the content across repaints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExternalId(u64);

static NEXT_EXTERNAL_ID: AtomicU64 = AtomicU64::new(1);

/// The external content needed to replay a display list on the calling thread.
///
/// Cloning the table preserves its registrations and shares their content.
/// Keep the table or its clone with the corresponding display list when
/// retaining a frame for later replay.
#[derive(Clone, Debug, Default)]
pub struct ExternalTable {
    /// The number of the last change among those of all tables, so two tables
    /// share it only when they hold the same.
    stamp: u64,
    entries: HashMap<ExternalId, Rc<External>>,
    by_widget: HashMap<WidgetId, Vec<ExternalId>>,
}

impl ExternalTable {
    /// Returns the content registered under `id`, or `None` if it is absent.
    /// A renderer skips operations whose registrations are missing.
    pub fn get(&self, id: ExternalId) -> Option<&External> {
        self.entries.get(&id).map(Rc::as_ref)
    }

    /// Registers content for a hand-built frame and returns its new ID.
    ///
    /// A widget instead registers through
    /// [`PaintCx::register_external`](crate::widget::PaintCx::register_external).
    ///
    /// # Examples
    ///
    /// ```
    /// use std::rc::Rc;
    /// use smudge_core::geometry::{Corners, Rect};
    /// use smudge_core::paint::{DisplayList, External, ExternalTable, PaintOp};
    ///
    /// let mut externals = ExternalTable::default();
    /// let id = externals.insert(Rc::new(External::new(1, 0, None, None)));
    /// let mut list = DisplayList::new();
    /// list.push_op(PaintOp::External {
    ///     rect: Rect::new(0.0, 0.0, 8.0, 8.0),
    ///     radius: Corners::ZERO,
    ///     id,
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// Panics if the process has exhausted its 64-bit registration IDs.
    pub fn insert(&mut self, content: Rc<External>) -> ExternalId {
        let mut raw = NEXT_EXTERNAL_ID.load(Ordering::Relaxed);
        let id = loop {
            let next = raw
                .checked_add(1)
                .expect("external registration IDs have not been exhausted");
            match NEXT_EXTERNAL_ID.compare_exchange_weak(
                raw,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break ExternalId(raw),
                Err(current) => raw = current,
            }
        };
        self.entries.insert(id, content);
        self.changes();
        id
    }

    /// Notes that the table changes.
    fn changes(&mut self) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        self.stamp = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    }

    /// Ties the new registration to the paint that produced it.
    pub(crate) fn insert_for_widget(
        &mut self,
        owner: WidgetId,
        content: Rc<External>,
    ) -> ExternalId {
        let id = self.insert(content);
        self.by_widget.entry(owner).or_default().push(id);
        id
    }

    /// Clears the last paint's registrations and keeps their index capacity.
    pub(crate) fn repaint_widget(&mut self, owner: WidgetId) {
        if let Some(ids) = self.by_widget.get_mut(&owner) {
            for id in ids.drain(..) {
                self.entries.remove(&id);
            }
            self.changes();
        }
    }

    /// Releases the registrations of an unmounted widget and its index.
    pub(crate) fn remove_widget(&mut self, owner: WidgetId) {
        if let Some(ids) = self.by_widget.remove(&owner) {
            for id in ids {
                self.entries.remove(&id);
            }
            self.changes();
        }
    }
}

impl PaintOp {
    /// Returns the rectangle in the operation's paint coordinates that this
    /// operation can change.
    ///
    /// The bounds cover the whole operation, including a stroke, which is drawn
    /// inside its rectangle. Anti-aliasing can shade pixels the edge passes
    /// through, which is why damage converts these bounds to physical pixels by
    /// rounding outwards rather than to the nearest pixel.
    pub fn bounds(&self) -> Rect {
        match self {
            PaintOp::FillRect { rect, .. }
            | PaintOp::StrokeRect { rect, .. }
            | PaintOp::StrokeSides { rect, .. }
            | PaintOp::InnerShadow { rect, .. } => *rect,
            PaintOp::Shadow { rect, blur, .. } => {
                if rect.is_empty() {
                    return Rect::default();
                }
                let reach = if blur.is_finite() && *blur > 0.0 {
                    *blur * 1.5
                } else {
                    0.0
                };
                Rect::new(
                    (rect.x0 - reach).floor(),
                    (rect.y0 - reach).floor(),
                    (rect.x1 + reach).ceil(),
                    (rect.y1 + reach).ceil(),
                )
            }
            PaintOp::Glyphs { origin, run, .. } => run.ink_bounds.translated(*origin),
            PaintOp::Image { rect, .. } => *rect,
            PaintOp::Path(paint) => paint.bounds(),
            PaintOp::External { rect, .. } => *rect,
        }
    }
}

/// One entry in a [`DisplayList`].
///
/// More kinds of items may come in later releases, so a renderer matches it
/// with a wildcard arm.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum DisplayItem {
    /// A drawing operation.
    Op(PaintOp),
    /// Clips every following item to this rectangle until the matching
    /// [`DisplayItem::PopClip`].
    PushClip(Rect),
    /// Clips every following item to this rectangle with rounded corners
    /// until the matching [`DisplayItem::PopClip`].
    ///
    /// It nests with clips, offsets and groups exactly as
    /// [`DisplayItem::PushClip`] does. Each radius is clamped to half the
    /// shorter side of the rectangle, and a clip whose radii are all zero
    /// clips like a plain rectangle.
    PushRoundedClip {
        /// The rectangle, in the coordinates of the open offset scope.
        rect: Rect,
        /// The radius of each corner, in logical pixels.
        radii: Corners,
    },
    /// Restores the clip that was active before the matching
    /// [`DisplayItem::PushClip`] or [`DisplayItem::PushRoundedClip`].
    PopClip,
    /// Draws every following item translated by this offset until the
    /// matching [`DisplayItem::PopOffset`].
    ///
    /// Offsets nest with clips and with each other: an item's window position
    /// is its own position plus the sum of the open offsets. Clips pushed
    /// inside an offset scope hold their rectangle in the scope's coordinates,
    /// so translating the scope moves the clip with the items it cuts.
    PushOffset(Point),
    /// Restores the offset that was active before the matching
    /// [`DisplayItem::PushOffset`].
    PopOffset,
    /// Draws every following item relative to this place, in whole logical
    /// pixels, until the matching [`DisplayItem::PopPlace`].
    ///
    /// Places nest with everything that offsets nest with, and an item's
    /// window position is its own position plus the sum of the open places and
    /// offsets. They differ in what a renderer may do. An offset is how far
    /// content is scrolled, and a renderer may round the sum of the offsets to
    /// whole physical pixels to keep shapes and text together while they move.
    /// A place is where the layout put a row that paints in coordinates of its
    /// own. It is added as it is, because two rows that touch would part or
    /// overlap if each were rounded for itself.
    PushPlace(Point),
    /// Restores the place that was active before the matching
    /// [`DisplayItem::PushPlace`].
    PopPlace,
    /// Draws every following item, until the matching
    /// [`DisplayItem::PopGroup`], as one group, which is then blended over
    /// what lies below at this opacity, between 0.0 and 1.0.
    ///
    /// The items of a group cover each other as usual, and only the result
    /// shows through at the group's opacity. Groups nest with clips, offsets
    /// and each other.
    PushGroup(f32),
    /// Blends the group the matching [`DisplayItem::PushGroup`] opened.
    PopGroup,
    /// Turns, scales, skews and moves every following item until the matching
    /// [`DisplayItem::PopTransform`].
    ///
    /// The map leads from the coordinates inside of the scope to those that
    /// surround it, where the open places and offsets apply to its result. It
    /// nests with everything else, and the places, offsets and clips pushed
    /// inside of the scope are turned with the items. A renderer draws what is
    /// upright and sharp without it as smooth edges, and draws nothing under a
    /// map without an [inverse](Affine::inverse).
    PushTransform(Affine),
    /// Restores the coordinates that were active before the matching
    /// [`DisplayItem::PushTransform`].
    PopTransform,
    /// Draws every following item, until the matching
    /// [`DisplayItem::PopFilter`], as one picture, which is then changed by this
    /// filter and drawn over what lies below.
    ///
    /// A blur reaches past what the items draw. The clips that are open around
    /// the scope cut the finished picture, and not what is drawn inside, so
    /// what lies outside of a clip or of the surface blurs into it. The blur
    /// grows with the transforms around the scope, by their average where they
    /// stretch one side more than the other. The scope nests with everything
    /// else.
    PushFilter(Filter),
    /// Filters and draws the picture that the matching
    /// [`DisplayItem::PushFilter`] opened.
    PopFilter,
    /// Draws everything that the items before this one drew, changed by this
    /// filter, over the pixels that the open clips leave.
    ///
    /// A group that is still open counts as finished here. At the sides of the
    /// surface the picture goes on with its last pixels. The item draws nothing
    /// inside of a [`DisplayItem::PushFilter`] scope.
    Backdrop(Filter),
    /// Says that the next `len` items draw the same as in every other list of
    /// this surface that has them under the same `id` and `version`.
    ///
    /// Another surface, or another [`App`](crate::app::App) in the same place,
    /// can use the same numbers for something else. A renderer therefore keeps
    /// what it made of the items for one surface, and lets it go with that.
    ///
    /// It draws nothing, so a renderer that keeps nothing passes over it. One
    /// that keeps what it made of the items can use it again, moved by the
    /// open places and offsets. What it makes of them can also depend on the
    /// scale and the clips around them, which the version leaves out.
    ///
    /// The items open and close their own scopes. They hold no other piece and
    /// no [`PaintOp::External`], whose content changes without a new version.
    /// The core writes pieces only after
    /// [`App::mark_pieces`](crate::app::App::mark_pieces).
    Piece {
        /// The node whose subtree the items draw.
        id: WidgetId,
        /// Differs whenever the items of `id` do.
        version: u64,
        /// How many items belong to it.
        len: usize,
    },
}

/// How far the open places and offsets of a display list move an item.
///
/// A renderer adds what every scope pushes and asks this for the window
/// position of each coordinate, so an edge that two rows share lands on one
/// spot, whichever of them draws it. The sums are taken in `f64` and only their
/// result is narrowed, because the place of a far row and the scroll that
/// brings it into view are both large and cancel each other.
///
/// ```
/// use smudge_core::geometry::{Point, Rect};
/// use smudge_core::paint::Shift;
///
/// let mut shift = Shift::default();
/// shift.push_offset(Point { x: 0.0, y: -30.0 });
/// shift.push_place(Point { x: 0.0, y: 40.0 });
/// let row = Rect::new(0.0, 0.0, 8.0, 5.0);
/// assert_eq!(shift.rect(row), Rect::new(0.0, 10.0, 8.0, 15.0));
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Shift {
    /// The sum of the open places, in logical pixels.
    pub place: Point,
    /// The sum of the open offsets, in logical pixels.
    pub offset: Point,
}

impl Shift {
    /// Adds the place of a [`DisplayItem::PushPlace`].
    pub fn push_place(&mut self, place: Point) {
        self.place.x += place.x;
        self.place.y += place.y;
    }

    /// Adds the offset of a [`DisplayItem::PushOffset`].
    pub fn push_offset(&mut self, offset: Point) {
        self.offset.x += offset.x;
        self.offset.y += offset.y;
    }

    /// Returns the logical window position of `point`.
    pub fn point(self, point: Point) -> Point {
        let moved = |at: f32, place: f32, offset: f32| {
            (f64::from(at) + f64::from(place) + f64::from(offset)) as f32
        };
        Point {
            x: moved(point.x, self.place.x, self.offset.x),
            y: moved(point.y, self.place.y, self.offset.y),
        }
    }

    /// Returns `rect` in logical window coordinates.
    pub fn rect(self, rect: Rect) -> Rect {
        let start = self.point(Point {
            x: rect.x0,
            y: rect.y0,
        });
        let end = self.point(Point {
            x: rect.x1,
            y: rect.y1,
        });
        Rect::new(start.x, start.y, end.x, end.y)
    }

    /// Returns the window position of `point` in physical pixels, from the left
    /// and from the top, for what is then rounded to one, such as the origin of a
    /// glyph.
    ///
    /// The scroll is scaled by itself, and one that is the nearest length to a
    /// whole number of pixels counts as that number. So content that scrolls by
    /// whole physical pixels keeps the fraction of a pixel that it lies at, which
    /// the wide result holds exactly.
    pub fn pixels(self, point: Point, scale: f32) -> [f64; 2] {
        let moved = |at: f32, place: f32, offset: f32| {
            let at = scaled(f64::from(at) + f64::from(place), scale);
            let pixels = scaled(f64::from(offset), scale);
            let whole = pixels.round();
            let meant = (whole / f64::from(scale)) as f32 == offset;
            at + if meant { whole } else { pixels }
        };
        [
            moved(point.x, self.place.x, self.offset.x),
            moved(point.y, self.place.y, self.offset.y),
        ]
    }
}

/// Returns `length` in physical pixels.
///
/// A length and a scale are rarely exact in `f32`, and their product misses
/// the whole or half pixel it stands for until it is rounded to `f32` as well.
/// Far from zero the steps of `f32` are too wide for that, and the product
/// stays as it is.
fn scaled(length: f64, scale: f32) -> f64 {
    let pixels = length * f64::from(scale);
    if pixels.abs() < f64::from(1 << 20) {
        f64::from(pixels as f32)
    } else {
        pixels
    }
}

/// A flat list of display items in paint order, ready for a renderer to replay.
///
/// The list is rebuilt from the widget tree whenever a node paints. Clips are
/// nested, so every [`DisplayItem::PushClip`] needs a later
/// [`DisplayItem::PopClip`], which [`DisplayList::finish`] checks in debug
/// builds. Offsets nest the same way with [`DisplayItem::PushOffset`] and
/// [`DisplayItem::PopOffset`], places with [`DisplayItem::PushPlace`] and
/// [`DisplayItem::PopPlace`], and transforms with
/// [`DisplayItem::PushTransform`] and [`DisplayItem::PopTransform`].
///
/// Two lists are equal when their items are.
#[derive(Clone, Default)]
pub struct DisplayList {
    items: Vec<DisplayItem>,
    /// The frame of an app that the items are, until one of them changes.
    record: Record,
    /// Where each node that is scrolled starts to offset its content.
    scopes: Vec<(WidgetId, usize)>,
    /// Whether an item filters.
    filters: bool,
    /// Whether one filters what lies behind it.
    backdrops: bool,
}

impl PartialEq for DisplayList {
    fn eq(&self, other: &DisplayList) -> bool {
        self.items == other.items
    }
}

impl std::fmt::Debug for DisplayList {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DisplayList")
            .field("items", &self.items)
            .finish()
    }
}

/// Names one frame among all that a window or another surface of an app drew.
///
/// A target, such as a window buffer or a texture, holds a frame when that
/// frame was drawn into it as a whole. It also does when it held the frame
/// just before, which [`FrameKey::follows`] tells, and then took the damage of
/// this one. Any other history proves nothing about its pixels, and the next
/// frame has to be drawn into it as a whole.
///
/// [`FrameOutput::key`](crate::app::FrameOutput::key) returns the key of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FrameKey {
    /// What the frame belongs to. No other surface in the process has it.
    pub source: u64,
    /// Changes with the size and the scale of the surface, after which no
    /// target holds an earlier frame.
    pub epoch: u32,
    /// Counts the frames of the surface that changed a pixel.
    pub frame: u64,
}

impl FrameKey {
    /// Returns whether this frame came directly after `previous`, so that its
    /// damage is all that the two differ in.
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let width = RwSignal::new(10.0);
    /// let grown = width.clone();
    /// let config = AppConfig {
    ///     viewport: Size::new(200.0, 100.0),
    ///     scale: 1.0,
    ///     clear_color: Color::WHITE.into(),
    ///     repaint: RepaintMode::Damage,
    /// };
    /// let mut app = App::new(config, move || {
    ///     let bar = panel().background(Color::BLACK).height(px(10.0));
    ///     panel().child(bar.width(move || px(grown.get())))
    /// });
    /// let first = app.frame().key().expect("the app made this frame");
    /// width.set(20.0);
    /// let second = app.frame().key().expect("the app made this frame");
    /// assert!(second.follows(first));
    /// assert!(!first.follows(second));
    /// ```
    pub fn follows(self, previous: FrameKey) -> bool {
        let next = FrameKey {
            frame: previous.frame.wrapping_add(1),
            ..previous
        };
        self == next
    }
}

/// Pixels of one frame that the next frame shows moved by a whole number of
/// physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PixelMove {
    /// Where the pixels are in the earlier frame.
    pub source: PixelRect,
    /// How far they move to the right.
    pub dx: i32,
    /// How far they move down.
    pub dy: i32,
}

/// The copies that turn one frame into the next, and what has to be drawn after
/// them. Together they take the place of the damage of the later frame.
///
/// No copy writes where another one reads or writes, so their order does not
/// matter. Within a copy, the pixels that it reads and those that it writes can
/// overlap.
///
/// [`DisplayList::moves`] returns them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameMoves {
    /// The frame whose pixels the copies move. A target that holds any other
    /// frame cannot use them.
    pub from: FrameKey,
    /// The frame that the target holds afterwards.
    pub to: FrameKey,
    /// The pixels to copy.
    pub copies: Vec<PixelMove>,
    /// What to draw after the copies.
    pub raster: Vec<PixelRect>,
}

/// What an app handed out together with a list.
#[derive(Clone, Default)]
struct Record {
    /// The key of the frame, or `None` once the list differs from it.
    key: Option<FrameKey>,
    clear_color: Color,
    scale: f32,
    full: bool,
    externals: u64,
    damage: Vec<PixelRect>,
    /// The moves of the last frame that had some, kept for their storage.
    moves: Option<Box<FrameMoves>>,
    /// Whether they are those of this frame.
    moved: bool,
}

impl DisplayList {
    /// Creates an empty list.
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Corners, Rect};
    /// use smudge_core::paint::{DisplayList, PaintOp};
    ///
    /// let mut list = DisplayList::new();
    /// list.push_op(PaintOp::FillRect {
    ///     rect: Rect::new(0.0, 0.0, 8.0, 8.0),
    ///     radius: Corners::ZERO,
    ///     brush: Color::BLACK.into(),
    /// });
    /// list.finish();
    /// assert_eq!(list.len(), 1);
    /// ```
    pub fn new() -> DisplayList {
        DisplayList::default()
    }

    /// Returns the items to change, after which the list is no frame any more.
    fn edit(&mut self) -> &mut Vec<DisplayItem> {
        self.record.key = None;
        &mut self.items
    }

    /// Notes that the list is the frame `key` of an app, which hands it out with
    /// these fields.
    pub(crate) fn record(
        &mut self,
        key: FrameKey,
        damage: &[PixelRect],
        full: bool,
        clear_color: Color,
        scale: f32,
        externals: &ExternalTable,
    ) {
        let record = &mut self.record;
        record.key = Some(key);
        record.clear_color = clear_color;
        record.scale = scale;
        record.full = full;
        record.externals = externals.stamp;
        record.damage.clear();
        record.damage.extend_from_slice(damage);
        record.moved = false;
    }

    /// Lets `find` fill in the copies and the raster of the moves that lead to
    /// the recorded frame from the one before, from the items and the scopes.
    /// They count when it returns `true`.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub(crate) fn find_moves(
        &mut self,
        find: impl FnOnce(&[DisplayItem], &[(WidgetId, usize)], &mut FrameMoves) -> bool,
    ) {
        let Some(to) = self.record.key else {
            return;
        };
        let from = FrameKey {
            frame: to.frame.wrapping_sub(1),
            ..to
        };
        let moves = self.record.moves.get_or_insert_with(|| {
            Box::new(FrameMoves {
                from,
                to,
                copies: Vec::new(),
                raster: Vec::new(),
            })
        });
        (moves.from, moves.to) = (from, to);
        self.record.moved = find(&self.items, &self.scopes, moves);
    }

    /// Returns what a target that holds the frame before can copy instead of
    /// drawing it, or `None` when this frame has nothing of the kind.
    ///
    /// A frame has moves when a scroll container that nothing in the list clips
    /// to round corners or fades moves its content by whole physical pixels. A
    /// frame on the web or on Android has none.
    ///
    /// They hold only for an output that still has
    /// [the key](crate::app::FrameOutput::key) [`FrameMoves::to`], and for a
    /// target that holds [`FrameMoves::from`]. For any other, the damage of the
    /// frame says what to draw.
    pub fn moves(&self) -> Option<&FrameMoves> {
        let record = &self.record;
        let moved = moves::FOUND && record.key.is_some() && record.moved;
        record.moves.as_deref().filter(|_| moved)
    }

    /// Returns the damage of the frame that the app handed out with the list.
    pub(crate) fn recorded_damage(&self) -> &[PixelRect] {
        &self.record.damage
    }

    /// Returns the key of the frame that `output` draws, whose list this is.
    pub(crate) fn key(&self, output: &FrameOutput<'_>) -> Option<FrameKey> {
        let record = &self.record;
        let covers = |rect: &PixelRect| output.damage.iter().any(|by| by.contains_rect(*rect));
        let same = record.clear_color == output.clear_color
            && record.scale == output.scale
            && record.full == output.full
            && record.externals == output.externals.stamp
            && (record.damage == output.damage || record.damage.iter().all(covers));
        record.key.filter(|_| same)
    }

    /// Starts the offset scope of the content that the node `id` scrolls.
    pub(crate) fn push_scroll(&mut self, id: WidgetId, offset: Point) {
        self.scopes.push((id, self.items.len()));
        self.push_offset(offset);
    }

    /// Removes every item, leaving the list empty and ready for a new build.
    pub fn clear(&mut self) {
        self.scopes.clear();
        self.filters = false;
        self.backdrops = false;
        self.edit().clear();
    }

    /// Appends one drawing operation.
    pub fn push_op(&mut self, op: PaintOp) {
        self.edit().push(DisplayItem::Op(op));
    }

    /// Appends several drawing operations in order.
    pub fn extend_ops(&mut self, ops: &[PaintOp]) {
        self.edit().extend(ops.iter().cloned().map(DisplayItem::Op));
    }

    /// Starts a clip to `rect`, which applies to every following item until the
    /// matching [`DisplayList::pop_clip`].
    pub fn push_clip(&mut self, rect: Rect) {
        self.edit().push(DisplayItem::PushClip(rect));
    }

    /// Starts a clip to `rect` with corners rounded by `radii`, which applies
    /// to every following item until the matching [`DisplayList::pop_clip`].
    pub fn push_rounded_clip(&mut self, rect: Rect, radii: Corners) {
        self.edit()
            .push(DisplayItem::PushRoundedClip { rect, radii });
    }

    /// Ends the most recent clip.
    ///
    /// Callers must pair every call with an earlier
    /// [`DisplayList::push_clip`] or [`DisplayList::push_rounded_clip`]. [`DisplayList::finish`] reports an imbalance
    /// in debug builds.
    pub fn pop_clip(&mut self) {
        self.edit().push(DisplayItem::PopClip);
    }

    /// Starts a scope that maps every following item by `map` until the matching
    /// [`DisplayList::pop_transform`].
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Corners, Point, Rect};
    /// use smudge_core::paint::{DisplayList, PaintOp};
    /// use smudge_core::transform::Transform;
    ///
    /// let mut list = DisplayList::new();
    /// list.push_transform(Transform::new().rotate(45.0).around(Point { x: 4.0, y: 4.0 }));
    /// list.push_op(PaintOp::FillRect {
    ///     rect: Rect::new(0.0, 0.0, 8.0, 8.0),
    ///     radius: Corners::ZERO,
    ///     brush: Color::BLACK.into(),
    /// });
    /// list.pop_transform();
    /// list.finish();
    /// ```
    pub fn push_transform(&mut self, map: Affine) {
        self.edit().push(DisplayItem::PushTransform(map));
    }

    /// Ends the most recent transform scope.
    pub fn pop_transform(&mut self) {
        self.edit().push(DisplayItem::PopTransform);
    }

    /// Starts a scope whose picture `filter` changes, until the matching
    /// [`DisplayList::pop_filter`].
    ///
    /// ```
    /// use smudge_core::filter::Filter;
    /// use smudge_core::geometry::{Color, Corners, Rect};
    /// use smudge_core::paint::{DisplayList, PaintOp};
    ///
    /// let mut list = DisplayList::new();
    /// list.push_filter(Filter::new().blur(3.0));
    /// list.push_op(PaintOp::FillRect {
    ///     rect: Rect::new(0.0, 0.0, 8.0, 8.0),
    ///     radius: Corners::ZERO,
    ///     brush: Color::BLACK.into(),
    /// });
    /// list.pop_filter();
    /// list.finish();
    /// ```
    pub fn push_filter(&mut self, filter: Filter) {
        self.filters = true;
        self.edit().push(DisplayItem::PushFilter(filter));
    }

    /// Ends the most recent filter scope.
    pub fn pop_filter(&mut self) {
        self.edit().push(DisplayItem::PopFilter);
    }

    /// Draws what the list holds so far once more, changed by `filter`, inside of
    /// the open clips.
    ///
    /// ```
    /// use smudge_core::filter::Filter;
    /// use smudge_core::geometry::{Color, Corners, Rect};
    /// use smudge_core::paint::{DisplayList, PaintOp};
    ///
    /// let mut list = DisplayList::new();
    /// list.push_op(PaintOp::FillRect {
    ///     rect: Rect::new(0.0, 0.0, 80.0, 80.0),
    ///     radius: Corners::ZERO,
    ///     brush: Color::BLACK.into(),
    /// });
    /// list.push_rounded_clip(Rect::new(20.0, 20.0, 60.0, 60.0), Corners::all(6.0));
    /// list.push_backdrop(Filter::new().blur(4.0));
    /// list.pop_clip();
    /// list.finish();
    /// ```
    pub fn push_backdrop(&mut self, filter: Filter) {
        self.filters = true;
        self.backdrops = true;
        self.edit().push(DisplayItem::Backdrop(filter));
    }

    /// Returns whether an item of the list filters a picture.
    pub fn has_filters(&self) -> bool {
        self.filters
    }

    pub(crate) fn has_backdrops(&self) -> bool {
        self.backdrops
    }

    /// Starts an offset scope, which translates every following item by
    /// `offset` until the matching [`DisplayList::pop_offset`].
    ///
    /// Scopes nest with clips and with each other. A clip pushed inside a
    /// scope holds its rectangle in the scope's coordinates, so it moves with
    /// the scope.
    pub fn push_offset(&mut self, offset: Point) {
        self.edit().push(DisplayItem::PushOffset(offset));
    }

    /// Ends the most recent offset scope.
    ///
    /// Callers must pair every call with an earlier
    /// [`DisplayList::push_offset`]. [`DisplayList::finish`] reports an
    /// imbalance in debug builds.
    pub fn pop_offset(&mut self) {
        self.edit().push(DisplayItem::PopOffset);
    }

    /// Appends a place that every following item is drawn relative to, up to
    /// the matching [`DisplayList::pop_place`].
    pub fn push_place(&mut self, place: Point) {
        self.edit().push(DisplayItem::PushPlace(place));
    }

    /// Appends the removal of the most recent open place.
    pub fn pop_place(&mut self) {
        self.edit().push(DisplayItem::PopPlace);
    }

    /// Starts a group drawn at `opacity`, which blends every following item
    /// as one until the matching [`DisplayList::pop_group`].
    pub fn push_group(&mut self, opacity: f32) {
        self.edit().push(DisplayItem::PushGroup(opacity));
    }

    /// Ends the most recent group.
    ///
    /// Callers must pair every call with an earlier
    /// [`DisplayList::push_group`]. [`DisplayList::finish`] reports an
    /// imbalance in debug builds.
    pub fn pop_group(&mut self) {
        self.edit().push(DisplayItem::PopGroup);
    }

    /// Starts a [`DisplayItem::Piece`], and returns its place for
    /// [`DisplayList::end_piece`].
    pub(crate) fn start_piece(&mut self, id: WidgetId, version: u64) -> usize {
        self.edit().push(DisplayItem::Piece {
            id,
            version,
            len: 0,
        });
        self.items.len() - 1
    }

    /// Ends the piece at `place`, or takes it back when nothing follows it.
    pub(crate) fn end_piece(&mut self, place: usize) {
        let count = self.items.len() - place - 1;
        if count == 0 {
            self.edit().truncate(place);
        } else if let DisplayItem::Piece { len, .. } = &mut self.edit()[place] {
            *len = count;
        }
    }

    /// Returns the items in paint order.
    pub fn items(&self) -> &[DisplayItem] {
        &self.items
    }

    /// Returns the number of items, counting clips.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when the list holds no item.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Completes a build of the list.
    ///
    /// The frame calls this once after rebuilding the list and before handing
    /// it to a renderer. In release builds it does nothing, because an
    /// unbalanced list is an internal invariant violation rather than input
    /// from outside the library.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when a clip has no matching
    /// [`DisplayItem::PopClip`], when a `PopClip` appears with no clip open,
    /// or when an offset, a place or a group is unbalanced the same way.
    pub fn finish(&mut self) {
        #[cfg(debug_assertions)]
        self.debug_assert_balanced();
    }

    /// Panics unless every clip, scope and group was pushed before
    /// it was popped.
    #[cfg(debug_assertions)]
    fn debug_assert_balanced(&self) {
        let mut open = 0usize;
        let mut open_offsets = 0usize;
        let mut open_places = 0usize;
        let mut open_groups = 0usize;
        let mut open_transforms = 0usize;
        let mut open_filters = 0usize;
        for item in &self.items {
            match item {
                DisplayItem::PushClip(_) | DisplayItem::PushRoundedClip { .. } => open += 1,
                DisplayItem::PopClip => {
                    debug_assert!(open > 0, "PopClip with no open clip");
                    open = open.saturating_sub(1);
                }
                DisplayItem::PushOffset(_) => open_offsets += 1,
                DisplayItem::PopOffset => {
                    debug_assert!(open_offsets > 0, "PopOffset with no open offset");
                    open_offsets = open_offsets.saturating_sub(1);
                }
                DisplayItem::PushPlace(_) => open_places += 1,
                DisplayItem::PopPlace => {
                    debug_assert!(open_places > 0, "PopPlace with no open place");
                    open_places = open_places.saturating_sub(1);
                }
                DisplayItem::PushGroup(_) => open_groups += 1,
                DisplayItem::PopGroup => {
                    debug_assert!(open_groups > 0, "PopGroup with no open group");
                    open_groups = open_groups.saturating_sub(1);
                }
                DisplayItem::PushTransform(_) => open_transforms += 1,
                DisplayItem::PopTransform => {
                    debug_assert!(open_transforms > 0, "PopTransform with no open transform");
                    open_transforms = open_transforms.saturating_sub(1);
                }
                DisplayItem::Backdrop(_) => {}
                DisplayItem::PushFilter(_) => open_filters += 1,
                DisplayItem::PopFilter => {
                    debug_assert!(open_filters > 0, "PopFilter with no open filter");
                    open_filters = open_filters.saturating_sub(1);
                }
                DisplayItem::Op(_) | DisplayItem::Piece { .. } => {}
            }
        }
        debug_assert_eq!(
            open_transforms, 0,
            "PushTransform with no matching PopTransform"
        );
        debug_assert_eq!(open_filters, 0, "PushFilter with no matching PopFilter");
        debug_assert_eq!(open, 0, "PushClip with no matching PopClip");
        debug_assert_eq!(open_offsets, 0, "PushOffset with no matching PopOffset");
        debug_assert_eq!(open_places, 0, "PushPlace with no matching PopPlace");
        debug_assert_eq!(open_groups, 0, "PushGroup with no matching PopGroup");
    }
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
