//! Conversion of a laid out text block into the glyph runs paint operations
//! carry.
//!
//! The conversion turns parley's positioned glyphs into the library's own
//! [`GlyphRun`], which carries the font as plain bytes so that paint
//! operations never depend on parley. Each run's ink bounds are measured with
//! skrifa and cover every glyph's outline and color forms plus one logical
//! pixel on every side for anti-aliasing, which is the area renderers may
//! rely on for damage.

use std::cell::{LazyCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;

use parley::FontData;
use parley::PositionedLayoutItem;
use skrifa::GlyphId;
use skrifa::MetadataProvider;
use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapGlyph, BitmapStrikes, Origin};
use skrifa::color::{
    Brush, ColorGlyphCollection, ColorGlyphFormat, ColorPainter, CompositeMode, Transform,
};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::model::glyph::outline::TransformSink;
use skrifa::raw::types::{BoundingBox, Point as FontPoint};
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::paint::{EMBOLDEN_MITER_LIMIT, FontBlob, GlyphRun, PositionedGlyph};

use crate::layout::Cut;
use crate::layout::Ellipsis;
use crate::layout::RichLayout;
use crate::layout::TextLayout;
use crate::layout::Truncation;
use crate::layout::{aligned_rtl, trim_hanging_whitespace};

thread_local! {
    /// The font blobs already mapped out of parley's font data, keyed by the
    /// blob identifier and face index. One entry per font keeps every run of a
    /// layout sharing the bytes, and keeps the identifier stable so renderers
    /// can cache glyphs under it.
    ///
    /// Entries hold the font bytes alive for the life of the thread. Fonts are
    /// few and outlive layouts in practice, so nothing collects them.
    static FONT_BLOBS: RefCell<HashMap<(u64, u32), FontBlob>> = RefCell::new(HashMap::new());

    static EXTENTS: RefCell<Extents> = RefCell::default();
}

/// The most glyphs whose extents are kept, which take 1 to 2 MiB.
const EXTENTS_MOST: usize = 28_672;

/// What a glyph covers, of which nothing depends on the size of the text.
#[derive(Clone, Copy)]
struct GlyphExtent {
    /// The box of the outline in font units, if there is one.
    outline: Option<BoundingBox<f32>>,
    /// Whether the glyph also has a color form or a bitmap.
    colored: bool,
}

/// The glyphs of one instance of a face that were painted.
struct InstanceExtents {
    /// How much of the font size one font unit is, or 0 for a font that does
    /// not say it.
    unit: f32,
    glyphs: HashMap<u32, GlyphExtent>,
}

/// The extents of the glyphs that were painted.
///
/// A CFF or variable font has no exact boxes in its tables, so each one takes
/// running the whole outline of its glyph, and every font takes a search
/// through its color tables. All extents go together once there are more than
/// [`EXTENTS_MOST`], which also ends those of fonts and instances that nothing
/// uses anymore.
#[derive(Default)]
struct Extents {
    /// The instances by font and index, then by [`GlyphRun::coords`].
    faces: HashMap<(u64, u32), HashMap<Vec<i16>, InstanceExtents>>,
    /// How many glyphs and instances there are.
    count: usize,
}

impl Extents {
    /// Runs `with` on the instance `coords` of `font`, to whose glyphs it may
    /// add. `unit` tells the share of a font unit when the instance is new.
    fn with<R>(
        &mut self,
        font: &FontData,
        coords: &[i16],
        unit: impl FnOnce() -> f32,
        with: impl FnOnce(&mut InstanceExtents) -> R,
    ) -> R {
        if self.count > EXTENTS_MOST {
            *self = Extents::default();
        }
        let face = self.faces.entry((font.data.id(), font.index)).or_default();
        if !face.contains_key(coords) {
            let new = InstanceExtents {
                unit: unit(),
                glyphs: HashMap::new(),
            };
            face.insert(coords.to_vec(), new);
            self.count += 1;
        }
        let instance = face.get_mut(coords).expect("the instance was just added");
        let before = instance.glyphs.len();
        let result = with(instance);
        self.count += instance.glyphs.len() - before;
        result
    }
}

impl TextLayout {
    /// Converts the laid out text into glyph runs at `origin`, in paint order.
    ///
    /// `origin` is where the top left corner of the layout box goes, in the
    /// caller's paint coordinates, which leave out the scroll offsets of
    /// enclosing views, so the first line's baseline lies one ascent below
    /// it. The layout itself carries no color, so `color` is the
    /// color every returned run paints with, resolved by the caller at paint
    /// time. Each run carries the font as bytes, the size its style used, the
    /// given color, and glyphs positioned in those same coordinates. A run
    /// whose text is empty produces no runs.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`crate::TextSystem::with`], in
    /// particular when called from inside another `with` call on the same
    /// thread.
    pub fn glyph_runs_at(&self, origin: Point, color: Color) -> Vec<GlyphRun> {
        glyph_runs_with(&self.layout, origin, color, self.truncation.as_ref())
    }
}

/// Converts the glyph runs of any laid out text into paint operations' runs.
///
/// The conversion is shared with the text input, which paints a parley
/// [`Layout`](parley::Layout) it drives through the editor rather than a
/// [`TextLayout`] it laid out itself, and truncates nothing.
pub(crate) fn glyph_runs<B: parley::Brush>(
    layout: &parley::Layout<B>,
    origin: Point,
    color: Color,
) -> Vec<GlyphRun> {
    glyph_runs_with(layout, origin, color, None)
}

