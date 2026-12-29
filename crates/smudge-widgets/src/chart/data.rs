//! What a chart shows: its series, its axes and the places a reader can stop
//! at.

use std::cmp::Ordering;
use std::fmt;
use std::rc::Rc;

use smudge_core::theme::ColorValue;
use smudge_core::widget_text::WidgetText;

use crate::number_locale::Numbers;

/// Values beyond this leave a gap, so that sums and differences stay finite.
const LARGEST: f64 = 1e300;

/// How a [`chart`](super::chart) draws its series.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChartKind {
    /// A line for each series, for a change over time.
    #[default]
    Line,
    /// A line for each series over a light fill down to zero.
    Area,
    /// A bar from zero for each value. Bars of several series stand side by
    /// side.
    Bar,
    /// A mark for each point. Up to four series have marks of their own shape.
    Scatter,
    /// A slice for each series, as large as its part of the sum. The values of
    /// one series add up to its slice, and values below zero count as zero.
    Pie,
}

/// Named values that belong together, drawn in one color.
///
/// ```
/// use smudge_widgets::chart::Series;
///
/// let visits = Series::new("Visits", [120.0, 180.0, 90.0]);
/// let heights = Series::points("Trees", [(3.0, 1.2), (8.0, 4.5)]);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub(super) name: Rc<str>,
    /// The points by their x. The y of a gap is not a number.
    pub(super) points: Rc<[(f64, f64)]>,
    pub(super) color: Option<ColorValue>,
}

impl Series {
    /// Creates a series of values at the places 0, 1, 2 and so on. A value
    /// that is infinite or not a number leaves a gap.
    pub fn new(name: impl Into<Rc<str>>, values: impl IntoIterator<Item = f64>) -> Series {
        let places = (0_u32..).map(f64::from);
        Series::points(name, places.zip(values))
    }

    /// Creates a series of points, each an x and a y, in any order. A y that
    /// is infinite or not a number leaves a gap, and a point with such an x is
    /// left out.
    pub fn points(
        name: impl Into<Rc<str>>,
        points: impl IntoIterator<Item = (f64, f64)>,
    ) -> Series {
        let is_number = |value: f64| value.abs() <= LARGEST;
        let mut points: Vec<(f64, f64)> = points
            .into_iter()
            .filter(|(x, _)| is_number(*x))
            .map(|(x, y)| (x, if is_number(y) { y } else { f64::NAN }))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Series {
            name: name.into(),
            points: points.into(),
            color: None,
        }
    }

    /// Draws the series in `color`. The theme has a color for each of the
    /// first eight series otherwise, chosen so that neighbors differ for people
    /// who do not see all colors.
    ///
    /// ```
    /// use smudge_core::theme::ColorToken;
    /// use smudge_widgets::chart::Series;
    ///
    /// let failed = Series::new("Failed", [2.0, 0.0, 1.0]).color(ColorToken::ERROR);
    /// ```
    pub fn color(mut self, color: impl Into<ColorValue>) -> Series {
        self.color = Some(color.into());
        self
    }

    /// Returns the value at `x`, unless there is none or a gap.
    fn at(&self, x: f64) -> Option<f64> {
        let at = self.points.partition_point(|point| point.0 < x);
        let (found, y) = *self.points.get(at)?;
        (found == x && !y.is_nan()).then_some(y)
    }

    fn sum(&self) -> f64 {
        let values = self.points.iter().map(|point| point.1);
        values.filter(|value| *value > 0.0).sum()
    }
}

/// The values that an [`Axis`] spans. An end that is not set follows the data.
///
/// ```
/// use smudge_widgets::chart::{Axis, Scale};
///
/// let percent = Axis::new().scale(Scale::new().start(0.0).end(100.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scale {
    pub(super) start: Option<f64>,
    pub(super) end: Option<f64>,
}

impl Scale {
    /// Creates a scale that follows the data at both ends.
    pub fn new() -> Scale {
        Scale::default()
    }

    /// Sets the value the axis starts at. One that is not finite changes
    /// nothing.
    pub fn start(mut self, value: f64) -> Scale {
        self.start = Some(value).filter(|value| value.abs() <= LARGEST);
        self
    }

    /// Sets the value the axis ends at. One that is not finite changes
    /// nothing.
    pub fn end(mut self, value: f64) -> Scale {
        self.end = Some(value).filter(|value| value.abs() <= LARGEST);
        self
    }

    /// Applies the set ends to the range that the data asks for. Ends in the
    /// wrong order are left out.
    pub(super) fn apply(&self, (low, high): (f64, f64)) -> (f64, f64) {
        let ends = (self.start.unwrap_or(low), self.end.unwrap_or(high));
        if ends.0 < ends.1 { ends } else { (low, high) }
    }

    fn holds(&self, value: f64) -> bool {
        let ordered = !matches!((self.start, self.end), (Some(start), Some(end)) if start >= end);
        let inside = self.start.is_none_or(|start| value >= start)
            && self.end.is_none_or(|end| value <= end);
        !value.is_nan() && (inside || !ordered)
    }
}

