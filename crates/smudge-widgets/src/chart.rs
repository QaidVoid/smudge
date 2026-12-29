//! Charts. [`chart`] shows data as lines, areas, bars, points or a pie, and
//! [`live_line`] shows a signal while it is measured.
//!
//! A [`LiveSeries`] holds the newest samples and lives on the thread of the
//! user interface. Another thread sends its samples through a
//! [`channel`](smudge_core::channel::channel):
//!
//! ```
//! use smudge_core::channel::{UiSender, channel};
//! use smudge_core::element::{Element, show};
//! use smudge_core::style::px;
//! use smudge_core::widget::Panel;
//! use smudge_text::label;
//! use smudge_widgets::chart::{LiveSeries, live_line};
//! use smudge_widgets::column;
//!
//! fn pulse(connect: impl FnOnce(UiSender<Vec<f32>>)) -> Element<Panel> {
//!     let series = LiveSeries::new(600);
//!     let (samples, empty) = (series.clone(), series.clone());
//!     connect(channel(move |batch: Vec<f32>| samples.extend(&batch)));
//!     column()
//!         .child(live_line(&series).accessible_label("Pulse").height(px(160.0)))
//!         .child(show(move || empty.is_empty(), || label("Nothing measured yet")))
//! }
//! ```

use std::cell::{Cell, RefCell};
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use smudge_core::element::{Element, Value};
use smudge_core::geometry::Point;
use smudge_core::paint::PaintOp;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{Role, Semantics};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::timer;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget};
use smudge_core::widget_text::WidgetText;
use smudge_core::window;
use web_time::Instant;

use crate::number_locale::{NumberExt, NumberLocale, Numbers, locales};

mod data;
mod plot;
mod scene;

pub use data::{Axis, ChartKind, Scale, Series};
pub use plot::{Chart, ChartExt, chart};

/// How wide a line is unless the app says otherwise, in logical pixels.
const LINE_WIDTH: f32 = 2.0;

/// How long assistive technology keeps a value before it hears of a new one.
const TOLD_FOR: Duration = Duration::from_secs(1);

/// The part of its size by which a constant signal may waver.
const ROUNDING: f64 = 4.0 * f32::EPSILON as f64;

/// How many steps an automatic range has at the least.
const STEPS: f64 = 8.0;

/// The newest samples of a signal that keeps growing.
///
/// It keeps as many samples as its capacity and forgets the oldest one for
/// each new one. A clone is another handle to the same samples. Adding a
/// sample allocates nothing, and all charts of the series repaint once in the
/// next frame, however many samples came since the last one. The samples and
/// what waits for them live as long as a handle does, also after the view that
/// made the series is gone.
///
/// ```
/// use smudge_widgets::chart::LiveSeries;
///
/// let series = LiveSeries::new(3);
/// assert!(series.is_empty());
/// series.extend(&[1.0, 2.0, 3.0]);
/// series.push(None);
/// assert_eq!(series.latest(), None, "the signal is lost");
/// assert!(!series.is_empty(), "but the samples before that still show");
/// ```
#[derive(Clone)]
pub struct LiveSeries(Rc<Samples>);

struct Samples {
    ring: RefCell<Ring>,
    /// Whether a chart has drawn the samples since they last changed. A hidden
    /// one draws nothing, so it is told of a single change only.
    drawn: Cell<bool>,
    /// Tells the charts to draw.
    redraw: RwSignal<()>,
    /// Tells the readers of the newest sample.
    changed: RwSignal<()>,
    empty: RwSignal<bool>,
    /// Keeps the signals for as long as a handle to the series lives.
    _owner: Owner,
}

/// The samples by their number, which counts all that ever came. A gap is not
/// a number.
struct Ring {
    slots: Box<[f32]>,
    numbers: Range<u64>,
    /// How many of them are no gaps.
    values: usize,
}

impl LiveSeries {
    /// Creates a series without samples that keeps up to `capacity` of them,
    /// and at least one.
    pub fn new(capacity: usize) -> LiveSeries {
        let owner = Owner::root();
        let (redraw, changed, empty) =
            owner.with(|| (crate::signal(()), crate::signal(()), crate::signal(true)));
        LiveSeries(Rc::new(Samples {
            ring: RefCell::new(Ring {
                slots: vec![f32::NAN; capacity.max(1)].into(),
                numbers: 0..0,
                values: 0,
            }),
            drawn: Cell::new(false),
            redraw,
            changed,
            empty,
            _owner: owner,
        }))
    }

