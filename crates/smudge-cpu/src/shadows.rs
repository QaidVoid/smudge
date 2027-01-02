//! The masks of shadows, for a renderer that draws them itself.
//!
//! The module is for Smudge's own renderers, which stretch a mask and show
//! the same shadow as [`CpuRenderer`](crate::CpuRenderer) up to rounding.
//! Apps have no use for it, and it can change in any release. The web build
//! leaves it out.
//!
//! A mask holds one quarter of a shadow, from its outer corner to its center,
//! and the other three mirror it. Its lengths count in standard deviations of
//! the blur, so shadows that only differ in scale share one.

use smudge_core::geometry::{Corners, PixelRect, Rect};

use crate::draw::{ShadowShape, Shape};
use crate::inset::InsetShape;

/// How far a shadow reaches around its rectangle.
pub const REACH: f32 = 3.0;

/// How many steps of a mask one unit of length has. The curve between two of
/// them is close to a line.
const STEPS: f32 = 6.0;

/// The most pixels of a side. Only a shadow with a tiny blur and a huge
/// radius needs more, and a mask with fewer would soften its edge.
const LARGEST: u32 = 1024;

/// The parts of a unit that a key tells apart.
const PARTS: f32 = 64.0;

/// What decides the mask of a shadow. A rectangle that is large enough to
/// have a middle where nothing changes has the mask of a smaller one, whose
/// middle is stretched.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShadowKey {
    width: u32,
    height: u32,
    radius: u32,
}

impl ShadowKey {
    /// Returns the key for a rectangle with these lengths, all in standard
    /// deviations of the blur and none of them negative. Returns `None` when
    /// the mask would be too large. Such a shadow has its own [`mask`].
    pub fn new(width: f32, height: f32, radius: f32) -> Option<ShadowKey> {
        let radius = radius.min(width / 2.0).min(height / 2.0);
        let whole = 2.0 * radius.hypot(2.0).max(REACH);
        let parts = |length: f32| (length * PARTS).round() as u32;
        let key = ShadowKey {
            width: parts(width.min(whole)),
            height: parts(height.min(whole)),
            radius: parts(radius),
        };
        let size = key.size();
        (size.0.max(size.1) <= LARGEST).then_some(key)
    }

    /// Returns the lengths of the quarter that the mask covers, with
    /// [`REACH`].
    pub fn span(self) -> (f32, f32) {
        let half = |parts: u32| parts as f32 / PARTS / 2.0 + REACH;
        (half(self.width), half(self.height))
    }

    /// Returns the width and the height of the mask in pixels. The center of
    /// the first pixel lies on the outer corner, and the center of the last
    /// one at the end of the [`ShadowKey::span`].
    pub fn size(self) -> (u32, u32) {
        let pixels = |span: f32| ((span * STEPS).ceil() as u32).saturating_add(1);
        let (across, down) = self.span();
        (pixels(across), pixels(down))
    }

    /// Returns the coverage of the quarter, in rows without padding.
    pub fn mask(self) -> Vec<u8> {
        let [width, height, radius] =
            [self.width, self.height, self.radius].map(|parts| parts as f32 / PARTS);
        let shape = ShadowShape::new(width, height, radius, 1.0);
        let (across, down) = self.span();
        let (columns, rows) = self.size();
        let place = |pixel: u32, pixels: u32, span: f32| {
            let end = (pixels - 1) as f32;
            span * (1.0 - pixel as f32 / end)
        };
        let mut mask = Vec::with_capacity(columns as usize * rows as usize);
        for row in 0..rows {
            let y = place(row, rows, down);
            mask.extend((0..columns).map(|column| {
                let coverage = shape.coverage(place(column, columns, across), y);
                (coverage * 255.0 + 0.5) as u8
            }));
        }
        mask
    }
}

/// Returns the coverage of the pixels of `area` by a shadow, in rows without
/// padding. The left, top, right and bottom `edges` of its rectangle, the
/// `radius` of its corners and the standard `deviation` of its blur count in
/// physical pixels, like the area. The radius is at most half the shorter
/// side, and the deviation is above zero.
pub fn mask(edges: [f32; 4], radius: f32, deviation: f32, area: PixelRect) -> Vec<u8> {
    let [left, top, right, bottom] = edges;
    let shape = ShadowShape::new(right - left, bottom - top, radius, deviation);
    let center = (left * 0.5 + right * 0.5, top * 0.5 + bottom * 0.5);
    let pixels = (area.y..area.y + area.height)
        .flat_map(|y| (area.x..area.x + area.width).map(move |x| (x, y)));
    pixels
        .map(|(x, y)| {
            let across = (x as f32 + 0.5 - center.0).abs();
            let down = (y as f32 + 0.5 - center.1).abs();
            (shape.coverage(across, down) * 255.0 + 0.5) as u8
        })
        .collect()
}

/// An inner shadow in physical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Inset {
    /// The left, top, right and bottom edge of the area it lies in.
    pub edges: [f32; 4],
    /// The radii of that area from the top left corner clockwise, each at most
    /// half the shorter side.
    pub radii: [f32; 4],
    /// The edges of the hole before blur.
    pub hole: [f32; 4],
    /// The radius of the hole.
    pub hole_radius: f32,
    /// The standard deviation of the blur, which is zero for a sharp hole.
    pub deviation: f32,
}

impl Inset {
    /// Returns how many pixels at the left, the top, the right and the bottom
    /// differ from the ones between them, which are all alike in a row or a
    /// column.
    pub fn margins(&self) -> [u32; 4] {
        let [left, top, right, bottom] = self.edges;
        let [top_left, top_right, bottom_right, bottom_left] = self.radii;
        let blurred = REACH * self.deviation + self.hole_radius;
        let margin = |one: f32, other: f32, into: f32| {
            let inside = into.max(0.0) + blurred;
            (one.max(other).max(inside).ceil() as u32).saturating_add(1)
        };
        [
            margin(top_left, bottom_left, self.hole[0] - left),
            margin(top_left, top_right, self.hole[1] - top),
            margin(top_right, bottom_right, right - self.hole[2]),
            margin(bottom_left, bottom_right, bottom - self.hole[3]),
        ]
    }

    /// Returns the coverage of the first `width` by `height` pixels, in rows
    /// without padding.
    pub fn mask(&self, (width, height): (u32, u32)) -> Vec<u8> {
        let shape = |[x0, y0, x1, y1]: [f32; 4], [a, b, c, d]: [f32; 4]| {
            let radius = Corners {
                top_left: a,
                top_right: b,
                bottom_right: c,
                bottom_left: d,
            };
            Shape::new(Rect::new(x0, y0, x1, y1), radius, 1.0)
        };
        let Some(outer) = shape(self.edges, self.radii) else {
            return vec![0; width as usize * height as usize];
        };
        let hole = shape(self.hole, [self.hole_radius; 4]);
        let inset = InsetShape::new(outer, hole, self.deviation);
        let mut mask = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            let row = inset.row(y);
            mask.extend((0..width).map(|x| (row.coverage(x) * 255.0 + 0.5) as u8));
        }
        mask
    }
}

#[cfg(test)]
#[path = "shadows_tests.rs"]
mod tests;