/// Converts a uniform-style editor layout into range-colored paint runs.
///
/// Clusters and whole ligatures take the last intersecting highlight's
/// color. Partitioning consumes the original positioned glyphs in visual
/// order, so colors change neither positioning nor shaping.
pub(crate) fn highlighted_glyph_runs(
    layout: &parley::Layout<()>,
    origin: Point,
    color: Color,
    highlights: &[(Range<usize>, Color)],
) -> Vec<GlyphRun> {
    if highlights.is_empty() {
        return glyph_runs(layout, origin, color);
    }
    let mut runs = Vec::new();
    let mut groups: Vec<(Range<usize>, usize)> = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            let mut clusters = run.run().clusters().peekable();
            while let Some(cluster) = clusters.next() {
                let mut range = cluster.text_range();
                let mut count = cluster.glyphs().count();
                while let Some(continuation) =
                    clusters.next_if(|next| next.is_ligature_continuation())
                {
                    range.end = continuation.text_range().end;
                    count += continuation.glyphs().count();
                }
                groups.push((range, count));
            }
            if run.run().is_rtl() {
                groups.reverse();
            }
            let mut parts = groups
                .drain(..)
                .filter(|(_, count)| *count > 0)
                .map(|(range, count)| {
                    let color = highlights
                        .iter()
                        .rev()
                        .find(|(span, _)| {
                            span.start < span.end
                                && span.start < range.end
                                && span.end > range.start
                        })
                        .map_or(color, |(_, color)| *color);
                    (color, count)
                })
                .peekable();
            let mut glyphs = run.positioned_glyphs();
            while let Some((color, mut count)) = parts.next() {
                while let Some((_, next_count)) = parts.next_if(|(next, _)| *next == color) {
                    count += next_count;
                }
                runs.push(paint_run(
                    run.run().font(),
                    run.run().font_size(),
                    run.run().synthesis(),
                    coords_of(run.run()),
                    glyphs
                        .by_ref()
                        .take(count)
                        .map(|glyph| (glyph.id, origin.x + glyph.x, origin.y + glyph.y)),
                    color,
                ));
            }
        }
    }
    runs
}

/// Converts the glyph runs of any laid out text into paint operations' runs,
/// cut to `truncation`.
///
/// `truncation` limits the conversion to a truncation's kept lines and cuts
/// the last of them at the reading end. The marker has its own run because
/// its font can differ from the cut run's.
pub(crate) fn glyph_runs_with<B: parley::Brush>(
    layout: &parley::Layout<B>,
    origin: Point,
    color: Color,
    truncation: Option<&Truncation>,
) -> Vec<GlyphRun> {
    let kept_lines = truncation.map_or(usize::MAX, |truncation| truncation.kept_lines);
    let mut runs = Vec::new();
    let rtl = layout.is_rtl();
    let aligned = aligned_rtl(layout);
    for (line_index, line) in layout.lines().enumerate().take(kept_lines) {
        let cut = match truncation {
            Some(truncation) if line_index + 1 == truncation.kept_lines => truncation.cut.as_ref(),
            _ => None,
        };
        let shift = cut.map_or(0.0, |cut| {
            let placed = cut.place(line.metrics().offset, rtl, aligned);
            if rtl {
                runs.extend(ellipsis_run(
                    cut,
                    origin,
                    placed.edge + placed.shift - cut.ellipsis_width(),
                    color,
                ));
            }
            placed.shift
        });
        let mut run_index = 0usize;
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            let index = run_index;
            run_index += 1;
            let kept = match cut {
                Some(cut) if !rtl && index > cut.run => break,
                Some(cut) if rtl && index < cut.run => continue,
                Some(cut) if index == cut.run => cut.glyphs,
                _ => usize::MAX,
            };
            if kept == 0 {
                continue;
            }
            let skip = if rtl && kept != usize::MAX {
                run.glyphs().count().saturating_sub(kept)
            } else {
                0
            };
            let glyphs = run
                .positioned_glyphs()
                .skip(skip)
                .take(kept)
                .map(|glyph| (glyph.id, origin.x + glyph.x + shift, origin.y + glyph.y));
            runs.push(paint_run(
                run.run().font(),
                run.run().font_size(),
                run.run().synthesis(),
                coords_of(run.run()),
                glyphs,
                color,
            ));
        }
        if !rtl && let Some(cut) = cut {
            let x = cut.place(line.metrics().offset, false, false).edge;
            runs.extend(ellipsis_run(cut, origin, x, color));
        }
    }
    runs
}

/// Paints a marker in its own font and instance at the cut's baseline.
fn ellipsis_run(cut: &Cut, origin: Point, x: f32, color: Color) -> Option<GlyphRun> {
    let ellipsis = cut.ellipsis.as_ref()?;
    let dots = (0..ellipsis.dots).map(|dot| {
        let dot_x = origin.x + x + dot as f32 * ellipsis.advance;
        (ellipsis.glyph, dot_x, origin.y + cut.baseline)
    });
    Some(paint_run(
        &ellipsis.font,
        ellipsis.size,
        ellipsis.synthesis,
        ellipsis.coords.clone(),
        dots,
        color,
    ))
}

/// Converts the glyph runs of a rich layout into paint operations' runs,
/// each painted with the color `colors` gives the span it belongs to, and
/// returns them with the underline of every underlined run.
///
/// An underline is a rectangle under its run's glyphs, placed and sized by
/// the run font's underline metrics, and paints in its span's color too.
pub(crate) fn rich_glyph_runs(
    layout: &RichLayout,
    origin: Point,
    colors: &[Color],
) -> (Vec<GlyphRun>, Vec<(Rect, Color)>) {
    let mut runs = Vec::new();
    let mut underlines = Vec::new();
    let rtl = layout.layout.is_rtl();
    for line in layout.layout.lines() {
        let hanging = line.metrics().hanging_advance;
        let items = line.items().count();
        for (at, item) in line.items().enumerate() {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            if run.run().font_size() == 0.0 {
                continue;
            }
            let color = colors
                .get(run.style().brush as usize)
                .copied()
                .unwrap_or(Color::BLACK);
            let glyphs = run
                .positioned_glyphs()
                .map(|glyph| (glyph.id, origin.x + glyph.x, origin.y + glyph.y));
            runs.push(paint_run(
                run.run().font(),
                run.run().font_size(),
                run.run().synthesis(),
                coords_of(run.run()),
                glyphs,
                color,
            ));
            if run.style().underline.is_some() {
                let metrics = run.run().font_metrics();
                let top = origin.y + run.baseline() - metrics.underline_offset;
                let mut left = origin.x + run.offset();
                let mut right = left + run.advance();
                // The whitespace a wrapped line ends with hangs past its end
                // edge, inside the run that carries it, and is not underlined.
                trim_hanging_whitespace(rtl, at, items, hanging, &mut left, &mut right);
                if right > left {
                    underlines.push((
                        Rect::new(left, top, right, top + metrics.underline_size.max(1.0)),
                        color,
                    ));
                }
            }
        }
    }
    (runs, underlines)
}

