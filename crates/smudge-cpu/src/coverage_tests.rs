//! The coverage of a row equals the coverage of each pixel worked out alone.

use smudge_core::app::FrameOutput;
use smudge_core::brush::Brush;
use smudge_core::geometry::{Color, Corners, PixelRect, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp, Shift};
use smudge_core::style::Edges;
use smudge_test::gradients::brush;

use super::super::{Shape, blend_image, put};
use super::Curves;
use crate::CpuRenderer;
use crate::gradients::PlacedShade;

/// The scales that the shapes are drawn at.
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

/// The side of the surface, in physical pixels.
const SIDE: u32 = 48;

/// The length of `(x, y)` as the system's library gives it.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn distance(x: f32, y: f32) -> f32 {
    x.hypot(y)
}

/// The length of `(x, y)`. Other libraries can round their own differently.
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn distance(x: f32, y: f32) -> f32 {
    let (x, y) = (f64::from(x), f64::from(y));
    (x * x + y * y).sqrt() as f32
}

/// Works out the coverage of one pixel from the shape alone, and how many
/// corner boxes the pixel lies in.
fn reference(shape: &Shape, x: u32, y: u32) -> (f32, usize) {
    let (left, top) = (x as f32, y as f32);
    let across = (shape.x1.min(left + 1.0) - shape.x0.max(left)).clamp(0.0, 1.0);
    let down = (shape.y1.min(top + 1.0) - shape.y0.max(top)).clamp(0.0, 1.0);
    let area = across * down;
    if area == 0.0 {
        return (0.0, 0);
    }

    let (cx, cy) = (left + 0.5, top + 0.5);
    let (radius, vertical) = (shape.radius, shape.vertical);
    let boxes = [
        cx < shape.x0 + radius.top_left
            && cy < shape.y0 + vertical.top_left
            && radius.top_left > 0.0,
        cx > shape.x1 - radius.top_right
            && cy < shape.y0 + vertical.top_right
            && radius.top_right > 0.0,
        cx > shape.x1 - radius.bottom_right
            && cy > shape.y1 - vertical.bottom_right
            && radius.bottom_right > 0.0,
        cx < shape.x0 + radius.bottom_left
            && cy > shape.y1 - vertical.bottom_left
            && radius.bottom_left > 0.0,
    ];
    let (rx, ry, ox, oy) = if boxes[0] {
        let (rx, ry) = (radius.top_left, vertical.top_left);
        (rx, ry, shape.x0 + rx, shape.y0 + ry)
    } else if boxes[1] {
        let (rx, ry) = (radius.top_right, vertical.top_right);
        (rx, ry, shape.x1 - rx, shape.y0 + ry)
    } else if boxes[2] {
        let (rx, ry) = (radius.bottom_right, vertical.bottom_right);
        (rx, ry, shape.x1 - rx, shape.y1 - ry)
    } else if boxes[3] {
        let (rx, ry) = (radius.bottom_left, vertical.bottom_left);
        (rx, ry, shape.x0 + rx, shape.y1 - ry)
    } else {
        return (area, 0);
    };
    let inside = if rx == ry {
        rx - distance(cx - ox, cy - oy)
    } else {
        let (u, v) = ((cx - ox) / rx, (cy - oy) / ry);
        let gradient = 2.0 * ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
        if gradient > 0.0 {
            (1.0 - u * u - v * v) / gradient
        } else {
            rx.min(ry)
        }
    };
    let found = boxes.iter().filter(|found| **found).count();
    (area.min((inside + 0.5).clamp(0.0, 1.0)), found)
}

/// A small generator, so every run compares the same shapes.
struct Random(u64);

impl Random {
    /// Returns a number from zero to `end`.
    fn to(&mut self, end: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * end
    }

    /// Returns a length that is zero, tiny, ordinary, whole or huge.
    fn length(&mut self, ordinary: f32) -> f32 {
        match self.to(8.0) as u32 {
            0 => 0.0,
            1 => self.to(0.6),
            2 => self.to(ordinary).round(),
            3 => ordinary * 1.0e6,
            _ => self.to(ordinary),
        }
    }

    /// Returns a rectangle, from a sliver to one past every edge, its radii
    /// and the widths of its border.
    fn shape(&mut self) -> (Rect, Corners, Edges<f32>) {
        let (x, y) = (self.to(24.0) - 6.0, self.to(24.0) - 6.0);
        let (x, y) = if self.to(1.0) < 0.3 {
            (x.round(), y.round())
        } else {
            (x, y)
        };
        let rect = Rect::new(x, y, x + self.length(30.0), y + self.length(30.0));
        let radii = if self.to(1.0) < 0.5 {
            Corners::all(self.length(14.0))
        } else {
            Corners {
                top_left: self.length(14.0),
                top_right: self.length(14.0),
                bottom_right: self.length(14.0),
                bottom_left: self.length(14.0),
            }
        };
        let widths = if self.to(1.0) < 0.5 {
            Edges::all(self.to(4.0))
        } else {
            Edges {
                top: self.to(9.0),
                right: self.to(9.0) * self.to(1.0).round(),
                bottom: self.to(9.0),
                left: self.to(9.0) * self.to(1.0).round(),
            }
        };
        (rect, radii, widths)
    }
}

/// Returns `widths` in physical pixels.
fn physical(widths: Edges<f32>, scale: f32) -> Edges<f32> {
    Edges {
        top: widths.top * scale,
        right: widths.right * scale,
        bottom: widths.bottom * scale,
        left: widths.left * scale,
    }
}