    /// Adds a sample. `None` leaves a gap in the line, and so does a value
    /// that is infinite or not a number.
    pub fn push(&self, value: Option<f32>) {
        self.extend(&[value.unwrap_or(f32::NAN)]);
    }

    /// Adds samples, the oldest one first. A value that is infinite or not a
    /// number leaves a gap in the line.
    pub fn extend(&self, values: &[f32]) {
        if values.is_empty() {
            return;
        }
        self.change(|ring| {
            for &value in values {
                ring.push(value);
            }
        });
    }

    /// Forgets all samples.
    pub fn clear(&self) {
        self.change(|ring| {
            ring.slots.fill(f32::NAN);
            ring.numbers.start = ring.numbers.end;
            ring.values = 0;
        });
    }

    /// Returns the newest sample, or `None` when that is a gap or there is
    /// none. A binding that reads it runs again with every change.
    pub fn latest(&self) -> Option<f32> {
        self.0.changed.with(|_| ());
        self.0.ring.borrow().latest()
    }

    /// Returns whether the series holds nothing to show: no sample, or only
    /// gaps. A binding that reads it runs again only when that changes.
    pub fn is_empty(&self) -> bool {
        self.0.empty.get()
    }

    /// Applies `change` and wakes what shows the samples. A series that held
    /// nothing before and after wakes nothing.
    fn change(&self, change: impl FnOnce(&mut Ring)) {
        let samples = &*self.0;
        let (before, after) = {
            let mut ring = samples.ring.borrow_mut();
            let before = ring.values;
            change(&mut ring);
            (before, ring.values)
        };
        if before == 0 && after == 0 {
            return;
        }
        samples.changed.set(());
        if samples.drawn.replace(false) {
            samples.redraw.set(());
        }
        if (before == 0) != (after == 0) {
            samples.empty.set(after == 0);
        }
    }
}

impl Ring {
    fn slot(&self, number: u64) -> usize {
        (number % self.slots.len() as u64) as usize
    }

    fn at(&self, number: u64) -> f32 {
        self.slots[self.slot(number)]
    }

    fn push(&mut self, value: f32) {
        let value = if value.is_finite() { value } else { f32::NAN };
        if self.numbers.end - self.numbers.start == self.slots.len() as u64 {
            self.values -= usize::from(!self.at(self.numbers.start).is_nan());
            self.numbers.start += 1;
        }
        let slot = self.slot(self.numbers.end);
        self.slots[slot] = value;
        self.values += usize::from(!value.is_nan());
        self.numbers.end += 1;
    }

    fn latest(&self) -> Option<f32> {
        let last = self.numbers.clone().next_back()?;
        Some(self.at(last)).filter(|value| !value.is_nan())
    }

    /// Returns the lowest and the highest value.
    fn ends(&self) -> (f64, f64) {
        let ends = (f32::INFINITY, f32::NEG_INFINITY);
        let (low, high) = self.slots.iter().fold(ends, |(low, high), &value| {
            (low.min(value), high.max(value))
        });
        (f64::from(low), f64::from(high))
    }
}

/// Draws the values that `at` tells for `numbers` with `pen`, at the places that
/// `x` and `y` tell. Of the ones between two gaps that share a column of pixels,
/// only the first, the lowest, the highest and the last count.
fn trace(
    numbers: Range<u64>,
    at: impl Fn(u64) -> f64,
    pen: &mut Pen,
    scale: f64,
    x: impl Fn(u64) -> f64,
    y: impl Fn(f64) -> f64,
) {
    let mut column = f64::NAN;
    let mut shared: Option<[u64; 4]> = None;
    let put = |pen: &mut Pen, shared: Option<[u64; 4]>| {
        let Some(mut numbers) = shared else {
            return;
        };
        numbers.sort_unstable();
        for (index, &number) in numbers.iter().enumerate() {
            if index == 0 || numbers[index - 1] != number {
                pen.go(x(number), y(at(number)));
            }
        }
    };
    for number in numbers {
        let value = at(number);
        if value.is_nan() {
            put(pen, shared.take());
            pen.lift();
            continue;
        }
        let here = (x(number) * scale).floor();
        if here != column {
            put(pen, shared.take());
            column = here;
        }
        let [_, low, high, last] = shared.get_or_insert([number; 4]);
        if value < at(*low) {
            *low = number;
        }
        if value > at(*high) {
            *high = number;
        }
        *last = number;
    }
    put(pen, shared);
    pen.lift();
}

