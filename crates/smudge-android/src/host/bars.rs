//! Whether the icons in the system's bars have to be dark, which depends on
//! what the app draws behind each bar.

use smudge_core::app::FrameOutput;
use smudge_core::brush::{Brush, GradientShape};
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::paint::{DisplayItem, PaintOp, Shift};

/// The luminance at which black and white show equally well.
const MIDDLE: f32 = 0.179;

/// How far from [`MIDDLE`] a color has to be before the icons change, so they
/// do not flip back and forth while a color moves past it.
const MARGIN: f32 = 0.04;

/// How far a shape may end short of a bar and still count as behind all of it,
/// in logical pixels.
const ROUNDING: f32 = 0.5;

/// Reads the shade behind the bar at the top and the one at the bottom from a
/// frame.
///
/// Every plain rectangle that lies behind a whole bar counts, blended over what
/// is below it, a gradient with its color nearest to the bar. Pictures and
/// rounded shapes do not, and neither does what scrolls, because the icons would change under a moving list.
#[derive(Default)]
pub(super) struct Bars {
    shift: Shift,
    places: Vec<Shift>,
    /// How many scrolled scopes are open.
    scrolled: usize,
    /// The part that each open clip leaves, or `None` for one that cuts more
    /// than a rectangle.
    clips: Vec<Option<Rect>>,
    /// The opacity of each open group, and its color behind each bar.
    groups: Vec<(f32, [Layer; 2])>,
    /// The last answer.
    light: Option<[bool; 2]>,
}

impl Bars {
    /// Returns for each bar whether it lies on something light. `covered` is
    /// how much the bars cover at the top and at the bottom, in logical pixels.
    ///
    /// It reads the whole frame, also what did not change.
    pub(super) fn read(
        &mut self,
        frame: &FrameOutput<'_>,
        size: (u32, u32),
        covered: [f32; 2],
    ) -> [bool; 2] {
        let pixel = 1.0 / frame.scale;
        let (width, height) = (size.0 as f32 * pixel, size.1 as f32 * pixel);
        let [top, bottom] = covered.map(|covered| covered.max(pixel));
        let bars = [
            Rect::new(0.0, 0.0, width, top),
            Rect::new(0.0, height - bottom, width, height),
        ];
        self.shift = Shift::default();
        self.places.clear();
        self.scrolled = 0;
        self.clips.clear();
        self.clips.push(Some(Rect::new(0.0, 0.0, width, height)));
        self.groups.clear();
        self.groups.push((1.0, [Layer::new(frame.clear_color); 2]));
        for item in frame.list.items() {
            self.item(item, &bars);
        }
        let shades = self.groups[0].1.map(Layer::luminance);
        let light = [0, 1].map(|bar| match self.light {
            Some(last) if (shades[bar] - MIDDLE).abs() <= MARGIN => last[bar],
            _ => shades[bar] > MIDDLE,
        });
        *self.light.insert(light)
    }

    fn item(&mut self, item: &DisplayItem, bars: &[Rect; 2]) {
        match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                radius,
                brush,
            }) if self.scrolled == 0 && *radius == Corners::ZERO => {
                let Some(area) = self.visible(*rect) else {
                    return;
                };
                if let Some((_, layers)) = self.groups.last_mut() {
                    for (layer, bar) in layers.iter_mut().zip(bars) {
                        if covers(area, *bar) {
                            layer.cover(Layer::new(shade(brush, *bar, self.shift)), 1.0);
                        }
                    }
                }
            }
            DisplayItem::PushClip(rect) => self.clips.push(self.visible(*rect)),
            DisplayItem::PushRoundedClip { rect, radii } => {
                let area = self.visible(*rect).filter(|_| *radii == Corners::ZERO);
                self.clips.push(area);
            }
            DisplayItem::PopClip => {
                self.clips.pop();
            }
            DisplayItem::PushGroup(opacity) => {
                self.groups.push((*opacity, [Layer::default(); 2]));
            }
            DisplayItem::PopGroup => {
                let Some((opacity, group)) = self.groups.pop() else {
                    return;
                };
                if let Some((_, below)) = self.groups.last_mut() {
                    for (below, layer) in below.iter_mut().zip(group) {
                        below.cover(layer, opacity);
                    }
                }
            }
            DisplayItem::PushPlace(by) => {
                self.places.push(self.shift);
                self.shift.push_place(*by);
            }
            DisplayItem::PopPlace => self.shift = self.places.pop().unwrap_or_default(),
            DisplayItem::PushOffset(_) | DisplayItem::PushTransform(_) => self.scrolled += 1,
            DisplayItem::PopOffset | DisplayItem::PopTransform => {
                self.scrolled = self.scrolled.saturating_sub(1)
            }
            _ => {}
        }
    }

    /// Returns what the open clips leave of `rect`, in the window's logical
    /// pixels.
    fn visible(&self, rect: Rect) -> Option<Rect> {
        let clip = self.clips.last().copied().flatten()?;
        Some(self.shift.rect(rect).intersect(clip))
    }
}

/// A color with its alpha multiplied in, each part from 0 to 1.
#[derive(Copy, Clone, Default)]
struct Layer {
    color: [f32; 3],
    alpha: f32,
}

impl Layer {
    fn new(color: Color) -> Layer {
        let alpha = f32::from(color.a) / 255.0;
        Layer {
            color: [color.r, color.g, color.b].map(|part| f32::from(part) / 255.0 * alpha),
            alpha,
        }
    }

    /// Puts `top` over this at an opacity.
    fn cover(&mut self, top: Layer, opacity: f32) {
        let rest = 1.0 - top.alpha * opacity;
        for (below, top) in self.color.iter_mut().zip(top.color) {
            *below = top * opacity + *below * rest;
        }
        self.alpha = top.alpha * opacity + self.alpha * rest;
    }

    fn luminance(self) -> f32 {
        let [r, g, b] = self.color.map(|part| part.powf(2.2));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
}

/// Returns the color of `brush` behind the middle of `bar`: of a gradient the
/// stop that is nearest. What is not linear shows its last color at the edges.
fn shade(brush: &Brush, bar: Rect, shift: Shift) -> Color {
    let Some(gradient) = brush.gradient() else {
        return brush.color().unwrap_or(Color::TRANSPARENT);
    };
    let from = shift.point(Point::default());
    let part = match gradient.shape() {
        GradientShape::Linear { start, end } => {
            let (x, y) = (end.x - start.x, end.y - start.y);
            let right = (bar.x0 + bar.x1) / 2.0 - from.x - start.x;
            let down = (bar.y0 + bar.y1) / 2.0 - from.y - start.y;
            ((right * x + down * y) / (x * x + y * y)).clamp(0.0, 1.0)
        }
        _ => 1.0,
    };
    let away = |offset: f32| (offset - part).abs();
    let stops = gradient.stops().iter();
    let nearest = stops.min_by(|a, b| away(a.offset).total_cmp(&away(b.offset)));
    nearest.map_or(Color::TRANSPARENT, |stop| stop.color)
}

/// Whether `area` lies behind all of `bar`.
fn covers(area: Rect, bar: Rect) -> bool {
    area.x0 <= bar.x0 + ROUNDING
        && area.y0 <= bar.y0 + ROUNDING
        && area.x1 >= bar.x1 - ROUNDING
        && area.y1 >= bar.y1 - ROUNDING
}

#[cfg(test)]
#[path = "bars_tests.rs"]
mod tests;
