//! Charts of data that is all there: what they draw, what the crosshair
//! repaints, and what the keyboard and assistive technology get of them.

use std::sync::Arc;

use proptest::prelude::*;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::Key;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, ScrollDirection, SemanticsNode};
use smudge_core::style::{WritingDirection, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_widgets::chart::{Axis, Chart, ChartExt, ChartKind, Scale, Series, chart};
use smudge_widgets::column;

const WIDTH: f32 = 320.0;
const HEIGHT: f32 = 200.0;

/// A window that one chart fills.
fn harness(direction: WritingDirection, make: impl Fn() -> Element<Chart> + 'static) -> Harness {
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(ColorToken::SURFACE)
            .writing_direction(direction)
            .child(make().width(pct(100.0)).height(pct(100.0)))
    });
    harness.settle();
    harness
}

fn month(count: usize) -> Vec<f64> {
    (0..count)
        .map(|at| 40.0 + 25.0 * (at as f64 * 0.9).sin() + at as f64)
        .collect()
}

fn sales() -> Vec<Series> {
    vec![
        Series::new("Online", [12.0, 19.0, 15.0, 22.0]),
        Series::new("In shops", [8.0, 7.0, 11.0, 6.0]),
    ]
}

fn months() -> Axis {
    Axis::new().labels(["April", "May", "June", "July"])
}

fn nodes(harness: &mut Harness, role: Role) -> Vec<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().filter(|node| node.role == role).collect()
}

fn labels(harness: &mut Harness, role: Role) -> Vec<String> {
    let nodes = nodes(harness, role).into_iter();
    nodes.map(|node| node.label.unwrap_or_default()).collect()
}

fn spoken(harness: &mut Harness) -> Vec<String> {
    let changes = harness.app().take_a11y_changes();
    let told = changes.announcements.into_iter();
    told.map(|told| told.message).collect()
}

/// How many texts the window shows, each value and name in a tooltip included.
fn texts(harness: &Harness) -> Vec<Rect> {
    let items = harness.list().items().iter();
    items
        .filter_map(|item| match item {
            DisplayItem::Op(op @ PaintOp::Glyphs { .. }) => Some(op.bounds()),
            _ => None,
        })
        .collect()
}

/// Every kind of chart, with gaps, values below zero and units.
fn sheet(direction: WritingDirection) -> Element<Panel> {
    let mut gap = month(24);
    gap[9] = f64::NAN;
    gap[10] = f64::NAN;
    let more: Vec<f64> = month(24).iter().rev().map(|value| value * 0.6).collect();
    let trees = |from: f64, up: f64| {
        (0..14).map(move |at| {
            let x = from + f64::from(at) * 1.7;
            (x, up + x * 0.3 + (x * 2.0).sin())
        })
    };
    let line = chart(move || {
        vec![
            Series::new("Berlin", gap.clone()),
            Series::new("Oslo", more.clone()),
        ]
    })
    .x_axis(Axis::new().title("Hour"))
    .y_axis(
        Axis::new()
            .title("Load")
            .format(|value| format!("{value} %")),
    );
    let area = chart(|| vec![Series::new("Online", month(12))])
        .kind(ChartKind::Area)
        .x_axis(Axis::new().labels([
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ]));
    let bar = chart(|| {
        vec![
            Series::new("North", [12.0, -6.0, 15.0, 22.0]),
            Series::new("South", [8.0, 7.0, -11.0, 6.0]),
            Series::new("West", [4.0, 9.0, 3.0, f64::NAN]),
        ]
    })
    .kind(ChartKind::Bar)
    .x_axis(months());
    let scatter = chart(move || {
        vec![
            Series::points("Oak", trees(2.0, 3.0)),
            Series::points("Birch", trees(5.0, 6.0)),
            Series::points("Pine", trees(8.0, 1.0)),
        ]
    })
    .kind(ChartKind::Scatter)
    .x_axis(Axis::new().title("Age"))
    .y_axis(Axis::new().title("Height"));
    let pie = chart(|| {
        vec![
            Series::new("Rent", [900.0]),
            Series::new("Food", [420.0]),
            Series::new("Travel", [130.0]),
            Series::new("Rest", [310.0]).color(ColorToken::TEXT_MUTED),
        ]
    })
    .kind(ChartKind::Pie);
    let small = chart(|| vec![Series::new("Flow", month(200))])
        .y_axis(Axis::new().scale(Scale::new().start(100.0).end(200.0)));
    let row = |left: Element<Chart>, right: Element<Chart>| {
        panel()
            .gap(24.0)
            .child(left.width(px(340.0)).height(px(220.0)))
            .child(right.width(px(340.0)).height(px(220.0)))
    };
    column()
        .writing_direction(direction)
        .background(ColorToken::SURFACE)
        .padding(px(16.0))
        .gap(24.0)
        .child(row(line, area))
        .child(row(bar, scatter))
        .child(row(pie, small))
}

