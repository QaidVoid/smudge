//! Checks of a font's color tables before vello reads them.
//!
//! vello draws COLR and bitmap glyphs itself and unwraps several parses of
//! those optional tables: `head`, `CPAL` and its color records, the COLR
//! paint graph and the PNG frame of a bitmap. A glyph is handed to vello only
//! when the form vello would pick for it parses and paints here first, with
//! skrifa, the same parse the CPU renderer uses. Every other glyph is drawn
//! by the encoder from its outline, so vello never reads the corrupt table.

use std::collections::HashMap;
use std::io::Cursor;

use skrifa::bitmap::{BitmapData, BitmapGlyph};
use skrifa::color::{Brush, ColorPainter, CompositeMode, Transform};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::raw::TableProvider;
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use smudge_core::paint::FontBlob;

/// The most variable instances whose verdicts a font keeps before it
/// starts over, so text whose weight moves cannot grow the map without end.
const MAX_INSTANCES: usize = 256;

/// The widest or tallest color bitmap a glyph may have, the same bound the
/// CPU renderer puts on a glyph image, so a hostile size never reaches an
/// allocation.
const MAX_BITMAP_SIDE: u32 = 4096;

/// The verdicts of every font the encoder has drawn, by font id and face
/// index.
#[derive(Default)]
pub(crate) struct ColorChecks {
    /// What each face allows.
    fonts: HashMap<(u64, u32), FontChecks>,
}

/// What one face's tables allow.
struct FontChecks {
    /// Whether vello takes its color path for the face, which it does when
    /// COLR and CPAL parse or the face has bitmap strikes.
    color: bool,
    /// Whether `head` parses, which vello's color path unwraps.
    head: bool,
    /// Whether vello may draw each glyph, by variable instance.
    verdicts: HashMap<Box<[i16]>, HashMap<u32, bool>>,
}

impl ColorChecks {
    /// Returns whether vello may draw every glyph of `font` without a
    /// check, because it never takes its color path for the face.
    pub(crate) fn plain(&mut self, font: &FontBlob) -> bool {
        !self.font(font).color
    }

    /// Returns whether vello may be handed a run of `font` at all. vello's
    /// color path unwraps `head` before it reads any glyph, so a face that
    /// takes that path with a `head` that does not parse never reaches it.
    pub(crate) fn usable(&mut self, font: &FontBlob) -> bool {
        let checks = self.font(font);
        !checks.color || checks.head
    }

    /// Returns whether vello may draw `glyph` of `font` at the variable
    /// instance `coords` name, checking and remembering it on first use.
    pub(crate) fn drawable(&mut self, font: &FontBlob, coords: &[i16], glyph: u32) -> bool {
        let checks = self.font(font);
        if !checks.color {
            return true;
        }
        if !checks.head {
            return false;
        }
        if let Some(&verdict) = checks.verdicts.get(coords).and_then(|map| map.get(&glyph)) {
            return verdict;
        }
        let verdict = face(font).is_some_and(|face| check(&face, coords, glyph));
        if !checks.verdicts.contains_key(coords) && checks.verdicts.len() >= MAX_INSTANCES {
            checks.verdicts.clear();
        }
        checks
            .verdicts
            .entry(coords.into())
            .or_default()
            .insert(glyph, verdict);
        verdict
    }

    /// Returns the checks of `font`, reading its tables on first use.
    fn font(&mut self, font: &FontBlob) -> &mut FontChecks {
        self.fonts
            .entry((font.id, font.index))
            .or_insert_with(|| match face(font) {
                Some(face) => FontChecks {
                    color: (face.colr().is_ok() && face.cpal().is_ok())
                        || !face.bitmap_strikes().is_empty(),
                    head: face.head().is_ok(),
                    verdicts: HashMap::new(),
                },
                None => FontChecks {
                    color: false,
                    head: false,
                    verdicts: HashMap::new(),
                },
            })
    }
}

/// Parses the face `font` names.
fn face(font: &FontBlob) -> Option<FontRef<'_>> {
    FontRef::from_index(font.data.as_ref().as_ref(), font.index).ok()
}

/// Checks the form vello picks for `glyph`: its COLR glyph if it has one,
/// else its bitmaps, else its outline, which needs no check.
fn check(face: &FontRef<'_>, coords: &[i16], glyph: u32) -> bool {
    let glyph = GlyphId::new(glyph);
    let location: Vec<NormalizedCoord> = coords
        .iter()
        .map(|&coord| NormalizedCoord::from_bits(coord))
        .collect();
    let location = LocationRef::new(&location);
    if let Some(color) = face.color_glyphs().get(glyph) {
        let Ok(cpal) = face.cpal() else {
            return false;
        };
        if !matches!(cpal.color_records_array(), Some(Ok(_))) {
            return false;
        }
        let Ok(head) = face.head() else {
            return false;
        };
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
            return false;
        }
        let mut painter = Checker {
            valid: true,
            transforms: vec![Transform::default()],
        };
        return color.paint(location, &mut painter).is_ok() && painter.valid;
    }
    face.bitmap_strikes()
        .iter()
        .filter_map(|strike| strike.get(glyph))
        .all(|bitmap| bitmap_decodes(&bitmap))
}

