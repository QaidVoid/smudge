//! Whole-frame behavior of `Element::pin_child`, through the builder and
//! its binding.

use std::cell::Cell;
use std::rc::Rc;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::{Element, for_each, show};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Length, Shadow, px};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::Harness;

/// The settings for the app under test.
fn config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 200.0,
            height: 200.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// The signals a pinned column reads.
#[derive(Clone)]
struct Knobs {
    /// The height of the first row.
    first: RwSignal<f32>,
    /// The pin of the column.
    pin: RwSignal<Option<(usize, f32)>>,
    /// The scroll offset of the view around the column.
    offset: RwSignal<f32>,
    /// Whether the view around the column is hidden.
    hidden: RwSignal<bool>,
}

impl Knobs {
    fn new() -> Knobs {
        Knobs {
            first: RwSignal::new(20.0),
            pin: RwSignal::new(Some((1, 50.0))),
            offset: RwSignal::new(0.0),
            hidden: RwSignal::new(false),
        }
    }
}

/// A view with a scroll offset around a column of three rows that pins one
/// of them.
fn pinned_view(knobs: &Knobs) -> Element<Panel> {
    let (first, pin, offset, hidden) = (
        knobs.first.clone(),
        knobs.pin.clone(),
        knobs.offset.clone(),
        knobs.hidden.clone(),
    );
    panel()
        .height(px(200.0))
        .hidden(move || hidden.get())
        .scroll_offset(move || Point {
            x: 0.0,
            y: offset.get(),
        })
        .child(
            Element::new(Panel)
                .column()
                .pin_child(move || pin.get())
                .child(panel().height(move || Length::px(first.get())))
                .child(panel().height(px(20.0)))
                .child(panel().height(px(20.0))),
        )
}

/// Returns the window rectangles of the visible nodes at `depth`.
fn rects_at(app: &App, depth: usize) -> Vec<Rect> {
    let mut rects = Vec::new();
    app.visit_nodes(|at, _, rect| {
        if at == depth {
            rects.push(rect);
        }
    });
    rects
}

/// The depth of the rows: under the root, the view and the column.
const ROWS: usize = 3;

#[test]
fn a_bound_pin_keeps_its_child_in_place_while_a_row_above_grows() {
    let knobs = Knobs::new();
    let built = knobs.clone();
    let mut app = App::new(config(), move || panel().child(pinned_view(&built)));
    let _ = app.frame();
    assert_eq!(rects_at(&app, ROWS)[1].y0, 50.0);

    knobs.first.set(45.0);
    let _ = app.frame();
    let rows = rects_at(&app, ROWS);
    assert_eq!(rows[1].y0, 50.0, "the pinned row stays put");
    assert_eq!(
        (rows[0].y0, rows[0].y1),
        (5.0, 50.0),
        "the grown row stacks upward"
    );
    assert_eq!(rows[2].y0, 70.0);
}

#[test]
fn a_pin_composes_with_the_scroll_offset_of_a_parent() {
    let knobs = Knobs::new();
    let built = knobs.clone();
    let mut app = App::new(config(), move || panel().child(pinned_view(&built)));
    let _ = app.frame();

    knobs.offset.set(10.0);
    let _ = app.frame();
    assert_eq!(
        rects_at(&app, ROWS)[1].y0,
        40.0,
        "the parent's offset moves the pinned place with the content"
    );
}

#[test]
fn a_new_bound_pin_moves_the_rows_without_a_layout_pass() {
    let knobs = Knobs::new();
    let built = knobs.clone();
    let mut app = App::new(config(), move || panel().child(pinned_view(&built)));
    let _ = app.frame();

    knobs.pin.set(Some((2, 0.0)));
    let _ = app.frame();
    assert!(!app.stats().layout_ran);
    assert_eq!(rects_at(&app, ROWS)[2].y0, 0.0);
}

#[test]
fn a_pin_under_a_hidden_view_lands_when_the_view_shows() {
    let knobs = Knobs::new();
    knobs.hidden.set(true);
    let built = knobs.clone();
    let mut app = App::new(config(), move || panel().child(pinned_view(&built)));
    let _ = app.frame();
    assert!(
        rects_at(&app, ROWS).is_empty(),
        "nothing shows while hidden"
    );

    knobs.first.set(45.0);
    let _ = app.frame();
    knobs.hidden.set(false);
    let _ = app.frame();
    let rows = rects_at(&app, ROWS);
    assert_eq!(
        rows[1].y0, 50.0,
        "the pin applies to the first visible pass"
    );
    assert_eq!(rows[0].y0, 5.0);
}

