//! Where a chart draws what.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::ops::Range;
use std::sync::Arc;

use smudge_core::geometry::{Corners, Point, Rect, Size};
use smudge_core::paint::GlyphRun;
use smudge_core::path::{Path, Segment};
use smudge_text::{TextLayout, TextStyle};

use super::data::{ChartKind, Data, Stop};
use super::{Pen, trace};

/// How far a label stays from its neighbor, in logical pixels.
const LABEL_GAP: f64 = 12.0;

/// How many labels an axis measures at the most.
const MOST_LABELS: usize = 48;

/// How wide a bar gets, and how far it stays from the bar beside it.
const BAR: (f64, f64) = (24.0, 2.0);

/// The radius of the mark of a point.
pub(super) const MARK: f64 = 4.0;

/// How much room the marks of the last values have beside the plot.
const EDGE: f32 = 7.0;

/// A text with its place in the chart.
pub(super) struct Label {
    pub(super) runs: Vec<Arc<GlyphRun>>,
    pub(super) at: Point,
    size: Size,
}

impl Label {
    fn new(text: &TextLayout, at: Point) -> Label {
        Label {
            runs: text.paint_runs().into_iter().map(Arc::new).collect(),
            at,
            size: text.size(),
        }
    }
}

/// A part of a pie, clockwise from the top, or the other way around where text
/// reads from right to left.
pub(super) struct Slice {
    pub(super) series: usize,
    pub(super) angles: Range<f64>,
}

/// The places of everything in a chart of one size, relative to the top left of
/// its content box.
pub(super) struct Scene {
    /// What the marks fill.
    pub(super) plot: Rect,
    /// The values from the start of the plot to its end, and from its bottom to
    /// its top.
    pub(super) x: (f64, f64),
    pub(super) y: (f64, f64),
    pub(super) labels: Vec<Label>,
    /// The values with a line across the plot.
    pub(super) grid: Vec<f64>,
    pub(super) slices: Vec<Slice>,
    kind: ChartKind,
    from_right: bool,
    /// How many places the plot has side by side.
    bands: usize,
}

impl Scene {
    pub(super) fn new(data: &Data, size: Size, style: &TextStyle, from_right: bool) -> Scene {
        let mut scene = Scene {
            plot: Rect::new(0.0, 0.0, size.width.max(0.0), size.height.max(0.0)),
            x: (0.0, 1.0),
            y: (0.0, 1.0),
            labels: Vec::new(),
            grid: Vec::new(),
            slices: Vec::new(),
            kind: data.kind,
            from_right,
            bands: data.stops.len(),
        };
        if data.stops.is_empty() {
            return scene;
        }
        if data.kind == ChartKind::Pie {
            let mut from = 0.0;
            for stop in &data.stops {
                let Some((series, _)) = stop.only else {
                    continue;
                };
                let to = from + data.slice(series) / data.sum;
                let angles = from..to;
                scene.slices.push(Slice { series, angles });
                from = to;
            }
            return scene;
        }
        scene.set_axes(data, size, style);
        scene
    }