/// Returns whether `bitmap` is a color bitmap that decodes to its own size,
/// as both renderers require.
fn bitmap_decodes(bitmap: &BitmapGlyph<'_>) -> bool {
    let (width, height) = (bitmap.width, bitmap.height);
    if width == 0
        || height == 0
        || width > MAX_BITMAP_SIDE
        || height > MAX_BITMAP_SIDE
        || !bitmap.ppem_y.is_finite()
        || bitmap.ppem_y <= 0.0
    {
        return false;
    }
    match bitmap.data {
        BitmapData::Png(data) => {
            let Some(mut reader) = png_reader(data, width, height) else {
                return false;
            };
            let Some(size) = reader.output_buffer_size() else {
                return false;
            };
            let mut pixels = vec![0; size];
            reader
                .next_frame(&mut pixels)
                .is_ok_and(|info| info.width == width && info.height == height)
        }
        BitmapData::Bgra(data) => u64::from(width) * u64::from(height) * 4 == data.len() as u64,
        BitmapData::Mask(_) => false,
    }
}

/// Reads the header of a PNG that must be `width` by `height` 8-bit RGBA
/// after expanding to alpha and stripping 16-bit channels, as vello asks,
/// or `None` when it claims anything else, before any pixel buffer is
/// allocated.
fn png_reader(data: &[u8], width: u32, height: u32) -> Option<png::Reader<Cursor<&[u8]>>> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let reader = decoder.read_info().ok()?;
    let fits = (reader.info().width, reader.info().height) == (width, height)
        && reader.output_color_type() == (png::ColorType::Rgba, png::BitDepth::Eight);
    fits.then_some(reader)
}

/// A painter that draws nothing and only notes whether a brush carries an
/// alpha vello refuses: one that is negative or not finite.
struct Checker {
    /// Cleared by the first brush vello would refuse.
    valid: bool,
    /// The transforms pushed so far, each composed with those below it.
    transforms: Vec<Transform>,
}

impl Checker {
    /// Notes whether `brush` carries only alphas, offsets and geometry both
    /// renderers accept, reached through `brush_transform` on top of the
    /// pushed transforms. The geometry rule is the CPU renderer's, so a
    /// glyph whose paint fails there is kept from vello too.
    fn check(&mut self, brush: &Brush<'_>, brush_transform: Option<Transform>) {
        let top = *self.transforms.last().unwrap_or(&Transform::default());
        let transform = brush_transform.map_or(top, |inner| top * inner);
        self.valid &= !malformed(brush, &transform);
        let fine = |alpha: f32| alpha.is_finite() && alpha >= 0.0;
        let stops_fine = |stops: &[skrifa::color::ColorStop]| {
            stops
                .iter()
                .all(|stop| fine(stop.alpha) && stop.offset.is_finite())
        };
        self.valid &= match brush {
            Brush::Solid { alpha, .. } => fine(*alpha),
            Brush::LinearGradient { color_stops, .. }
            | Brush::RadialGradient { color_stops, .. }
            | Brush::SweepGradient { color_stops, .. } => stops_fine(color_stops),
        };
    }
}

impl ColorPainter for Checker {
    fn push_transform(&mut self, transform: Transform) {
        let top = *self.transforms.last().unwrap_or(&Transform::default());
        self.transforms.push(top * transform);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, _glyph: GlyphId) {}

    fn push_clip_box(&mut self, _clip_box: BoundingBox<f32>) {}

    fn pop_clip(&mut self) {}

    fn fill(&mut self, brush: Brush<'_>) {
        self.check(&brush, None);
    }

    fn fill_glyph(&mut self, _glyph: GlyphId, transform: Option<Transform>, brush: Brush<'_>) {
        self.check(&brush, transform);
    }

    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

/// Returns whether `brush` is a gradient the CPU renderer refuses to paint:
/// one with a coordinate, radius or angle that is not finite, a negative
/// radius, or a `transform` into its space that is not finite or flattens it.
fn malformed(brush: &Brush<'_>, transform: &Transform) -> bool {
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
    let determinant = transform.xx * transform.yy - transform.yx * transform.xy;
    !geometry
        || !finite(&[
            transform.xx,
            transform.yx,
            transform.xy,
            transform.yy,
            transform.dx,
            transform.dy,
        ])
        || !determinant.is_finite()
        || determinant == 0.0
}

#[cfg(test)]
#[path = "color_check_tests.rs"]
mod tests;
