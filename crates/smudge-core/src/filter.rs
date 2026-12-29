//! Blurring what is drawn and changing its colors.
//!
//! A [`Filter`] is what a style says about a node. It changes the picture of the
//! node and of everything in it once that is drawn, and leaves the layout and
//! the pointer as they are.
//!
//! ```
//! use smudge_core::filter::Filter;
//! use smudge_core::widget::panel;
//!
//! let locked = panel().filter(Filter::new().blur(6.0).grayscale(0.5));
//! # let _ = locked;
//! ```

use std::ops::Range;

use crate::geometry::{PixelRect, Point, Rect};
use crate::paint::{DisplayItem, Shift};
use crate::style::bounded_or;
use crate::transform::Affine;

/// The largest blur, in logical pixels.
const MOST_BLUR: f32 = 64.0;

/// The largest blur in physical pixels, whatever the scale and the transforms.
const MOST_PIXELS: f64 = 256.0;

/// The share of each color in how bright a pixel looks.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// A blur and changes of the colors, applied to a finished picture.
///
/// The color changes apply in the order that the methods are called in, and
/// the blur applies before them. A color is cut to what a screen shows once,
/// at the end, so `brightness(2.0)` and `brightness(0.5)` after each other leave
/// a picture as it is.
///
/// The values are the ones of style sheets: `1.0` leaves the brightness, the
/// contrast and the saturation as they are, and `0.0` leaves the grayscale. A
/// negative number counts as zero, and one that is not a number changes
/// nothing.
///
/// ```
/// use smudge_core::filter::Filter;
///
/// let faded = Filter::new().saturate(0.4).brightness(1.1);
/// assert!(!faded.is_identity());
/// assert!(Filter::new().blur(0.0).is_identity());
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Filter {
    /// The standard deviation of the blur in logical pixels, and for each of
    /// red, green and blue how much of red, green, blue and white it gets.
    pub(crate) parts: [f32; 13],
}

impl Default for Filter {
    fn default() -> Filter {
        Filter::new()
    }
}

impl Filter {
    /// Returns the filter that leaves a picture as it is.
    pub const fn new() -> Filter {
        let mut parts = [0.0; 13];
        (parts[1], parts[6], parts[11]) = (1.0, 1.0, 1.0);
        Filter { parts }
    }

    /// Blurs the picture. `radius` is the standard deviation in logical pixels,
    /// as in `blur(4px)` of a style sheet, and at most 64. A second blur adds to
    /// the first one.
    #[must_use]
    pub fn blur(mut self, radius: f32) -> Filter {
        self.parts[0] = self.parts[0].hypot(amount(radius, 0.0)).min(MOST_BLUR);
        self
    }

    /// Takes the color out of the picture, all of it at `1.0`.
    #[must_use]
    pub fn grayscale(self, share: f32) -> Filter {
        self.saturate(1.0 - amount(share, 0.0).min(1.0))
    }

    /// Makes the picture `factor` times as bright.
    #[must_use]
    pub fn brightness(self, factor: f32) -> Filter {
        self.then(amount(factor, 1.0), 0.0, 0.0)
    }

    /// Moves every color away from the middle gray, or toward it below `1.0`.
    #[must_use]
    pub fn contrast(self, factor: f32) -> Filter {
        let factor = amount(factor, 1.0);
        self.then(factor, 0.0, 0.5 - factor * 0.5)
    }

    /// Makes the colors stronger, or weaker below `1.0`.
    #[must_use]
    pub fn saturate(self, factor: f32) -> Filter {
        let factor = amount(factor, 1.0);
        self.then(factor, 1.0 - factor, 0.0)
    }

    /// Returns whether the filter leaves every picture as it is.
    pub fn is_identity(&self) -> bool {
        *self == Filter::new()
    }

    /// Returns the standard deviation of the blur in logical pixels, and how much
    /// each of red, green and blue gets of red, green, blue and white, for a
    /// renderer whose system filters.
    #[doc(hidden)]
    pub fn to_parts(self) -> (f32, [f32; 12]) {
        let colors = std::array::from_fn(|at| self.parts[1 + at].clamp(-64.0, 64.0));
        (self.parts[0].clamp(0.0, MOST_BLUR), colors)
    }