#[test]
fn every_pixel_has_the_coverage_it_has_alone() {
    let mut random = Random(0x2545_f491);
    let (mut partial, mut shared) = (0, 0);
    for round in 0..12_000 {
        let scale = SCALES[round % 4];
        let (rect, radii, widths) = random.shape();
        let Some(outer) = Shape::new(rect, radii, scale) else {
            continue;
        };
        let crossed = Shape {
            radius: radii,
            vertical: random.shape().1,
            ..outer
        };
        let inner = outer.inset(physical(widths, scale));
        for shape in [outer, crossed].into_iter().chain(inner) {
            let curves = Curves::new(shape);
            for y in 0..SIDE {
                let row = curves.row(y);
                let run = row.steady();
                let shown = run.start.min(SIDE)..run.end.min(SIDE);
                let first = row.coverage(run.start).to_bits();
                for x in shown {
                    assert_eq!(row.coverage(x).to_bits(), first, "{run:?} in row {y}");
                }
                for x in 0..SIDE {
                    let (expected, boxes) = reference(&shape, x, y);
                    partial += usize::from(expected > 0.0 && expected < 1.0);
                    shared += usize::from(boxes > 1);
                    assert_eq!(
                        row.coverage(x).to_bits(),
                        expected.to_bits(),
                        "pixel ({x}, {y}) of {rect:?} with {radii:?} and {widths:?} at {scale}"
                    );
                }
            }
        }
    }
    assert!(partial > 100_000, "only {partial} pixels lie on an edge");
    assert!(shared > 1_000, "only {shared} pixels lie in several boxes");
}

#[test]
fn a_run_ends_before_the_first_pixel_that_a_curve_cuts() {
    let mut random = Random(0x7654_3210);
    let mut cut = 0;
    for _ in 0..4_000 {
        let (x, y) = (random.to(900.0), random.to(900.0));
        let side = random.to(2_000.0) + 1.0;
        let rect = Rect::new(x, y, x + side, y + side);
        let radius = Corners::all(random.to(side));
        let shape = Shape::new(rect, radius, 1.0).expect("the rectangle has an area");
        let curves = Curves::new(shape);
        for _ in 0..50 {
            let at = (y + random.to(side)) as u32;
            let row = curves.row(at);
            let run = row.steady();
            if run.is_empty() {
                continue;
            }
            let whole = (shape.y1.min(at as f32 + 1.0) - shape.y0.max(at as f32)).min(1.0);
            for x in [run.start, run.end - 1] {
                assert_eq!(reference(&shape, x, at).0, whole, "{x} of {run:?} in {at}");
            }
            cut += usize::from(run.start > 0 && reference(&shape, run.start - 1, at).0 < whole);
        }
    }
    assert!(cut > 100_000, "only {cut} runs start at an edge or a curve");
}

/// Draws a fill or a border alone, and compares every pixel with the coverage
/// that it has alone.
fn compare_drawn(
    renderer: &mut CpuRenderer,
    (rect, radius, widths): (Rect, Corners, Edges<f32>),
    is_border: bool,
    brush: &Brush,
    scale: f32,
) {
    let Some(outer) = Shape::new(rect, radius, scale) else {
        return;
    };
    let hole = outer.inset(physical(widths, scale)).filter(|_| is_border);
    let mut list = DisplayList::new();
    list.push_op(if is_border {
        PaintOp::StrokeSides {
            rect,
            radius,
            widths,
            brush: brush.clone(),
        }
    } else {
        PaintOp::FillRect {
            rect,
            radius,
            brush: brush.clone(),
        }
    });
    renderer.render(&FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        }],
        full: true,
        clear_color: Color::WHITE,
        scale,
    });
    let gradient = brush.gradient();
    let shade = gradient.map(|own| PlacedShade::new(own, Shift::default(), scale));
    for (at, pixel) in renderer.pixels().as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (at as u32 % SIDE, at as u32 / SIDE);
        let hole = hole.map_or(0.0, |inner| reference(&inner, x, y).0);
        let coverage = (reference(&outer, x, y).0 - hole).max(0.0);
        let mut expected = [255; 4];
        match (&shade, brush.color()) {
            (Some(shade), _) => {
                let part = (coverage * 255.0 + 0.5) as u32;
                blend_image(&mut expected, shade.pixel(x, y), part);
            }
            (None, color) => {
                let color = color.expect("a brush without a gradient has one color");
                let alpha = (coverage * f32::from(color.a) + 0.5) as u32;
                put(&mut expected, color, alpha);
            }
        }
        assert_eq!(
            *pixel, expected,
            "pixel ({x}, {y}) of {rect:?} with {radius:?} and {widths:?} at {scale}"
        );
    }
}

#[test]
fn fills_and_borders_draw_the_coverage_of_every_pixel() {
    let mut random = Random(0x1234_5677);
    let mut renderer = CpuRenderer::new(SIDE, SIDE);
    for round in 0..8_000 {
        let shape = random.shape();
        let kinds = [200, 40, 41, 42, 43];
        let color = Color::rgba(kinds[round % 5], 40, 90, [255, 140][round / 4 % 2]);
        let brush = brush(color, shape.0);
        let is_border = round / 8 % 2 == 0 && shape.2 != Edges::all(0.0);
        compare_drawn(&mut renderer, shape, is_border, &brush, SCALES[round % 4]);
    }
}

#[test]
fn a_border_row_that_ends_a_corner_keeps_the_curve_of_the_outer_edge() {
    let top = Edges {
        top: 1.0,
        ..Edges::all(0.0)
    };
    let shape = (Rect::new(4.0, 2.95, 30.0, 20.0), Corners::all(1.0), top);
    let mut renderer = CpuRenderer::new(SIDE, SIDE);
    let brush = Color::rgb(200, 40, 90).into();
    compare_drawn(&mut renderer, shape, true, &brush, 1.0);
}