/// How far an emboldened outline is pushed outward on every side, as a share
/// of the font size: a stroke of a twenty-fourth of the em, half of it on
/// each side, which brings a regular face close to its bold.
const EMBOLDEN_SHARE: f32 = 1.0 / 48.0;

/// Returns the variation coordinates `run` was shaped at, as
/// [`GlyphRun::coords`] carries them, empty for the default instance.
pub(crate) fn coords_of<B: parley::Brush>(run: &parley::Run<'_, B>) -> Vec<i16> {
    let coords = run.normalized_coords();
    if coords.iter().all(|coord| coord.to_bits() == 0) {
        return Vec::new();
    }
    coords.iter().map(|coord| coord.to_bits()).collect()
}

/// The location in a variable face that `coords`, as
/// [`GlyphRun::coords`] carries them, name.
fn location(coords: &[i16]) -> Vec<NormalizedCoord> {
    coords
        .iter()
        .map(|&coord| NormalizedCoord::from_bits(coord))
        .collect()
}

/// Builds one [`GlyphRun`] out of the glyph identifiers and absolute pen
/// positions `glyphs` yields, painted with `font` at `size` and at the
/// variable instance `coords` name, emboldened and slanted as `synthesis`
/// asks.
///
/// Every glyph's ink is measured with skrifa against that font and instance,
/// once for all sizes, then grown by the farthest a mitered corner of the
/// embolden reaches and sheared by the slant. A color glyph also claims the extent of
/// each color form it has, sheared but not emboldened, since a renderer may
/// draw any of them.
fn paint_run(
    font: &FontData,
    size: f32,
    synthesis: parley::fontique::Synthesis,
    coords: Vec<i16>,
    glyphs: impl Iterator<Item = (u32, f32, f32)>,
    color: Color,
) -> GlyphRun {
    let embolden = if synthesis.embolden() {
        size * EMBOLDEN_SHARE
    } else {
        0.0
    };
    let skew = synthesis.skew().unwrap_or(0.0);
    let slope = skew.to_radians().tan();
    let reach = embolden * EMBOLDEN_MITER_LIMIT;
    // Only a glyph that was never painted before, or one with a color form,
    // makes skrifa read the font, and then once per run.
    let location = LazyCell::new(|| location(&coords));
    let face = LazyCell::new(|| skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok());
    let metrics = LazyCell::new(|| {
        let location = LocationRef::new(&location);
        Some(face.as_ref()?.glyph_metrics(Size::unscaled(), location))
    });
    let colors = LazyCell::new(|| Some(ColorExtents::new(face.as_ref()?, size)));
    let mut painted = Vec::new();
    let mut ink = Rect::default();
    let unit = || {
        let head = face.as_ref().and_then(|face| face.head().ok());
        let per_em = head.map_or(0, |head| head.units_per_em());
        if per_em == 0 {
            0.0
        } else {
            f32::from(per_em).recip()
        }
    };
    EXTENTS.with_borrow_mut(|extents| {
        extents.with(font, &coords, unit, |instance| {
            let units = instance.unit * size;
            for (id, x, y) in glyphs {
                let mut claim = |x_min: f32, y_min: f32, x_max: f32, y_max: f32, reach: f32| {
                    let (x_min, y_min) = (x_min - reach, y_min - reach);
                    let (x_max, y_max) = (x_max + reach, y_max + reach);
                    // The slant moves a point right by its height above the baseline
                    // times the slope.
                    let (low, high) = (y_min * slope, y_max * slope);
                    // Font coordinates grow up, window coordinates down.
                    ink = ink.union(Rect::new(
                        x + x_min + low.min(high),
                        y - y_max,
                        x + x_max + low.max(high),
                        y - y_min,
                    ));
                };
                let glyph = GlyphId::new(id);
                let extent = *instance.glyphs.entry(id).or_insert_with(|| {
                    let mut colored = false;
                    if let Some(colors) = &*colors {
                        colors.each(glyph, LocationRef::new(&location), |_, _, _, _| {
                            colored = true;
                        });
                    }
                    GlyphExtent {
                        outline: metrics.as_ref().and_then(|metrics| metrics.bounds(glyph)),
                        colored,
                    }
                });
                if let Some(bounds) = extent.outline {
                    claim(
                        bounds.x_min * units,
                        bounds.y_min * units,
                        bounds.x_max * units,
                        bounds.y_max * units,
                        reach,
                    );
                }
                if extent.colored
                    && let Some(colors) = &*colors
                {
                    colors.each(
                        glyph,
                        LocationRef::new(&location),
                        |x_min, y_min, x_max, y_max| {
                            claim(x_min, y_min, x_max, y_max, 0.0);
                        },
                    );
                }
                painted.push(PositionedGlyph { id, x, y });
            }
        })
    });
    GlyphRun {
        font: font_blob(font),
        size,
        color,
        glyphs: painted,
        embolden,
        skew,
        coords,
        ink_bounds: expand(ink, 1.0),
    }
}

