//! Paints COLR glyph graphs into cached, one-em scenes.

use skrifa::color::{
    Brush, ColorGlyphFormat, ColorPainter, ColorPalettes, ColorStop, CompositeMode, Extend,
    Transform,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlineGlyphCollection};
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use smudge_core::geometry::Color;
use vello::Scene;
use vello::kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use vello::peniko::{BlendMode, Brush as SceneBrush, Compose, Fill, Gradient, Mix};

use crate::encoder::{BezPen, peniko_color};

/// A cached one-em drawing with conservative bounds for an opacity group.
pub(super) struct GlyphScene {
    pub(super) scene: Scene,
    pub(super) ink: Option<Rect>,
    /// Whether the cached scene is an untinted bitmap coverage mask.
    pub(super) coverage: bool,
}

/// Tries one COLR form, returning its scene and whether it uses the text color.
pub(super) fn colr(
    face: &FontRef<'_>,
    id: GlyphId,
    format: ColorGlyphFormat,
    location: LocationRef<'_>,
    color: Color,
) -> Option<(GlyphScene, bool)> {
    let glyph = face.color_glyphs().get_with_format(id, format)?;
    let palettes = ColorPalettes::new(face);
    let palette = palettes.get(0)?;
    let metrics = face.metrics(Size::unscaled(), location);
    let BoundingBox {
        x_min,
        y_min,
        x_max,
        y_max,
    } = glyph
        .bounding_box(location, Size::unscaled())
        .or(metrics.bounds)?;
    let em = f64::from(metrics.units_per_em);
    let bounds = Rect::new(
        f64::from(x_min) / em,
        -f64::from(y_max) / em,
        f64::from(x_max) / em,
        -f64::from(y_min) / em,
    );
    if em <= 0.0 || !bounds.is_finite() || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return None;
    }
    let mut painter = Painter {
        scene: Scene::new(),
        outlines: face.outline_glyphs(),
        location,
        palette: palette.colors(),
        foreground: color,
        foreground_used: false,
        valid: true,
        ink: None,
        bounds,
        transforms: vec![Affine::scale_non_uniform(1.0 / em, -1.0 / em)],
    };
    glyph.paint(location, &mut painter).ok()?;
    painter.valid.then_some((
        GlyphScene {
            scene: painter.scene,
            ink: painter.ink,
            coverage: false,
        },
        painter.foreground_used,
    ))
}

struct Painter<'a> {
    scene: Scene,
    outlines: OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
    palette: &'a [skrifa::color::Color],
    foreground: Color,
    foreground_used: bool,
    valid: bool,
    bounds: Rect,
    ink: Option<Rect>,
    transforms: Vec<Affine>,
}