    /// Applies one more change of the colors: each becomes `own` times itself,
    /// `gray` times its brightness and `white` more.
    #[inline(never)]
    fn then(mut self, own: f32, gray: f32, white: f32) -> Filter {
        let before = self.parts;
        let row = |at: usize, column: usize| before[1 + at * 4 + column];
        for at in 0..3 {
            for column in 0..4 {
                let bright: f32 = (0..3)
                    .map(|row_at| LUMA[row_at] * row(row_at, column))
                    .sum();
                let extra = if column == 3 { white } else { 0.0 };
                self.parts[1 + at * 4 + column] = own * row(at, column) + gray * bright + extra;
            }
        }
        self
    }

    /// Returns the change of the colors as a renderer applies it, or `None` when
    /// there is none.
    fn tint(&self) -> Option<Tint> {
        let rows = std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                let part = self.parts[1 + row * 4 + column].clamp(-64.0, 64.0);
                (part * Tint::ONE as f32).round() as i32
            })
        });
        let same = std::array::from_fn(|row| {
            std::array::from_fn(|column| if row == column { Tint::ONE } else { 0 })
        });
        (rows != same).then_some(Tint { rows })
    }
}

/// Returns the number a filter counts with.
fn amount(value: f32, unset: f32) -> f32 {
    bounded_or(value, unset).max(0.0)
}

/// A change of colors in whole numbers, so that every renderer gets the same
/// bytes.
#[doc(hidden)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tint {
    /// For each of red, green and blue how much it gets of red, green, blue and
    /// the alpha, in parts of [`Tint::ONE`].
    pub rows: [[i32; 4]; 3],
}

impl Tint {
    /// The number that leaves a color as it is.
    pub const ONE: i32 = 1 << 12;

    /// Changes premultiplied pixels of four bytes.
    pub fn apply(&self, pixels: &mut [u8]) {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let from = pixel.map(i32::from);
            for (to, row) in pixel.iter_mut().zip(&self.rows) {
                let sum: i32 = row.iter().zip(from).map(|(part, color)| part * color).sum();
                *to = ((sum + Tint::ONE / 2) >> 12).clamp(0, from[3]) as u8;
            }
        }
    }
}

/// How a renderer blurs: three times by the average of a row of cells, first
/// along the rows and then along the columns.
///
/// A cell is a square of `step` pixels, and the grid of the cells is that of the
/// surface. The average goes over `half` cells on both sides, and over
/// `edge` parts out of 64 of the next one on each side, so the blur grows evenly
/// with its radius.
#[doc(hidden)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Boxes {
    /// The side of a cell in pixels: 1, 2 or 4.
    pub step: u32,
    /// How many whole cells count on each side.
    pub half: u32,
    /// How much the next cell counts, out of 64.
    pub edge: u32,
}

impl Boxes {
    /// Returns the boxes for a standard deviation in physical pixels, or `None`
    /// when nothing would blur.
    pub fn new(deviation: f64) -> Option<Boxes> {
        if deviation.is_nan() || deviation < 0.05 {
            return None;
        }
        let deviation = deviation.min(MOST_PIXELS);
        let step = match deviation {
            ..3.0 => 1,
            ..8.0 => 2,
            _ => 4,
        };
        // Shrinking and growing the picture blur it a little too, by this
        // variance, which the boxes leave out.
        let side = f64::from(step * step);
        let variance = (deviation * deviation - (side - 1.0) / 4.0) / (3.0 * side);
        let half = (((1.0 + 12.0 * variance).sqrt() - 1.0) / 2.0).floor();
        let (count, next) = (2.0 * half + 1.0, (half + 1.0) * (half + 1.0));
        let inside = half * (half + 1.0) * count / 3.0;
        let edge = (variance * count - inside) / (2.0 * (next - variance));
        Some(Boxes {
            step,
            half: half as u32,
            edge: (edge * 64.0).round() as u32,
        })
    }

    /// Returns how far a pixel reaches: no pixel farther away than this changes
    /// it. It is a multiple of four.
    pub fn support(self) -> u32 {
        (3 * (self.half + 1) * self.step + 2 * self.step).next_multiple_of(4)
    }

