//! The masks of blurred strokes, for every renderer of Smudge.
//!
//! The module is for Smudge's own renderers, which stretch the same masks and
//! so show the same glow. Apps have no use for it, and it can change in any
//! release.
//!
//! A blur hides every detail that is much smaller than its deviation. The mask
//! of a stroke therefore has only as many pixels as its deviation needs, and
//! the renderers draw it like a small image in the color of the stroke.

use std::collections::HashMap;

use smudge_core::brush::{Extend, Gradient, GradientShape};
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::image::Image;
use smudge_core::path::{LineCap, LineJoin, PathPaint, Segment, Stroke};
use tiny_skia::{Pixmap, Transform};

use crate::draw::{skia_paint, skia_path, skia_stroke};
use crate::gradients::Shade;

/// How many pixels of a mask one deviation of its blur has. The curve between
/// two of them is close to a line.
const FINE: f32 = 4.0;

/// The most pixels of a mask for one physical pixel in each direction, which a
/// blur of a few pixels reaches.
const DENSEST: f32 = 2.0;

/// The most pixels of a side. A path that needs more has a mask only for what
/// is near the surface, and one that is coarser when even that needs more.
const LARGEST: f32 = 2048.0;

/// How many pixels the ends of a mask for a part of a path move at once, so a
/// path that scrolls does not need another one in every frame.
const STEP: f32 = 256.0;

/// How many deviations a blur reaches, as [`PathPaint::bounds`] counts it.
const REACH: f32 = 3.0;

/// What drawing the pixels of a stroke and stretching its mask blur by
/// themselves, as the square of a deviation in pixels of the mask.
const BLURRED: f32 = 0.25;

/// The bytes of the masks that stay without being drawn.
const LIMIT: usize = 8 << 20;

/// How many parts of a pixel of the mask tell two paths apart. The same path
/// can differ by less in two places, because its lengths are rounded there.
const PARTS: f32 = 64.0;

/// The masks of the blurred strokes that were drawn, by what decides their
/// pixels. A stroke that moves or changes its color keeps its mask, and one
/// with a gradient has another image in the colors of that.
#[derive(Default)]
pub struct Glows {
    masks: HashMap<Box<[i32]>, Mask>,
    /// The bytes of all masks and of what they are kept by.
    bytes: usize,
    /// The number of the current frame.
    frame: u64,
    /// What decides the pixels of the mask that is looked up.
    key: Vec<i32>,
}

struct Mask {
    image: Image,
    /// The last frame that drew it.
    used: u64,
}

impl Mask {
    /// Returns how many bytes it takes under a key with `length` numbers.
    fn bytes(&self, length: usize) -> usize {
        self.image.pixels().len() + length * size_of::<i32>() + size_of::<(Box<[i32]>, Mask)>()
    }
}

impl Glows {
    /// Starts the next frame. The masks that the last one did not draw go when
    /// all of them take more than a few megabytes, the ones that were unused
    /// for the longest time first. One whose image somebody else still holds
    /// counts as drawn.
    pub fn begin(&mut self) {
        while self.bytes > LIMIT {
            let unused = self
                .masks
                .iter()
                .filter(|(_, mask)| mask.used < self.frame && !mask.image.is_shared());
            let Some((key, _)) = unused.min_by_key(|(_, mask)| mask.used) else {
                break;
            };
            let key = key.clone();
            if let Some(mask) = self.masks.remove(&key) {
                self.bytes -= mask.bytes(key.len());
            }
        }
        self.frame += 1;
    }

