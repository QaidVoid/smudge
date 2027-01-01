//! Charts of data that is all there: the element, what it draws and how a
//! reader walks through it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::element::{Element, Value, for_each, show};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::paint::PaintOp;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::reactive::{Memo, RwSignal, prelude::*};
use smudge_core::semantics::{Announcer, Politeness, Role, ScrollRoom, Semantics};
use smudge_core::style::{Edges, Length, WritingDirection, pct, px};
use smudge_core::theme::{ColorToken, ColorValue, Theme};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window;
use smudge_text::{TextStyle, label};

use crate::number_locale::{NumberExt, NumberLocale, Numbers, locales};

use super::data::{Axis, ChartKind, Data, Reading, Series, Stop};
use super::scene::{MARK, Scene, mark};
use super::{LINE_WIDTH, stylesheet};

/// The colors of the first series, in an order in which neighbors differ for
/// people who do not see all colors.
const COLORS: [ColorToken; 8] = [
    ColorToken("series-1"),
    ColorToken("series-2"),
    ColorToken("series-3"),
    ColorToken("series-4"),
    ColorToken("series-5"),
    ColorToken("series-6"),
    ColorToken("series-7"),
    ColorToken("series-8"),
];

/// How many rows of the data assistive technology has at a time.
const ROWS: usize = 50;

/// How far the tooltip stays from what it tells about, in logical pixels.
const BESIDE: f32 = 12.0;

/// The widget [`chart`] builds.
pub struct Chart(Rc<Shared>);

struct Shared {
    kind: RwSignal<ChartKind>,
    x: RwSignal<Axis>,
    y: RwSignal<Axis>,
    numbers: RwSignal<Option<Rc<dyn Numbers>>>,
    direction: RwSignal<WritingDirection>,
    data: Memo<Shown>,
    /// The number of the stop that the crosshair is at.
    cursor: RwSignal<Option<usize>>,
    /// The number of the first block of rows that assistive technology has.
    block: RwSignal<usize>,
    placed: RefCell<Option<Placed>>,
    /// Tells that the places of the stops changed.
    moved: RwSignal<()>,
}

/// The newest data. Two are equal only when they are the same.
#[derive(Clone)]
struct Shown(Rc<Data>);

impl PartialEq for Shown {
    fn eq(&self, other: &Shown) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A scene with all that it was made from.
struct Placed {
    data: Shown,
    size: Size,
    style: TextStyle,
    from_right: bool,
    scene: Rc<Scene>,
}

impl Shared {
    fn data(&self) -> Rc<Data> {
        self.data.get().0
    }

    /// Returns the stop that the crosshair is at and its number.
    fn stop(&self, data: &Data) -> Option<(usize, Stop)> {
        let at = self.cursor.get()?;
        data.stops.get(at).map(|stop| (at, *stop))
    }

    /// Returns the places of the chart that `cx` paints. The plot and the
    /// crosshair ask for the same one, so it is kept.
    fn scene(&self, cx: &PaintCx<'_>) -> (Rc<Data>, Rc<Scene>) {
        let data = self.data.read(Clone::clone);
        let style = TextStyle::from(cx.text());
        let size = cx.content.size();
        let from_right = cx.writing_direction == WritingDirection::RightToLeft;
        if let Some(placed) = &*self.placed.borrow()
            && (placed.data == data && placed.size == size)
            && (placed.style == style && placed.from_right == from_right)
        {
            return (data.0, Rc::clone(&placed.scene));
        }
        let scene = Rc::new(Scene::new(&data.0, size, &style, from_right));
        self.placed.replace(Some(Placed {
            data: data.clone(),
            size,
            style,
            from_right,
            scene: Rc::clone(&scene),
        }));
        if self.cursor.read(Option::is_some) {
            self.moved.set(());
        }
        (data.0, scene)
    }

    fn set_cursor(&self, to: Option<usize>) {
        if self.cursor.read(|cursor| *cursor != to) {
            self.cursor.set(to);
        }
    }

    /// Moves the crosshair to the stop nearest to `at` in the plot.
    fn point_at(&self, at: Point) {
        let found = self.placed.borrow().as_ref().and_then(|placed| {
            let data = &placed.data.0;
            placed.scene.stop_near(data, at)
        });
        self.set_cursor(found);
    }