/// Draws lines, but not where they are too high or too low to be seen.
struct Pen {
    path: Path,
    top: f64,
    bottom: f64,
    /// How long the line of a lone sample is. Round and square ends make it a
    /// dot, and without a length some renderers would leave it out. Without
    /// ends that reach past it, it is as long as the line is wide.
    dot: f64,
    /// Where the line began and where it is.
    line: Option<[(f64, f64); 2]>,
    /// How far the line has gone from where it began.
    reach: f64,
    /// Where the path ends.
    end: Option<(f64, f64)>,
}

impl Pen {
    fn go(&mut self, x: f64, y: f64) {
        let to = (x, y);
        let Some([start, from]) = self.line else {
            self.line = Some([to; 2]);
            return;
        };
        self.line = Some([start, to]);
        let gone = (x - start.0).abs().max((y - start.1).abs());
        self.reach = self.reach.max(gone);
        self.stroke(from, to);
    }

    /// Ends the line.
    fn lift(&mut self) {
        if let Some([(x, y), _]) = self.line.take()
            && self.reach < self.dot
        {
            let half = self.dot * 0.5;
            self.stroke((x - half, y), (x + half, y));
        }
        self.reach = 0.0;
        self.end = None;
    }

    /// Adds the part of a line that lies between the top and the bottom.
    fn stroke(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (above, below) = (from.1.min(to.1), from.1.max(to.1));
        if below < self.top || above > self.bottom {
            return;
        }
        let within = |(x, y): (f64, f64)| {
            let edge = y.clamp(self.top, self.bottom);
            if edge == y {
                (x, y)
            } else {
                let part = (edge - from.1) / (to.1 - from.1);
                (from.0 + (to.0 - from.0) * part, edge)
            }
        };
        let (from, to) = (within(from), within(to));
        let point = |(x, y): (f64, f64)| Point {
            x: x as f32,
            y: y as f32,
        };
        let mut path = std::mem::take(&mut self.path);
        if self.end != Some(from) {
            path = path.move_to(point(from));
        }
        self.path = path.line_to(point(to));
        self.end = Some(to);
    }
}

/// The widget [`live_line`] builds.
pub struct LiveLine {
    series: LiveSeries,
    /// The range the app chose.
    range: Option<(f64, f64)>,
    /// The range that was chosen last from the samples.
    chosen: Cell<Option<(f64, f64)>>,
    /// The language of the value that assistive technology hears.
    numbers: Option<Rc<dyn Numbers>>,
}

impl LiveLine {
    /// Returns the range for samples from `low` to `high`. It stays as it is
    /// while they lie inside and use at least half of it.
    fn range_of(&self, low: f64, high: f64) -> (f64, f64) {
        let kept = self.chosen.get().filter(|&(start, end)| {
            start <= low && high <= end && (high - low) * 2.0 >= end - start
        });
        let range = kept.unwrap_or_else(|| stepped(low, high));
        self.chosen.set(Some(range));
        range
    }
}