/// The extents of a face's color glyphs at one size, in font coordinates
/// scaled to logical pixels with y growing up.
struct ColorExtents<'a> {
    /// The face's COLR glyphs.
    colors: ColorGlyphCollection<'a>,
    /// Every available bitmap table, because one table may lack the glyph.
    strikes: [Option<BitmapStrikes<'a>>; 3],
    /// Whether this sbix face has a fixed platform baseline adjustment.
    baseline_adjusted: bool,
    /// The face's bounding box from `head`, which covers a COLR glyph
    /// without a clip box.
    face_box: Option<(f32, f32, f32, f32)>,
    /// Logical pixels per font unit.
    units: f32,
    /// The font size in logical pixels.
    size: f32,
}

impl<'a> ColorExtents<'a> {
    /// Reads the color tables of `face` for text at `size` logical pixels.
    fn new(face: &skrifa::FontRef<'a>, size: f32) -> ColorExtents<'a> {
        let head = face.head().ok();
        let units = head
            .as_ref()
            .map(|head| head.units_per_em())
            .filter(|&upem| upem > 0)
            .map_or(0.0, |upem| size / f32::from(upem));
        let strikes = [BitmapFormat::Sbix, BitmapFormat::Cbdt, BitmapFormat::Ebdt]
            .map(|format| BitmapStrikes::with_format(face, format));
        let baseline_adjusted = strikes[0].is_some()
            && face
                .localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME)
                .any(|name| name.chars().eq("AppleColorEmoji".chars()));
        ColorExtents {
            colors: face.color_glyphs(),
            strikes,
            baseline_adjusted,
            face_box: head.map(|head| {
                (
                    f32::from(head.x_min()) * units,
                    f32::from(head.y_min()) * units,
                    f32::from(head.x_max()) * units,
                    f32::from(head.y_max()) * units,
                )
            }),
            units,
            size,
        }
    }

    /// Calls `claim` with each extent a color or bitmap form of `glyph` can cover:
    /// a COLRv1 clip box, the face's box for a COLR glyph without one, and
    /// the scaled pixels of every strike's bitmap, grown by half a bitmap
    /// pixel for the resampling that enlarges it.
    fn each(
        &self,
        glyph: GlyphId,
        location: LocationRef<'_>,
        mut claim: impl FnMut(f32, f32, f32, f32),
    ) {
        let v1 = self.colors.get_with_format(glyph, ColorGlyphFormat::ColrV1);
        let clip = v1
            .as_ref()
            .and_then(|color| color.bounding_box(location, Size::new(self.size)));
        if let Some(clip) = clip {
            claim(clip.x_min, clip.y_min, clip.x_max, clip.y_max);
        }
        let v0 = self.colors.get_with_format(glyph, ColorGlyphFormat::ColrV0);
        if ((v1.is_some() && clip.is_none()) || v0.is_some())
            && let Some((x_min, y_min, x_max, y_max)) = self.face_box
        {
            claim(x_min, y_min, x_max, y_max);
        }
        for (format, bitmap) in self.bitmaps(glyph) {
            let rect = self.bitmap_bounds(format, &bitmap, 0.0);
            claim(rect.x0, rect.y0, rect.x1, rect.y1);
        }
    }

    fn bitmaps(&self, glyph: GlyphId) -> impl Iterator<Item = (BitmapFormat, BitmapGlyph<'a>)> {
        self.strikes.iter().flatten().flat_map(move |table| {
            let format = table.format();
            table.iter().filter_map(move |strike| {
                let b = strike.get(glyph)?;
                (b.ppem_y > 0.0 && (!matches!(b.data, BitmapData::Mask(_)) || b.ppem_x > 0.0))
                    .then_some((format?, b))
            })
        })
    }

    /// Damage covers the filter margin on both axes. A reveal at the native
    /// pixel size needs only the bitmap edges on that axis.
    fn bitmap_bounds(&self, format: BitmapFormat, bitmap: &BitmapGlyph<'_>, physical: f32) -> Rect {
        let scale_y = self.size / bitmap.ppem_y;
        let ppem_x = if matches!(bitmap.data, BitmapData::Mask(_)) {
            bitmap.ppem_x
        } else {
            bitmap.ppem_y
        };
        let scale_x = self.size / ppem_x;
        let (outer_x, outer_y) = if self.baseline_adjusted && format == BitmapFormat::Sbix {
            (0.0, -self.size / 8.0)
        } else {
            (bitmap.bearing_x * self.units, bitmap.bearing_y * self.units)
        };
        let left = outer_x + scale_x * bitmap.inner_bearing_x;
        let mut top = outer_y + scale_y * bitmap.inner_bearing_y;
        if bitmap.placement_origin == Origin::BottomLeft {
            top += scale_y * bitmap.height as f32;
        }
        let bottom = top - scale_y * bitmap.height as f32;
        let right = left + scale_x * bitmap.width as f32;
        let reach_x = if physical == ppem_x {
            0.0
        } else {
            scale_x * 0.5
        };
        let reach_y = if physical == bitmap.ppem_y {
            0.0
        } else {
            scale_y * 0.5
        };
        Rect::new(
            left - reach_x,
            bottom - reach_y,
            right + reach_x,
            top + reach_y,
        )
    }

    /// Selects by format and physical ppem without sorting or decoding images.
    fn selected_bitmap(
        &self,
        glyph: GlyphId,
        scale: f32,
        has_outline: impl FnOnce() -> bool,
    ) -> Option<Rect> {
        let physical = self.size * scale;
        let mut best = None;
        for (format, bitmap) in self.bitmaps(glyph) {
            let mask = matches!(bitmap.data, BitmapData::Mask(_));
            let native = bitmap.ppem_x == physical && bitmap.ppem_y == physical;
            if !usable_bitmap(format, &bitmap) {
                continue;
            }
            let target = if mask {
                physical.ceil()
            } else {
                (physical * 64.0).round() / 64.0
            };
            let rank = |ppem: f32| {
                let value = ppem as i32;
                (ppem < target, if ppem < target { -value } else { value })
            };
            let key = (
                mask,
                !mask && format != BitmapFormat::Sbix,
                mask && !native,
                rank(bitmap.ppem_y),
                if mask {
                    rank(bitmap.ppem_x)
                } else {
                    (false, 0)
                },
            );
            if best.as_ref().is_none_or(|(prior, _)| key < *prior) {
                best = Some((key, self.bitmap_bounds(format, &bitmap, physical)));
            }
        }
        let ((_, _, nonnative_mask, _, _), bounds) = best?;
        (!(nonnative_mask && has_outline())).then_some(bounds)
    }
}

