//! Bounded scenes and strike decodes for GPU color glyphs.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapGlyph, BitmapStrikes, Origin};
use skrifa::color::ColorGlyphFormat;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::DrawSettings;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use smudge_core::geometry::Color;
use smudge_core::paint::{FontBlob, GlyphRun, PositionedGlyph};
use vello::Scene;
use vello::kurbo::{Affine, BezPath, Rect, Shape, Vec2};
use vello::peniko::{BlendMode, Blob, Fill, ImageAlphaType, ImageData, ImageFormat};

use crate::color_painter::{GlyphScene, colr};
use crate::encoder::{BezPen, draw_tinted};

const LIMIT: usize = 16 * 1024 * 1024;
const ENTRIES: usize = 8192;
const STRIKE_LIMIT: u32 = 4096;

type Font = (u64, u32);
type Strike = (Font, u32, BitmapFormat, usize);
type Key = (Font, u32, u32, u32, u32, bool, Option<Color>);

/// The size bin used for caching, with exact unquantized native ppem separate.
#[derive(Clone, Copy)]
struct BitmapSize {
    physical: f32,
    native_ppem: bool,
    mask_cutoff: u32,
}

#[derive(Default)]
struct Generation {
    entries: HashMap<Key, Option<GlyphScene>>,
    strikes: HashMap<Strike, Option<ImageData>>,
    weight: usize,
}

impl Generation {
    fn fits(&self, len: usize, weight: usize) -> bool {
        len < ENTRIES && weight <= LIMIT - self.weight
    }
}

/// The form and size caches for one encoder.
#[derive(Default)]
pub(crate) struct ColorCache {
    faces: HashMap<Font, bool>,
    instances: HashMap<Font, HashMap<Box<[i16]>, u32>>,
    ids: u32,
    current: Generation,
    previous: Generation,
    #[cfg(test)]
    paints: usize,
}

impl ColorCache {
    /// Whether the face can be sent straight to the GPU renderer's outline path.
    pub(crate) fn plain(&mut self, font: &FontBlob) -> bool {
        if self.faces.len() >= ENTRIES {
            self.faces.clear();
        }
        *self.faces.entry((font.id, font.index)).or_insert_with(|| {
            let face = face(font);
            face.is_none_or(|face| {
                !(face.colr().is_ok() && face.cpal().is_ok())
                    && [BitmapFormat::Sbix, BitmapFormat::Cbdt, BitmapFormat::Ebdt]
                        .into_iter()
                        .all(|format| {
                            BitmapStrikes::with_format(&face, format)
                                .is_none_or(|strikes| strikes.is_empty())
                        })
            })
        })
    }