fn picture(direction: WritingDirection, scheme: ColorScheme) -> Vec<u8> {
    let mut harness = Harness::new(736.0, 740.0, 2.0, move || sheet(direction));
    harness.app().set_color_scheme(Some(scheme));
    harness.settle();
    harness.png()
}

#[test]
fn every_kind_in_the_light_theme() {
    let png = picture(WritingDirection::LeftToRight, ColorScheme::Light);
    insta::assert_binary_snapshot!(".png", png);
}

#[test]
fn every_kind_in_the_dark_theme_from_right_to_left() {
    let png = picture(WritingDirection::RightToLeft, ColorScheme::Dark);
    insta::assert_binary_snapshot!(".png", png);
}

#[test]
fn the_crosshair_of_every_kind() {
    for (name, kind) in [
        ("line", ChartKind::Line),
        ("area", ChartKind::Area),
        ("bar", ChartKind::Bar),
        ("scatter", ChartKind::Scatter),
        ("pie", ChartKind::Pie),
    ] {
        let mut harness = harness(WritingDirection::LeftToRight, move || {
            chart(sales).kind(kind).x_axis(months())
        });
        harness.move_to(Point { x: 190.0, y: 110.0 });
        harness.settle();
        harness.assert_matches_full_repaint();
        let window = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
        let texts = texts(&harness);
        assert!(texts.iter().all(|text| window.union(*text) == window));
        insta::assert_binary_snapshot!(&format!("crosshair_{name}.png"), harness.png());
    }
}

#[test]
fn a_moving_crosshair_repaints_only_itself_and_the_tooltip() {
    let mut harness = harness(WritingDirection::LeftToRight, || {
        chart(|| vec![Series::new("Load", month(60))])
    });
    let line = |harness: &Harness| {
        let mut items = harness.list().items().iter();
        items.find_map(|item| match item {
            DisplayItem::Op(PaintOp::Path(path)) => Some(path.clone()),
            _ => None,
        })
    };
    harness.move_to(Point { x: 80.0, y: 60.0 });
    harness.settle();
    let before = line(&harness).expect("a line");
    harness.move_to(Point { x: 120.0, y: 60.0 });
    let report = harness.frame();
    let after = line(&harness).expect("a line");
    assert!(Arc::ptr_eq(&before, &after), "the plot keeps what it drew");
    let pixels: u32 = report
        .damage
        .iter()
        .map(|rect| rect.width * rect.height)
        .sum();
    assert!(pixels > 0);
    assert!(pixels < (WIDTH * HEIGHT) as u32 / 3, "{pixels} pixels");
    harness.assert_matches_full_repaint();
}