    /// Returns how much a pixel and each one next to it on one side counts when
    /// all three boxes go over a line at once, out of 65536. Boxes at the full
    /// size are small enough for that, and there is nothing for others.
    pub fn weights(self) -> Option<[u32; 10]> {
        if self.step > 1 {
            return None;
        }
        let half = self.half as usize;
        let mut line = [0u64; 19];
        line[9] = 1;
        for _ in 0..3 {
            let before = line;
            for (at, sum) in line.iter_mut().enumerate() {
                *sum = 0;
                for (from, count) in before.iter().enumerate() {
                    *sum += count
                        * match at.abs_diff(from) {
                            by if by <= half => 64,
                            by if by == half + 1 => u64::from(self.edge),
                            _ => 0,
                        };
                }
            }
        }
        let all: u64 = line.iter().sum();
        let mut weights: [u32; 10] =
            std::array::from_fn(|at| (((line[9 + at] << 16) + all / 2) / all) as u32);
        weights[0] = (1 << 16) - 2 * weights[1..].iter().sum::<u32>();
        Some(weights)
    }

    /// Returns the factor that makes the sum of a box, with 64 for each whole
    /// cell, an average with 24 bits after the point.
    pub fn share(self) -> u32 {
        let count = 64 * (2 * self.half + 1) + 2 * self.edge;
        ((1 << 24) + count / 2) / count
    }
}

/// The pixels around a surface that a filtered group is drawn on too, so that
/// what lies outside of the surface blurs into it.
#[doc(hidden)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Margin {
    /// The physical pixels on each side, a multiple of four.
    pub pixels: u32,
    /// The same in logical pixels.
    pub length: f32,
}

impl Margin {
    /// Returns the margin of a surface at `scale`.
    pub fn new(scale: f32) -> Margin {
        let pixels = ((1024.0 * scale) / 4.0).round().clamp(1.0, 2048.0) * 4.0;
        Margin {
            pixels: pixels as u32,
            length: pixels / scale,
        }
    }
}

/// A part of a display list whose picture is filtered before it is shown.
///
/// Its rectangles count from the corner of the [`Margin`] around the surface.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Scope {
    /// The item that shows the picture.
    pub start: usize,
    /// The items that draw the picture.
    pub items: Range<usize>,
    /// The scope around this one, among the scopes of the list.
    pub around: Option<usize>,
    /// How the picture is blurred.
    pub boxes: Option<Boxes>,
    /// How its colors change.
    pub tint: Option<Tint>,
    /// The open places and offsets at the first of the items.
    pub shift: Shift,
    /// The map from there to the physical pixels of the surface, for items under
    /// a transform.
    pub map: Option<Affine>,
    /// The pixels that the picture can change once it is filtered.
    pub area: PixelRect,
    /// The pixels that the items draw.
    pub ink: PixelRect,
    /// Whether the picture is what lies behind a node, so that its items are all
    /// the ones before it, on the clear color.
    pub is_backdrop: bool,
}

impl Scope {
    /// Returns how far a pixel of the filtered picture reaches.
    pub fn support(&self) -> u32 {
        self.boxes.map_or(0, Boxes::support)
    }

    /// Returns the pixels of the picture that `wanted` of the filtered one needs,
    /// on the grid of the cells. `whole` is all there is of the picture.
    pub fn input(&self, wanted: PixelRect, whole: PixelRect) -> PixelRect {
        let on_grid = |rect: PixelRect| {
            let (x, y) = (rect.x & !3, rect.y & !3);
            PixelRect {
                x,
                y,
                width: (rect.x + rect.width).next_multiple_of(4) - x,
                height: (rect.y + rect.height).next_multiple_of(4) - y,
            }
        };
        // Four more pixels leave a cell without ink at every side, and what
        // lies beyond the picture counts as the cell at its side.
        on_grid(grown(wanted, self.support()))
            .intersect(on_grid(grown(self.ink, self.support() + 4)))
            .and_then(|input| input.intersect(whole))
            .unwrap_or_default()
    }
}

/// Returns `rect` with `by` more pixels on each side, as far as there are any.
#[doc(hidden)]
pub fn grown(rect: PixelRect, by: u32) -> PixelRect {
    if rect.width == 0 || rect.height == 0 {
        return PixelRect::default();
    }
    let (x, y) = (rect.x.saturating_sub(by), rect.y.saturating_sub(by));
    PixelRect {
        x,
        y,
        width: rect.x + rect.width + by - x,
        height: rect.y + rect.height + by - y,
    }
}

/// The filtered parts of a display list, each after those inside it.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct Scopes {
    /// The scopes, in the order that their pictures are finished in.
    pub all: Vec<Scope>,
    open: Vec<Open>,
    clips: Vec<PixelRect>,
    places: Vec<(Shift, Option<Affine>, bool)>,
}

