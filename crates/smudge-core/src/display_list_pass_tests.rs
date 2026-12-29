//! Tests of the extents that let the list and the pointer pass a subtree by.

use std::rc::Rc;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

use super::*;
use crate::app::{App, AppConfig, RepaintMode};
use crate::element::{Element, for_each};
use crate::geometry::{Color, Size};
use crate::paint::DisplayItem;
use crate::reactive::{RwSignal, prelude::*};
use crate::style::{Edges, Length, Shadow, px};
use crate::widget::{Panel, panel};

const EVERYWHERE: Rect = Rect::new(
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
    f32::INFINITY,
    f32::INFINITY,
);

#[derive(Clone, Copy, Debug)]
struct Row {
    key: u8,
    height: f32,
    shadow: f32,
    out: f32,
    clips: bool,
    hidden: bool,
    /// Whether both sides are fixed, so that the row is laid out alone.
    fixed: bool,
    /// The height of its content.
    content: f32,
}

fn any_row() -> impl Strategy<Value = Row> {
    let shape = (0u8..8, 0.0f32..90.0, 0.0f32..60.0, -150.0f32..150.0);
    let flags = (any::<bool>(), any::<bool>(), any::<bool>());
    (shape, flags, 0.0f32..150.0).prop_map(
        |((key, height, shadow, out), (clips, hidden, fixed), content)| Row {
            key,
            height,
            shadow,
            out,
            clips,
            hidden,
            fixed,
            content,
        },
    )
}

#[derive(Clone, Debug)]
enum Change {
    Rows(Vec<Row>),
    Shadow(usize, f32),
    Content(usize, f32),
    Clips(usize, bool),
    Outer(f32),
    Inner(f32),
    Frame,
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        prop::collection::vec(any_row(), 0..8).prop_map(|mut rows| {
            let mut seen = Vec::new();
            rows.retain(|row| {
                !seen.contains(&row.key) && {
                    seen.push(row.key);
                    true
                }
            });
            Change::Rows(rows)
        }),
        (0usize..8, 0.0f32..90.0).prop_map(|(at, to)| Change::Shadow(at, to)),
        (0usize..8, 0.0f32..150.0).prop_map(|(at, to)| Change::Content(at, to)),
        (0usize..8, any::<bool>()).prop_map(|(at, to)| Change::Clips(at, to)),
        (0.0f32..400.0).prop_map(Change::Outer),
        (0.0f32..400.0).prop_map(Change::Inner),
        Just(Change::Frame),
    ]
}

#[derive(Clone)]
struct Knobs {
    rows: RwSignal<Vec<Row>>,
    outer: RwSignal<f32>,
    inner: RwSignal<f32>,
}

impl Knobs {
    fn new(rows: Vec<Row>) -> Knobs {
        Knobs {
            rows: RwSignal::new(rows),
            outer: RwSignal::new(0.0),
            inner: RwSignal::new(0.0),
        }
    }
}

fn inset(top: f32, left: f32) -> Edges<Length> {
    Edges {
        top: px(top),
        right: Length::Auto,
        bottom: Length::Auto,
        left: px(left),
    }
}

/// A row with a transparent box that may lie far outside of it.
fn row(key: u8, rows: &RwSignal<Vec<Row>>) -> Element<Panel> {
    let read = |get: fn(&Row) -> f32| {
        let rows = rows.clone();
        move || {
            let rows = rows.get();
            rows.iter().find(|row| row.key == key).map_or(0.0, get)
        }
    };
    let height = read(|row| row.height);
    let shadow = read(|row| row.shadow);
    let out = read(|row| row.out);
    let clips = read(|row| f32::from(u8::from(row.clips)));
    let hidden = read(|row| f32::from(u8::from(row.hidden)));
    let fixed = read(|row| f32::from(u8::from(row.fixed)));
    let content = read(|row| row.content);
    panel()
        .width(move || [Length::Auto, px(60.0)][fixed() as usize])
        .height(move || px(height()))
        .shrink(0.0)
        .background(Color::rgb(key, 0, 0))
        .hidden(move || hidden() > 0.0)
        .overflow(move || [Overflow::Visible, Overflow::Clip][clips() as usize])
        .shadows(move || {
            let offset = Point {
                x: 0.0,
                y: shadow(),
            };
            Rc::<[Shadow]>::from([Shadow::new(offset, 2.0, Color::BLACK)])
        })
        .child(
            panel()
                .width(px(25.0))
                .height(move || px(content()))
                .shrink(0.0),
        )
        .child(
            panel()
                .absolute()
                .inset(move || inset(out(), 5.0))
                .width(px(15.0))
                .height(px(15.0)),
        )
}