/// Rejects unsupported forms and inconsistent dimensions using only metadata.
/// PNG chunk checksums and image data are checked during rendering.
fn usable_bitmap(format: BitmapFormat, bitmap: &BitmapGlyph<'_>) -> bool {
    let (w, h) = (bitmap.width, bitmap.height);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return false;
    }
    match &bitmap.data {
        BitmapData::Mask(mask) => {
            let row = w * u32::from(mask.bpp);
            if mask.is_packed {
                mask.data.len() >= (row * h).div_ceil(8) as usize
            } else {
                mask.data.len() == (row.div_ceil(8) * h) as usize
            }
        }
        BitmapData::Bgra(data) => {
            format != BitmapFormat::Ebdt && data.len() == (w * h * 4) as usize
        }
        BitmapData::Png(data) => {
            format != BitmapFormat::Ebdt
                && data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                && data.get(16..20) == Some(&w.to_be_bytes())
                && data.get(20..24) == Some(&h.to_be_bytes())
                && matches!(
                    data.get(24..33),
                    Some([8 | 16, 2 | 6, 0, 0, 0 | 1, ..] | [1 | 2 | 4 | 8, 3, 0, 0, 0 | 1, ..])
                )
        }
    }
}

/// Includes all four edges even when a run's advance is zero.
pub(crate) fn include_edges(a: Rect, b: Rect) -> Rect {
    Rect::new(
        a.x0.min(b.x0),
        a.y0.min(b.y0),
        a.x1.max(b.x1),
        a.y1.max(b.y1),
    )
}

/// Bounds along one axis of a cubic, including its interior extrema.
fn cubic_range(start: f32, first: f32, second: f32, end: f32) -> (f32, f32) {
    let mut low = start.min(end);
    let mut high = start.max(end);
    if first.min(second) < low || first.max(second) > high {
        let c = first - start;
        let b = second - first - c;
        let a = end - second - (second - first) - b;
        let discriminant = b * b - a * c;
        if discriminant >= 0.0 {
            let q = -b - discriminant.sqrt().copysign(b);
            for t in [q / a, c / q] {
                if t > 0.0 && t < 1.0 {
                    let v = start + t * (3.0 * c + t * (3.0 * b + t * a));
                    low = low.min(v);
                    high = high.max(v);
                }
            }
        }
    }
    (low, high)
}

/// Measures a closed outline after synthetic weight and slant are applied.
/// Smooth edges lie within one stroke radius. Only an outer miter can
/// reach farther, and only at its own join.
struct OutlineInk {
    radius: f32,
    slope: f32,
    bounds: Rect,
    start: FontPoint<f32>,
    at: FontPoint<f32>,
    first_direction: Option<FontPoint<f32>>,
    incoming: Option<FontPoint<f32>>,
}

impl OutlineInk {
    fn new(radius: f32, slope: f32) -> Self {
        Self {
            radius,
            slope,
            bounds: NO_POINTS,
            start: FontPoint::default(),
            at: FontPoint::default(),
            first_direction: None,
            incoming: None,
        }
    }

    fn join(&mut self, outgoing: FontPoint<f32>) {
        let Some(incoming) = self.incoming else {
            self.first_direction = Some(outgoing);
            return;
        };
        let dot = incoming.x * outgoing.x + incoming.y * outgoing.y;
        if 1.0 + dot >= 2.0 / EMBOLDEN_MITER_LIMIT.powi(2) {
            let turn = incoming.x * outgoing.y - incoming.y * outgoing.x;
            let sum = incoming + outgoing;
            let tip = self.at
                + FontPoint::new(sum.y, -sum.x) * (self.radius.copysign(turn) / (1.0 + dot));
            let x = tip.x + self.slope * tip.y;
            self.bounds = include_edges(self.bounds, Rect::new(x, tip.y, x, tip.y));
        }
    }

    fn segment(&mut self, first: FontPoint<f32>, second: FontPoint<f32>, end: FontPoint<f32>) {
        let start = self.at;
        let direction = |from, toward: [FontPoint<f32>; 3]| {
            let delta = toward.into_iter().find(|p| *p != from)? - from;
            Some(delta / (delta.x * delta.x + delta.y * delta.y).sqrt())
        };
        let Some(outgoing) = direction(start, [first, second, end]) else {
            return;
        };
        self.join(outgoing);
        self.incoming = direction(end, [second, first, start]).map(|d| -d);
        self.at = end;

        let x = |p: FontPoint<f32>| p.x + self.slope * p.y;
        let (left, right) = cubic_range(x(start), x(first), x(second), x(end));
        let (low, high) = cubic_range(start.y, first.y, second.y, end.y);
        let dx = self.radius * (1.0 + self.slope * self.slope).sqrt();
        self.bounds = include_edges(
            self.bounds,
            Rect::new(left - dx, low - self.radius, right + dx, high + self.radius),
        );
    }
}

impl OutlinePen for OutlineInk {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = FontPoint::new(x, y);
        self.at = self.start;
        self.first_direction = None;
        self.incoming = None;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = FontPoint::new(x, y);
        self.segment(self.at, end, end);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let control = FontPoint::new(cx, cy);
        let end = FontPoint::new(x, y);
        self.segment(
            self.at + (control - self.at) * (2.0 / 3.0),
            end + (control - end) * (2.0 / 3.0),
            end,
        );
    }

    fn curve_to(&mut self, cx: f32, cy: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.segment(
            FontPoint::new(cx, cy),
            FontPoint::new(cx1, cy1),
            FontPoint::new(x, y),
        );
    }

    fn close(&mut self) {
        self.line_to(self.start.x, self.start.y);
        if let Some(first) = self.first_direction {
            self.join(first);
        }
    }
}