impl Painter<'_> {
    /// Returns the transform from the current paint coordinates to one em.
    fn transform(&self) -> Affine {
        self.transforms.last().copied().unwrap_or(Affine::IDENTITY)
    }

    /// Includes the outline of each fill before clipping, so opacity does
    /// not add a new clip even to a glyph that paints outside the font bounds.
    fn include(&mut self, bounds: Rect) {
        if bounds.is_finite() && bounds.width() > 0.0 && bounds.height() > 0.0 {
            self.ink = Some(self.ink.map_or(bounds, |ink| ink.union(bounds)));
        }
    }

    /// Resolves one palette color or the special foreground entry.
    fn color(&mut self, index: u16, alpha: f32) -> vello::peniko::Color {
        self.valid &= alpha.is_finite() && alpha >= 0.0;
        let color = if let Some(c) = self.palette.get(usize::from(index)) {
            Color::rgba(c.red, c.green, c.blue, c.alpha)
        } else {
            self.foreground_used = true;
            self.foreground
        };
        peniko_color(color).multiply_alpha(if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            0.0
        })
    }

    /// Resolves the stop positions and palette against the current glyph.
    fn stops(&mut self, stops: &[ColorStop]) -> Vec<vello::peniko::ColorStop> {
        self.valid &= !stops.is_empty() && stops.iter().all(|stop| stop.offset.is_finite());
        stops
            .iter()
            .map(|s| vello::peniko::ColorStop {
                offset: s.offset,
                color: self.color(s.palette_index, s.alpha).into(),
            })
            .collect()
    }

    /// Converts a brush and its adjustment in font space.
    fn brush(&mut self, brush: Brush<'_>) -> (SceneBrush, Affine) {
        let point = |p: skrifa::raw::types::Point<f32>| Point::new(f64::from(p.x), f64::from(p.y));
        let spread = |e| match e {
            Extend::Repeat => vello::peniko::Extend::Repeat,
            Extend::Reflect => vello::peniko::Extend::Reflect,
            _ => vello::peniko::Extend::Pad,
        };
        let mut adjustment = Affine::IDENTITY;
        let gradient = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                return (self.color(palette_index, alpha).into(), adjustment);
            }
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                self.valid &= point(p0).is_finite() && point(p1).is_finite();
                Gradient::new_linear(point(p0), point(p1))
                    .with_extend(spread(extend))
                    .with_stops(&*self.stops(color_stops))
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                self.valid &= point(c0).is_finite()
                    && point(c1).is_finite()
                    && r0.is_finite()
                    && r1.is_finite()
                    && r0 >= 0.0
                    && r1 >= 0.0;
                Gradient::new_two_point_radial(point(c0), r0, point(c1), r1)
                    .with_extend(spread(extend))
                    .with_stops(&*self.stops(color_stops))
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                self.valid &=
                    point(c0).is_finite() && start_angle.is_finite() && end_angle.is_finite();
                adjustment = Affine::translate(Vec2::new(0.0, 2.0 * f64::from(c0.y)))
                    * Affine::scale_non_uniform(1.0, -1.0);
                Gradient::new_sweep(point(c0), start_angle.to_radians(), end_angle.to_radians())
                    .with_extend(spread(extend))
                    .with_stops(&*self.stops(color_stops))
            }
        };
        (gradient.into(), adjustment)
    }

    /// Reads an outline in font units without desktop hinting.
    fn outline(&self, id: GlyphId) -> Option<BezPath> {
        let mut path = BezPath::new();
        self.outlines
            .get(id)?
            .draw(
                DrawSettings::unhinted(Size::unscaled(), self.location),
                &mut BezPen(&mut path),
            )
            .ok()?;
        Some(path)
    }
}

impl ColorPainter for Painter<'_> {
    fn push_transform(&mut self, t: Transform) {
        let transform = self.transform() * affine(t);
        self.valid &= transform.is_finite();
        self.transforms.push(transform);
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }

    fn push_clip_glyph(&mut self, id: GlyphId) {
        let Some(path) = self.outline(id) else {
            self.valid = false;
            return;
        };
        self.scene
            .push_clip_layer(Fill::NonZero, self.transform(), &path);
    }

    fn push_clip_box(&mut self, bounds: BoundingBox<f32>) {
        let rect = Rect::new(
            bounds.x_min.into(),
            bounds.y_min.into(),
            bounds.x_max.into(),
            bounds.y_max.into(),
        );
        self.valid &= rect.is_finite();
        if self.valid {
            self.scene
                .push_clip_layer(Fill::NonZero, self.transform(), &rect);
        }
    }

    fn pop_clip(&mut self) {
        if self.valid {
            self.scene.pop_layer();
        }
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let (brush, adjustment) = self.brush(brush);
        let fill_transform = self.transform() * adjustment;
        self.valid &= usable_brush_transform(&brush, fill_transform);
        if self.valid {
            self.include(self.bounds);
            self.scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                &brush,
                Some(fill_transform),
                &self.bounds,
            );
        }
    }

    fn fill_glyph(&mut self, glyph: GlyphId, brush_transform: Option<Transform>, brush: Brush<'_>) {
        let Some(path) = self.outline(glyph) else {
            self.valid = false;
            return;
        };
        let (brush, adjustment) = self.brush(brush);
        let local = brush_transform.map_or(Affine::IDENTITY, affine) * adjustment;
        self.valid &= usable_brush_transform(&brush, self.transform() * local);
        if self.valid {
            let transform = self.transform();
            self.include(transform.transform_rect_bbox(path.bounding_box()));
            self.scene
                .fill(Fill::NonZero, transform, &brush, Some(local), &path);
        }
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        if self.valid {
            self.scene.push_layer(
                Fill::NonZero,
                blend(mode),
                1.0,
                Affine::IDENTITY,
                &self.bounds,
            );
        }
    }

    fn pop_layer(&mut self) {
        if self.valid {
            self.scene.pop_layer();
        }
    }
}

