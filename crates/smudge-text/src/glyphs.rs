//! Conversion of a laid out text block into the glyph runs paint operations
//! carry.
//!
//! The conversion turns parley's positioned glyphs into the library's own
//! [`GlyphRun`], which carries the font as plain bytes so that paint
//! operations never depend on parley. Each run's ink bounds are measured with
//! skrifa and cover every glyph's outline and color forms plus one logical
//! pixel on every side for anti-aliasing, which is the area renderers may
//! rely on for damage.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

use parley::FontData;
use parley::PositionedLayoutItem;
use skrifa::GlyphId;
use skrifa::MetadataProvider;
use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapStrikes, Origin};
use skrifa::color::{ColorGlyphCollection, ColorGlyphFormat};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::raw::TableProvider;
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
/// Every glyph's ink is measured with skrifa against that font, size and
/// instance, then grown by the farthest a mitered corner of the embolden
/// reaches and sheared by the slant. A color glyph also claims the extent of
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
    // skrifa reads the font once per run, not once per glyph.
    let location = location(&coords);
    let face = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok();
    let metrics = face
        .as_ref()
        .map(|face| face.glyph_metrics(Size::new(size), LocationRef::new(&location)));
    let colors = face.as_ref().map(|face| ColorExtents::new(face, size));
    let mut painted = Vec::new();
    let mut ink = Rect::default();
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
        if let Some(bounds) = metrics.as_ref().and_then(|metrics| metrics.bounds(glyph)) {
            claim(
                bounds.x_min,
                bounds.y_min,
                bounds.x_max,
                bounds.y_max,
                reach,
            );
        }
        if let Some(colors) = &colors {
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
        let all = self.strikes.iter().flatten().flat_map(|table| {
            let baseline_adjusted =
                self.baseline_adjusted && table.format() == Some(BitmapFormat::Sbix);
            table.iter().map(move |strike| (strike, baseline_adjusted))
        });
        for (strike, baseline_adjusted) in all {
            let Some(bitmap) = strike.get(glyph) else {
                continue;
            };
            if !bitmap.ppem_y.is_finite() || bitmap.ppem_y <= 0.0 {
                continue;
            }
            let scale_y = self.size / bitmap.ppem_y;
            let scale_x = if matches!(bitmap.data, BitmapData::Mask(_)) {
                if !bitmap.ppem_x.is_finite() || bitmap.ppem_x <= 0.0 {
                    continue;
                }
                self.size / bitmap.ppem_x
            } else {
                scale_y
            };
            let (outer_x, outer_y) = if baseline_adjusted {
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
            let (reach_x, reach_y) = (scale_x * 0.5, scale_y * 0.5);
            claim(
                left - reach_x,
                bottom - reach_y,
                right + reach_x,
                top + reach_y,
            );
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

/// Measures a marker from a loaded face when ordinary family/weight
/// matching could not shape it, honoring the requested variable weight.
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
    let synthesis = info.synthesis(Default::default(), Default::default(), style.weight);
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