/// What a frame needs of a filtered picture, both from the corner of the
/// [`Margin`], and both without pixels when it needs nothing.
#[doc(hidden)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// The pixels of the filtered picture that are shown.
    pub output: PixelRect,
    /// The pixels to draw before the filter.
    pub input: PixelRect,
}

/// A group whose end was not reached yet.
#[derive(Clone, Debug)]
struct Open {
    scope: Scope,
    /// The first scope inside of it.
    first: usize,
    /// How many clips and places were open around it.
    clips: usize,
    places: usize,
    is_hidden: bool,
}

impl Scopes {
    /// Puts what each scope has to draw for a repaint of `damage`, on a surface of
    /// `width` by `height` pixels at `scale`, into `parts`.
    pub fn parts(
        &self,
        damage: &[PixelRect],
        (width, height): (u32, u32),
        scale: f32,
        parts: &mut Vec<Part>,
    ) {
        let margin = Margin::new(scale).pixels;
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: width + 2 * margin,
            height: height + 2 * margin,
        };
        let surface = PixelRect {
            x: margin,
            y: margin,
            width,
            height,
        };
        parts.clear();
        parts.resize(self.all.len(), Part::default());
        for (at, scope) in self.all.iter().enumerate().rev() {
            let mut output = match scope.around {
                Some(around) => scope.area.intersect(parts[around].input),
                None => (damage.iter())
                    .filter_map(|rect| {
                        let (x, y) = (rect.x + margin, rect.y + margin);
                        PixelRect { x, y, ..*rect }.intersect(scope.area)
                    })
                    .reduce(PixelRect::union),
            };
            if scope.around.is_none() {
                for (reader, part) in self.all.iter().zip(&*parts).skip(at + 1) {
                    if reader.is_backdrop
                        && let Some(read) = scope.area.intersect(part.input)
                    {
                        output = Some(output.map_or(read, |output| output.union(read)));
                    }
                }
            }
            if let Some(output) = output {
                let whole = if scope.is_backdrop { surface } else { whole };
                let input = scope.input(output, whole);
                parts[at] = Part { output, input };
            }
        }
    }

    /// Returns the pixels of the surface that show what lies behind them, in paint
    /// order, and how far a pixel behind them reaches.
    pub(crate) fn readers(&self, scale: f32) -> impl Iterator<Item = (PixelRect, u32)> {
        let margin = Margin::new(scale).pixels;
        let readers = self.all.iter().filter(|scope| scope.is_backdrop);
        readers
            .filter(|scope| scope.area.area() > 0)
            .map(move |scope| {
                let area = PixelRect {
                    x: scope.area.x - margin,
                    y: scope.area.y - margin,
                    ..scope.area
                };
                (area, scope.support())
            })
    }

    /// Finds the scopes of `items`, a list for a surface of `width` by `height`
    /// physical pixels.
    pub fn find(&mut self, items: &[DisplayItem], scale: f32, width: u32, height: u32) {
        self.all.clear();
        self.open.clear();
        self.clips.clear();
        self.places.clear();
        let margin = Margin::new(scale);
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: width + 2 * margin.pixels,
            height: height + 2 * margin.pixels,
        };
        let surface = PixelRect {
            x: margin.pixels,
            y: margin.pixels,
            width,
            height,
        };
        let mut clip = surface;
        let mut shift = Shift::default();
        let mut map: Option<Affine> = None;
        let mut is_hidden = false;
        for (index, item) in items.iter().enumerate() {
            let pixels = |rect: Rect| {
                let rect = shift.rect(rect);
                let rect = match map {
                    Some(map) => map.rect(rect),
                    None => Affine::scaling(scale).rect(rect),
                };
                on_margin(rect, margin, whole)
            };
            match item {
                DisplayItem::Op(op) => {
                    if let Some(open) = self.open.last_mut()
                        && !is_hidden
                        && let Some(area) = pixels(op.bounds()).intersect(clip)
                    {
                        open.scope.ink = open.scope.ink.union(area);
                    }
                }
                DisplayItem::PushClip(rect) | DisplayItem::PushRoundedClip { rect, .. } => {
                    self.clips.push(clip);
                    clip = clip.intersect(pixels(*rect)).unwrap_or_default();
                }
                DisplayItem::PopClip => clip = self.clips.pop().unwrap_or(clip),
                DisplayItem::PushOffset(_)
                | DisplayItem::PushPlace(_)
                | DisplayItem::PushTransform(_) => {
                    self.places.push((shift, map, is_hidden));
                    match item {
                        DisplayItem::PushOffset(by) => shift.push_offset(*by),
                        DisplayItem::PushPlace(by) => shift.push_place(*by),
                        DisplayItem::PushTransform(by) => {
                            if let Some(by) = by.moved() {
                                shift.push_place(by);
                                continue;
                            }
                            let at = Affine::translation(shift.point(Point::default()));
                            let around = map.unwrap_or(Affine::scaling(scale));
                            let to_surface = by.then(at).then(around);
                            is_hidden |= to_surface.inverse().is_none();
                            (map, shift) = (Some(to_surface), Shift::default());
                        }
                        _ => {}
                    }
                }
                DisplayItem::PopOffset | DisplayItem::PopPlace | DisplayItem::PopTransform => {
                    (shift, map, is_hidden) = self.places.pop().unwrap_or((shift, map, is_hidden));
                }
                DisplayItem::PushFilter(filter) | DisplayItem::Backdrop(filter) => {
                    let mut scope = Scope {
                        start: index,
                        items: index + 1..items.len(),
                        around: None,
                        boxes: boxes(filter, map, scale),
                        tint: filter.tint(),
                        shift,
                        map,
                        area: clip,
                        ink: PixelRect::default(),
                        is_backdrop: matches!(item, DisplayItem::Backdrop(_)),
                    };
                    if !scope.is_backdrop {
                        self.open.push(Open {
                            scope,
                            first: self.all.len(),
                            clips: self.clips.len(),
                            places: self.places.len(),
                            is_hidden,
                        });
                        clip = whole;
                    } else if self.open.is_empty() && !is_hidden {
                        scope.items = 0..index;
                        (scope.shift, scope.map) = (Shift::default(), None);
                        scope.ink = surface;
                        self.all.push(scope);
                    }
                }
                DisplayItem::PopFilter => {
                    let Some(open) = self.open.pop() else {
                        continue;
                    };
                    let mut scope = open.scope;
                    scope.items.end = index;
                    clip = scope.area;
                    self.clips.truncate(open.clips);
                    self.places.truncate(open.places);
                    (shift, map, is_hidden) = (scope.shift, scope.map, open.is_hidden);
                    scope.area = grown(scope.ink, scope.support())
                        .intersect(clip)
                        .unwrap_or_default();
                    if let Some(around) = self.open.last_mut() {
                        around.scope.ink = around.scope.ink.union(scope.area);
                    }
                    let at = self.all.len();
                    for inner in &mut self.all[open.first..] {
                        inner.around.get_or_insert(at);
                    }
                    self.all.push(scope);
                }
                _ => {}
            }
        }
    }
}

