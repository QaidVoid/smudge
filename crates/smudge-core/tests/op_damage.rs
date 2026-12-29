//! What a node that paints again repaints: only the operations that changed,
//! and every pixel that differs from a full repaint.

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::PaintOp;
use smudge_core::path::{Path, PathPaint};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_test::Harness;

/// One drawing at a place inside the node.
#[derive(Clone, Copy, Debug)]
struct Shape {
    kind: u8,
    at: (u8, u8),
    size: (u8, u8),
    shade: u8,
}

impl Shape {
    fn op(self, origin: Point) -> PaintOp {
        let (x, y) = (
            origin.x + f32::from(self.at.0) * 0.5,
            origin.y + f32::from(self.at.1) * 0.5,
        );
        let rect = Rect::new(
            x,
            y,
            x + f32::from(self.size.0) * 0.5,
            y + f32::from(self.size.1) * 0.5,
        );
        let color = Color::rgba(self.shade, 90, 255 - self.shade, 150);
        let radius = Corners::all(2.0);
        match self.kind {
            0 => PaintOp::FillRect {
                rect,
                radius,
                brush: color.into(),
            },
            1 => PaintOp::StrokeRect {
                rect,
                radius,
                width: 1.5,
                brush: color.into(),
            },
            2 => PaintOp::Shadow {
                rect,
                radius: 2.0,
                blur: 4.0,
                color,
            },
            _ => {
                let (x, y) = (rect.x1, rect.y1);
                let path = Path::polygon([rect.origin(), Point { x, y: rect.y0 }, Point { x, y }]);
                PaintOp::Path(PathPaint::filled(path, color).into())
            }
        }
    }
}

struct Drawing {
    under: Vec<Shape>,
    over: Vec<Shape>,
}

impl Widget for Drawing {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.extend(self.under.iter().map(|shape| shape.op(cx.rect.origin())));
    }

    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.extend(self.over.iter().map(|shape| shape.op(cx.rect.origin())));
    }
}

struct UnderKey;
struct OverKey;

#[derive(Clone)]
struct Knobs {
    under: RwSignal<Vec<Shape>>,
    over: RwSignal<Vec<Shape>>,
    left: RwSignal<f32>,
    radius: RwSignal<f32>,
    opacity: RwSignal<f32>,
    narrow: RwSignal<f32>,
    sibling: RwSignal<f32>,
}

impl Knobs {
    fn new() -> Knobs {
        Knobs {
            under: RwSignal::new(Vec::new()),
            over: RwSignal::new(Vec::new()),
            left: RwSignal::new(4.0),
            radius: RwSignal::new(0.0),
            opacity: RwSignal::new(1.0),
            narrow: RwSignal::new(60.0),
            sibling: RwSignal::new(2.0),
        }
    }
}

/// A drawing with a child in a clipping parent, over a background that shows
/// through.
fn harness(knobs: &Knobs, scale: f32) -> Harness {
    let knobs = knobs.clone();
    let mut harness = Harness::new(80.0, 60.0, scale, move || {
        let Knobs {
            under,
            over,
            left,
            radius,
            opacity,
            narrow,
            sibling,
        } = knobs;
        let drawing = Element::new(Drawing {
            under: Vec::new(),
            over: Vec::new(),
        })
        .bind(
            UnderKey,
            move || under.get(),
            |drawing, shapes| {
                drawing.under = shapes;
                Dirty::Paint
            },
        )
        .bind(
            OverKey,
            move || over.get(),
            |drawing, shapes| {
                drawing.over = shapes;
                Dirty::Paint
            },
        )
        .width(px(50.0))
        .height(px(40.0))
        .border(2.0)
        .clip(true)
        .corner_radius(move || radius.get().into())
        .opacity(move || opacity.get())
        .child(
            panel()
                .width(px(30.0))
                .height(px(12.0))
                .background(Color::rgb(30, 160, 60)),
        );
        panel()
            .background(Color::rgb(230, 220, 200))
            .padding_edges(move || smudge_core::style::Edges {
                left: left.get(),
                right: 0.0,
                top: 5.0,
                bottom: 0.0,
            })
            .child(
                panel()
                    .clip(true)
                    .width(move || px(narrow.get()))
                    .height(px(44.0))
                    .child(drawing),
            )
            .child(
                panel()
                    .width(px(3.0))
                    .height(move || px(sibling.get()))
                    .background(Color::rgb(20, 20, 90)),
            )
    });
    harness.settle();
    harness
}

fn shape() -> impl Strategy<Value = Shape> {
    let place = (0_u8..110, 0_u8..90);
    (0_u8..4, place, (0_u8..40, 0_u8..40), any::<u8>()).prop_map(|(kind, at, size, shade)| Shape {
        kind,
        at,
        size,
        shade,
    })
}

#[derive(Clone, Debug)]
enum Change {
    Edit(bool, prop::sample::Index, Shape),
    Insert(bool, prop::sample::Index, Shape),
    Remove(bool, prop::sample::Index),
    Move(bool, prop::sample::Index, (u8, u8)),
    Left(u8),
    Radius(u8),
    Opacity(u8),
    Narrow(u8),
    Sibling(u8),
}

