//! A bounded cache of rasterized glyph alpha masks and color images.
//!
//! Outlining a glyph and filling its path is the expensive part of drawing
//! text, so each glyph is rasterized once into an 8-bit alpha mask, or for a
//! color glyph into a premultiplied RGBA image, and blitted from the cache
//! afterwards. An entry depends on the glyph, its variable instance, its
//! quantized size, embolden and slant, its subpixel x phase, and for a color
//! glyph whose paint uses the text color, that color, never on the area
//! being drawn, so a damaged repaint blits the same bytes a full repaint
//! would. Embolden does not apply to color glyphs.
//!
//! Rasterization is unhinted, at the exact quantized size, with grayscale
//! anti-aliasing only. y is snapped to whole physical pixels and x keeps a
//! quarter-pixel phase, which keeps vertical stems steady without LCD
//! filtering.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use skrifa::GlyphId;
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::pen::PathElement;
use skrifa::outline::{DrawSettings, OutlinePen};
use smudge_core::geometry::Color;
use smudge_core::paint::{EMBOLDEN_MITER_LIMIT, FontBlob};
use tiny_skia::{FillRule, LineJoin, Mask, PathBuilder, Stroke, Transform};

use crate::color_glyph::{self, Placement};

/// The largest font size a glyph is rasterized at, in physical pixels.
///
/// A mask is as tall and wide as its glyph's ink, so the size bounds the
/// memory one mask can take. Text larger than this draws nothing.
pub(crate) const MAX_GLYPH_SIZE: f32 = 1024.0;

/// The widest or tallest mask that is rasterized, in pixels.
///
/// A glyph's ink can reach past its em box, so this sits above
/// [`MAX_GLYPH_SIZE`] rather than matching it. Anything wider or taller draws
/// nothing rather than allocating a mask of unbounded size.
const MAX_MASK_DIMENSION: u32 = 4096;

/// The memory the cache holds in its current generation before the older one
/// is dropped, in bytes of mask.
///
/// The previous generation can hold as much again, so the cache peaks at about
/// twice this budget.
const DEFAULT_BUDGET: usize = 16 * 1024 * 1024;

/// The most variable instances the cache numbers before it starts over.
///
/// Text whose weight moves takes a new instance every frame, so the numbers
/// would grow without end. Starting over drops the mask of every instance
/// but the default, since a mask is keyed by its instance's number.
pub(crate) const MAX_INSTANCES: usize = 256;

/// The key a glyph mask is cached under.
///
/// The subpixel bin is the quarter-pixel phase of the glyph's x origin, so a
/// glyph needs one mask per phase and none for y, which is snapped to whole
/// physical pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct MaskKey {
    /// The identifier of the font bytes, as [`FontBlob`] reports it.
    pub(crate) font_id: u64,
    /// The face inside the font file.
    pub(crate) font_index: u32,
    /// The glyph inside the face.
    pub(crate) glyph_id: u32,
    /// The variable instance the glyph is drawn at, as
    /// [`GlyphCache::instance`] numbered it, or 0 for the face's default.
    pub(crate) instance: u32,
    /// The font size in 1/64 physical pixels.
    pub(crate) size: i32,
    /// True only when the size was a whole ppem before rounding.
    pub(crate) native_ppem: bool,
    /// The first integer mask strike at or above the unrounded size.
    pub(crate) mask_cutoff: u16,
    /// How far the outline is pushed outward, in 1/64 physical pixels.
    pub(crate) embolden: i32,
    /// The slant in 1/64 degrees, positive to lean the top right.
    pub(crate) skew: i32,
    /// The quarter-pixel phase of the x origin, from 0 to 3.
    pub(crate) subpixel: u32,
    /// The opaque text RGB, for the image of a color glyph whose
    /// paint uses it, or `None` for every other entry.
    pub(crate) foreground: Option<u32>,
}

/// Every glyph of every frame is looked up by its key, so this feeds the hasher
/// three packed numbers and not each field. It leaves out what seldom differs
/// between glyphs that agree in the rest.
impl Hash for MaskKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let pair = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
        let phase = self.instance << 2 | self.subpixel;
        state.write_u64(self.font_id);
        state.write_u64(pair(self.glyph_id, self.size.cast_unsigned()));
        state.write_u64(pair(phase, self.foreground.map_or(0, |color| !color)));
    }
}