/// The traversal pushes at most one clip and one transform per level,
/// in addition to the initial state and the root clip.
const PAINT_STACK: usize = skrifa::raw::limits::MAX_RECURSION_DEPTH + 2;

type InkPoint = FontPoint<f32>;

fn cross(a: InkPoint, b: InkPoint) -> f32 {
    a.x * b.y - a.y * b.x
}

fn add_point(bounds: &mut Rect, p: InkPoint) {
    *bounds = include_edges(*bounds, Rect::new(p.x, p.y, p.x, p.y));
}

const NO_POINTS: Rect = Rect::new(
    f32::INFINITY,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
);

#[derive(Clone, Copy)]
enum Clip {
    Box(BoundingBox<f32>),
    Glyph(GlyphId),
}

const MAX_CORNERS: usize = PAINT_STACK * 4;

fn box_corners(b: BoundingBox<f32>, transform: Transform) -> [InkPoint; 4] {
    let point = |x, y| {
        let (x, y) = transform.transform(x, y);
        InkPoint::new(x, y)
    };
    let mut corners = [
        point(b.x_min, b.y_min),
        point(b.x_max, b.y_min),
        point(b.x_max, b.y_max),
        point(b.x_min, b.y_max),
    ];
    if cross(corners[1] - corners[0], corners[3] - corners[0]) < 0.0 {
        corners.swap(1, 3);
    }
    corners
}

/// Cuts a counterclockwise convex polygon at the directed edge from a to b.
fn cut_polygon(points: &mut [InkPoint], count: usize, a: InkPoint, b: InkPoint) -> usize {
    let side = |p| cross(b - a, p - a);
    let poly = &mut points[..count];
    let inside = |p| side(p) > 0.0;
    let Some(outside) = poly.iter().position(|&p| !inside(p)) else {
        return count;
    };
    poly.rotate_left(outside);
    let Some(first) = poly.iter().position(|&p| inside(p)) else {
        return 0;
    };
    poly.rotate_left(first);
    let kept = poly.iter().take_while(|&&p| inside(p)).count();
    let crossing = |p, q| p + (q - p) * (side(p) / (side(p) - side(q)));
    let enter = crossing(poly[count - 1], poly[0]);
    let leave = crossing(poly[kept - 1], poly[kept]);
    points[kept] = leave;
    points[kept + 1] = enter;
    kept + 2
}

/// The boundary of the intersection consists of outline segments inside the
/// convex clip and clip edges inside the nonzero winding fill. Their extrema
/// occur on the clipped segments or at enclosed clip vertices.
struct ClippedOutline<'a> {
    corners: &'a [InkPoint],
    winding: &'a mut [i32],
    bounds: Rect,
    start: InkPoint,
    at: InkPoint,
}

impl ClippedOutline<'_> {
    fn line(&mut self, end: InkPoint) {
        let start = self.at;
        self.at = end;
        if start == end {
            return;
        }
        let delta = end - start;
        let (mut enter, mut leave) = (0.0f32, 1.0f32);
        let mut previous = self.corners.last().copied().unwrap_or_default();
        for (&corner, winding) in self.corners.iter().zip(&mut *self.winding) {
            let side = cross(delta, corner - start);
            if start.y <= corner.y && end.y > corner.y && side > 0.0 {
                *winding += 1;
            } else if end.y <= corner.y && start.y > corner.y && side < 0.0 {
                *winding -= 1;
            }
            let edge = corner - previous;
            let from = cross(edge, start - previous);
            let to = cross(edge, end - previous);
            if from < 0.0 && to < 0.0 {
                leave = -1.0;
            } else if from < 0.0 {
                enter = enter.max(from / (from - to));
            } else if to < 0.0 {
                leave = leave.min(from / (from - to));
            }
            previous = corner;
        }
        if enter <= leave {
            add_point(&mut self.bounds, start + delta * enter);
            add_point(&mut self.bounds, start + delta * leave);
        }
    }
}