/// Returns how `filter` blurs what is drawn through `map`, or upright at `scale`.
fn boxes(filter: &Filter, map: Option<Affine>, scale: f32) -> Option<Boxes> {
    let stretch = map.map_or(f64::from(scale), Affine::stretch);
    Boxes::new(f64::from(filter.parts[0]) * stretch)
}

/// Returns the pixels that `rect` of the surface can touch, with one more on
/// each side for the rounding.
fn on_margin(rect: Rect, margin: Margin, whole: PixelRect) -> PixelRect {
    if rect.is_empty() {
        return PixelRect::default();
    }
    let at = |edge: f32, side: f32, most: u32| {
        (f64::from(edge) + f64::from(side) + f64::from(margin.pixels)).clamp(0.0, f64::from(most))
    };
    let x = at(rect.x0, -1.0, whole.width).floor() as u32;
    let y = at(rect.y0, -1.0, whole.height).floor() as u32;
    PixelRect {
        x,
        y,
        width: at(rect.x1, 1.0, whole.width).ceil() as u32 - x,
        height: at(rect.y1, 1.0, whole.height).ceil() as u32 - y,
    }
}

/// Returns how far a blur of `radius` logical pixels reaches in physical ones,
/// where one logical pixel is `stretch` physical ones.
pub(crate) fn reach(radius: f32, stretch: f64) -> f32 {
    Boxes::new(f64::from(radius) * stretch).map_or(0.0, |boxes| boxes.support() as f32)
}

#[cfg(test)]
#[path = "filter_tests.rs"]
mod tests;