/// What the bytes of a [`GlyphMask`] hold.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pixels {
    /// One coverage byte per pixel, drawn in the run's color.
    Coverage,
    /// Four premultiplied RGBA bytes per pixel, composited at the run alpha.
    Color,
    /// No bytes: the glyph is a color glyph whose image depends on the text
    /// color, and is cached under the key with that color.
    Foreground,
    /// No bytes: the glyph is a color or bitmap glyph that embolden does not change,
    /// and is cached under the key without embolden.
    Unemboldened,
}

/// One rasterized glyph: its alpha mask or color image and where it sits
/// relative to the glyph's baseline origin, in physical pixels.
///
/// The bearings can be negative, which happens when the ink reaches left of
/// the origin or above the baseline.
pub(crate) struct GlyphMask {
    /// The pixels, row-major with no padding, as [`GlyphMask::pixels`] says.
    data: Vec<u8>,
    /// What `data` holds.
    pixels: Pixels,
    /// The mask width in pixels.
    width: u32,
    /// The mask height in pixels.
    height: u32,
    /// Distance from the glyph's x origin to the mask's left edge.
    left: i32,
    /// Distance from the glyph's baseline y to the mask's top edge.
    top: i32,
    /// Whether the glyph is made of curves, and not of pixels.
    scalable: bool,
}

impl GlyphMask {
    /// Returns the mask width in pixels.
    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// Returns the mask height in pixels.
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// Returns the distance from the glyph's x origin to the mask's left edge.
    pub(crate) fn left(&self) -> i32 {
        self.left
    }

    /// Returns the distance from the glyph's baseline y to the mask's top
    /// edge.
    pub(crate) fn top(&self) -> i32 {
        self.top
    }

    /// Returns the bytes, row-major with no padding.
    pub(crate) fn data(&self) -> &[u8] {
        &self.data
    }

    /// Returns what the bytes hold.
    pub(crate) fn pixels(&self) -> Pixels {
        self.pixels
    }

    /// Returns whether the glyph is made of curves, so that a transform can draw
    /// it again as sharp, and not of pixels.
    pub(crate) fn is_scalable(&self) -> bool {
        self.scalable
    }

    /// The memory the mask occupies, in bytes.
    fn size_in_bytes(&self) -> usize {
        self.data.len()
    }

    /// A mask with no pixels, for a glyph whose outline is empty.
    fn empty() -> GlyphMask {
        GlyphMask {
            data: Vec::new(),
            pixels: Pixels::Coverage,
            width: 0,
            height: 0,
            left: 0,
            top: 0,
            scalable: true,
        }
    }
}

/// A cache of glyph masks that keeps two generations.
///
/// The current generation becomes the previous one when a miss cannot fit.
/// A hit in the previous generation moves to the current one only when
/// there is room. Otherwise it is reused where it already lives. Each
/// generation caps both pixel bytes and the number of recorded keys.
pub(crate) struct GlyphCache {
    current: HashMap<MaskKey, GlyphMask>,
    previous: HashMap<MaskKey, GlyphMask>,
    /// The number of each variable instance a mask was drawn at, by its
    /// coordinates. The default instance is 0 and is not listed.
    instances: HashMap<Box<[i16]>, u32>,
    /// Rejected bitmap strikes, independent of the requested size or instance.
    bad_strikes: HashSet<color_glyph::BitmapKey>,
    /// The bytes of mask the current generation holds.
    bytes: usize,
    budget: usize,
    entry_limit: usize,
    #[cfg(not(target_family = "wasm"))]
    epoch: u64,
    hits: u64,
    misses: u64,
}

impl GlyphCache {
    /// Creates a cache with the default memory budget.
    pub(crate) fn new() -> GlyphCache {
        GlyphCache::with_budget(DEFAULT_BUDGET)
    }