    /// Returns the blurred stroke of `paint` as an image, and the rectangle it
    /// fills in the coordinates of the path, at `scale` physical pixels for
    /// each logical one. Makes the image when it is new, so call this only for a
    /// path that shows.
    ///
    /// `surface` is the whole surface in the coordinates of the path. Of a path
    /// that is much longer than that, the image shows only what is near it.
    ///
    /// The image of a stroke with one color is drawn with that color as its
    /// tint, and one with a gradient has the colors of that. Returns `None` for
    /// a stroke that has no blur or draws nothing.
    pub fn draw(&mut self, paint: &PathPaint, scale: f32, surface: Rect) -> Option<(Rect, Image)> {
        let (stroke, deviation) = blurred(paint)?;
        let part = Part::new(paint, deviation, scale, surface)?;
        let mut key = std::mem::take(&mut self.key);
        key.clear();
        describe(paint, stroke, deviation, &part, &mut key);
        let base = key.len();
        if let Some(gradient) = stroke.brush.gradient() {
            describe_gradient(gradient, first(paint), &mut key);
        }
        let image = self.find(&key).or_else(|| {
            let mask = self.find(&key[..base]).or_else(|| {
                let image = mask(paint, stroke, deviation, &part)?;
                Some(self.keep(&key[..base], image))
            })?;
            let Some(gradient) = stroke.brush.gradient() else {
                return Some(mask);
            };
            let image = colored(&mask, part.rect, gradient)?;
            Some(self.keep(&key, image))
        });
        self.key = key;
        Some((part.rect, image?))
    }

    /// Returns the image for `key`, which the current frame draws then.
    fn find(&mut self, key: &[i32]) -> Option<Image> {
        let mask = self.masks.get_mut(key)?;
        mask.used = self.frame;
        Some(mask.image.clone())
    }

    fn keep(&mut self, key: &[i32], image: Image) -> Image {
        let mask = Mask {
            image: image.clone(),
            used: self.frame,
        };
        self.bytes += mask.bytes(key.len());
        self.masks.insert(key.into(), mask);
        image
    }
}

/// Returns whether the mask of `paint` shows the whole path wherever that is on
/// a surface, at `scale` physical pixels for each logical one. That is so for a
/// path without a blurred stroke, which has none.
pub fn is_whole(paint: &PathPaint, scale: f32) -> bool {
    blurred(paint).is_none_or(|(_, deviation)| {
        let bounds = paint.bounds();
        bounds.width().max(bounds.height()) * finest(deviation, scale) <= LARGEST
    })
}

/// Returns how many pixels of a mask one logical pixel needs.
fn finest(deviation: f32, scale: f32) -> f32 {
    (FINE / deviation).min(DENSEST * scale)
}

/// What a mask shows of a path.
struct Part {
    /// The rectangle it fills in the coordinates of the path.
    rect: Rect,
    /// How many pixels one logical pixel has.
    fine: f32,
    /// Where it lies from the first point of the path, in steps, when it does
    /// not show the whole path.
    place: Option<[i32; 4]>,
}

impl Part {
    fn new(paint: &PathPaint, deviation: f32, scale: f32, surface: Rect) -> Option<Part> {
        let bounds = paint.bounds();
        let fine = finest(deviation, scale);
        if is_whole(paint, scale) {
            return Some(Part {
                rect: bounds,
                fine,
                place: None,
            });
        }
        let (start, reach, step) = (first(paint), deviation * REACH, STEP / fine);
        let first = |near: f32, start: f32| ((near - reach - start) / step).floor() as i32;
        let last = |far: f32, start: f32| ((far + reach - start) / step).ceil() as i32;
        let place = [
            first(bounds.x0.max(surface.x0), start.x),
            first(bounds.y0.max(surface.y0), start.y),
            last(bounds.x1.min(surface.x1), start.x),
            last(bounds.y1.min(surface.y1), start.y),
        ];
        let edge = |at: usize, start: f32| start + place[at] as f32 * step;
        let rect = Rect::new(
            edge(0, start.x).max(bounds.x0),
            edge(1, start.y).max(bounds.y0),
            edge(2, start.x).min(bounds.x1),
            edge(3, start.y).min(bounds.y1),
        );
        let side = rect.width().max(rect.height());
        (!rect.is_empty()).then(|| Part {
            rect,
            fine: fine.min(LARGEST / side),
            place: Some(place),
        })
    }
}