impl OutlinePen for ClippedOutline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = InkPoint::new(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(InkPoint::new(x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let control = InkPoint::new(cx, cy);
        let end = InkPoint::new(x, y);
        let a = self.at + (control - self.at) * (2.0 / 3.0);
        let b = end + (control - end) * (2.0 / 3.0);
        self.curve_to(a.x, a.y, b.x, b.y, x, y);
    }

    fn curve_to(&mut self, cx: f32, cy: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let start = self.at;
        let a = InkPoint::new(cx, cy);
        let b = InkPoint::new(cx1, cy1);
        let end = InkPoint::new(x, y);
        if start == a && a == b && b == end {
            return;
        }
        let mut previous = self.corners.last().copied().unwrap_or_default();
        if self.corners.iter().all(|&corner| {
            let edge = corner - previous;
            previous = corner;
            [start, a, b, end]
                .iter()
                .all(|&p| cross(edge, p - corner) >= 0.0)
        }) {
            let (left, right) = cubic_range(start.x, a.x, b.x, end.x);
            let (low, high) = cubic_range(start.y, a.y, b.y, end.y);
            self.bounds = include_edges(self.bounds, Rect::new(left, low, right, high));
            self.line(end);
            return;
        }
        let extent = |p: InkPoint| p.x.abs().max(p.y.abs());
        let bend = extent(start - a * 2.0 + b).max(extent(a - b * 2.0 + end));
        let steps = (96.0 * bend).sqrt().ceil().clamp(1.0, 256.0) as u32;
        for step in 1..steps {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            self.line(
                start * (u * u * u)
                    + a * (3.0 * u * u * t)
                    + b * (3.0 * u * t * t)
                    + end * (t * t * t),
            );
        }
        self.line(end);
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

/// Measures the union of clipped fills in slanted, scaled font coordinates.
struct ColorInk<'a> {
    outlines: &'a skrifa::OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
    transforms: [Transform; PAINT_STACK],
    transform: usize,
    clips: [(Clip, usize); PAINT_STACK],
    clip: usize,
    bounds: Rect,
    missing: bool,
}

impl<'a> ColorInk<'a> {
    fn new(
        outlines: &'a skrifa::OutlineGlyphCollection<'a>,
        location: LocationRef<'a>,
        units: f32,
        slope: f32,
    ) -> Self {
        let base = Transform::from_elements([units, 0.0, slope * units, units, 0.0, 0.0]);
        Self {
            outlines,
            location,
            transforms: [base; PAINT_STACK],
            transform: 0,
            clips: [(Clip::Glyph(GlyphId::new(0)), 0); PAINT_STACK],
            clip: 0,
            bounds: Rect::default(),
            missing: false,
        }
    }

    fn push_clip(&mut self, clip: Clip) {
        self.clips[self.clip] = (clip, self.transform);
        self.clip += 1;
    }

    fn fill_bounds(&self) -> Option<Rect> {
        let clips = &self.clips[..self.clip];
        let mut points = [InkPoint::default(); MAX_CORNERS];
        let mut count = 0;
        for &(clip, index) in clips {
            let Clip::Box(b) = clip else { continue };
            let corners = box_corners(b, self.transforms[index]);
            if !corners.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
                return None;
            }
            if b.x_min >= b.x_max
                || b.y_min >= b.y_max
                || cross(corners[1] - corners[0], corners[3] - corners[0]) == 0.0
            {
                return Some(Rect::default());
            }
            if count == 0 {
                points[..4].copy_from_slice(&corners);
                count = 4;
            } else {
                for i in 0..4 {
                    count = cut_polygon(&mut points, count, corners[i], corners[(i + 1) % 4]);
                    if count < 3 {
                        return Some(Rect::default());
                    }
                }
            }
        }
        let corners = &points[..count];
        let mut bounds = None;
        for &(clip, index) in clips {
            let Clip::Glyph(id) = clip else { continue };
            let outline = self.outlines.get(id)?;
            let settings = DrawSettings::unhinted(Size::unscaled(), self.location);
            let transform = self.transforms[index];
            let mut winding = [0; MAX_CORNERS];
            let pen = ClippedOutline {
                corners,
                winding: &mut winding[..count],
                start: InkPoint::default(),
                at: InkPoint::default(),
                bounds: NO_POINTS,
            };
            let mut pen = TransformSink::new(pen, transform);
            outline.draw(settings, &mut pen).ok()?;
            let mut b = pen.into_inner().bounds;
            for (&corner, &w) in corners.iter().zip(&winding) {
                if w != 0 {
                    add_point(&mut b, corner);
                }
            }
            bounds = Some(bounds.map_or(b, |prior: Rect| prior.intersect(b)));
        }
        bounds.or_else(|| {
            let mut b = NO_POINTS;
            for &p in corners {
                add_point(&mut b, p);
            }
            (!corners.is_empty()).then_some(b)
        })
    }
}

impl ColorPainter for ColorInk<'_> {
    fn push_transform(&mut self, transform: Transform) {
        let next = self.transforms[self.transform] * transform;
        self.missing |= !next.elements().into_iter().all(f32::is_finite);
        self.transform += 1;
        self.transforms[self.transform] = next;
    }

    fn pop_transform(&mut self) {
        self.transform -= 1;
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.push_clip(Clip::Glyph(glyph));
    }

    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        self.push_clip(Clip::Box(b));
    }

    fn pop_clip(&mut self) {
        self.clip -= 1;
    }

    fn fill(&mut self, _: Brush<'_>) {
        match self.fill_bounds() {
            Some(b) if b.is_empty() => {}
            Some(b) if [b.x0, b.y0, b.x1, b.y1].into_iter().all(f32::is_finite) => {
                self.bounds = self.bounds.union(b);
            }
            _ => self.missing = true,
        }
    }

    fn push_layer(&mut self, _: CompositeMode) {}
}