    /// Appends a color glyph at a placement, or asks the caller to use the outline.
    pub(crate) fn draw(
        &mut self,
        out: &mut Scene,
        run: &GlyphRun,
        glyph: &PositionedGlyph,
        physical: f32,
        placement: Affine,
    ) -> bool {
        let (font, coords, glyph) = (&run.font, &*run.coords, glyph.id);
        let foreground = Color::rgb(run.color.r, run.color.g, run.color.b);
        let font_key = (font.id, font.index);
        if self.instances.len() >= ENTRIES || self.ids == u32::MAX {
            self.instances.clear();
            self.current = Generation::default();
            self.previous = Generation::default();
            self.ids = 0;
        }
        let instance = if coords.is_empty() {
            0
        } else {
            let by_coords = self.instances.entry(font_key).or_default();
            if let Some(&id) = by_coords.get(coords) {
                id
            } else {
                if by_coords.len() >= 16 {
                    by_coords.clear();
                }
                self.ids += 1;
                by_coords.insert(coords.into(), self.ids);
                self.ids
            }
        };
        // Match the CPU glyph cache's physical size bin, so the two
        // renderers choose the same bitmap strike near a native size.
        let size = BitmapSize {
            physical: (physical * 64.0).round() / 64.0,
            native_ppem: physical.fract() == 0.0,
            mask_cutoff: physical.ceil() as u32,
        };
        let plain = (
            font_key,
            instance,
            glyph,
            size.physical.to_bits(),
            size.mask_cutoff,
            size.native_ppem,
            None,
        );
        let colored = (
            font_key,
            instance,
            glyph,
            size.physical.to_bits(),
            size.mask_cutoff,
            size.native_ppem,
            Some(foreground),
        );
        for key in [plain, colored] {
            if let Some(scene) = self.current.entries.get(&key) {
                return append(scene.as_ref(), out, placement, run.color);
            }
            if let Some(scene) = self.previous.entries.get(&key) {
                let answer = append(scene.as_ref(), out, placement, run.color);
                let weight = glyph_scene_weight(scene.as_ref());
                if self.current.fits(self.current.entries.len(), weight)
                    && let Some(scene) = self.previous.entries.remove(&key)
                {
                    self.previous.weight -= weight;
                    self.current.weight += weight;
                    self.current.entries.insert(key, scene);
                }
                return answer;
            }
        }
        #[cfg(test)]
        {
            self.paints += 1;
        }
        let rendered = face(font).and_then(|face| {
            let id = GlyphId::new(glyph);
            let normalized: Vec<_> = coords
                .iter()
                .copied()
                .map(NormalizedCoord::from_bits)
                .collect();
            let location = LocationRef::new(&normalized);
            [ColorGlyphFormat::ColrV1, ColorGlyphFormat::ColrV0]
                .into_iter()
                .find_map(|format| colr(&face, id, format, location, foreground))
                .or_else(|| {
                    self.bitmap(&face, font_key, id, location, size, false)
                        .or_else(|| self.bitmap(&face, font_key, id, location, size, true))
                        .map(|scene| (scene, false))
                })
        });
        let (key, scene) = match rendered {
            Some((scene, true)) => (colored, Some(scene)),
            Some((scene, false)) => (plain, Some(scene)),
            None => (plain, None),
        };
        let answer = append(scene.as_ref(), out, placement, run.color);
        let weight = glyph_scene_weight(scene.as_ref());
        if self.reserve(self.current.entries.len(), weight) {
            self.current.entries.insert(key, scene);
        }
        answer
    }