fn change() -> impl Strategy<Value = Change> {
    let at = || (any::<bool>(), any::<prop::sample::Index>());
    prop_oneof![
        4 => (at(), shape()).prop_map(|((over, at), shape)| Change::Edit(over, at, shape)),
        2 => (at(), shape()).prop_map(|((over, at), shape)| Change::Insert(over, at, shape)),
        1 => at().prop_map(|(over, at)| Change::Remove(over, at)),
        6 => (at(), (0_u8..110, 0_u8..90)).prop_map(|((over, at), to)| Change::Move(over, at, to)),
        1 => (0_u8..12).prop_map(Change::Left),
        1 => (0_u8..12).prop_map(Change::Radius),
        1 => (0_u8..=4).prop_map(Change::Opacity),
        1 => (10_u8..60).prop_map(Change::Narrow),
        2 => (0_u8..10).prop_map(Change::Sibling),
    ]
}

fn apply(knobs: &Knobs, change: &Change) {
    let list = |over: bool| if over { &knobs.over } else { &knobs.under };
    match change {
        Change::Edit(over, at, shape) => list(*over).update(|shapes| {
            if !shapes.is_empty() {
                let at = at.index(shapes.len());
                shapes[at] = *shape;
            }
        }),
        Change::Insert(over, at, shape) => list(*over).update(|shapes| {
            shapes.insert(at.index(shapes.len() + 1), *shape);
        }),
        Change::Remove(over, at) => list(*over).update(|shapes| {
            if !shapes.is_empty() {
                shapes.remove(at.index(shapes.len()));
            }
        }),
        Change::Move(over, at, to) => list(*over).update(|shapes| {
            if !shapes.is_empty() {
                let at = at.index(shapes.len());
                shapes[at].at = *to;
            }
        }),
        Change::Left(to) => knobs.left.set(f32::from(*to) * 0.5),
        Change::Radius(to) => knobs.radius.set(f32::from(*to)),
        Change::Opacity(to) => knobs.opacity.set(f32::from(*to) * 0.25),
        Change::Narrow(to) => knobs.narrow.set(f32::from(*to)),
        Change::Sibling(to) => knobs.sibling.set(f32::from(*to)),
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    /// Whatever changes about a drawing and the node around it, the damaged
    /// repaint is the full one.
    #[test]
    fn changed_operations_repaint_as_a_whole_frame_does(
        start in prop::collection::vec(shape(), 0..6),
        inside in prop::collection::vec(shape(), 0..4),
        scale in prop::sample::select(vec![1.0_f32, 1.25, 2.0]),
        steps in prop::collection::vec(prop::collection::vec(change(), 1..3), 1..10),
    ) {
        let knobs = Knobs::new();
        knobs.under.set(start);
        knobs.over.set(inside);
        let mut harness = harness(&knobs, scale);
        for step in &steps {
            for change in step {
                apply(&knobs, change);
            }
            harness.frame();
            harness.assert_matches_full_repaint();
        }
    }
}

fn dot(at: (u8, u8), shade: u8) -> Shape {
    Shape {
        kind: 0,
        at,
        size: (8, 8),
        shade,
    }
}

const fn square(x: u32, y: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width: 16,
        height: 16,
    }
}

#[test]
fn a_mark_that_moves_damages_where_it_was_and_where_it_is() {
    let knobs = Knobs::new();
    knobs.under.set(vec![dot((8, 40), 10), dot((60, 60), 200)]);
    let mut harness = harness(&knobs, 4.0);
    knobs.under.update(|shapes| shapes[0].at = (76, 40));
    let report = harness.frame();
    assert_eq!(report.damage, [square(32, 100), square(168, 100)]);
    harness.assert_matches_full_repaint();
}

#[test]
fn rounder_corners_repaint_what_they_cut_off_in_a_frame_with_a_layout() {
    let knobs = Knobs::new();
    knobs.over.set(vec![Shape {
        kind: 0,
        at: (0, 0),
        size: (100, 80),
        shade: 40,
    }]);
    let mut harness = harness(&knobs, 1.0);
    knobs.radius.set(14.0);
    knobs.sibling.set(8.0);
    let report = harness.frame();
    assert!(report.layout_ran);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_change_inside_the_border_damages_nothing_of_the_border() {
    let knobs = Knobs::new();
    let shape = |shade| Shape {
        kind: 0,
        at: (0, 0),
        size: (40, 40),
        shade,
    };
    knobs.over.set(vec![shape(40), dot((60, 60), 200)]);
    let mut harness = harness(&knobs, 1.0);
    knobs.over.update(|shapes| shapes[0] = shape(90));
    let report = harness.frame();
    let cut = PixelRect {
        x: 6,
        y: 7,
        width: 18,
        height: 18,
    };
    assert_eq!(report.damage, [cut]);
}

#[test]
fn a_repaint_that_draws_the_same_damages_nothing() {
    let knobs = Knobs::new();
    knobs.under.set(vec![dot((8, 40), 10)]);
    knobs.over.set(vec![dot((60, 60), 200)]);
    let mut harness = harness(&knobs, 1.0);
    knobs.under.update(|_| ());
    let report = harness.frame();
    assert_eq!(report.nodes_painted, 1);
    assert_eq!(report.damage, []);
}

#[test]
fn an_operation_more_repaints_the_whole_drawing() {
    let knobs = Knobs::new();
    knobs.under.set(vec![dot((8, 40), 10), dot((60, 60), 200)]);
    let mut harness = harness(&knobs, 1.0);
    knobs
        .under
        .update(|shapes| shapes.insert(0, dot((8, 60), 90)));
    let report = harness.frame();
    let whole = PixelRect {
        x: 8,
        y: 25,
        width: 30,
        height: 14,
    };
    assert_eq!(report.damage, [whole]);
}