    fn set_axes(&mut self, data: &Data, size: Size, style: &TextStyle) {
        let lay = |text: &str| TextLayout::new(text, style, None);
        let line = lay("0").size().height;
        let title = |title: &Option<_>| title.as_deref().map(lay);
        let (x_title, y_title) = (title(&data.x.title), title(&data.y.title));
        let band = |title: &Option<TextLayout>| title.as_ref().map_or(0.0, |_| line + 4.0);
        self.plot.y0 = (band(&y_title) + line * 0.5).ceil();
        self.plot.y1 = (size.height - line - 6.0 - band(&x_title)).floor();
        self.plot.y1 = self.plot.y1.max(self.plot.y0);

        let from_zero = matches!(data.kind, ChartKind::Area | ChartKind::Bar);
        let most = (f64::from(self.plot.height()) / f64::from(line * 2.5)) as usize;
        let shown = data.stops.iter().flat_map(|stop| data.values(*stop));
        let ends = ends(shown.map(|(_, value)| value), from_zero);
        let (range, step) = rounded(data.y.scale.apply(ends), most.clamp(1, 6));
        self.y = data.y.scale.apply(range);
        self.grid = ticks(self.y, step).collect();
        let texts: Vec<TextLayout> = self
            .grid
            .iter()
            .map(|value| lay(&data.y.tick(*value, step)))
            .collect();
        let widest = |texts: &[TextLayout]| {
            let widths = texts.iter().map(|text| text.size().width);
            widths.fold(0.0, f32::max)
        };
        let gutter = (widest(&texts) + 8.0).min(size.width * 0.5).ceil();
        let end = if self.kind == ChartKind::Bar {
            0.0
        } else {
            EDGE
        };
        let end = end.min(size.width - gutter);
        (self.plot.x0, self.plot.x1) = if self.from_right {
            (end, size.width - gutter)
        } else {
            (gutter, size.width - end)
        };
        let mut free = f32::INFINITY;
        for (value, text) in self.grid.iter().zip(texts) {
            let Size { width, height } = text.size();
            let y = self.y_at(*value) as f32 - height * 0.5;
            if y + height > free || width + 8.0 > gutter {
                continue;
            }
            free = y;
            let x = if self.from_right {
                self.plot.x1 + 8.0
            } else {
                gutter - 8.0 - width
            };
            let at = Point { x, y };
            self.labels.push(Label::new(&text, at));
        }

        let ticks = self.set_x(data, &lay);
        let mut taken: Vec<(f32, f32)> = Vec::new();
        for (value, text) in ticks {
            let width = text.size().width;
            let middle = self.x_at(data, value) as f32;
            let x = (middle - width * 0.5).min(size.width - width).max(0.0);
            let gap = LABEL_GAP as f32 * 0.5;
            let is_free = |&(from, to): &(f32, f32)| x + width + gap <= from || to + gap <= x;
            if width > size.width || !taken.iter().all(is_free) {
                continue;
            }
            taken.push((x, x + width));
            let y = self.plot.y1 + 6.0;
            let at = Point { x, y };
            self.labels.push(Label::new(&text, at));
        }

        for (text, is_x) in [(x_title, true), (y_title, false)] {
            let Some(text) = text else { continue };
            let width = text.size().width;
            let at = if is_x {
                Point {
                    x: ((self.plot.x0 + self.plot.x1 - width) * 0.5).max(0.0),
                    y: size.height - line,
                }
            } else {
                let x = if self.from_right {
                    size.width - width
                } else {
                    0.0
                };
                Point { x, y: 0.0 }
            };
            self.labels.push(Label::new(&text, at));
        }
        self.part_labels(size);
    }

    /// Leaves out each label that has no room beside the ones added before it.
    /// The lines of two axes may come closer than their letters.
    fn part_labels(&mut self, size: Size) {
        let area = Rect::new(0.0, -0.5, size.width + 0.5, size.height + 0.5);
        let mut taken: Vec<Rect> = Vec::with_capacity(self.labels.len());
        self.labels.retain(|label| {
            let Point { x, y } = label.at;
            let Size { width, height } = label.size;
            let rect = Rect::new(x, y, x + width, y + height);
            let ink = Rect::new(
                x - 2.0,
                y + height * 0.15,
                x + width + 2.0,
                y + height * 0.9,
            );
            let is_free = area.union(rect) == area
                && taken.iter().all(|other| other.intersect(ink).is_empty());
            if is_free {
                taken.push(ink);
            }
            is_free
        });
    }