#[test]
fn the_band_of_a_chosen_group_leaves_its_bars_as_they_are() {
    let ink = Color::rgb(200, 40, 90);
    let mut harness = harness(WritingDirection::LeftToRight, move || {
        chart(move || vec![Series::new("Online", [12.0, 19.0]).color(ink)]).kind(ChartKind::Bar)
    });
    let bar = harness.list().items().iter().find_map(|item| match item {
        DisplayItem::Op(PaintOp::FillRect {
            rect,
            brush: smudge_core::brush::Brush::Solid(color),
            ..
        }) if *color == ink => Some(*rect),
        _ => None,
    });
    let bar = bar.expect("the first group has a bar");
    let at = |harness: &Harness, x: f32| harness.pixel(x as u32, bar.y1 as u32 - 3);
    let inside = [bar.x0 + 2.0, bar.x1 - 2.0];
    let before = inside.map(|x| at(&harness, x));
    let beside = at(&harness, bar.x0 - 3.0);
    for key in [Key::Tab, Key::ArrowRight] {
        harness.press_key(key);
        harness.settle();
    }
    harness.assert_matches_full_repaint();
    assert_eq!(inside.map(|x| at(&harness, x)), before);
    assert_ne!(
        at(&harness, bar.x0 - 3.0),
        beside,
        "the band shows beside it"
    );
    harness.press_key(Key::Escape);
    harness.settle();
    harness.assert_matches_full_repaint();
    assert_eq!(at(&harness, bar.x0 - 3.0), beside);
}

#[test]
fn the_keyboard_walks_through_the_values_and_tells_them() {
    let mut harness = harness(WritingDirection::LeftToRight, || {
        chart(sales).x_axis(months())
    });
    let quiet = texts(&harness).len();
    harness.press_key(Key::Tab);
    harness.settle();
    spoken(&mut harness);
    for (key, told) in [
        (Key::ArrowRight, Some("April: Online 12, In shops 8")),
        (Key::ArrowRight, Some("May: Online 19, In shops 7")),
        (Key::End, Some("July: Online 22, In shops 6")),
        (Key::ArrowRight, None),
        (Key::ArrowLeft, Some("June: Online 15, In shops 11")),
        (Key::Home, Some("April: Online 12, In shops 8")),
    ] {
        harness.press_key(key.clone());
        harness.settle();
        assert_eq!(spoken(&mut harness), Vec::from_iter(told), "{key:?}");
        assert!(texts(&harness).len() > quiet, "the tooltip shows");
    }
    harness.press_key(Key::Escape);
    harness.settle();
    assert_eq!(texts(&harness).len(), quiet);
}

#[test]
fn the_left_key_goes_forward_where_text_reads_from_right_to_left() {
    let mut harness = harness(WritingDirection::RightToLeft, || {
        chart(sales).x_axis(months())
    });
    harness.press_key(Key::Tab);
    harness.settle();
    spoken(&mut harness);
    harness.press_key(Key::ArrowLeft);
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    let told = spoken(&mut harness);
    assert_eq!(
        told.last().map(String::as_str),
        Some("May: Online 19, In shops 7")
    );
}

#[test]
fn a_finger_shows_the_values_and_a_tap_beside_the_chart_hides_them() {
    let mut harness = Harness::new(WIDTH, HEIGHT + 60.0, 1.0, || {
        column().child(chart(sales).width(px(WIDTH)).height(px(HEIGHT)))
    });
    harness.settle();
    let quiet = texts(&harness).len();
    harness.touch_down(1, Point { x: 200.0, y: 100.0 });
    harness.settle();
    harness.touch_up(1, Point { x: 200.0, y: 100.0 });
    harness.settle();
    assert!(texts(&harness).len() > quiet);
    let beside = Point {
        x: 200.0,
        y: HEIGHT + 40.0,
    };
    harness.touch_down(1, beside);
    harness.touch_up(1, beside);
    harness.settle();
    assert_eq!(texts(&harness).len(), quiet);
}

#[test]
fn assistive_technology_reads_the_data_as_a_table() {
    let mut harness = harness(WritingDirection::LeftToRight, || {
        chart(sales)
            .x_axis(months().title("Month"))
            .accessible_label("Sales")
    });
    assert!(labels(&mut harness, Role::Group).contains(&"Sales".to_owned()));
    let table = nodes(&mut harness, Role::Table).remove(0);
    assert_eq!((table.row_count, table.column_count), (Some(4), Some(3)));
    assert_eq!(
        labels(&mut harness, Role::ColumnHeader),
        ["Month", "Online", "In shops"]
    );
    let cells = labels(&mut harness, Role::Cell);
    assert_eq!(cells[..6], ["April", "12", "8", "May", "19", "7"]);
    assert_eq!(cells.len(), 12);
}