    /// Finds the first available strike in size preference order.
    fn bitmap(
        &mut self,
        face: &FontRef<'_>,
        font: Font,
        id: GlyphId,
        location: LocationRef<'_>,
        size: BitmapSize,
        coverage: bool,
    ) -> Option<GlyphScene> {
        let upem = f64::from(face.head().ok()?.units_per_em());
        if upem <= 0.0 {
            return None;
        }
        let available = if coverage {
            [
                BitmapStrikes::with_format(face, BitmapFormat::Cbdt),
                BitmapStrikes::with_format(face, BitmapFormat::Ebdt),
            ]
        } else {
            [
                BitmapStrikes::with_format(face, BitmapFormat::Sbix),
                BitmapStrikes::with_format(face, BitmapFormat::Cbdt),
            ]
        };
        let mut strikes: Vec<_> = available
            .iter()
            .flatten()
            .filter_map(|table| table.format().map(|format| (table, format)))
            .flat_map(|(table, format)| {
                table
                    .iter()
                    .enumerate()
                    .filter_map(move |(i, strike)| strike.get(id).map(|bitmap| (format, i, bitmap)))
            })
            .filter(|(_, _, b)| {
                b.ppem_y.is_finite()
                    && b.ppem_y > 0.0
                    && (!coverage || (b.ppem_x.is_finite() && b.ppem_x > 0.0))
                    && matches!(b.data, BitmapData::Mask(_)) == coverage
            })
            .collect();
        let target = if coverage {
            size.mask_cutoff as f32
        } else {
            size.physical
        };
        let native =
            |b: &BitmapGlyph<'_>| size.native_ppem && b.ppem_x == target && b.ppem_y == target;
        let only_native = coverage
            && strikes.iter().any(|(_, _, b)| !native(b))
            && face.outline_glyphs().get(id).is_some_and(|outline| {
                let mut path = BezPath::new();
                if outline
                    .draw(
                        DrawSettings::unhinted(Size::unscaled(), location),
                        &mut BezPen(&mut path),
                    )
                    .is_err()
                {
                    return false;
                }
                let ink = path.bounding_box();
                ink.width() > 0.0 && ink.height() > 0.0 && path.segments().next().is_some()
            });
        // Keep sbix precedence for color, but try CBDT before masks when
        // none of the sbix strikes can draw the glyph.
        let priority = |format| u8::from(!coverage && format == BitmapFormat::Cbdt);
        strikes.sort_by(|(a_format, _, a), (b_format, _, b)| {
            priority(*a_format)
                .cmp(&priority(*b_format))
                .then_with(|| (coverage && native(b)).cmp(&(coverage && native(a))))
                .then_with(|| strike_order(target, a.ppem_y, b.ppem_y))
                .then_with(|| {
                    if coverage {
                        strike_order(target, a.ppem_x, b.ppem_x)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
        });
        let baseline_adjusted = strikes
            .iter()
            .any(|(format, _, _)| *format == BitmapFormat::Sbix)
            && face
                .localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME)
                .any(|name| name.chars().eq("AppleColorEmoji".chars()));
        for (format, index, glyph) in strikes {
            if only_native && !native(&glyph) {
                continue;
            }
            let key = (font, id.to_u32(), format, index);
            let image = self.strike(key).unwrap_or_else(|| {
                let decoded = decode(&glyph);
                self.remember_strike(key, decoded.clone());
                decoded
            });
            let Some(image) = image else { continue };
            let scale_y = 1.0 / f64::from(glyph.ppem_y);
            let scale_x = if coverage {
                1.0 / f64::from(glyph.ppem_x)
            } else {
                scale_y
            };
            let baseline_adjusted = baseline_adjusted && format == BitmapFormat::Sbix;
            let (outer_x, outer_y) = if baseline_adjusted {
                (0.0, 1.0 / 8.0)
            } else {
                (
                    f64::from(glyph.bearing_x) / upem,
                    -f64::from(glyph.bearing_y) / upem,
                )
            };
            let x = outer_x + scale_x * f64::from(glyph.inner_bearing_x);
            let mut y = outer_y - scale_y * f64::from(glyph.inner_bearing_y);
            if glyph.placement_origin == Origin::BottomLeft {
                y -= scale_y * f64::from(glyph.height);
            }
            let mut scene = Scene::new();
            scene.draw_image(
                &image,
                Affine::translate(Vec2::new(x, y)) * Affine::scale_non_uniform(scale_x, scale_y),
            );
            let ink = Rect::new(
                x,
                y,
                x + f64::from(image.width) * scale_x,
                y + f64::from(image.height) * scale_y,
            );
            return Some(GlyphScene {
                scene,
                ink: Some(ink),
                coverage,
            });
        }
        None
    }

    /// Reserves space for a miss. A hit never rotates away another hit;
    /// when it cannot be promoted, it is replayed from its old generation.
    /// Both maps in a generation share the same byte budget.
    fn reserve(&mut self, len: usize, weight: usize) -> bool {
        if weight > LIMIT {
            return false;
        }
        if !self.current.fits(len, weight) {
            self.previous = std::mem::take(&mut self.current);
        }
        self.current.weight += weight;
        true
    }

    fn strike(&mut self, key: Strike) -> Option<Option<ImageData>> {
        if let Some(decoded) = self.current.strikes.get(&key) {
            return Some(decoded.clone());
        }
        let decoded = self.previous.strikes.get(&key)?.clone();
        let weight = strike_weight(decoded.as_ref());
        if self.current.fits(self.current.strikes.len(), weight) {
            self.previous.strikes.remove(&key);
            self.previous.weight -= weight;
            self.current.weight += weight;
            self.current.strikes.insert(key, decoded.clone());
        }
        Some(decoded)
    }

    fn remember_strike(&mut self, key: Strike, decoded: Option<ImageData>) {
        if self.reserve(self.current.strikes.len(), strike_weight(decoded.as_ref())) {
            self.current.strikes.insert(key, decoded);
        }
    }
}

fn glyph_scene_weight(paint: Option<&GlyphScene>) -> usize {
    paint.map_or(0, |paint| scene_weight(&paint.scene))
}

fn strike_weight(image: Option<&ImageData>) -> usize {
    image.map_or(0, |image| image.data.len())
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

/// Parses the face without guessing formats on corrupted data.
fn face(font: &FontBlob) -> Option<FontRef<'_>> {
    FontRef::from_index(font.data.as_ref().as_ref(), font.index).ok()
}

/// Replays a cached scene without needing to parse the font or allocate a cache key.
fn append(paint: Option<&GlyphScene>, out: &mut Scene, transform: Affine, color: Color) -> bool {
    let Some(paint) = paint else { return false };
    let alpha = color.a;
    if !paint.coverage && alpha == 255 {
        out.append(&paint.scene, Some(transform));
    } else if alpha != 0
        && let Some(ink) = paint.ink
    {
        let clip = transform.transform_rect_bbox(ink).inflate(1.0, 1.0);
        if clip.is_finite() {
            if paint.coverage {
                draw_tinted(out, clip, color, |out| {
                    out.append(&paint.scene, Some(transform))
                });
            } else {
                out.push_layer(
                    Fill::NonZero,
                    BlendMode::default(),
                    f32::from(alpha) / 255.0,
                    Affine::IDENTITY,
                    &clip,
                );
                out.append(&paint.scene, Some(transform));
                out.pop_layer();
            }
        }
    }
    true
}

/// Counts stream bytes for the scene-generation budget.
fn scene_weight(scene: &Scene) -> usize {
    let e = scene.encoding();
    size_of_val(e.path_tags.as_slice())
        + size_of_val(e.path_data.as_slice())
        + size_of_val(e.draw_tags.as_slice())
        + size_of_val(e.draw_data.as_slice())
        + size_of_val(e.transforms.as_slice())
        + size_of_val(e.styles.as_slice())
        + size_of_val(e.resources.color_stops.as_slice())
        + size_of_val(e.resources.patches.as_slice())
        + e.resources
            .patches
            .iter()
            .map(|patch| match patch {
                vello::low_level::vello_encoding::Patch::Image { image, .. } => image.data.len(),
                _ => 0,
            })
            .sum::<usize>()
}

/// Decodes the strike while retaining its original alpha representation.
fn decode(glyph: &BitmapGlyph<'_>) -> Option<ImageData> {
    let (width, height) = (glyph.width, glyph.height);
    if width == 0 || height == 0 || width > STRIKE_LIMIT || height > STRIKE_LIMIT {
        return None;
    }
    let expected = width as usize * height as usize * 4;
    let (data, alpha_type) = match &glyph.data {
        BitmapData::Mask(mask) => {
            let alpha = mask.decode(width, height).ok()?;
            let rgba = alpha
                .into_iter()
                .flat_map(|a| [255, 255, 255, a])
                .collect::<Box<_>>();
            (rgba, ImageAlphaType::Alpha)
        }
        BitmapData::Bgra(data) if data.len() == expected => {
            let rgba = data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[b, g, r, a]| [r, g, b, a])
                .collect::<Box<_>>();
            (rgba, ImageAlphaType::AlphaPremultiplied)
        }
        BitmapData::Png(data) => {
            let mut decoder = png::Decoder::new(Cursor::new(data));
            decoder
                .set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
            let mut reader = decoder.read_info().ok()?;
            if (reader.info().width, reader.info().height) != (width, height)
                || reader.output_color_type() != (png::ColorType::Rgba, png::BitDepth::Eight)
            {
                return None;
            }
            let mut rgba = vec![0; reader.output_buffer_size()?];
            let info = reader.next_frame(&mut rgba).ok()?;
            if (info.width, info.height) != (width, height) {
                return None;
            }
            rgba.truncate(expected);
            (rgba.into_boxed_slice(), ImageAlphaType::Alpha)
        }
        _ => return None,
    };
    Some(ImageData {
        data: Blob::new(Arc::new(data)),
        format: ImageFormat::Rgba8,
        alpha_type,
        width,
        height,
    })
}

#[cfg(test)]
#[path = "color_cache_tests.rs"]
mod tests;