    /// Chooses the values of the horizontal axis and returns the ones with a
    /// label.
    fn set_x(&mut self, data: &Data, lay: &impl Fn(&str) -> TextLayout) -> Vec<(f64, TextLayout)> {
        let width = f64::from(self.plot.width());
        let ends = ends(data.stops.iter().map(|stop| stop.x), false);
        let widest = |ticks: &[(f64, TextLayout)]| {
            let widths = ticks.iter().map(|(_, text)| text.size().width);
            f64::from(widths.fold(0.0, f32::max)) + LABEL_GAP
        };
        let named = !data.x.labels.is_empty();
        if self.kind == ChartKind::Bar || named && self.kind != ChartKind::Scatter {
            let first = data.stops[0].x;
            let last = data.stops[data.stops.len() - 1].x;
            if self.kind != ChartKind::Bar {
                self.x = data
                    .x
                    .scale
                    .apply(if first < last { (first, last) } else { ends });
            }
            let every = data.stops.len().div_ceil(MOST_LABELS);
            let tick = |stop: &Stop| (stop.x, lay(&data.x.text(stop.x)));
            let mut ticks: Vec<_> = data.stops.iter().step_by(every).map(tick).collect();
            let room = width / ticks.len() as f64;
            let fewer = (widest(&ticks) / room.max(1.0)).ceil().max(1.0) as usize;
            let mut at = 0;
            ticks.retain(|_| {
                at += 1;
                (at - 1) % fewer == 0
            });
            return ticks;
        }
        let whole = data.stops.iter().all(|stop| stop.x.fract() == 0.0);
        let mut most = ((width / 64.0) as usize).clamp(1, 10);
        loop {
            let (range, step) = rounded(data.x.scale.apply(ends), most);
            let step = if whole { step.max(1.0) } else { step };
            self.x = data.x.scale.apply(match self.kind {
                ChartKind::Scatter => range,
                _ => ends,
            });
            let tick = |value| (value, lay(&data.x.tick(value, step)));
            let ticks: Vec<_> = ticks(self.x, step).map(tick).collect();
            let room = width * step / (self.x.1 - self.x.0);
            if most == 1 || widest(&ticks) <= room {
                return ticks;
            }
            most -= 1;
        }
    }

    pub(super) fn y_at(&self, value: f64) -> f64 {
        let part = (value - self.y.0) / (self.y.1 - self.y.0);
        f64::from(self.plot.y1) - part * f64::from(self.plot.height())
    }

    /// Returns the middle of the band with the number `at`.
    fn band_at(&self, at: usize) -> f64 {
        self.along((at as f64 + 0.5) / self.bands as f64)
    }

    fn along(&self, part: f64) -> f64 {
        let part = if self.from_right { 1.0 - part } else { part };
        f64::from(self.plot.x0) + part * f64::from(self.plot.width())
    }

    fn place(&self, x: f64) -> f64 {
        self.along((x - self.x.0) / (self.x.1 - self.x.0))
    }

    /// Returns where the value `x` of the horizontal axis lies.
    pub(super) fn x_at(&self, data: &Data, x: f64) -> f64 {
        if self.kind == ChartKind::Bar {
            self.band_at(data.stops.partition_point(|stop| stop.x < x))
        } else {
            self.place(x)
        }
    }

    /// Returns the center and the radius of a pie.
    pub(super) fn circle(&self) -> (Point, f32) {
        let Rect { x0, y0, x1, y1 } = self.plot;
        let center = Point {
            x: (x0 + x1) * 0.5,
            y: (y0 + y1) * 0.5,
        };
        let radius = (self.plot.width().min(self.plot.height()) * 0.5 - 2.0).max(0.0);
        (center, radius)
    }

    pub(super) fn slice(&self, slice: &Slice) -> Path {
        let (center, radius) = self.circle();
        let turn = if self.from_right { -TAU } else { TAU };
        let from = slice.angles.start * turn - FRAC_PI_2;
        let sweep = (slice.angles.end - slice.angles.start) * turn;
        let radii = Point {
            x: radius,
            y: radius,
        };
        let path = Path::new();
        let path = if self.slices.len() == 1 {
            path
        } else {
            path.move_to(center)
        };
        path.arc(center, radii, from as f32, sweep as f32).close()
    }