/// Returns an app of a column with a row of each of `heights`, which each hold
/// a child of the same height, `gap` apart.
fn column_of(heights: [f32; 2], gap: f32, knobs: &Knobs) -> App {
    let (pin, hidden) = (knobs.pin.clone(), knobs.hidden.clone());
    App::new(config(), move || {
        let row = |height: f32| {
            let filled = panel().height(px(height)).shrink(0.0);
            panel().height(px(height)).shrink(0.0).child(filled)
        };
        let column = Element::new(Panel).column().gap(px(gap));
        let column = column.pin_child(move || pin.get());
        let column = column.child(row(heights[0])).child(row(heights[1]));
        panel().child(panel().child(column.hidden(move || hidden.get())))
    })
}

#[test]
fn a_child_that_fills_a_pinned_row_ends_where_the_row_and_the_next_one_meet() {
    for tenths in 0..200 {
        let heights = [10.7, 20.0 + tenths as f32 / 10.0];
        for pin in [(0, 1.0), (1, 0.0), (1, 0.3)] {
            let knobs = Knobs::new();
            knobs.pin.set(Some(pin));
            let mut app = column_of(heights, 0.0, &knobs);
            let _ = app.frame();
            let rows = rects_at(&app, ROWS);
            assert_eq!(rows, rects_at(&app, ROWS + 1), "{heights:?} at {pin:?}");
            assert_eq!(rows[0].y1, rows[1].y0, "{heights:?} at {pin:?}");
        }
    }
}

#[test]
fn a_pinning_column_comes_back_from_hiding_as_it_was() {
    let knobs = Knobs::new();
    knobs.pin.set(Some((1, 0.0)));
    let mut app = column_of([10.5, 20.5], 0.0, &knobs);
    let _ = app.frame();
    let shown = rects_at(&app, ROWS);
    for hidden in [true, false] {
        knobs.hidden.set(hidden);
        let _ = app.frame();
    }
    assert_eq!(rects_at(&app, ROWS), shown);
}

#[test]
fn a_gap_far_below_a_pixel_still_moves_the_next_row_of_a_pinning_column() {
    let knobs = Knobs::new();
    knobs.pin.set(Some((0, 1.0)));
    let gap = 1.0 / 1024.0;
    let mut app = column_of([20.5 - gap, 20.0], gap, &knobs);
    let _ = app.frame();
    assert_eq!(rects_at(&app, ROWS)[1].y0, 22.0);
}

/// Draws nothing, and reports the top of the rectangle it paints into.
struct Reports(Rc<Cell<f32>>);

impl Widget for Reports {
    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        self.0.set(cx.rect.y0);
    }
}

#[test]
fn rows_paint_from_their_own_tops_as_soon_as_their_column_pins() {
    let knobs = Knobs::new();
    knobs.pin.set(None);
    let (pin, top) = (knobs.pin.clone(), Rc::new(Cell::new(f32::NAN)));
    let reported = top.clone();
    let mut app = App::new(config(), move || {
        let column = Element::new(Panel).column();
        let column = column.pin_child(move || pin.get());
        let column = column.child(panel().height(px(20.0)));
        panel().child(column.child(Element::new(Reports(reported.clone())).height(px(20.0))))
    });
    for (pin, paints_at) in [(None, 20.0), (Some((0, 0.0)), 0.0), (None, 20.0)] {
        knobs.pin.set(pin);
        let _ = app.frame();
        assert_eq!(top.get(), paints_at, "pinned by {pin:?}");
    }
}

#[test]
fn a_removed_pinning_node_leaves_the_tree_consistent_and_remounts_pinned() {
    let knobs = Knobs::new();
    let mounted = RwSignal::new(true);
    let built = knobs.clone();
    let visible = mounted.clone();
    let mut app = App::new(config(), move || {
        let built = built.clone();
        let visible = visible.clone();
        panel().child(show(move || visible.get(), move || pinned_view(&built)))
    });
    let _ = app.frame();

    mounted.set(false);
    let _ = app.frame();
    knobs.first.set(45.0);
    let _ = app.frame();

    mounted.set(true);
    let _ = app.frame();
    // Under the root, the slot, the view and the column.
    let rows = rects_at(&app, ROWS + 1);
    assert_eq!(rows[1].y0, 50.0);
    assert_eq!(rows[0].y0, 5.0);
}