/// A gradient needs a finite invertible brush coordinate system.
fn usable_brush_transform(brush: &SceneBrush, transform: Affine) -> bool {
    !matches!(brush, SceneBrush::Gradient(_))
        || (transform.is_finite()
            && transform.determinant().is_finite()
            && transform.determinant() != 0.0)
}

/// Translates font-affine fields into the scene's matrix order.
fn affine(t: Transform) -> Affine {
    Affine::new([
        t.xx.into(),
        t.yx.into(),
        t.xy.into(),
        t.yy.into(),
        t.dx.into(),
        t.dy.into(),
    ])
}

/// Maps component blend and Porter-Duff composition independently.
fn blend(mode: CompositeMode) -> BlendMode {
    let normal = Mix::Normal;
    let (mix, compose) = match mode {
        CompositeMode::Clear => (normal, Compose::Clear),
        CompositeMode::Src => (normal, Compose::Copy),
        CompositeMode::Dest => (normal, Compose::Dest),
        CompositeMode::DestOver => (normal, Compose::DestOver),
        CompositeMode::SrcIn => (normal, Compose::SrcIn),
        CompositeMode::DestIn => (normal, Compose::DestIn),
        CompositeMode::SrcOut => (normal, Compose::SrcOut),
        CompositeMode::DestOut => (normal, Compose::DestOut),
        CompositeMode::SrcAtop => (normal, Compose::SrcAtop),
        CompositeMode::DestAtop => (normal, Compose::DestAtop),
        CompositeMode::Xor => (normal, Compose::Xor),
        CompositeMode::Plus => (normal, Compose::Plus),
        CompositeMode::Screen => (Mix::Screen, Compose::SrcOver),
        CompositeMode::Overlay => (Mix::Overlay, Compose::SrcOver),
        CompositeMode::Darken => (Mix::Darken, Compose::SrcOver),
        CompositeMode::Lighten => (Mix::Lighten, Compose::SrcOver),
        CompositeMode::ColorDodge => (Mix::ColorDodge, Compose::SrcOver),
        CompositeMode::ColorBurn => (Mix::ColorBurn, Compose::SrcOver),
        CompositeMode::HardLight => (Mix::HardLight, Compose::SrcOver),
        CompositeMode::SoftLight => (Mix::SoftLight, Compose::SrcOver),
        CompositeMode::Difference => (Mix::Difference, Compose::SrcOver),
        CompositeMode::Exclusion => (Mix::Exclusion, Compose::SrcOver),
        CompositeMode::Multiply => (Mix::Multiply, Compose::SrcOver),
        CompositeMode::HslHue => (Mix::Hue, Compose::SrcOver),
        CompositeMode::HslSaturation => (Mix::Saturation, Compose::SrcOver),
        CompositeMode::HslColor => (Mix::Color, Compose::SrcOver),
        CompositeMode::HslLuminosity => (Mix::Luminosity, Compose::SrcOver),
        _ => (normal, Compose::SrcOver),
    };
    BlendMode::new(mix, compose)
}

#[cfg(test)]
#[path = "color_painter_tests.rs"]
mod tests;