#[test]
fn the_table_of_a_pie_has_the_shares() {
    let mut harness = harness(WritingDirection::LeftToRight, || {
        let series = || {
            vec![
                Series::new("Rent", [50.0, 25.0]),
                Series::new("Food", [25.0]),
            ]
        };
        chart(series).kind(ChartKind::Pie)
    });
    let cells = labels(&mut harness, Role::Cell);
    assert_eq!(cells, ["Rent", "75", "75%", "Food", "25", "25%"]);
}

#[test]
fn a_long_table_holds_fifty_rows_and_follows_the_keyboard() {
    let mut harness = harness(WritingDirection::LeftToRight, || {
        chart(|| vec![Series::new("Load", month(500))])
    });
    let first = |harness: &mut Harness| {
        let rows = nodes(harness, Role::Row);
        assert_eq!(rows.len(), 50);
        rows[0].row_index
    };
    assert_eq!(first(&mut harness), Some(0));
    let table = nodes(&mut harness, Role::Table).remove(0);
    assert_eq!(table.row_count, Some(500));
    harness.press_key(Key::Tab);
    harness.press_key(Key::End);
    harness.settle();
    assert_eq!(first(&mut harness), Some(450));
    assert!(!harness.app().scroll(table.id, ScrollDirection::Down));
    assert!(harness.app().scroll(table.id, ScrollDirection::Up));
    harness.settle();
    assert_eq!(first(&mut harness), Some(400));
}

#[test]
fn new_data_repaints_and_a_crosshair_past_its_end_goes() {
    let values = RwSignal::new(month(20));
    let read = values.clone();
    let mut harness = harness(WritingDirection::LeftToRight, move || {
        let read = read.clone();
        chart(move || vec![Series::new("Load", read.get())])
    });
    let quiet = texts(&harness).len();
    harness.press_key(Key::Tab);
    harness.press_key(Key::End);
    harness.settle();
    assert!(texts(&harness).len() > quiet);
    values.set(vec![40.0; 5]);
    harness.settle();
    harness.assert_matches_full_repaint();
    assert_eq!(labels(&mut harness, Role::Cell).len(), 10);
    let fresh = self::harness(WritingDirection::LeftToRight, || {
        chart(|| vec![Series::new("Load", vec![40.0; 5])])
    });
    assert_eq!(texts(&harness), texts(&fresh), "no tooltip");
}

#[test]
fn a_pointer_finds_the_slice_under_it_in_both_directions() {
    for (direction, first) in [
        (WritingDirection::LeftToRight, 200.0),
        (WritingDirection::RightToLeft, 120.0),
    ] {
        let mut harness = harness(direction, || {
            let series = || vec![Series::new("Rent", [30.0]), Series::new("Food", [70.0])];
            chart(series).kind(ChartKind::Pie)
        });
        harness.move_to(Point { x: first, y: 90.0 });
        harness.settle();
        let nodes = harness.app().semantics_nodes();
        let told = |text: &str| {
            let is_told = |node: &SemanticsNode| {
                node.role != Role::Cell
                    && [&node.label, &node.value].contains(&&Some(text.to_owned()))
            };
            nodes.iter().any(is_told)
        };
        assert!(told("30 (30%)") && !told("70 (70%)"), "{direction:?}");
    }
}

#[test]
fn the_tooltip_follows_its_value_when_the_chart_grows() {
    let shown = |width: f32| {
        let mut harness = Harness::new(width, HEIGHT, 1.0, || {
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .child(chart(sales).width(pct(100.0)).height(pct(100.0)))
        });
        harness.settle();
        harness.press_key(Key::Tab);
        harness.press_key(Key::Home);
        harness.press_key(Key::ArrowRight);
        harness.settle();
        harness
    };
    let mut grown = shown(WIDTH);
    let size = Size::new(WIDTH * 2.0, HEIGHT);
    grown.app().set_viewport(size, 1.0);
    grown.settle();
    assert_eq!(texts(&grown), texts(&shown(WIDTH * 2.0)));
}