/// How an axis of a chart reads.
///
/// ```
/// use smudge_widgets::chart::Axis;
///
/// let day = Axis::new().title("Day").labels(["Mon", "Tue", "Wed"]);
/// let price = Axis::new().format(|value| format!("{value:.2} €"));
/// ```
#[derive(Clone, Default)]
pub struct Axis {
    pub(super) title: Option<Rc<str>>,
    pub(super) scale: Scale,
    pub(super) labels: Rc<[Rc<str>]>,
    format: Option<Rc<dyn Fn(f64) -> String>>,
    /// The language of the numbers without a format, and whether groups of
    /// digits have marks between them.
    pub(super) numbers: Option<(Rc<dyn Numbers>, bool)>,
}

impl fmt::Debug for Axis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Axis")
            .field("title", &self.title)
            .field("scale", &self.scale)
            .field("labels", &self.labels)
            .finish_non_exhaustive()
    }
}

impl Axis {
    /// Creates an axis that follows the data and writes plain numbers.
    pub fn new() -> Axis {
        Axis::default()
    }

    /// Names what the axis measures, beside the axis and as the heading of its
    /// column for assistive technology.
    pub fn title(mut self, title: impl Into<Rc<str>>) -> Axis {
        self.title = Some(title.into());
        self
    }

    /// Sets the values the axis spans. A line that leaves them is cut off.
    pub fn scale(mut self, scale: Scale) -> Axis {
        self.scale = scale;
        self
    }

    /// Names the places 0, 1, 2 and so on, which are those of
    /// [`Series::new`]. Where not all names fit side by side, the axis shows
    /// every second one, or fewer.
    pub fn labels<L: Into<Rc<str>>>(mut self, labels: impl IntoIterator<Item = L>) -> Axis {
        self.labels = labels.into_iter().map(Into::into).collect();
        self
    }

    /// Writes the values with `format`, at the axis, in the tooltip and for
    /// assistive technology. Use it for units, dates and the number format of a
    /// language. The chart follows the signals that `format` reads.
    pub fn format(mut self, format: impl Fn(f64) -> String + 'static) -> Axis {
        self.format = Some(Rc::new(format));
        self
    }

    /// Reads what the format reads, so that whoever calls this follows it. The
    /// numbers at the axis are written while the chart paints, which follows
    /// no signal by itself.
    pub(super) fn follow(&self) {
        if let Some(format) = &self.format {
            format(0.0);
        }
    }

    /// Returns the text of a value in the data.
    pub(super) fn text(&self, value: f64) -> String {
        let place = Some(value).filter(|value| value.fract() == 0.0 && *value >= 0.0);
        if let Some(label) = place.and_then(|place| self.labels.get(place as usize)) {
            return label.to_string();
        }
        match &self.format {
            Some(format) => format(value),
            None => self.localized(plain(value)),
        }
    }

    /// Returns the text of one of the round values that lie `step` apart.
    pub(super) fn tick(&self, value: f64, step: f64) -> String {
        if self.format.is_some() || !self.labels.is_empty() || value.abs() >= 1e15 || step < 1e-9 {
            return self.text(value);
        }
        let digits = (-step.log10().floor()).max(0.0) as usize;
        self.localized(format!("{:.digits$}", value + 0.0))
    }

    /// Writes a plain number in the language of the axis.
    fn localized(&self, plain: String) -> String {
        match &self.numbers {
            Some((numbers, grouped)) => numbers.localized(&plain, *grouped),
            None => plain,
        }
    }
}