    /// Returns the band of a stop in a bar chart.
    pub(super) fn band(&self, at: usize) -> Rect {
        let half = f64::from(self.plot.width()) / self.bands as f64 * 0.5;
        let middle = self.band_at(at);
        Rect {
            x0: (middle - half) as f32,
            x1: (middle + half) as f32,
            ..self.plot
        }
    }

    /// Returns the bar for the value of one of `count` series, with its ends on
    /// whole pixels.
    pub(super) fn bar(
        &self,
        band: usize,
        (series, count): (usize, usize),
        value: f64,
        scale: f64,
    ) -> Option<(Rect, Corners)> {
        let room = f64::from(self.plot.width()) / self.bands as f64 * 0.8;
        let gap = if room / count as f64 > 3.0 * BAR.1 {
            BAR.1
        } else {
            0.0
        };
        let width = (room / count as f64 - gap).clamp(1.0 / scale, BAR.0);
        let order = if self.from_right {
            count - 1 - series
        } else {
            series
        };
        let all = (width + gap) * count as f64 - gap;
        let from = self.band_at(band) - all * 0.5 + (width + gap) * order as f64;
        let round = |at: f64| (at * scale).round() / scale;
        let zero = self.y_at(0.0_f64.clamp(self.y.0, self.y.1));
        let end = self.y_at(value.clamp(self.y.0, self.y.1));
        let (x0, x1) = (round(from), round(from + width));
        let x1 = x1.max(x0 + 1.0 / scale);
        let (y0, y1) = (round(zero.min(end)), round(zero.max(end)));
        if y0 >= y1 {
            return None;
        }
        let radius = MARK.min((x1 - x0) * 0.5).min(y1 - y0) as f32;
        let mut corners = Corners::ZERO;
        if end < zero {
            (corners.top_left, corners.top_right) = (radius, radius);
        } else {
            (corners.bottom_left, corners.bottom_right) = (radius, radius);
        }
        let rect = Rect::new(x0 as f32, y0 as f32, x1 as f32, y1 as f32);
        Some((rect, corners))
    }

    /// Returns the line through the points of a series, each part of it between
    /// two gaps for itself.
    pub(super) fn line(&self, points: &[(f64, f64)], scale: f64, width: f64) -> Path {
        let points = self.cut(points);
        let mut pen = Pen {
            path: Path::with_capacity(points.len().min(4096)),
            top: f64::NEG_INFINITY,
            bottom: f64::INFINITY,
            dot: width * 0.02,
            line: None,
            reach: 0.0,
            end: None,
        };
        trace(
            0..points.len() as u64,
            |at| points[at as usize].1,
            &mut pen,
            scale,
            |at| self.place(points[at as usize].0),
            |value| self.y_at(value),
        );
        pen.path
    }

    /// Returns the points that lie inside the plot. Where the line between two
    /// of them crosses an edge it gets a point there, and beyond it a gap.
    fn cut(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let inside = |(x, y): (f64, f64)| {
            (self.x.0..=self.x.1).contains(&x) && (self.y.0..=self.y.1).contains(&y)
        };
        let mut cut = Vec::with_capacity(points.len());
        for (at, &to) in points.iter().enumerate() {
            if let Some(from) = at.checked_sub(1).map(|at| points[at])
                && !(from.1.is_nan() || to.1.is_nan() || inside(from) && inside(to))
                && let Some((start, end)) = self.part(from, to)
            {
                let at = |part: f64| {
                    let x = from.0 + (to.0 - from.0) * part;
                    let y = from.1 + (to.1 - from.1) * part;
                    (x, y.clamp(self.y.0, self.y.1))
                };
                if start > 0.0 {
                    cut.push(at(start));
                }
                if end < 1.0 {
                    cut.extend([at(end), (at(end).0, f64::NAN)]);
                }
            }
            if to.1.is_nan() || inside(to) {
                cut.push(to);
            }
        }
        cut
    }