/// The box of the tooltip and the texts in it.
fn tooltip(harness: &Harness) -> Option<(Rect, Vec<Rect>)> {
    let mut ops = harness.list().items().iter().filter_map(|item| match item {
        DisplayItem::Op(op) => Some(op),
        _ => None,
    });
    let frame = ops.rfind(|op| matches!(op, PaintOp::StrokeRect { .. }))?;
    let frame = frame.bounds();
    let count = harness.list().items().iter();
    let after = count.skip_while(|item| match item {
        DisplayItem::Op(op @ PaintOp::StrokeRect { .. }) => op.bounds() != frame,
        _ => true,
    });
    let inside = after.filter_map(|item| match item {
        DisplayItem::Op(op @ PaintOp::Glyphs { .. }) => Some(op.bounds()),
        _ => None,
    });
    Some((frame, inside.collect()))
}

#[test]
fn a_tooltip_holds_its_texts_and_stays_on_a_narrow_chart() {
    let trees = || {
        let points = |up: f64| (1..12).map(f64::from).map(move |x| (x, up + x.sqrt()));
        vec![
            Series::points("Oak", points(1.0)),
            Series::points("Birch", points(2.5)),
        ]
    };
    let shares = || {
        vec![
            Series::new("Rent", [900.0]),
            Series::new("Food", [420.0]),
            Series::new("Travel", [310.0]),
        ]
    };
    let directions = [WritingDirection::LeftToRight, WritingDirection::RightToLeft];
    for direction in directions {
        for kind in [ChartKind::Bar, ChartKind::Scatter, ChartKind::Pie] {
            for width in [120.0, 155.0, 400.0] {
                let mut harness = Harness::new(width, HEIGHT, 1.0, move || {
                    let series = match kind {
                        ChartKind::Scatter => trees(),
                        ChartKind::Pie => shares(),
                        _ => sales(),
                    };
                    panel()
                        .width(pct(100.0))
                        .height(pct(100.0))
                        .writing_direction(direction)
                        .child(
                            chart(move || series.clone())
                                .kind(kind)
                                .width(pct(100.0))
                                .height(pct(100.0)),
                        )
                });
                harness.settle();
                harness.press_key(Key::Tab);
                let mut shown = 0;
                for _ in 0..12 {
                    harness.press_key(Key::ArrowRight);
                    harness.settle();
                    let Some((frame, texts)) = tooltip(&harness) else {
                        continue;
                    };
                    let name = format!("{direction:?} {kind:?} {width}: {frame:?}");
                    assert!(frame.x0 >= 0.0 && frame.x1 <= width, "{name}");
                    shown += texts.len();
                    for text in texts {
                        let fits = text.x0 >= frame.x0 && text.x1 <= frame.x1;
                        assert!(fits && text.y1 <= frame.y1, "{name} {text:?}");
                    }
                }
                assert!(shown > 0, "{direction:?} {kind:?} {width}");
            }
        }
    }
}

#[test]
fn an_empty_chart_draws_nothing_and_takes_no_key() {
    let mut harness = harness(WritingDirection::LeftToRight, || {
        chart(|| vec![Series::new("Load", [f64::NAN, f64::INFINITY])])
    });
    harness.press_key(Key::Tab);
    spoken(&mut harness);
    harness.press_key(Key::ArrowRight);
    harness.move_to(Point { x: 80.0, y: 60.0 });
    harness.settle();
    assert_eq!(texts(&harness), []);
    assert_eq!(spoken(&mut harness), Vec::<String>::new());
}

#[test]
fn a_color_of_the_app_wins_over_that_of_the_theme() {
    let red = Color::rgb(200, 0, 0);
    let harness = harness(WritingDirection::LeftToRight, move || {
        chart(move || vec![Series::new("Failed", [5.0]).color(red)]).kind(ChartKind::Bar)
    });
    let is_bar = |item: &DisplayItem| matches!(item, DisplayItem::Op(PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(color), .. }) if *color == red);
    assert!(harness.list().items().iter().any(is_bar));
}