/// Returns the first point of a path, from which its lengths count.
fn first(paint: &PathPaint) -> Point {
    match paint.path.segments().first() {
        Some(Segment::MoveTo(to)) => *to,
        _ => Point::default(),
    }
}

/// Returns the stroke of `paint` and its deviation when it draws with a blur.
fn blurred(paint: &PathPaint) -> Option<(&Stroke, f32)> {
    let stroke = paint.stroke.as_ref()?;
    let deviation = stroke.deviation()?;
    (stroke.draws() && paint.path.is_drawable()).then_some((stroke, deviation))
}

/// Adds what decides the pixels of the mask for `part` of `paint` to `key`.
fn describe(paint: &PathPaint, stroke: &Stroke, deviation: f32, part: &Part, key: &mut Vec<i32>) {
    let bits = |length: f32| (length + 0.0).to_bits() as i32;
    key.extend([
        bits(part.fine),
        bits(deviation),
        bits(stroke.width),
        bits(stroke.effective_miter_limit()),
        match stroke.join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            _ => 2,
        },
        match stroke.cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            _ => 2,
        },
    ]);
    if let Some(place) = part.place {
        key.push(-9);
        key.extend(place);
    }
    if let Some(dash) = &stroke.dash {
        key.push(dash.lengths.len() as i32);
        let lengths = dash.lengths.iter().chain([&dash.offset]);
        key.extend(lengths.map(|length| bits(*length)));
    }
    let start = first(paint);
    let parts = part.fine * PARTS;
    for segment in paint.path.segments() {
        let none = Point::default();
        let (kind, points, count) = match *segment {
            Segment::MoveTo(to) => (-1, [to, none, none], 1),
            Segment::LineTo(to) => (-2, [to, none, none], 1),
            Segment::QuadTo(control, to) => (-3, [control, to, none], 2),
            Segment::CubicTo(first, second, to) => (-4, [first, second, to], 3),
            _ => (-5, [none; 3], 0),
        };
        key.push(kind);
        for point in points.into_iter().take(count) {
            key.extend(
                [point.x - start.x, point.y - start.y].map(|at| (at * parts).round() as i32),
            );
        }
    }
}

/// Adds what decides the colors of `gradient` on a path that starts at `start`.
/// The lengths are exact, because a gradient that repeats often shows the
/// smallest difference far away.
fn describe_gradient(gradient: &Gradient, start: Point, key: &mut Vec<i32>) {
    let bits = |length: f32| (length + 0.0).to_bits() as i32;
    let place = |at: Point| [bits(at.x - start.x), bits(at.y - start.y)];
    key.push(match gradient.extend() {
        Extend::Repeat => -6,
        Extend::Reflect => -7,
        _ => -8,
    });
    match gradient.shape() {
        GradientShape::Linear { start, end } => {
            key.push(0);
            key.extend(place(start));
            key.extend(place(end));
        }
        GradientShape::Radial { center, radius } => {
            key.push(1);
            key.extend(place(center));
            key.push(bits(radius));
        }
        GradientShape::Conic { center, angle } => {
            key.push(2);
            key.extend(place(center));
            key.push(bits(angle));
        }
        _ => {}
    }
    for stop in gradient.stops() {
        let Color { r, g, b, a } = stop.color;
        key.extend([bits(stop.offset), i32::from_be_bytes([a, r, g, b])]);
    }
}