    /// Creates a cache with `budget` pixel bytes in each generation.
    ///
    /// A generation can hold a single larger pixel payload instead. The
    /// size of a key and its record also limits the number of entries, so
    /// spaces and color markers cannot accumulate without bound.
    pub(crate) fn with_budget(budget: usize) -> GlyphCache {
        GlyphCache {
            current: HashMap::new(),
            previous: HashMap::new(),
            instances: HashMap::new(),
            bad_strikes: HashSet::new(),
            bytes: 0,
            budget,
            entry_limit: (budget / std::mem::size_of::<(MaskKey, GlyphMask)>()).max(1),
            #[cfg(not(target_family = "wasm"))]
            epoch: 0,
            hits: 0,
            misses: 0,
        }
    }

    /// Returns the number [`MaskKey::instance`] takes for the variable
    /// instance `coords` name, as [`GlyphRun::coords`] carries them: 0 for
    /// the default instance, and the same number for the same coordinates
    /// until the cache starts over.
    ///
    /// The cache starts over, dropping every number and the mask of every
    /// instance but the default, when a new instance would pass
    /// [`MAX_INSTANCES`]. A number taken before is then stale, so a caller
    /// takes the number again for every run rather than keeping it.
    ///
    /// [`GlyphRun::coords`]: smudge_core::paint::GlyphRun::coords
    pub(crate) fn instance(&mut self, coords: &[i16]) -> u32 {
        if coords.iter().all(|&coord| coord == 0) {
            return 0;
        }
        if let Some(&number) = self.instances.get(coords) {
            return number;
        }
        if self.instances.len() >= MAX_INSTANCES {
            #[cfg(not(target_family = "wasm"))]
            {
                self.epoch = self.epoch.wrapping_add(1);
            }
            self.instances.clear();
            self.current.retain(|key, _| key.instance == 0);
            self.previous.retain(|key, _| key.instance == 0);
            self.bytes = self.current.values().map(GlyphMask::size_in_bytes).sum();
        }
        let number = self.instances.len() as u32 + 1;
        self.instances.insert(coords.into(), number);
        number
    }

    /// Returns the mask or color image for `key`, rasterizing it from
    /// `font` at the variable instance `coords` name on a miss. `coords` are
    /// the ones [`GlyphCache::instance`] numbered as the key's instance, and
    /// `foreground` is the run's color, which a color glyph whose paint uses
    /// it is drawn with and keyed by, without its alpha.
    ///
    /// Returns `None` when the glyph has no mask because its font cannot be
    /// read or its size is out of range. A glyph with an empty outline yields
    /// an empty mask, so repeated draws of a space hit the cache too. The
    /// returned entry never holds a marker.
    pub(crate) fn entry(
        &mut self,
        key: MaskKey,
        font: &FontBlob,
        coords: &[i16],
        foreground: Color,
    ) -> Option<&GlyphMask> {
        let key = self.resolve(key, font, coords, foreground)?;
        self.cached(key)
    }

    /// Returns the entry that either generation holds under `key` itself,
    /// which can be a marker of a color glyph, or `None` when none does.
    pub(crate) fn cached(&self, key: MaskKey) -> Option<&GlyphMask> {
        self.current.get(&key).or_else(|| self.previous.get(&key))
    }

    /// Resolves `key` to a mask in either generation, following the markers
    /// of a color glyph.
    pub(crate) fn resolve(
        &mut self,
        key: MaskKey,
        font: &FontBlob,
        coords: &[i16],
        foreground: Color,
    ) -> Option<MaskKey> {
        match self.fetch(key, font, coords, foreground)? {
            Pixels::Unemboldened if key.embolden != 0 => {
                self.resolve(without_embolden(key), font, coords, foreground)
            }
            Pixels::Foreground if key.foreground.is_none() => {
                let key = with_foreground(key, foreground);
                self.fetch(key, font, coords, foreground)?;
                Some(key)
            }
            _ => Some(key),
        }
    }