    /// Returns which part of the line from `from` to `to` lies inside the plot.
    fn part(&self, from: (f64, f64), to: (f64, f64)) -> Option<(f64, f64)> {
        let mut part = (0.0_f64, 1.0_f64);
        for (start, end, range) in [(from.0, to.0, self.x), (from.1, to.1, self.y)] {
            if start == end {
                if start < range.0 || start > range.1 {
                    return None;
                }
                continue;
            }
            let meets = |edge: f64| (edge - start) / (end - start);
            let (first, second) = (meets(range.0), meets(range.1));
            part.0 = part.0.max(first.min(second));
            part.1 = part.1.min(first.max(second));
        }
        (part.0 < part.1).then_some(part)
    }

    /// Returns the area between a line and zero, or the edge nearest to it.
    pub(super) fn area(&self, line: &Path) -> Path {
        let base = self.y_at(0.0_f64.clamp(self.y.0, self.y.1)) as f32;
        let mut area = Path::with_capacity(line.segments().len() * 2);
        let mut end: Option<Point> = None;
        let close = |area: Path, end: Option<Point>| match end {
            Some(end) => area.line_to(Point { y: base, ..end }).close(),
            None => area,
        };
        for segment in line.segments() {
            let to = match segment {
                Segment::MoveTo(to) => {
                    area = close(area, end).move_to(Point { y: base, ..*to });
                    *to
                }
                Segment::LineTo(to) => *to,
                _ => continue,
            };
            area = area.line_to(to);
            end = Some(to);
        }
        close(area, end)
    }

    /// Returns the stop nearest to a point in the chart.
    pub(super) fn stop_near(&self, data: &Data, at: Point) -> Option<usize> {
        let count = data.stops.len();
        if count == 0 {
            return None;
        }
        let (x, y) = (f64::from(at.x), f64::from(at.y));
        match self.kind {
            ChartKind::Pie => {
                let (center, radius) = self.circle();
                let (right, down) = (at.x - center.x, at.y - center.y);
                if right.hypot(down) > radius {
                    return None;
                }
                let right = if self.from_right { -right } else { right };
                let turned = f64::from(right).atan2(f64::from(-down)) / TAU;
                let turned = turned.rem_euclid(1.0);
                let slice = |slice: &Slice| slice.angles.contains(&turned);
                self.slices.iter().position(slice)
            }
            ChartKind::Scatter => {
                let far = |stop: &Stop| {
                    let at = self.point(data, *stop);
                    (f64::from(at.x) - x).hypot(f64::from(at.y) - y)
                };
                let stops = data.stops.iter().map(far).enumerate();
                stops.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
            }
            _ => {
                let width = f64::from(self.plot.width()).max(1.0);
                let part = ((x - f64::from(self.plot.x0)) / width).clamp(0.0, 1.0);
                let part = if self.from_right { 1.0 - part } else { part };
                if self.kind == ChartKind::Bar {
                    return Some(((part * count as f64) as usize).min(count - 1));
                }
                let value = self.x.0 + part * (self.x.1 - self.x.0);
                let after = data.stops.partition_point(|stop| stop.x < value);
                let far = |at: &usize| (data.stops[*at].x - value).abs();
                let near = [after.saturating_sub(1), after.min(count - 1)];
                near.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
            }
        }
    }

    /// Returns where the one point of a stop lies.
    fn point(&self, data: &Data, stop: Stop) -> Point {
        let (x, y) = stop.only.map_or((stop.x, 0.0), |only| data.point(only));
        Point {
            x: self.place(x) as f32,
            y: self.y_at(y) as f32,
        }
    }

    /// Returns the places of the values of a stop with their series.
    pub(super) fn points(&self, data: &Data, stop: Stop) -> Vec<(usize, Point)> {
        let x = self.place(stop.x) as f32;
        let shown = |(at, value): (usize, f64)| {
            let is_inside = value >= self.y.0 && value <= self.y.1;
            let y = self.y_at(value) as f32;
            is_inside.then_some((at, Point { x, y }))
        };
        data.values(stop).filter_map(shown).collect()
    }