/// Returns a range with round ends around the values from `low` to `high`. If
/// they differ by no more than rounding does, they lie in its middle.
fn stepped(low: f64, high: f64) -> (f64, f64) {
    let size = low.abs().max(high.abs());
    if high - low <= size * ROUNDING {
        let room = if size > 0.0 { size * 0.1 } else { 1.0 };
        return (low - room, high + room);
    }
    let least = (high - low) / STEPS;
    let unit = 10_f64.powf(least.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .map(|times| times * unit)
        .into_iter()
        .find(|step| *step >= least)
        .unwrap_or(least);
    ((low / step).floor() * step, (high / step).ceil() * step)
}

impl Widget for LiveLine {
    /// Describes an image with the newest sample as its value.
    fn semantics(&self) -> Option<Semantics> {
        let latest = self.series.0.ring.borrow().latest();
        Some(Semantics {
            value: latest.map(|value| {
                let plain = value.to_string();
                match &self.numbers {
                    Some(numbers) => numbers.localized(&plain, true),
                    None => plain,
                }
            }),
            ..Semantics::new(Role::Image)
        })
    }

    /// Paints the background and the border.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }

    /// Paints the line inside the border, which cuts it where the samples
    /// leave a fixed range.
    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let samples = &*self.series.0;
        samples.drawn.set(true);
        let ring = samples.ring.borrow();
        if ring.values == 0 {
            self.chosen.set(None);
            return;
        }
        let (low, high) = self.range.unwrap_or_else(|| {
            let (low, high) = ring.ends();
            self.range_of(low, high)
        });
        let [x0, y0, x1, y1] =
            [cx.content.x0, cx.content.y0, cx.content.x1, cx.content.y1].map(f64::from);
        let stroke = cx.style.paint.styled_stroke(
            Stroke::new(LINE_WIDTH, cx.text().color)
                .with_join(LineJoin::Round)
                .with_cap(LineCap::Round),
        );
        if !stroke.draws() {
            return;
        }
        let line = f64::from(stroke.width);
        let (width, height) = (x1 - x0 - line, y1 - y0 - line);
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let scale = f64::from(window::scale());
        let (right, base) = (x1 - line * 0.5, y1 - line * 0.5);
        let step = width / (ring.slots.len() - 1).max(1) as f64;
        let newest = ring.numbers.end - 1;
        let points = 4.0 * (width * scale + 2.0);
        let mut pen = Pen {
            path: Path::with_capacity(ring.values.min(points as usize)),
            top: f64::from(cx.rect.y0) - line,
            bottom: f64::from(cx.rect.y1) + line,
            dot: line
                * if stroke.cap == LineCap::Butt {
                    1.0
                } else {
                    0.02
                },
            line: None,
            reach: 0.0,
            end: None,
        };
        trace(
            ring.numbers.clone(),
            |number| f64::from(ring.at(number)),
            &mut pen,
            scale,
            |number| right - (newest - number) as f64 * step,
            |value| base - (value - low) / (high - low) * height,
        );
        out.push(PaintOp::Path(Arc::new(PathPaint::stroked(
            pen.path, stroke,
        ))));
    }
}

/// The builder methods a [`live_line`] adds to its element.
pub trait LiveLineExt: Sized {
    /// Shows the values of `range`, from the bottom of the chart to its top.
    /// The border cuts the line where it leaves them.
    ///
    /// Without a range, and with one that has no size or an end that is not
    /// finite, the chart chooses one from the samples it shows.
    ///
    /// ```
    /// use smudge_widgets::chart::{LiveLineExt, LiveSeries, live_line};
    ///
    /// let load = live_line(&LiveSeries::new(120)).range(0.0..=100.0);
    /// ```
    fn range(self, range: RangeInclusive<f32>) -> Self;

    /// Sets how wide the line is, in logical pixels. It is 2 pixels wide
    /// otherwise, and one without a positive finite width draws nothing.
    ///
    /// This sets the [`stroke_width`](Element::stroke_width) of the chart. A
    /// stylesheet that sets `stroke-width` for a state such as `:hover`, or as
    /// `!important`, takes precedence, as over any value a builder sets.
    ///
    /// ```
    /// use smudge_widgets::chart::{LiveLineExt, LiveSeries, live_line};
    ///
    /// let thin = live_line(&LiveSeries::new(120)).line_width(1.0);
    /// ```
    fn line_width(self, width: f32) -> Self;
}

struct RangeKey;

impl LiveLineExt for Element<LiveLine> {
    fn range(self, range: RangeInclusive<f32>) -> Self {
        self.bind(RangeKey, Value::Static(range), |chart, range| {
            let (low, high) = (f64::from(*range.start()), f64::from(*range.end()));
            chart.range = Some((low, high))
                .filter(|(low, high)| low.is_finite() && high.is_finite() && low < high);
            Dirty::Paint
        })
    }

    fn line_width(self, width: f32) -> Self {
        self.stroke_width(width)
    }
}

