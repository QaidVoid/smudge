//! Paths with gradients, which every renderer draws alike.

use smudge_core::brush::{Extend, Gradient};
use smudge_core::geometry::{Color, Point};
use smudge_core::path::{LineCap, Path, PathPaint, Stroke};

/// The side of a square, in logical pixels.
const SIDE: f32 = 34.0;

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Fills the square at this place with a gradient.
fn square(x: f32, y: f32, gradient: Gradient) -> PathPaint {
    let corners = [(0.0, 0.0), (SIDE, 0.0), (SIDE, SIDE), (0.0, SIDE)];
    let outline = Path::polygon(corners.map(|(across, down)| point(x + across, y + down)));
    PathPaint::filled(outline, gradient)
}

/// Returns gradients of every shape and extent as fills, lines and a glow, for
/// a surface of 200 by 150 logical pixels. Some have two stops at one place,
/// stops inside their ends or at them, transparent ones, a single one or none.
pub fn gradients() -> Vec<PathPaint> {
    let (red, blue) = (Color::rgb(230, 40, 50), Color::rgb(40, 90, 230));
    let two = |gradient: Gradient| gradient.with_stop(0.0, red).with_stop(1.0, blue);
    let slanted = |x: f32, y: f32| Gradient::linear(point(x, y), point(x + SIDE, y + 17.0));
    let middle = |x: f32, y: f32| point(x + 17.0, y + 17.0);
    let fading = slanted(43.0, 4.0).with_stop(0.0, red);
    let hard = slanted(82.0, 4.0).with_stop(0.3, red).with_stop(0.6, blue);
    let clear = Gradient::conic(middle(160.0, 43.0), -1.0).with_stop(0.2, Color::TRANSPARENT);
    let mut paints = vec![
        square(4.0, 4.0, two(slanted(4.0, 4.0))),
        square(43.0, 4.0, fading.with_stop(1.0, Color::TRANSPARENT)),
        square(82.0, 4.0, hard.with_stop(0.6, red).with_stop(0.8, blue)),
        square(121.0, 4.0, slanted(121.0, 4.0).with_stop(0.5, blue)),
        square(160.0, 4.0, slanted(160.0, 4.0)),
        square(121.0, 43.0, two(Gradient::conic(middle(121.0, 43.0), 0.7))),
        square(160.0, 43.0, clear.with_stop(0.9, blue)),
    ];
    let extents = [Extend::Pad, Extend::Repeat, Extend::Reflect];
    for (index, extend) in extents.into_iter().enumerate() {
        let x = 4.0 + 39.0 * index as f32;
        let bands = Gradient::linear(point(x + 10.0, 0.0), point(x + 20.0, 0.0));
        let rings = Gradient::radial(middle(x, 82.0), 9.0);
        paints.push(square(x, 43.0, two(bands).with_extend(extend)));
        paints.push(square(x, 82.0, two(rings).with_extend(extend)));
    }
    let (center, across) = (point(129.0, 94.0), point(178.0, 84.0));
    let disc = Gradient::radial(center, 8.0).with_stop(0.0, blue);
    let disc = disc.with_stop(1.0, red).with_stop(1.0, Color::TRANSPARENT);
    paints.push(PathPaint::filled(Path::circle(center, 11.0), disc));
    let band = Gradient::linear(point(183.0, 0.0), point(191.0, 0.0));
    let band = band.with_stop(0.0, red).with_stop(0.0, blue);
    let band = band.with_stop(1.0, blue).with_stop(1.0, red);
    let end = point(196.0, 104.0);
    let corners = [across, point(end.x, across.y), end, point(across.x, end.y)];
    paints.push(PathPaint::filled(Path::polygon(corners), band));
    let line = [(8.0, 135.0), (90.0, 122.0), (110.0, 142.0), (190.0, 128.0)];
    let line = Path::polyline(line.map(|(x, y)| point(x, y)));
    let trail = Gradient::linear(point(8.0, 0.0), point(190.0, 0.0))
        .with_stop(0.1, Color::TRANSPARENT)
        .with_stop(0.8, red)
        .with_stop(1.0, blue);
    let stroke = Stroke::new(4.0, trail).with_cap(LineCap::Round);
    let glow = stroke.clone().with_blur(10.0);
    paints.push(PathPaint::stroked(line.clone(), glow));
    paints.push(PathPaint::stroked(line, stroke));
    let center = point(158.0, 100.0);
    let ring = Stroke::new(5.0, two(Gradient::conic(center, 0.0)));
    let disc = PathPaint::filled(Path::circle(center, 14.0), two(slanted(141.0, 83.0)));
    paints.push(disc.with_stroke(ring));
    paints
}