#[test]
fn a_stylesheet_changes_the_color_of_a_series_unless_its_value_is_invalid() {
    let shown = |css: &str| {
        let css = css.to_owned();
        let mut harness = harness(WritingDirection::LeftToRight, || {
            chart(|| vec![Series::new("Online", [5.0])]).kind(ChartKind::Bar)
        });
        let sheet = Stylesheet::parse("app.css", &css);
        harness.app().add_stylesheet(sheet);
        harness.settle();
        move |color: Color| {
            let mut items = harness.list().items().iter();
            items.any(|item| matches!(item, DisplayItem::Op(PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(ink), .. }) if *ink == color))
        }
    };
    let default = Color::rgb(0x1f, 0x74, 0xd8);
    assert!(shown("")(default));
    assert!(shown(":root { --chart-1: #c80000; }")(Color::rgb(
        200, 0, 0
    )));
    assert!(shown(":root { --chart-1: 12px; }")(default));
}

fn value() -> impl Strategy<Value = f64> {
    prop_oneof![
        6 => -100.0_f64..100.0,
        2 => prop::num::f64::ANY,
        1 => Just(0.0),
        1 => Just(1e15),
        1 => Just(f64::NAN),
    ]
}

fn kind() -> impl Strategy<Value = ChartKind> {
    prop::sample::select(vec![
        ChartKind::Line,
        ChartKind::Area,
        ChartKind::Bar,
        ChartKind::Scatter,
        ChartKind::Pie,
    ])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever the values are, the labels of the axes keep apart and inside
    /// the chart, and all places are finite.
    #[test]
    fn labels_never_overlap(
        values in prop::collection::vec(value(), 1..40),
        kind in kind(),
        named in any::<bool>(),
        right in any::<bool>(),
        width in 30.0_f32..500.0,
        height in 20.0_f32..260.0,
    ) {
        let direction = if right {
            WritingDirection::RightToLeft
        } else {
            WritingDirection::LeftToRight
        };
        let mut harness = Harness::new(500.0, 260.0, 1.0, move || {
            let values = values.clone();
            let names = (0..if named { 40 } else { 0 }).map(|at| format!("{at}. of the month"));
            let axis = Axis::new().title("X").labels(names.collect::<Vec<_>>());
            panel().writing_direction(direction).child(
                chart(move || vec![Series::new("", values.clone())])
                    .kind(kind)
                    .x_axis(axis)
                    .width(px(width))
                    .height(px(height)),
            )
        });
        harness.settle();
        let is_legend = kind == ChartKind::Pie;
        let texts = texts(&harness);
        for (at, text) in texts.iter().enumerate() {
            prop_assert!([text.x0, text.y0, text.x1, text.y1].iter().all(|edge| edge.is_finite()));
            if is_legend {
                continue;
            }
            for other in &texts[..at] {
                prop_assert!(text.intersect(*other).is_empty(), "{text:?} {other:?}");
            }
        }
        for item in harness.list().items() {
            if let DisplayItem::Op(op) = item {
                let bounds = op.bounds();
                prop_assert!(bounds.x0.is_finite() && bounds.y1.is_finite(), "{op:?}");
            }
        }
    }

    /// The crosshair may be anywhere and the data may change below it: a
    /// repaint of the damage is one of everything.
    #[test]
    fn any_change_repaints_as_a_full_frame_does(
        kind in kind(),
        right in any::<bool>(),
        steps in prop::collection::vec(
            prop_oneof![
                3 => (0.0_f32..WIDTH, 0.0_f32..HEIGHT).prop_map(|at| (Some(at), None)),
                1 => prop::collection::vec(prop::collection::vec(value(), 0..30), 0..4)
                    .prop_map(|data| (None, Some(data))),
            ],
            1..8,
        ),
    ) {
        let data = RwSignal::new(vec![month(12), month(9)]);
        let read = data.clone();
        let direction = if right {
            WritingDirection::RightToLeft
        } else {
            WritingDirection::LeftToRight
        };
        let mut harness = harness(direction, move || {
            let read = read.clone();
            let series = move || {
                let data = read.get().into_iter().enumerate();
                data.map(|(at, values)| Series::new(format!("S{at}"), values)).collect()
            };
            chart(series).kind(kind)
        });
        for (at, values) in steps {
            if let Some((x, y)) = at {
                harness.move_to(Point { x, y });
            }
            if let Some(values) = values {
                data.set(values);
            }
            harness.settle();
            harness.assert_matches_full_repaint();
        }
    }
}