    /// Reuses or rasterizes `key` and returns what its entry holds.
    fn fetch(
        &mut self,
        key: MaskKey,
        font: &FontBlob,
        coords: &[i16],
        foreground: Color,
    ) -> Option<Pixels> {
        if let Some(mask) = self.current.get(&key) {
            self.hits += 1;
            return Some(mask.pixels);
        }
        if let Some(mask) = self.previous.get(&key) {
            self.hits += 1;
            let pixels = mask.pixels;
            let bytes = mask.size_in_bytes();
            if self.fits_in_current(bytes) {
                let mask = self
                    .previous
                    .remove(&key)
                    .expect("the previous generation still holds the hit");
                self.bytes += bytes;
                self.current.insert(key, mask);
            }
            return Some(pixels);
        }
        self.misses += 1;
        let mask = rasterize(key, font, coords, foreground, None, &mut self.bad_strikes)?;
        let pixels = mask.pixels;
        if !self.fits_in_current(mask.size_in_bytes()) {
            #[cfg(not(target_family = "wasm"))]
            {
                self.epoch = self.epoch.wrapping_add(1);
            }
            self.previous = std::mem::take(&mut self.current);
            self.bytes = 0;
        }
        self.bytes += mask.size_in_bytes();
        self.current.insert(key, mask);
        Some(pixels)
    }

    fn fits_in_current(&self, bytes: usize) -> bool {
        self.current.len() < self.entry_limit
            && (self.bytes == 0 || bytes <= self.budget.saturating_sub(self.bytes))
    }

    /// Changes whenever warming may invalidate a previously visited mask or instance.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Looks up an instance without registering new coordinates.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn resident_instance(&self, coords: &[i16]) -> Option<u32> {
        if coords.iter().all(|&coord| coord == 0) {
            Some(0)
        } else {
            self.instances.get(coords).copied()
        }
    }

    /// Looks up an entry that the warm pass visited without invalidation,
    /// following a color glyph that uses the text color to its image for
    /// `foreground`.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn resident_entry(&self, key: MaskKey, foreground: Color) -> Option<&GlyphMask> {
        let mask = self.cached(key)?;
        match mask.pixels {
            Pixels::Unemboldened if key.embolden != 0 => {
                self.resident_entry(without_embolden(key), foreground)
            }
            Pixels::Foreground if key.foreground.is_none() => {
                self.cached(with_foreground(key, foreground))
            }
            _ => Some(mask),
        }
    }

    /// Returns how many variable instances have a number.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn instances(&self) -> usize {
        self.instances.len()
    }

    /// Returns the bytes of mask the current generation holds.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Returns how many draws found a cached mask.
    #[cfg(test)]
    pub(crate) fn hits(&self) -> u64 {
        self.hits
    }

    /// Returns how many draws had to rasterize a mask.
    #[cfg(test)]
    pub(crate) fn misses(&self) -> u64 {
        self.misses
    }
}

/// Returns `key` for the image of a color glyph, which ignores embolden.
fn without_embolden(key: MaskKey) -> MaskKey {
    MaskKey { embolden: 0, ..key }
}

/// Returns `key` for the image of a color glyph drawn with `foreground`.
pub(crate) fn with_foreground(key: MaskKey, foreground: Color) -> MaskKey {
    MaskKey {
        foreground: Some(u32::from_be_bytes([
            foreground.r,
            foreground.g,
            foreground.b,
            255,
        ])),
        ..key
    }
}

/// Rasterizes the glyph of an entry that is [scalable](GlyphMask::is_scalable)
/// through `map`, which leads from the physical pixels around its origin to the
/// surface, and returns it with the pixel of the surface that it starts at.
///
/// Nothing keeps it, because its pixels depend on the exact place.
pub(crate) fn turned(
    key: MaskKey,
    font: &FontBlob,
    coords: &[i16],
    foreground: Color,
    map: Transform,
) -> Option<(GlyphMask, f32, f32)> {
    let (x, y) = (map.tx.floor(), map.ty.floor());
    let map = map.post_translate(-x, -y);
    let draw = |key| {
        let key = with_foreground(key, foreground);
        rasterize(
            key,
            font,
            coords,
            foreground,
            Some(map),
            &mut HashSet::new(),
        )
    };
    let mut mask = draw(key)?;
    if mask.pixels == Pixels::Unemboldened {
        mask = draw(without_embolden(key))?;
    }
    let (left, top) = (x + mask.left as f32, y + mask.top as f32);
    Some((mask, left, top))
}