/// Includes positioned outline, color and bitmap bounds, using the run's
/// font metrics when bounds are unavailable. Empty outlines add no ink.
pub(crate) fn include_positioned_ink(
    run: &parley::GlyphRun<'_, u32>,
    location: &mut Vec<NormalizedCoord>,
    fallback: Rect,
    ink: &mut Option<Rect>,
) {
    let mut include = |rect| *ink = Some(ink.map_or(rect, |bounds| include_edges(bounds, rect)));
    let shaped = run.run();
    let font = shaped.font();
    let Ok(face) = skrifa::FontRef::from_index(font.data.as_ref(), font.index) else {
        include(fallback);
        return;
    };
    let coords = shaped.normalized_coords();
    location.clear();
    if coords.iter().any(|coord| coord.to_bits() != 0) {
        location.extend(
            coords
                .iter()
                .map(|coord| NormalizedCoord::from_bits(coord.to_bits())),
        );
    }
    let location = LocationRef::new(location);
    let size = Size::new(shaped.font_size());
    let metrics = face.glyph_metrics(size, location);
    let scale = smudge_core::window::scale();
    let synthesis = shaped.synthesis();
    let slope = synthesis.skew().unwrap_or_default().to_radians().tan();
    let radius = if synthesis.embolden() {
        (shaped.font_size() * EMBOLDEN_SHARE).min(smudge_core::paint::MAX_EMBOLDEN)
    } else {
        0.0
    };
    let colors = ColorExtents::new(&face, shaped.font_size());
    if colors.units <= 0.0 {
        include(fallback);
        return;
    }
    let colr = face
        .colr()
        .ok()
        .filter(|_| skrifa::color::ColorPalettes::new(&face).get(0).is_some());
    let outlines = face.outline_glyphs();
    for glyph in run.positioned_glyphs() {
        let mut claim = |left: f32, low: f32, right: f32, high: f32, slope: f32| {
            if high <= low || right <= left {
                return;
            }
            let left = left + (low * slope).min(high * slope);
            let right = right + (low * slope).max(high * slope);
            let rect = Rect::new(
                glyph.x + (left * scale).floor() / scale,
                glyph.y - (high * scale).ceil() / scale,
                glyph.x + (right * scale).ceil() / scale,
                glyph.y - (low * scale).floor() / scale,
            );
            if [rect.x0, rect.x1, rect.y0, rect.y1]
                .iter()
                .all(|v| v.is_finite())
            {
                include(rect);
            } else {
                include(fallback);
            }
        };
        let id = GlyphId::new(glyph.id);
        if colr.is_some()
            && let Some(v1) = colors.colors.get_with_format(id, ColorGlyphFormat::ColrV1)
        {
            let mut painter = ColorInk::new(&outlines, location, colors.units, slope);
            let painted = v1.paint(location, &mut painter);
            let b = painter.bounds;
            claim(b.x0, b.y0, b.x1, b.y1, 0.0);
            if painted.is_err() || painter.missing {
                include(fallback);
            }
            continue;
        }
        let mut claim_outline = |id, radius| {
            if let Some(path) = outlines.get(id) {
                let mut pen = OutlineInk::new(radius, slope);
                path.draw(DrawSettings::unhinted(size, location), &mut pen)
                    .ok()?;
                let b = pen.bounds;
                if b.x0 <= b.x1 {
                    claim(b.x0, b.y0, b.x1, b.y1, 0.0);
                    return Some(());
                }
            }
            let b = metrics.bounds(id)?;
            claim(b.x_min, b.y_min, b.x_max, b.y_max, slope);
            Some(())
        };
        if let Some(colr) = &colr
            && let Some(layers) = colr.v0_base_glyph(id)
        {
            let mut missing = layers.is_empty();
            for layer in layers {
                if colr
                    .v0_layer(layer)
                    .and_then(|(id, _)| claim_outline(id.into(), 0.0))
                    .is_none()
                {
                    missing = true;
                }
            }
            if missing {
                include(fallback);
            }
            continue;
        }
        if let Some(b) = colors.selected_bitmap(id, scale, || {
            metrics
                .bounds(id)
                .is_some_and(|b| b.x_max > b.x_min && b.y_max > b.y_min)
                && outlines.get(id).is_some()
        }) {
            claim(b.x0, b.y0, b.x1, b.y1, slope);
        } else if claim_outline(id, radius).is_none() {
            include(fallback);
        }
    }
}

/// Resolves the ellipsis glyph truncation appends, measured with the font
/// and size of the run it ends.
///
/// The horizontal ellipsis stands in for the cut text, or three full stops
/// when the font maps no ellipsis. Returns `None` when the font maps
/// neither, so truncation looks for the ellipsis elsewhere.
pub(crate) fn ellipsis_glyph(run: &parley::Run<'_, ()>) -> Option<Ellipsis> {
    ellipsis_from_marks(run, &[('\u{2026}', 1), ('.', 3)])
}

/// Measures the first available marker as it draws in one run's font.
pub(crate) fn ellipsis_from_marks(
    run: &parley::Run<'_, ()>,
    choices: &[(char, u32)],
) -> Option<Ellipsis> {
    let font = run.font();
    let font_size = run.font_size();
    let coords = coords_of(run);
    let face = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let charmap = face.charmap();
    let (glyph, dots) = choices
        .iter()
        .find_map(|&(mark, dots)| charmap.map(mark).map(|glyph| (glyph.to_u32(), dots)))?;
    let location = location(&coords);
    let metrics = face.glyph_metrics(Size::new(font_size), LocationRef::new(&location));
    let advance = metrics.advance_width(GlyphId::new(glyph)).unwrap_or(0.0);
    Some(Ellipsis {
        font: font.clone(),
        size: font_size,
        synthesis: run.synthesis(),
        coords,
        glyph,
        dots,
        advance,
    })
}

/// Measures a fallback marker with the requested weight and slant.
pub(crate) fn marker_from_face(
    info: &fontique::FontInfo,
    cache: &mut fontique::SourceCache,
    style: &crate::style::TextStyle,
    mark: char,
    dots: u32,
) -> Option<Ellipsis> {
    let data = info.load(Some(cache))?;
    let face = skrifa::FontRef::from_index(data.as_ref(), info.index()).ok()?;
    let glyph = face.charmap().map(mark)?;
    let synthesis = info.synthesis(Default::default(), style.slant(), style.weight);
    let location = face
        .axes()
        .location(synthesis.variation_settings().iter().copied());
    let advance = face
        .glyph_metrics(Size::new(style.size), &location)
        .advance_width(glyph)
        .unwrap_or(0.0);
    let coords = if location.coords().iter().all(|coord| coord.to_bits() == 0) {
        Vec::new()
    } else {
        location
            .coords()
            .iter()
            .map(|coord| coord.to_bits())
            .collect()
    };
    Some(Ellipsis {
        font: FontData::new(data, info.index()),
        size: style.size,
        synthesis,
        coords,
        glyph: glyph.to_u32(),
        dots,
        advance,
    })
}

/// Returns the [`FontBlob`] for parley's font data, reusing the blob the font
/// collection already holds.
fn font_blob(font: &FontData) -> FontBlob {
    FONT_BLOBS.with(|cache| {
        cache
            .borrow_mut()
            .entry((font.data.id(), font.index))
            .or_insert_with(|| {
                let (data, id) = font.data.clone().into_raw_parts();
                FontBlob {
                    id,
                    data,
                    index: font.index,
                }
            })
            .clone()
    })
}

/// Grows a non-empty rectangle by `by` pixels on every side.
fn expand(rect: Rect, by: f32) -> Rect {
    if rect.is_empty() {
        rect
    } else {
        Rect::new(rect.x0 - by, rect.y0 - by, rect.x1 + by, rect.y1 + by)
    }
}

#[cfg(test)]
#[path = "glyphs_tests.rs"]
mod tests;