    /// Moves the crosshair with a key and returns whether it took the key.
    fn key(&self, key: &Key, announcer: &Announcer) -> bool {
        let data = self.data.read(Clone::clone).0;
        let Some(last) = data.stops.len().checked_sub(1) else {
            return false;
        };
        let cursor = self.cursor.read(|cursor| cursor.filter(|at| *at <= last));
        let direction = self.direction.read(|direction| *direction);
        let to = match (crate::reading_key(key, direction), cursor) {
            (Key::Escape, Some(_)) => {
                self.set_cursor(None);
                return true;
            }
            (Key::ArrowRight | Key::PageDown | Key::Home, None) => 0,
            (Key::ArrowLeft | Key::PageUp | Key::End, None) => last,
            (Key::ArrowRight, Some(at)) => at + 1,
            (Key::ArrowLeft, Some(at)) => at.saturating_sub(1),
            (Key::PageDown, Some(at)) => at + 10,
            (Key::PageUp, Some(at)) => at.saturating_sub(10),
            (Key::Home, Some(_)) => 0,
            (Key::End, Some(_)) => last,
            _ => return false,
        };
        let to = to.min(last);
        if cursor != Some(to) {
            self.set_cursor(Some(to));
            announcer.announce(data.spoken(data.stops[to]), Politeness::Polite);
        }
        if self.block.read(|block| *block != to / ROWS) {
            self.block.set(to / ROWS);
        }
        true
    }