fn scroller(offset: &RwSignal<f32>, height: f32) -> Element<Panel> {
    let offset = offset.clone();
    panel()
        .width(px(90.0))
        .height(px(height))
        .shrink(0.0)
        .overflow(Overflow::Scroll)
        .scroll_offset(move || Point {
            x: 0.0,
            y: offset.get(),
        })
}

fn mount(knobs: &Knobs) -> App {
    let config = AppConfig {
        viewport: Size::new(100.0, 200.0),
        scale: 1.25,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let Knobs { rows, outer, inner } = knobs.clone();
    App::new(config, move || {
        let keys = rows.clone();
        let list = for_each(
            move || keys.get(),
            |row| row.key,
            move |of| row(of.key, &rows),
        );
        let column = panel()
            .column()
            .width(px(80.0))
            .shrink(0.0)
            .child(list.column());
        panel().child(
            scroller(&outer, 180.0).child(
                panel()
                    .column()
                    .shrink(0.0)
                    .child(panel().height(px(90.0)).shrink(0.0))
                    .child(scroller(&inner, 150.0).child(column))
                    .child(panel().height(px(300.0)).shrink(0.0)),
            ),
        )
    })
}

/// Returns what the pointer finds at some places of the window.
fn hits(tree: &WidgetTree) -> Vec<Option<WidgetId>> {
    let root = tree.root.expect("the app has a root");
    let places = (0..40).map(|at| Point {
        x: 10.0 + (at % 2) as f32 * 40.0,
        y: at as f32 * 5.0,
    });
    places
        .map(|at| tree.hit::<false, false, false>(root, at, false, None, None))
        .collect()
}

fn check_hits(tree: &WidgetTree) -> Result<(), TestCaseError> {
    let found = hits(tree);
    let kept: Vec<_> = tree
        .nodes
        .iter()
        .map(|(id, node)| (id, node.extent.replace(EVERYWHERE)))
        .collect();
    let all = hits(tree);
    for (id, extent) in kept {
        tree.nodes[id].extent.set(extent);
    }
    prop_assert_eq!(found, all);
    Ok(())
}

fn check_extents(tree: &WidgetTree) -> Result<(), TestCaseError> {
    let kept: Vec<_> = tree
        .nodes
        .iter()
        .map(|(id, node)| (id, node.extent.replace(UNKNOWN)))
        .collect();
    for &(id, extent) in kept.iter().filter(|(_, extent)| !extent.x0.is_nan()) {
        let fresh = tree.extent(id);
        prop_assert_eq!(
            around(extent, fresh),
            extent,
            "{:?} grew to {:?}",
            id,
            fresh
        );
    }
    for (id, extent) in kept {
        tree.nodes[id].extent.set(extent);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    /// What is kept of an extent covers what the subtree is now, and passing
    /// subtrees by does not change what the pointer finds.
    #[test]
    fn kept_extents_cover_their_subtrees(first in prop::collection::vec(any_row(), 1..2), changes in prop::collection::vec(change(), 1..24)) {
        let knobs = Knobs::new(first);
        let mut app = mount(&knobs);
        app.frame();
        for change in changes {
            match change {
                Change::Rows(rows) => knobs.rows.set(rows),
                Change::Shadow(at, to) => knobs.rows.update(|rows| {
                    if let Some(row) = rows.get_mut(at) {
                        row.shadow = to;
                    }
                }),
                Change::Content(at, to) => knobs.rows.update(|rows| {
                    if let Some(row) = rows.get_mut(at) {
                        row.content = to;
                    }
                }),
                Change::Clips(at, to) => knobs.rows.update(|rows| {
                    if let Some(row) = rows.get_mut(at) {
                        row.clips = to;
                    }
                }),
                Change::Outer(to) => knobs.outer.set(to),
                Change::Inner(to) => knobs.inner.set(to),
                Change::Frame => {
                    app.frame();
                    check_extents(app.tree())?;
                }
            }
            check_hits(app.tree())?;
        }
    }
}

fn rows(count: u8, shape: Row) -> Vec<Row> {
    (0..count).map(|key| Row { key, ..shape }).collect()
}

const PLAIN: Row = Row {
    key: 0,
    height: 50.0,
    shadow: 0.0,
    out: 0.0,
    clips: false,
    hidden: false,
    fixed: false,
    content: 0.0,
};

/// Returns the rows that the next list draws.
fn drawn(app: &mut App) -> Vec<u8> {
    let items = app.frame().list.items().iter();
    items
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                brush: crate::brush::Brush::Solid(color),
                ..
            }) => Some(color.r),
            _ => None,
        })
        .collect()
}