/// Rasterizes one glyph into a color image, or into an alpha mask when it
/// has no color form that draws.
///
/// A color glyph under a key with embolden yields a [`Pixels::Unemboldened`]
/// marker, and one under a key without a foreground whose paint uses the
/// text color yields a [`Pixels::Foreground`] marker, instead of an image.
///
/// The outline is drawn unhinted at the variable instance `coords` name and
/// the key's quantized size, flipped for a coordinate system whose y grows
/// down, widened by the key's embolden, sheared by its slant about the
/// baseline origin, and shifted by its subpixel phase. The mask spans the
/// result's bounds with one pixel of slack on every side, so every
/// anti-aliased edge pixel it can shade is inside the mask, and the bearings
/// report where that rectangle sits relative to the glyph's baseline origin.
fn rasterize(
    key: MaskKey,
    font: &FontBlob,
    coords: &[i16],
    foreground: Color,
    turn: Option<Transform>,
    bad_strikes: &mut HashSet<color_glyph::BitmapKey>,
) -> Option<GlyphMask> {
    if key.size <= 0 || key.size as f32 / 64.0 > MAX_GLYPH_SIZE {
        return None;
    }
    let data = font.data.as_ref().as_ref();
    let font = skrifa::FontRef::from_index(data, key.font_index).ok()?;
    let location: Vec<NormalizedCoord> = coords
        .iter()
        .map(|&coord| NormalizedCoord::from_bits(coord))
        .collect();
    let placement = Placement {
        size: key.size as f32 / 64.0,
        native_ppem: key.native_ppem,
        mask_cutoff: key.mask_cutoff,
        slope: (key.skew as f32 / 64.0).to_radians().tan(),
        shift: key.subpixel as f32 / 4.0,
        turn,
        max_dimension: MAX_MASK_DIMENSION,
    };
    let glyph = GlyphId::new(key.glyph_id);
    if let Some(image) = color_glyph::rasterize(
        &font,
        glyph,
        &location,
        placement,
        Color::rgb(foreground.r, foreground.g, foreground.b),
        (key.font_id, key.font_index),
        bad_strikes,
    ) {
        if key.embolden != 0 {
            return Some(GlyphMask {
                pixels: Pixels::Unemboldened,
                ..GlyphMask::empty()
            });
        }
        if image.foreground && key.foreground.is_none() {
            return Some(GlyphMask {
                pixels: Pixels::Foreground,
                ..GlyphMask::empty()
            });
        }
        return Some(GlyphMask {
            data: image.data,
            pixels: if image.coverage {
                Pixels::Coverage
            } else {
                Pixels::Color
            },
            width: image.width,
            height: image.height,
            left: image.left,
            top: image.top,
            scalable: image.scalable,
        });
    }
    let outline = font.outline_glyphs().get(glyph)?;

    let mut collector = OutlineCollector::default();
    let settings = DrawSettings::unhinted(
        Size::new(key.size as f32 / 64.0),
        LocationRef::new(&location),
    );
    outline.draw(settings, &mut collector).ok()?;

    let Some((x_min, y_min, x_max, y_max)) = collector.bounds() else {
        return Some(GlyphMask::empty());
    };
    let embolden = key.embolden.max(0) as f32 / 64.0;
    let reach = embolden * EMBOLDEN_MITER_LIMIT;
    let (x_min, y_min, x_max, y_max) = (x_min - reach, y_min - reach, x_max + reach, y_max + reach);
    // With y growing down, leaning the top right moves a point left by its y
    // times the slope.
    let slope = placement.slope;
    let (top, bottom) = (-y_min * slope, -y_max * slope);
    let shift = placement.shift;
    let (x_min, x_max) = (
        x_min + top.min(bottom) + shift,
        x_max + top.max(bottom) + shift,
    );
    let (x_min, y_min, x_max, y_max) = match turn {
        None => (x_min, y_min, x_max, y_max),
        Some(turn) => {
            let bounds = tiny_skia::Rect::from_ltrb(x_min, y_min, x_max, y_max)?;
            let around = bounds.transform(turn)?;
            (around.left(), around.top(), around.right(), around.bottom())
        }
    };
    let x0 = x_min.floor() - 1.0;
    let y0 = y_min.floor() - 1.0;
    let width = (x_max.ceil() + 1.0 - x0) as u32;
    let height = (y_max.ceil() + 1.0 - y0) as u32;
    if width == 0 || height == 0 || width > MAX_MASK_DIMENSION || height > MAX_MASK_DIMENSION {
        return None;
    }

    let mut builder = PathBuilder::new();
    for element in &collector.elements {
        match *element {
            PathElement::MoveTo { x, y } => builder.move_to(x, y),
            PathElement::LineTo { x, y } => builder.line_to(x, y),
            PathElement::QuadTo { cx0, cy0, x, y } => builder.quad_to(cx0, cy0, x, y),
            PathElement::CurveTo {
                cx0,
                cy0,
                cx1,
                cy1,
                x,
                y,
            } => builder.cubic_to(cx0, cy0, cx1, cy1, x, y),
            PathElement::Close => builder.close(),
        }
    }
    let Some(path) = builder.finish() else {
        return Some(GlyphMask::empty());
    };
    let placement = match turn {
        None => Transform::from_row(1.0, 0.0, -slope, 1.0, shift - x0, -y0),
        Some(turn) => Transform::from_row(1.0, 0.0, -slope, 1.0, shift, 0.0)
            .post_concat(turn)
            .post_translate(-x0, -y0),
    };
    let mut mask = Mask::new(width, height)?;
    mask.fill_path(&path, FillRule::Winding, true, placement);
    if embolden > 0.0 {
        // The fill and a stroke as wide as twice the embolden, centered on
        // the outline, together cover the outline pushed out by the embolden.
        let stroke = Stroke {
            width: embolden * 2.0,
            line_join: LineJoin::Miter,
            miter_limit: EMBOLDEN_MITER_LIMIT,
            ..Stroke::default()
        };
        if let Some(widened) = path.stroke(&stroke, 1.0) {
            mask.fill_path(&widened, FillRule::Winding, true, placement);
        }
    }
    Some(GlyphMask {
        data: mask.data().to_vec(),
        pixels: Pixels::Coverage,
        width,
        height,
        left: x0 as i32,
        top: y0 as i32,
        scalable: true,
    })
}