    /// Returns the rows of the data that assistive technology has, with their
    /// numbers.
    fn rows(&self) -> Vec<(usize, Vec<Rc<str>>)> {
        let data = self.data();
        let first = self.block.get().min(data.stops.len() / ROWS) * ROWS;
        let stops = data.stops.iter().enumerate().skip(first).take(ROWS);
        stops.map(|(at, stop)| (at, data.cells(*stop))).collect()
    }
}

/// Returns the color of the series with the number `at`.
fn color(data: &Data, at: usize, theme: &Theme) -> Color {
    let own = data.series.get(at).and_then(|series| series.color);
    let token = COLORS.get(at).copied().unwrap_or(ColorToken::TEXT_MUTED);
    own.unwrap_or(ColorValue::Token(token)).resolve(theme)
}

impl Widget for Chart {
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.0.direction.read(|current| *current != direction) {
            self.0.direction.set(direction);
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// Draws the axes and the marks.
struct Plot(Rc<Shared>);

impl Widget for Plot {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let (data, scene) = self.0.scene(cx);
        let origin = cx.content.origin();
        let scale = f64::from(window::scale());
        let pixel = (1.0 / scale) as f32;
        let ink = |at| color(&data, at, cx.theme);
        let surface = ColorValue::Token(ColorToken::SURFACE).resolve(cx.theme);
        let path = |paint: PathPaint| PaintOp::Path(Arc::new(paint.translated(origin)));

        for value in &scene.grid {
            let y = ((scene.y_at(*value) * scale).round() / scale) as f32;
            let rect = Rect::new(scene.plot.x0, y, scene.plot.x1, y + pixel);
            let is_base = *value == 0.0 || scene.y.0 == *value && scene.y.0 > 0.0;
            let ink = ColorValue::Token(ColorToken::BORDER).resolve(cx.theme);
            let faint = Color {
                a: ink.a / 2,
                ..ink
            };
            out.push(PaintOp::FillRect {
                rect: rect.translated(origin),
                radius: Corners::ZERO,
                brush: (if is_base { ink } else { faint }).into(),
            });
        }

        match data.kind {
            ChartKind::Pie => {
                for slice in &scene.slices {
                    let paint = PathPaint::filled(scene.slice(slice), ink(slice.series));
                    let gap = Stroke::new(2.0, surface).with_join(LineJoin::Round);
                    let is_whole = scene.slices.len() == 1;
                    out.push(path(if is_whole {
                        paint
                    } else {
                        paint.with_stroke(gap)
                    }));
                }
            }
            ChartKind::Bar => {
                let shown = self.0.stop(&data);
                let band = shown.map_or(Rect::default(), |(at, _)| scene.band(at));
                let text = cx.text().color;
                out.push(PaintOp::FillRect {
                    rect: band.translated(origin),
                    radius: Corners::ZERO,
                    brush: (Color {
                        a: text.a / 10,
                        ..text
                    })
                    .into(),
                });
                let count = data.series.len();
                for (band, stop) in data.stops.iter().enumerate() {
                    for (at, value) in data.values(*stop) {
                        if let Some((rect, radius)) = scene.bar(band, (at, count), value, scale) {
                            out.push(PaintOp::FillRect {
                                rect: rect.translated(origin),
                                radius,
                                brush: ink(at).into(),
                            });
                        }
                    }
                }
            }
            ChartKind::Scatter => {
                let mut marks = vec![Path::new(); data.series.len()];
                for stop in &data.stops {
                    for (at, point) in scene.points(&data, *stop) {
                        marks[at] = mark(std::mem::take(&mut marks[at]), at, point, MARK as f32);
                    }
                }
                for (at, marks) in marks.into_iter().enumerate() {
                    if marks.is_drawable() {
                        let ring = Stroke::new(1.0, surface);
                        out.push(path(PathPaint::filled(marks, ink(at)).with_stroke(ring)));
                    }
                }
            }
            _ => {
                let width = cx
                    .style
                    .paint
                    .styled_stroke(Stroke::new(LINE_WIDTH, surface));
                let lines: Vec<Path> = data
                    .series
                    .iter()
                    .map(|series| scene.line(&series.points, scale, f64::from(width.width)))
                    .collect();
                if data.kind == ChartKind::Area {
                    for (at, line) in lines.iter().enumerate() {
                        let ink = ink(at);
                        let fill = Color {
                            a: ink.a / 6,
                            ..ink
                        };
                        out.push(path(PathPaint::filled(scene.area(line), fill)));
                    }
                }
                for (at, line) in lines.into_iter().enumerate() {
                    let stroke = Stroke::new(LINE_WIDTH, ink(at))
                        .with_join(LineJoin::Round)
                        .with_cap(LineCap::Round);
                    let stroke = cx.style.paint.styled_stroke(stroke);
                    if line.is_drawable() && stroke.draws() {
                        out.push(path(PathPaint::stroked(line, stroke)));
                    }
                }
            }
        }

        let color = cx.text().color;
        for label in &scene.labels {
            let origin = Point {
                x: label.at.x + origin.x,
                y: label.at.y + origin.y,
            };
            out.extend(label.runs.iter().map(|run| PaintOp::Glyphs {
                origin,
                brush: color.into(),
                run: Arc::clone(run),
            }));
        }
    }
}

/// Marks the stop under the pointer, over the plot. A bar chart does it below
/// its bars, where the plot draws them.
struct Crosshair(Rc<Shared>);

impl Widget for Crosshair {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let (data, scene) = self.0.scene(cx);
        let Some((at, stop)) = self.0.stop(&data) else {
            return;
        };
        let origin = cx.content.origin();
        let path = |paint: PathPaint| PaintOp::Path(Arc::new(paint.translated(origin)));
        let ink = cx.text().color;
        match data.kind {
            ChartKind::Pie => {
                if let Some(slice) = scene.slices.get(at) {
                    let edge = Stroke::new(2.0, ink).with_join(LineJoin::Round);
                    out.push(path(PathPaint::stroked(scene.slice(slice), edge)));
                }
                return;
            }
            ChartKind::Bar => return,
            ChartKind::Scatter => {}
            _ => {
                let scale = window::scale();
                let x = (scene.anchor(&data, at).x * scale).round() / scale;
                let rect = Rect {
                    x0: x,
                    x1: x + 1.0 / scale,
                    ..scene.plot
                };
                out.push(PaintOp::FillRect {
                    rect: rect.translated(origin),
                    radius: Corners::ZERO,
                    brush: ink.into(),
                });
            }
        }
        let surface = ColorValue::Token(ColorToken::SURFACE).resolve(cx.theme);
        for (series, point) in scene.points(&data, stop) {
            let shape = if data.kind == ChartKind::Scatter {
                series
            } else {
                0
            };
            let ring = Stroke::new(2.0, surface);
            let shape = mark(Path::new(), shape, point, MARK as f32 + 2.0);
            let paint = PathPaint::filled(shape, color(&data, series, cx.theme));
            out.push(path(paint.with_stroke(ring)));
        }
    }
}

/// Shows the color of a series beside its name.
struct Swatch(Rc<Shared>, usize);

impl Widget for Swatch {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let data = self.0.data.read(Clone::clone).0;
        let color = color(&data, self.1, cx.theme);
        let Rect { x0, y0, x1, y1 } = cx.content;
        let middle = Point {
            x: (x0 + x1) * 0.5,
            y: (y0 + y1) * 0.5,
        };
        let radius = (x1 - x0).min(y1 - y0) * 0.5;
        match data.kind {
            ChartKind::Scatter => {
                let mark = mark(Path::new(), self.1, middle, radius * 0.75);
                out.push(PaintOp::Path(Arc::new(PathPaint::filled(mark, color))));
            }
            ChartKind::Line | ChartKind::Area => out.push(PaintOp::FillRect {
                rect: Rect::new(x0, middle.y - 1.5, x1, middle.y + 1.5),
                radius: Corners::all(1.5),
                brush: color.into(),
            }),
            _ => out.push(PaintOp::FillRect {
                rect: cx.content,
                radius: Corners::all(2.0),
                brush: color.into(),
            }),
        }
    }
}