#[test]
fn the_list_holds_the_rows_near_the_view_and_follows_the_scroll() {
    let knobs = Knobs::new(rows(40, PLAIN));
    let mut app = mount(&knobs);
    assert_eq!(drawn(&mut app), [0, 1]);
    knobs.inner.set(1000.0);
    assert_eq!(drawn(&mut app), [19, 20, 21]);
    knobs.outer.set(300.0);
    assert!(drawn(&mut app).is_empty(), "the inner view is out of sight");
}

#[test]
fn a_box_far_outside_its_row_draws_and_takes_the_pointer_without_it() {
    let far = Row {
        out: -100.0,
        ..PLAIN
    };
    let knobs = Knobs::new(rows(9, far));
    let mut app = mount(&knobs);
    app.frame();
    let tree = app.tree();
    let root = tree.root.expect("the app has a root");
    let at = Point { x: 10.0, y: 95.0 };
    let hit = tree.hit::<false, false, false>(root, at, false, None, None);
    let hit = hit.expect("something is there");
    assert_eq!(tree.nodes[hit].rect.height(), 15.0, "the transparent box");
    let parent = tree.nodes[hit].parent.expect("it is in a row");
    let below = tree.nodes[parent].rect.y0 > 180.0;
    assert!(below, "whose own box is below the view");
}

#[test]
fn a_box_shows_out_of_its_row_once_the_row_clips_no_more() {
    let far = Row {
        out: -40.0,
        clips: true,
        ..PLAIN
    };
    let knobs = Knobs::new(rows(3, far));
    let mut app = mount(&knobs);
    app.frame();
    let at = Point { x: 10.0, y: 105.0 };
    let find = |app: &App| {
        let tree = app.tree();
        let root = tree.root.expect("the app has a root");
        tree.hit::<false, false, false>(root, at, false, None, None)
            .map(|id| tree.nodes[id].rect.height())
    };
    assert_ne!(find(&app), Some(15.0));
    knobs.rows.update(|rows| rows[1].clips = false);
    app.frame();
    assert_eq!(find(&app), Some(15.0));
}

#[test]
fn a_row_that_grows_out_of_sight_shows_when_it_reaches_the_view() {
    let knobs = Knobs::new(rows(3, PLAIN));
    let mut app = mount(&knobs);
    app.frame();
    knobs.inner.set(400.0);
    knobs
        .rows
        .update(|rows| rows.extend((3..20).map(|key| Row { key, ..PLAIN })));
    drawn(&mut app);
    let before = drawn(&mut app);
    knobs.rows.update(|rows| rows[0].height = 450.0);
    let after = drawn(&mut app);
    assert!(!before.contains(&0));
    assert!(after.contains(&0), "{after:?}");
}