/// Collects the elements of one outline in physical pixels, flipped for a
/// coordinate system whose y grows down.
#[derive(Default)]
struct OutlineCollector {
    /// The path elements collected so far.
    elements: Vec<PathElement>,
}

impl OutlineCollector {
    /// Returns the bounds of every point the collected elements mention,
    /// including control points, or `None` when nothing was collected.
    fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let mut bounds: Option<(f32, f32, f32, f32)> = None;
        let fold = |bounds: &mut Option<(f32, f32, f32, f32)>, x: f32, y: f32| {
            *bounds = Some(match *bounds {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        };
        for element in &self.elements {
            match *element {
                PathElement::MoveTo { x, y } | PathElement::LineTo { x, y } => {
                    fold(&mut bounds, x, y);
                }
                PathElement::QuadTo { cx0, cy0, x, y, .. } => {
                    fold(&mut bounds, cx0, cy0);
                    fold(&mut bounds, x, y);
                }
                PathElement::CurveTo {
                    cx0,
                    cy0,
                    cx1,
                    cy1,
                    x,
                    y,
                } => {
                    fold(&mut bounds, cx0, cy0);
                    fold(&mut bounds, cx1, cy1);
                    fold(&mut bounds, x, y);
                }
                PathElement::Close => {}
            }
        }
        bounds
    }
}

impl OutlinePen for OutlineCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        self.elements.push(PathElement::MoveTo { x, y: -y });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.elements.push(PathElement::LineTo { x, y: -y });
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.elements.push(PathElement::QuadTo {
            cx0,
            cy0: -cy0,
            x,
            y: -y,
        });
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.elements.push(PathElement::CurveTo {
            cx0,
            cy0: -cy0,
            cx1,
            cy1: -cy1,
            x,
            y: -y,
        });
    }

    fn close(&mut self) {
        self.elements.push(PathElement::Close);
    }
}

#[cfg(test)]
#[path = "glyph_cache_tests.rs"]
mod tests;