/// Returns `mask`, which fills `rect` in the coordinates of `gradient`, in the
/// colors of that.
fn colored(mask: &Image, rect: Rect, gradient: &Gradient) -> Option<Image> {
    let shade = Shade::new(gradient);
    let (width, height) = (mask.width(), mask.height());
    let (wide, high) = (rect.width() / width as f32, rect.height() / height as f32);
    let mut pixels = Vec::with_capacity(mask.pixels().len());
    for (at, mask) in (0..).zip(mask.pixels().as_chunks::<4>().0) {
        let color = shade.at(Point {
            x: rect.x0 + ((at % width) as f32 + 0.5) * wide,
            y: rect.y0 + ((at / width) as f32 + 0.5) * high,
        });
        pixels.extend(
            color.map(|channel| ((u32::from(channel) * u32::from(mask[3]) + 127) / 255) as u8),
        );
    }
    Image::from_premultiplied_rgba(width, height, pixels).ok()
}

/// Draws and blurs the stroke of `paint` inside `part`.
fn mask(paint: &PathPaint, stroke: &Stroke, deviation: f32, part: &Part) -> Option<Image> {
    let Part { rect, fine, .. } = *part;
    let side = |length: f32| (length * fine - 1e-2).ceil().max(1.0);
    let (width, height) = (side(rect.width()), side(rect.height()));
    let mut line = Pixmap::new(width as u32, height as u32)?;
    let (across, down) = (width / rect.width(), height / rect.height());
    line.stroke_path(
        &skia_path(&paint.path)?,
        &skia_paint(Color::WHITE),
        &skia_stroke(stroke, &paint.path),
        Transform::from_row(across, 0.0, 0.0, down, -rect.x0 * across, -rect.y0 * down),
        None,
    );
    let coverage = line.data().as_chunks::<4>().0.iter();
    let coverage = coverage.map(|pixel| f32::from(pixel[3])).collect();
    let pixels = blur(coverage, width as usize, deviation * fine);
    let pixels = pixels.iter().flat_map(|alpha| [(alpha + 0.5) as u8; 4]);
    Image::from_premultiplied_rgba(width as u32, height as u32, pixels.collect()).ok()
}

/// Returns `pixels`, which has rows of `width`, blurred by a Gaussian. Works
/// in each row only on the pixels between the ends of what is drawn there,
/// which are few beside the peaks of a line.
fn blur(mut pixels: Vec<f32>, width: usize, deviation: f32) -> Vec<f32> {
    let reach = (deviation * REACH).ceil() as usize;
    let variance = (deviation * deviation - BLURRED).max(0.01);
    let weight = |at: usize| (-0.5 * (at as f32 - reach as f32).powi(2) / variance).exp();
    let mut weights: Vec<f32> = (0..=2 * reach).map(weight).collect();
    let all: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|weight| *weight /= all);

    let mut row = vec![0.0; width + 2 * reach];
    let mut spans = Vec::with_capacity(pixels.len() / width);
    for target in pixels.chunks_exact_mut(width) {
        let drawn = |pixel: &f32| *pixel > 0.0;
        let span = match target.iter().position(drawn) {
            Some(start) => {
                let end = target.iter().rposition(drawn).unwrap_or(start);
                start.saturating_sub(reach)..(end + reach + 1).min(width)
            }
            None => 0..0,
        };
        row[reach..reach + width].copy_from_slice(target);
        target.fill(0.0);
        for (at, weight) in weights.iter().enumerate() {
            let from = &row[at..][span.clone()];
            add(&mut target[span.clone()], from, *weight);
        }
        spans.push(span);
    }
    let height = pixels.len() / width;
    let mut blurred = vec![0.0; pixels.len()];
    for (y, target) in blurred.chunks_exact_mut(width).enumerate() {
        for (at, weight) in weights.iter().enumerate() {
            let from = (y + at).checked_sub(reach).filter(|from| *from < height);
            if let Some(from) = from {
                let span = spans[from].clone();
                let source = &pixels[from * width..][span.clone()];
                add(&mut target[span], source, *weight);
            }
        }
    }
    blurred
}

fn add(target: &mut [f32], source: &[f32], weight: f32) {
    for (target, source) in target.iter_mut().zip(source) {
        *target += source * weight;
    }
}

#[cfg(test)]
#[path = "glows_tests.rs"]
mod tests;