/// Creates a chart that draws the samples of `series` as a line, with the
/// newest one at its right edge.
///
/// The width of the chart holds as many samples as the series keeps, so a
/// series that is not full yet leaves the left of it blank. The chart is
/// blank as long as the series is empty, and the app says so with a view of
/// its own that reads [`LiveSeries::is_empty`].
///
/// The values from the bottom to the top follow the samples that the chart
/// shows. They end at round numbers, grow as soon as a sample lies outside,
/// and shrink once the samples use less than half of them, for example after
/// an outlier has left the chart. A constant signal runs through the middle.
/// [`LiveLineExt::range`] sets them instead.
///
/// Drawing a frame costs what the chart is wide and not how many samples it
/// holds. The line is one path with at most four points for each pixel column:
/// the first, the lowest, the highest and the last sample there, so every peak
/// shows. Each gap adds a few points, and so does each place where the line
/// leaves a fixed range. Only reading the samples takes longer with more of
/// them. A line that goes up and down in every column costs several times as
/// much as a calm one, so show seconds of a fast signal and not minutes.
///
/// New samples cause one frame however many they are, and none while the chart
/// is [`hidden`](Element::hidden). Without new samples it asks for no frame,
/// apart from one within a second after the last sample, which paints nothing
/// and tells assistive technology the final value.
///
/// The chart takes no size of its own, so give it one, or let its parent
/// stretch it.
///
/// Its style name is `live-line`, and the line has its `color`. A stylesheet
/// can also set `stroke-width`, `stroke-linecap` and `stroke-linejoin`. Its `own-ink`
/// class keeps the accent color even at the app root.
///
/// Assistive technology hears an image with the newest sample as its value. It
/// hears of a new one at most once a second, and none is announced. Name the
/// chart with [`accessible_label`](Element::accessible_label), and give it the
/// language of the number with [`NumberExt::locale`].
///
/// ```
/// use smudge_core::style::px;
/// use smudge_widgets::chart::{LiveSeries, live_line};
///
/// let series = LiveSeries::new(600);
/// let chart = live_line(&series).accessible_label("Pulse").height(px(160.0));
/// series.extend(&[0.2, 0.9, 0.4]);
/// ```
#[track_caller]
pub fn live_line(series: &LiveSeries) -> Element<LiveLine> {
    let samples = series.clone();
    let told = Rc::new(Told {
        at: Cell::new(None),
        waits: Cell::new(false),
        again: crate::signal(()),
    });
    let again = told.again.clone();
    Element::new(LiveLine {
        series: series.clone(),
        range: None,
        chosen: Cell::new(None),
        numbers: None,
    })
    .style_name("live-line")
    .class("own-ink")
    .default_stylesheet(stylesheet())
    .default_accessible_text(WidgetText::LIVE_CHART)
    .repaint_with(move || {
        samples.0.redraw.with(|_| ());
        window::scale();
        told.changed();
    })
    .describe_with(move || again.with(|_| ()))
}

impl NumberExt for Element<LiveLine> {
    fn locale(self, locale: impl Fn() -> NumberLocale + 'static) -> Self {
        struct LocaleKey;
        let locales = locales(locale);
        self.bind(
            LocaleKey,
            Value::Dynamic(Rc::new(move || locales())),
            |chart, numbers| {
                chart.numbers = Some(numbers);
                Dirty::Clean
            },
        )
    }
}

/// Tells assistive technology of a chart's value, but not too often.
struct Told {
    at: Cell<Option<Instant>>,
    /// Whether a timer runs that tells the value.
    waits: Cell<bool>,
    again: RwSignal<()>,
}

impl Told {
    fn tell(&self) {
        self.at.set(Some(timer::now()));
        self.again.set(());
    }

    /// Tells the value now, or as soon as the last one is old enough.
    fn changed(self: &Rc<Self>) {
        if self.waits.get() {
            return;
        }
        let since = |at| timer::now().saturating_duration_since(at);
        let rest = self
            .at
            .get()
            .map_or(Duration::ZERO, |at| TOLD_FOR.saturating_sub(since(at)));
        if rest.is_zero() {
            self.tell();
            return;
        }
        self.waits.set(true);
        let told = Rc::clone(self);
        timer::after(rest, move || {
            told.waits.set(false);
            told.tell();
        });
    }
}

/// Returns the default look of charts, which only apps with one load.
fn stylesheet() -> Stylesheet {
    thread_local! {
        static CHART: Stylesheet =
            Stylesheet::parse_default("smudge-widgets/chart.css", include_str!("chart.css"));
    }
    CHART.with(Clone::clone)
}