/// Writes `value` with up to ten digits that count.
fn plain(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let size = value.abs().log10().floor();
    if !(-9.0..15.0).contains(&size) {
        return format!("{value:e}");
    }
    let digits = (9.0 - size).max(0.0) as usize;
    let text = format!("{value:.digits$}");
    if !text.contains('.') {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A place that the crosshair stops at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stop {
    pub(super) x: f64,
    /// The series and the number of the one point here. Without it, the stop
    /// is for all series that have a value at its x.
    pub(super) only: Option<(usize, usize)>,
}

/// What a stop tells: what it is, and the values with their series.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Reading {
    pub(super) title: Option<String>,
    pub(super) values: Vec<(usize, String)>,
}

/// All that a chart draws.
pub(super) struct Data {
    pub(super) kind: ChartKind,
    pub(super) series: Vec<Series>,
    pub(super) x: Axis,
    pub(super) y: Axis,
    pub(super) stops: Vec<Stop>,
    /// What all slices of a pie add up to.
    pub(super) sum: f64,
}

impl Data {
    pub(super) fn new(kind: ChartKind, series: Vec<Series>, x: Axis, y: Axis) -> Data {
        let sum = series.iter().map(Series::sum).sum();
        let numbered = || series.iter().enumerate();
        let mut stops: Vec<Stop> = match kind {
            ChartKind::Pie => numbered()
                .filter(|(_, series)| series.sum() > 0.0)
                .map(|(at, _)| Stop {
                    x: 0.0,
                    only: Some((at, 0)),
                })
                .collect(),
            ChartKind::Scatter => numbered()
                .flat_map(|(at, series)| {
                    let points = series.points.iter().enumerate();
                    let shown = points.filter(|(_, (_, value))| y.scale.holds(*value));
                    shown.map(move |(number, (x, _))| Stop {
                        x: *x,
                        only: Some((at, number)),
                    })
                })
                .collect(),
            _ => {
                let points = series.iter().flat_map(|series| series.points.iter());
                points
                    .filter(|(_, y)| !y.is_nan())
                    .map(|(x, _)| Stop { x: *x, only: None })
                    .collect()
            }
        };
        if kind != ChartKind::Pie {
            stops.retain(|stop| x.scale.holds(stop.x));
            stops.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(Ordering::Equal));
            stops.dedup_by(|a, b| a.x == b.x && a.only.is_none());
        }
        Data {
            kind,
            series,
            x,
            y,
            stops,
            sum,
        }
    }

    /// Returns the value at a stop for one point only.
    pub(super) fn point(&self, (series, number): (usize, usize)) -> (f64, f64) {
        self.series[series].points[number]
    }

    /// Returns the series and the values at `stop`.
    pub(super) fn values(&self, stop: Stop) -> impl Iterator<Item = (usize, f64)> + '_ {
        let all = self.series.iter().enumerate();
        all.filter_map(move |(at, series)| match stop.only {
            None => series.at(stop.x).map(|value| (at, value)),
            Some((only, number)) => {
                (only == at).then(|| (at, series.points.get(number).map_or(0.0, |point| point.1)))
            }
        })
    }

    pub(super) fn slice(&self, series: usize) -> f64 {
        self.series[series].sum()
    }

    pub(super) fn share(&self, series: usize) -> String {
        let percent = self.slice(series) / self.sum * 100.0;
        match &self.y.numbers {
            Some((numbers, _)) => numbers.share(&format!("{percent:.0}")),
            None => format!("{percent:.0}%"),
        }
    }

    pub(super) fn reading(&self, stop: Stop) -> Reading {
        match (self.kind, stop.only) {
            (ChartKind::Pie, Some((at, _))) => {
                let value = self.y.text(self.slice(at));
                Reading {
                    title: None,
                    values: vec![(at, format!("{value} ({})", self.share(at)))],
                }
            }
            (_, Some(only)) => {
                let (x, y) = self.point(only);
                Reading {
                    title: Some(self.x.text(x)),
                    values: vec![(only.0, self.y.text(y))],
                }
            }
            (_, None) => Reading {
                title: Some(self.x.text(stop.x)),
                values: self
                    .values(stop)
                    .map(|(at, value)| (at, self.y.text(value)))
                    .collect(),
            },
        }
    }

    /// Returns a stop in one line of text.
    pub(super) fn spoken(&self, stop: Stop) -> String {
        let reading = self.reading(stop);
        let values: Vec<String> = reading
            .values
            .iter()
            .map(|(at, value)| format!("{} {value}", self.series[*at].name))
            .collect();
        let values = values.join(", ");
        match reading.title {
            Some(title) => format!("{title}: {values}"),
            None => values,
        }
    }

    /// Returns the headings of the data as a table.
    pub(super) fn headings(&self) -> Vec<Rc<str>> {
        let title = |axis: &Axis, other: &str| axis.title.clone().unwrap_or_else(|| other.into());
        let name = || Rc::from(WidgetText::CHART_SERIES.get());
        match self.kind {
            ChartKind::Pie => vec![
                name(),
                title(&self.y, &WidgetText::CHART_VALUE.get()),
                Rc::from(WidgetText::CHART_SHARE.get()),
            ],
            ChartKind::Scatter => vec![name(), title(&self.x, "X"), title(&self.y, "Y")],
            _ => {
                let names = self.series.iter().map(|series| Rc::clone(&series.name));
                std::iter::once(title(&self.x, "X")).chain(names).collect()
            }
        }
    }

    /// Returns the row of `stop` in the table.
    pub(super) fn cells(&self, stop: Stop) -> Vec<Rc<str>> {
        match stop.only {
            Some((at, _)) if self.kind == ChartKind::Pie => vec![
                Rc::clone(&self.series[at].name),
                self.y.text(self.slice(at)).into(),
                self.share(at).into(),
            ],
            Some(only) => {
                let (x, y) = self.point(only);
                vec![
                    Rc::clone(&self.series[only.0].name),
                    self.x.text(x).into(),
                    self.y.text(y).into(),
                ]
            }
            None => {
                let value = |series: &Series| match series.at(stop.x) {
                    Some(value) => self.y.text(value).into(),
                    None => Rc::from(""),
                };
                std::iter::once(self.x.text(stop.x).into())
                    .chain(self.series.iter().map(value))
                    .collect()
            }
        }
    }
}
