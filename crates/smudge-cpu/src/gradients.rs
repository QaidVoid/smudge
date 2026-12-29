//! The colors of a gradient at each place.
//!
//! A gradient is sampled from a ramp of colors, by the rule of the GPU
//! renderer, so both put a hard edge on the same pixel. What a place gets
//! depends on nothing but the place, so a damaged repaint gives the same bytes
//! as a full one.

use std::f32::consts::TAU;

use smudge_core::brush::{Brush, Extend, Gradient, GradientShape, GradientStop};
use smudge_core::geometry::{Color, PixelRect, Point};
use smudge_core::paint::Shift;
use smudge_core::transform::Affine;

use crate::draw::coverage::Curves;
use crate::draw::{Canvas, blend_image};

/// How many colors a ramp has.
const SAMPLES: usize = 512;

/// The colors of a gradient, ready to be looked up.
pub(crate) struct Shade {
    /// The premultiplied colors from the offset zero to one. The last is what
    /// lies beyond the end, also when several colors end there.
    ramp: [[u8; 4]; SAMPLES],
    shape: GradientShape,
    extend: Extend,
}

impl Shade {
    pub(crate) fn new(gradient: &Gradient) -> Shade {
        let last = (SAMPLES - 1) as f32;
        let mut ramp = std::array::from_fn(|at| color(gradient.stops(), at as f32 / last));
        if let Some(end) = gradient.stops().last() {
            ramp[SAMPLES - 1] = rounded(premultiplied(end.color));
        }
        Shade {
            ramp,
            shape: gradient.shape(),
            extend: gradient.extend(),
        }
    }

    /// Returns the premultiplied color at a place in the coordinates of the
    /// gradient.
    pub(crate) fn at(&self, place: Point) -> [u8; 4] {
        let from = |center: Point| {
            let away = |at: f32, from: f32| f64::from(at) - f64::from(from);
            (away(place.x, center.x), away(place.y, center.y))
        };
        let offset = match self.shape {
            GradientShape::Linear { start, end } => {
                let (x, y) = from(start);
                let (along, down) = (f64::from(end.x - start.x), f64::from(end.y - start.y));
                ((x * along + y * down) / (along * along + down * down)) as f32
            }
            GradientShape::Radial { center, radius } => {
                let (x, y) = from(center);
                ((x * x + y * y).sqrt() / f64::from(radius)) as f32
            }
            GradientShape::Conic { center, angle } => {
                let (x, y) = from(center);
                let turn = ((y as f32).atan2(x as f32) - angle) / TAU;
                turn - turn.floor()
            }
            _ => 0.0,
        };
        let offset = match self.extend {
            Extend::Repeat => offset - offset.floor(),
            Extend::Reflect => (offset - 2.0 * (0.5 * offset).round()).abs(),
            _ => offset.clamp(0.0, 1.0),
        };
        let at = (offset * (SAMPLES - 1) as f32).round() as usize;
        self.ramp[at.min(SAMPLES - 1)]
    }
}

/// A gradient at its place on a surface.
pub(crate) struct PlacedShade {
    shade: Shade,
    origin: Point,
    scale: f32,
    /// Leads from physical pixels to where the origin is taken from, under a
    /// transform.
    back: Option<Affine>,
}

impl PlacedShade {
    /// Places a gradient of an operation that `offset` moves.
    #[cold]
    pub(crate) fn new(gradient: &Gradient, offset: Shift, scale: f32) -> PlacedShade {
        PlacedShade {
            shade: Shade::new(gradient),
            origin: offset.point(Point::default()),
            scale,
            back: None,
        }
    }

    /// Places a gradient of an operation that `offset` moves inside of a
    /// transform, from which `back` leads to it.
    #[cold]
    pub(crate) fn turned(gradient: &Gradient, offset: Shift, back: Affine) -> PlacedShade {
        PlacedShade {
            back: Some(back),
            ..PlacedShade::new(gradient, offset, 1.0)
        }
    }

    /// Returns the premultiplied color of a pixel, taken at its center.
    pub(crate) fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let place = match self.back {
            Some(back) => back.point(Point { x, y }),
            None => Point {
                x: x / self.scale,
                y: y / self.scale,
            },
        };
        self.shade.at(Point {
            x: place.x - self.origin.x,
            y: place.y - self.origin.y,
        })
    }

    /// Blends the gradient into a row of pixels that starts at `(x, y)`, by a
    /// coverage out of 255 for each.
    #[cold]
    pub(crate) fn blend_row<'a>(
        &self,
        targets: impl Iterator<Item = &'a mut [u8; 4]>,
        (x, y): (u32, u32),
        coverage: &[u8],
    ) {
        for ((x, target), &coverage) in (x..).zip(targets).zip(coverage) {
            if coverage != 0 {
                blend_image(target, self.pixel(x, y), u32::from(coverage));
            }
        }
    }
}

impl Canvas<'_> {
    /// Fills a shape, less the one inside it, with the gradient of a brush.
    ///
    /// The pixels that share one coverage still have a color each, by their
    /// own place.
    pub(crate) fn shade(
        &mut self,
        area: PixelRect,
        (outer, inner): (&Curves, Option<&Curves>),
        (brush, offset): (&Brush, Shift),
    ) {
        let Some(gradient) = brush.gradient() else {
            return;
        };
        let shade = PlacedShade::new(gradient, offset, self.scale);
        let right = area.x + area.width;
        for y in area.y..area.y + area.height {
            let outer = outer.row(y);
            let inner = inner.map(|inner| inner.row(y));
            let part = |x: u32| {
                let hole = inner.map_or(0.0, |inner| inner.coverage(x));
                ((outer.coverage(x) - hole).max(0.0) * 255.0 + 0.5) as u32
            };
            let run = match &inner {
                Some(inner) => outer.steady_around(inner),
                None => outer.steady(),
            };
            let shared = if run.is_empty() { 0 } else { part(run.start) };
            let start = self.index(area.x, y);
            let row = &mut self.pixels[start..start + area.width as usize * 4];
            let row = row.as_chunks_mut::<4>().0;
            let mut x = area.x;
            while x < right {
                let inside = run.contains(&x);
                if inside && shared == 0 {
                    x = run.end;
                    continue;
                }
                let part = if inside { shared } else { part(x) };
                if part != 0 {
                    let target = &mut row[(x - area.x) as usize];
                    blend_image(target, shade.pixel(x, y), part);
                }
                x += 1;
            }
        }
    }
}

/// Returns the premultiplied color of `stops` at `offset`. At a hard edge that
/// is the first of its colors.
fn color(stops: &[GradientStop], offset: f32) -> [u8; 4] {
    let next = stops.partition_point(|stop| stop.offset < offset);
    rounded(
        match (next.checked_sub(1).map(|at| stops[at]), stops.get(next)) {
            (Some(before), Some(after)) => {
                let part = (offset - before.offset) / (after.offset - before.offset);
                let (from, to) = (premultiplied(before.color), premultiplied(after.color));
                std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * part)
            }
            (before, after) => before
                .or(after.copied())
                .map_or([0.0; 4], |stop| premultiplied(stop.color)),
        },
    )
}

fn premultiplied(color: Color) -> [f32; 4] {
    let alpha = f32::from(color.a);
    [color.r, color.g, color.b, 255].map(|channel| f32::from(channel) * alpha / 255.0)
}

fn rounded(color: [f32; 4]) -> [u8; 4] {
    color.map(|channel| (channel + 0.5) as u8)
}

#[cfg(test)]
#[path = "gradients_tests.rs"]
mod tests;