fn swatch(shared: &Rc<Shared>, series: usize) -> Element<Swatch> {
    let data = shared.data.clone();
    Element::new(Swatch(Rc::clone(shared), series))
        .style_name("chart-swatch")
        .repaint_with(move || data.with(|_| ()))
}

/// The rows that assistive technology reads. It scrolls them block by block.
struct Rows(Rc<Shared>);

impl Widget for Rows {
    fn semantics(&self) -> Option<Semantics> {
        let count = self.0.data.read(|data| data.0.stops.len());
        let first = self.0.block.read(|block| *block) * ROWS;
        let mut semantics = Semantics::new(Role::Table);
        if count > ROWS {
            semantics.scroll = Some(ScrollRoom {
                up: first as f32,
                down: count.saturating_sub(first + ROWS) as f32,
                ..ScrollRoom::default()
            });
        }
        Some(semantics)
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

fn everywhere<W: Widget>(element: Element<W>) -> Element<W> {
    element.absolute().inset(Edges::all(px(0.0)))
}

fn cell(role: Role, column: usize, text: Rc<str>) -> Element<Panel> {
    everywhere(panel())
        .role(role)
        .accessible_label(text.to_string())
        .accessible_column_index(column)
}

fn table(shared: &Rc<Shared>) -> Element<Rows> {
    let (heads, rows, wheel, told) = (
        shared.data.clone(),
        Rc::clone(shared),
        Rc::clone(shared),
        Rc::clone(shared),
    );
    let (lines, columns) = (shared.data.clone(), shared.data.clone());
    everywhere(Element::new(Rows(Rc::clone(shared))))
        .responds_at(|_| false)
        .default_accessible_text(WidgetText::CHART_DATA)
        .accessible_row_count(move || lines.with(|data| data.0.stops.len()))
        .accessible_column_count(move || columns.with(|data| data.0.headings().len()))
        .describe_with(move || {
            told.data.with(|_| ());
            told.block.with(|_| ());
        })
        .on_wheel(move |step| {
            let last = wheel.data.read(|data| data.0.stops.len()).max(1);
            let block = wheel.block.read(|block| *block);
            let to = if step.y > 0.0 {
                (block + 1).min((last - 1) / ROWS)
            } else {
                block.saturating_sub(1)
            };
            if to == block {
                return Handled::No;
            }
            wheel.block.set(to);
            Handled::Yes
        })
        .child(everywhere(for_each(
            move || {
                let names = heads.with(|data| data.0.headings());
                names.into_iter().enumerate().collect()
            },
            Clone::clone,
            |(column, name)| cell(Role::ColumnHeader, column, name),
        )))
        .child(everywhere(for_each(
            move || rows.rows(),
            Clone::clone,
            |(at, cells)| {
                let cells = cells.into_iter().enumerate().map(move |(column, text)| {
                    cell(Role::Cell, column, text).accessible_row_index(at)
                });
                everywhere(panel())
                    .role(Role::Row)
                    .accessible_row_index(at)
                    .children(cells)
            },
        )))
}

/// Names the series, each beside its color.
fn legend(shared: &Rc<Shared>) -> Element<Panel> {
    let (names, swatches) = (shared.data.clone(), Rc::clone(shared));
    panel().style_name("chart-legend").child(
        for_each(
            move || {
                let data = names.get().0;
                let name = |(at, series): (usize, &Series)| {
                    let name = series.name.to_string();
                    let is_part = data.kind == ChartKind::Pie && data.slice(at) > 0.0;
                    let share = is_part.then(|| data.share(at));
                    (
                        at,
                        share.map_or(name.clone(), |share| format!("{name} {share}")),
                    )
                };
                data.series.iter().enumerate().map(name).collect()
            },
            Clone::clone,
            move |(at, name)| {
                panel()
                    .style_name("chart-legend-entry")
                    .child(swatch(&swatches, at))
                    .child(label(name))
            },
        )
        .style_name("chart-legend-entries"),
    )
}

/// How much room the tooltip leaves on its left or on its right to be beside
/// what it tells about, or zero on the side that it reaches into.
fn gap_beside((at, size, _): (Point, Size, ChartKind), is_left: bool) -> f32 {
    match (at.x * 2.0 > size.width, is_left) {
        (false, true) => at.x + BESIDE,
        (true, false) => size.width - at.x + BESIDE,
        _ => 0.0,
    }
}

/// Tells the values of the stop under the pointer.
///
/// The room beside the tooltip gives way when the texts need it, so that the
/// tooltip then covers a part of the chart instead of reaching out of it.
fn tooltip(shared: &Rc<Shared>) -> Element<Panel> {
    let reading = {
        let shared = Rc::clone(shared);
        Memo::new(move || {
            let data = shared.data();
            shared
                .stop(&data)
                .map_or_else(Reading::default, |(_, stop)| data.reading(stop))
        })
    };
    let (title, titled, rows) = (reading.clone(), reading.clone(), reading);
    let (names, swatches) = (shared.data.clone(), Rc::clone(shared));
    let place = {
        let shared = Rc::clone(shared);
        move || {
            shared.moved.with(|_| ());
            let at = shared.cursor.get();
            let placed = shared.placed.borrow();
            let placed = placed.as_ref()?;
            let data = &placed.data.0;
            let at = at.filter(|at| *at < data.stops.len())?;
            Some((placed.scene.anchor(data, at), placed.size, data.kind))
        }
    };
    let (slot, direction) = (place.clone(), shared.direction.clone());
    let beside = move |is_first: bool| {
        let (place, direction) = (place.clone(), direction.clone());
        let gap = move || {
            let is_left = is_first == (direction.get() == WritingDirection::LeftToRight);
            place().map_or(0.0, |place| gap_beside(place, is_left))
        };
        let basis = gap.clone();
        panel()
            .basis(move || px(basis()))
            .grow(move || if gap() > 0.0 { 0.0 } else { 1.0 })
    };
    let (before, after) = (beside(true), beside(false));
    let told = panel()
        .style_name("chart-tooltip")
        .shrink(0.0)
        .max_width(pct(100.0))
        .child(show(
            move || titled.with(|reading| reading.title.is_some()),
            move || {
                let title = title.clone();
                label(move || title.with(|reading| reading.title.clone().unwrap_or_default()))
                    .class("title")
            },
        ))
        .child(
            for_each(
                move || rows.with(|reading| reading.values.clone()),
                Clone::clone,
                move |(at, value)| {
                    let name = names.read(|data| data.0.series[at].name.to_string());
                    panel()
                        .style_name("chart-tooltip-row")
                        .child(swatch(&swatches, at))
                        .child(label(value).class("value"))
                        .child(label(name))
                },
            )
            .style_name("chart-tooltip-rows"),
        );
    panel()
        .row()
        .absolute()
        .responds_at(|_| false)
        .inset(move || {
            let mut inset = Edges::all(px(0.0));
            let Some((at, size, kind)) = slot() else {
                return inset;
            };
            let is_low = matches!(kind, ChartKind::Pie | ChartKind::Scatter);
            if is_low && at.y * 2.0 > size.height {
                inset.top = Length::Auto;
                inset.bottom = px(size.height - at.y);
            } else {
                inset.top = px(at.y);
                inset.bottom = Length::Auto;
            }
            inset
        })
        .child(before)
        .child(told)
        .child(after)
}

/// The builder methods a [`chart`] adds to its element.
pub trait ChartExt: Sized {
    /// Sets how the series are drawn, which is as lines otherwise.
    ///
    /// ```
    /// use smudge_widgets::chart::{ChartExt, ChartKind, Series, chart};
    ///
    /// let visits = chart(|| vec![Series::new("Visits", [120.0, 180.0, 90.0])])
    ///     .kind(ChartKind::Bar);
    /// ```
    fn kind(self, kind: impl Into<Value<ChartKind>>) -> Self;

    /// Sets how the horizontal axis reads. A pie has none.
    ///
    /// ```
    /// use smudge_widgets::chart::{Axis, ChartExt, Series, chart};
    ///
    /// let visits = chart(|| vec![Series::new("Visits", [120.0, 180.0, 90.0])])
    ///     .x_axis(Axis::new().labels(["Mon", "Tue", "Wed"]));
    /// ```
    fn x_axis(self, axis: impl Into<Value<Axis>>) -> Self;

    /// Sets how the vertical axis reads. For a pie, it tells how the values
    /// are written.
    ///
    /// ```
    /// use smudge_widgets::chart::{Axis, ChartExt, Scale, Series, chart};
    ///
    /// let load = chart(|| vec![Series::new("Load", [12.0, 80.0, 45.0])])
    ///     .y_axis(Axis::new().scale(Scale::new().start(0.0).end(100.0)));
    /// ```
    fn y_axis(self, axis: impl Into<Value<Axis>>) -> Self;
}

impl From<ChartKind> for Value<ChartKind> {
    fn from(kind: ChartKind) -> Self {
        Value::Static(kind)
    }
}

impl From<Axis> for Value<Axis> {
    fn from(axis: Axis) -> Self {
        Value::Static(axis)
    }
}

struct KindKey;
struct XKey;
struct YKey;

impl ChartExt for Element<Chart> {
    fn kind(self, kind: impl Into<Value<ChartKind>>) -> Self {
        self.bind(KindKey, kind, |chart, kind| {
            chart.0.kind.set(kind);
            Dirty::Clean
        })
    }

    fn x_axis(self, axis: impl Into<Value<Axis>>) -> Self {
        self.bind(XKey, axis, |chart, axis| {
            chart.0.x.set(axis);
            Dirty::Clean
        })
    }

    fn y_axis(self, axis: impl Into<Value<Axis>>) -> Self {
        self.bind(YKey, axis, |chart, axis| {
            chart.0.y.set(axis);
            Dirty::Clean
        })
    }
}

impl NumberExt for Element<Chart> {
    fn locale(self, locale: impl Fn() -> NumberLocale + 'static) -> Self {
        struct LocaleKey;
        let locales = locales(locale);
        self.bind(
            LocaleKey,
            Value::Dynamic(Rc::new(move || locales())),
            |chart, numbers| {
                chart.0.numbers.set(Some(numbers));
                Dirty::Clean
            },
        )
    }
}

/// Creates a chart of the series that `series` returns. It runs again when a
/// signal it reads changes.
///
/// Set [`ChartKind`] with [`ChartExt::kind`], and names, units and ends of the
/// axes with [`ChartExt::x_axis`] and [`ChartExt::y_axis`]. The values along an
/// axis are round, and labels that have no room are left out. A chart of
/// two series or more names them in a legend, and so does a pie. Give the chart
/// a height, or it is 240 pixels high.
///
/// A mouse, a pen or a finger over the chart shows the values there, and so do
/// the arrow keys once the chart has the focus. Home and End go to the first and
/// the last value, Page Up and Page Down go ten values further, and Escape hides
/// them. Only the pixels of the crosshair and the tooltip repaint then.
///
/// In a window that reads from right to left, the chart starts at the right.
///
/// The numbers are plain until [`NumberExt::locale`] gives the chart a
/// language. Along the horizontal axis they have no marks between groups, as
/// years have none. An [`Axis::format`] goes before the language.
///
/// Assistive technology hears a group with the data as a table in it, fifty rows
/// at a time, and each value that a key moves to. Name the chart with
/// [`accessible_label`](Element::accessible_label).
///
/// A line has at most four points for each pixel column, so it costs what the
/// chart is wide. Every bar and every mark of a scatter chart is drawn, so show
/// hundreds of them and not thousands. For samples that keep coming, see
/// [`live_line`](super::live_line).
///
/// Its style name is `chart`, with `chart-legend`, `chart-plot` and
/// `chart-tooltip` in it. The series have the theme colors `chart-1` to
/// `chart-8`, and all after them the color of muted text.
///
/// ```
/// use smudge_widgets::chart::{Axis, ChartExt, Series, chart};
///
/// let sales = chart(|| {
///     vec![
///         Series::new("Online", [12.0, 19.0, 15.0]),
///         Series::new("In shops", [8.0, 7.0, 11.0]),
///     ]
/// })
/// .x_axis(Axis::new().labels(["April", "May", "June"]))
/// .accessible_label("Sales by month");
/// ```
#[track_caller]
pub fn chart(series: impl Fn() -> Vec<Series> + 'static) -> Element<Chart> {
    let (kind, x, y) = (
        crate::signal(ChartKind::default()),
        crate::signal(Axis::new()),
        crate::signal(Axis::new()),
    );
    let numbers = crate::signal(None);
    let data = {
        let (kind, x, y, numbers) = (kind.clone(), x.clone(), y.clone(), numbers.clone());
        Memo::new(move || {
            let (mut x, mut y) = (x.get(), y.get());
            x.follow();
            y.follow();
            let numbers: Option<Rc<dyn Numbers>> = numbers.get();
            x.numbers = numbers.clone().map(|numbers| (numbers, false));
            y.numbers = numbers.map(|numbers| (numbers, true));
            Shown(Rc::new(Data::new(kind.get(), series(), x, y)))
        })
    };
    let shared = Rc::new(Shared {
        kind,
        x,
        y,
        numbers,
        direction: crate::signal(WritingDirection::LeftToRight),
        data: data.clone(),
        cursor: crate::signal(None),
        block: crate::signal(0),
        placed: RefCell::new(None),
        moved: crate::signal(()),
    });
    let announcer = Announcer::new();
    let named = {
        let data = data.clone();
        move || data.with(|Shown(data)| data.series.len() > 1 || data.kind == ChartKind::Pie)
    };
    let pointed = {
        let shared = Rc::clone(&shared);
        move || shared.stop(&shared.data()).is_some()
    };
    let (legend_of, tooltip_of) = (Rc::clone(&shared), Rc::clone(&shared));
    let (moved, pressed, left, outside) = (
        Rc::clone(&shared),
        Rc::clone(&shared),
        Rc::clone(&shared),
        Rc::clone(&shared),
    );
    let (keys, blurred, spoken) = (Rc::clone(&shared), Rc::clone(&shared), announcer.clone());
    let (cursor, drawn) = (shared.cursor.clone(), data.clone());
    let crosshair = everywhere(Element::new(Crosshair(Rc::clone(&shared))))
        .responds_at(|_| false)
        .repaint_with(move || {
            cursor.with(|_| ());
            drawn.with(|_| ());
            window::scale();
        });
    let chosen = shared.cursor.clone();
    let plot = Element::new(Plot(Rc::clone(&shared)))
        .style_name("chart-plot")
        .repaint_with(move || {
            if data.with(|Shown(data)| data.kind == ChartKind::Bar) {
                chosen.with(|_| ());
            }
            window::scale();
        })
        .on_pointer_move(move |at| moved.point_at(at))
        .on_pointer_down(move |at| pressed.point_at(at))
        .on_hover(move |inside| {
            if !inside {
                left.set_cursor(None);
            }
        })
        .on_press_outside(move || outside.set_cursor(None))
        .child(crosshair)
        .child(table(&shared))
        .child(everywhere(show(pointed, move || tooltip(&tooltip_of))).responds_at(|_| false));
    Element::new(Chart(shared))
        .style_name("chart")
        .default_stylesheet(stylesheet())
        .role(Role::Group)
        .default_accessible_text(WidgetText::CHART)
        .focusable()
        .announcer(&announcer)
        .on_key(move |event| {
            if event.pressed && keys.key(&event.key, &spoken) {
                Handled::Yes
            } else {
                Handled::No
            }
        })
        .on_focus(move |inside| {
            if !inside {
                blurred.set_cursor(None);
            }
        })
        .child(show(named, move || legend(&legend_of)))
        .child(plot)
}