    /// Returns what the tooltip of the stop with the number `at` points to.
    pub(super) fn anchor(&self, data: &Data, at: usize) -> Point {
        let top = |x: f64| Point {
            x: x as f32,
            y: self.plot.y0,
        };
        match self.kind {
            ChartKind::Pie => {
                let (center, radius) = self.circle();
                let Some(slice) = self.slices.get(at) else {
                    return center;
                };
                let middle = (slice.angles.start + slice.angles.end) * 0.5 * TAU;
                let across = if self.from_right { -radius } else { radius };
                Point {
                    x: center.x + across * 0.6 * middle.sin() as f32,
                    y: center.y - radius * 0.6 * middle.cos() as f32,
                }
            }
            ChartKind::Scatter => self.point(data, data.stops[at]),
            ChartKind::Bar => top(self.band_at(at)),
            _ => top(self.place(data.stops[at].x)),
        }
    }
}

/// Appends the mark of a point. Four series in a row have different ones.
pub(super) fn mark(path: Path, series: usize, at: Point, radius: f32) -> Path {
    let point = |right: f32, down: f32| Point {
        x: at.x + right * radius,
        y: at.y + down * radius,
    };
    match series % 4 {
        0 => {
            let radii = Point {
                x: radius,
                y: radius,
            };
            let path = path.move_to(point(1.0, 0.0));
            path.arc(at, radii, 0.0, std::f32::consts::TAU).close()
        }
        1 => path
            .move_to(point(-0.9, -0.9))
            .line_to(point(0.9, -0.9))
            .line_to(point(0.9, 0.9))
            .line_to(point(-0.9, 0.9))
            .close(),
        2 => path
            .move_to(point(0.0, -1.15))
            .line_to(point(1.1, 0.85))
            .line_to(point(-1.1, 0.85))
            .close(),
        _ => path
            .move_to(point(0.0, -1.3))
            .line_to(point(1.3, 0.0))
            .line_to(point(0.0, 1.3))
            .line_to(point(-1.3, 0.0))
            .close(),
    }
}

/// Returns the lowest and the highest value with some room between them.
fn ends(values: impl Iterator<Item = f64>, from_zero: bool) -> (f64, f64) {
    let start = if from_zero {
        (0.0, 0.0)
    } else {
        (f64::INFINITY, f64::NEG_INFINITY)
    };
    let (low, high) = values.fold(start, |(low, high), value| {
        (low.min(value), high.max(value))
    });
    if low > high {
        return (0.0, 1.0);
    }
    let size = low.abs().max(high.abs());
    if high - low > size * 1e-12 {
        return (low, high);
    }
    let room = if size > 1e-300 { size * 0.1 } else { 1.0 };
    if from_zero {
        (0.0, 1.0)
    } else {
        (low - room, high + room)
    }
}

/// Moves the ends outward to round values, and returns them with a round step
/// that divides them into `most` parts or fewer, not counting what the ends
/// added.
fn rounded((low, high): (f64, f64), most: usize) -> ((f64, f64), f64) {
    let least = (high - low) / most as f64;
    let unit = 10_f64.powf(least.log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0].map(|times| times * unit);
    let step = steps.into_iter().find(|step| *step >= least);
    let step = step.unwrap_or(least);
    let ends = ((low / step).floor() * step, (high / step).ceil() * step);
    (ends, step)
}

/// Returns the multiples of `step` from one end of `range` to the other.
fn ticks(range: (f64, f64), step: f64) -> impl Iterator<Item = f64> {
    let slack = 1e-9;
    let first = (range.0 / step - slack).ceil();
    let last = (range.1 / step + slack).floor();
    let count = (last - first).clamp(-1.0, 64.0) as i64;
    (0..=count).map(move |at| (first + at as f64) * step)
}