#[test]
fn a_pin_wins_over_the_offset_chosen_for_a_new_range() {
    struct Offset;
    impl Widget for Offset {
        fn scroll_range_child_limit(&self) -> Option<usize> {
            Some(usize::MAX)
        }

        fn scroll_end_laid_out(&self, _end: Point) -> Option<Point> {
            Some(Point { x: 0.0, y: 20.0 })
        }

        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    }

    for settles in [false, true] {
        let mut harness = smudge_test::Harness::new(200.0, 200.0, 1.0, move || {
            let sibling = panel().height(px(10.0)).focusable();
            panel()
                .column()
                .child(
                    Element::new(Offset)
                        .column()
                        .height(px(100.0))
                        .shrink(0.0)
                        .on_reveal(|_| {})
                        .pin_child(|| Some((1, 0.0)))
                        .child(panel().height(px(60.0)).shrink(0.0))
                        .child(panel().height(px(80.0)).shrink(0.0)),
                )
                .child(if settles {
                    sibling.autofocus().focused(|patch| patch.height(px(30.0)))
                } else {
                    sibling
                })
        });
        harness.press_key(smudge_core::input::Key::ArrowDown);
        harness.frame();
        let app = harness.app();
        assert_eq!(
            rects_at(app, 1)[1].height(),
            if settles { 30.0 } else { 10.0 }
        );
        assert_eq!(rects_at(app, 2)[1].y0, 0.0, "settles {settles}");
    }
}

#[test]
fn an_absolute_child_stays_where_it_is_while_the_pinned_rows_move() {
    let knobs = Knobs::new();
    let first = knobs.first.clone();
    let mut app = App::new(config(), move || {
        let first = first.clone();
        panel().child(
            Element::new(Panel)
                .column()
                .pin_child(|| Some((1, 50.0)))
                .child(panel().height(move || Length::px(first.get())))
                .child(panel().height(px(20.0)))
                .child(panel().absolute().width(px(10.0)).height(px(10.0))),
        )
    });
    let _ = app.frame();
    let before = rects_at(&app, 2);

    knobs.first.set(45.0);
    let _ = app.frame();
    let after = rects_at(&app, 2);
    assert_eq!(after[1], before[1], "the pinned row stays put");
    assert_eq!(after[2], before[2], "the absolute child stays put");
}

/// What the nested columns read: the heights of the outer rows' headers and
/// of the inner rows, the gap between rows, both pins, whether the columns are
/// hidden, and how far the view around them scrolled.
#[derive(Clone)]
struct Nested {
    heights: [RwSignal<f32>; 6],
    gap: RwSignal<f32>,
    hidden: RwSignal<bool>,
    outer: RwSignal<(usize, f32)>,
    inner: RwSignal<(usize, f32)>,
    offset: RwSignal<f32>,
    pressed: RwSignal<Option<(usize, usize)>>,
}

impl Nested {
    /// Three rows in a pinning column. Each holds a header, a clipped column
    /// that pins one of three rows of its own, and a mark without a flow. The
    /// inner rows are filled by a child.
    fn view(&self) -> Element<Panel> {
        let (outer, offset) = (self.outer.clone(), self.offset.clone());
        let (hidden, gap) = (self.hidden.clone(), self.gap.clone());
        let mut column = Element::new(Panel)
            .column()
            .shrink(0.0)
            .gap(move || px(gap.get()).into())
            .hidden(move || hidden.get())
            .pin_child(move || Some(outer.get()));
        for row in 0..3 {
            let (header, inner) = (self.heights[row].clone(), self.inner.clone());
            let gap = self.gap.clone();
            let mut nested = Element::new(Panel)
                .column()
                .shrink(0.0)
                .gap(move || px(gap.get()).into())
                .pin_child(move || Some(inner.get()));
            for at in 0..3 {
                let (height, pressed) = (self.heights[3 + at].clone(), self.pressed.clone());
                let inside = height.clone();
                let filled = panel().height(move || px(inside.get() - 2.0)).shrink(0.0);
                nested = nested.child(
                    panel()
                        .height(move || px(height.get()))
                        .shrink(0.0)
                        .on_press(move || pressed.set(Some((row, at))))
                        .background(Color::rgba(40 * at as u8, 90, 60 * row as u8, 120))
                        .border(1.0)
                        .child(filled),
                );
            }
            column = column.child(
                panel()
                    .column()
                    .shrink(0.0)
                    .corner_radius(if row == 1 { 6.0 } else { 0.0 })
                    .shadows(move || {
                        Rc::from([Shadow::new(Point { x: 0.0, y: 2.0 }, 6.0, Color::BLACK)])
                    })
                    .background(Color::rgba(200, 220, 40 * row as u8, 200))
                    .child(panel().height(move || px(header.get())).shrink(0.0))
                    .child(
                        panel()
                            .column()
                            .height(px(60.0))
                            .shrink(0.0)
                            .corner_radius(if row == 2 { 9.0 } else { 0.0 })
                            .clip(true)
                            .child(nested),
                    )
                    .child(
                        panel()
                            .absolute()
                            .width(px(7.0))
                            .height(px(7.0))
                            .background(Color::BLACK),
                    ),
            );
        }
        panel()
            .column()
            .width(px(200.0))
            .height(px(200.0))
            .scroll_offset(move || Point {
                x: 0.0,
                y: offset.get(),
            })
            .child(column)
    }

    fn harness(&self, scale: f32) -> Harness {
        let view = self.clone();
        let mut harness = Harness::new(200.0, 200.0, scale, move || panel().child(view.view()));
        harness.settle();
        harness
    }
}

/// The depths of the rows in both columns.
const NESTED: [usize; 2] = [3, 6];

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 48,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/proptest-regressions/pin.txt"
        )))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn nested_pins_draw_and_hit_what_a_fresh_layout_shows(
        scale in prop::sample::select(vec![1.0f32, 1.25, 1.5, 2.0]),
        whole in any::<bool>(),
        steps in prop::collection::vec((0usize..12, 4.0f32..50.0), 1..12),
    ) {
        let value = |value: f32| if whole { value.round() } else { value };
        let nested = Nested {
            heights: std::array::from_fn(|at| RwSignal::new(value(9.3 + 6.7 * at as f32))),
            gap: RwSignal::new(0.0),
            hidden: RwSignal::new(false),
            outer: RwSignal::new((1, 40.0)),
            inner: RwSignal::new((1, 12.0)),
            offset: RwSignal::new(0.0),
            pressed: RwSignal::new(None),
        };
        let mut harness = nested.harness(scale);
        for (what, number) in steps {
            match what {
                0..6 => nested.heights[what].set(value(number)),
                6 | 7 => nested.outer.set((what - 5, value(number))),
                8 => nested.inner.set((number as usize % 3, value(number))),
                9 => nested.offset.set(number / 3.0),
                10 => nested.gap.set(value(number / 8.0)),
                _ => {
                    let shown = NESTED.map(|depth| rects_at(harness.app(), depth));
                    for hidden in [true, false] {
                        nested.hidden.set(hidden);
                        harness.settle();
                    }
                    prop_assert_eq!(NESTED.map(|depth| rects_at(harness.app(), depth)), shown);
                }
            }
            harness.settle();
            harness.assert_matches_full_repaint();
            if whole {
                harness.assert_matches(&nested.harness(scale));
            }
            for depth in NESTED {
                let rows = rects_at(harness.app(), depth);
                for pair in rows.chunks(3).flat_map(|rows| rows.windows(2)) {
                    let apart = pair[1].y0 - pair[0].y1;
                    let gap = nested.gap.get();
                    prop_assert!(
                        apart == gap || (gap > 0.0 && (apart - gap).abs() < 1.001),
                        "rows at depth {} lie {} apart with a gap of {}", depth, apart, gap
                    );
                }
            }
            let filled = rects_at(harness.app(), NESTED[1] + 1);
            for (row, filled) in rects_at(harness.app(), NESTED[1]).iter().zip(filled) {
                let apart = [filled.y0 - row.y0 - 1.0, row.y1 - 1.0 - filled.y1];
                prop_assert!(apart.iter().all(|by| by.abs() < 0.01), "{filled:?} in {row:?}");
            }
            let shown = rects_at(harness.app(), NESTED[0]);
            let inner = rects_at(harness.app(), NESTED[1]);
            for (index, rect) in inner.iter().enumerate() {
                let (row, at) = (index / 3, index % 3);
                let port = Rect::new(0.0, shown[row].y1 - 60.0, 200.0, shown[row].y1);
                let seen = rect.intersect(port).intersect(Rect::new(0.0, 0.0, 200.0, 200.0));
                if seen.height() < 2.0 {
                    continue;
                }
                nested.pressed.set(None);
                harness.click(Point { x: 100.0, y: (seen.y0 + seen.y1) / 2.0 });
                prop_assert_eq!(nested.pressed.get(), Some((row, at)));
            }
        }
    }
}

/// Rows that keep their fraction of a pixel, while the ones above them leave,
/// can together end on another pixel than they would alone.
#[test]
fn what_touches_the_end_of_pinned_rows_still_does_when_rows_leave() {
    for footer in [false, true] {
        let gone = RwSignal::new(0u32);
        let first = gone.clone();
        let mut app = App::new(config(), move || {
            let first = first.clone();
            let rows = for_each(
                move || (first.get()..12).collect::<Vec<_>>(),
                |key| *key,
                |key| panel().height(px(10.0 + (key % 5) as f32 * 0.3)),
            );
            let rows = rows.column().shrink(0.0).pin_child(|| Some((0, 0.0)));
            let around = panel().column().shrink(0.0).child(rows);
            panel().column().child(if footer {
                around.child(panel().height(px(5.0)))
            } else {
                around
            })
        });
        for left in (2..=12).rev() {
            gone.set(12 - left);
            let _ = app.frame();
            let (around, inside) = (rects_at(&app, 1)[0], rects_at(&app, 2));
            let end = rects_at(&app, 3).last().expect("a row is left").y1;
            assert_eq!(inside[0].y1, end, "the column of {left} rows");
            let below = if footer { inside[1].y0 } else { around.y1 };
            assert_eq!(below, end, "below {left} rows, footer {footer}");
        }
    }
}
