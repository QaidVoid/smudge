//! Changes in boxes of a fixed size, which are laid out alone, against a fresh
//! mount: what shows, where everything lies and what a press reaches. Two window
//! buffers that take turns have to show the same as well.

use std::cell::RefCell;
use std::rc::Rc;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::app::FrameOutput;
use smudge_core::element::{ContainerAxis, Element, for_each};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{ExternalTable, PaintOp, PixelMove};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Direction, Edge, Edges, Length, Overflow, Shadow, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_cpu::XrgbRenderer;
use smudge_test::Harness;
use smudge_test::gradients::{brush, in_place_of};
use smudge_test::pieces::Pieces;
use smudge_text::{TextSystem, label};

const VIEW: (f32, f32) = (170.0, 150.0);

/// The texts of a label. Some are of the same size, so a change between them
/// needs no layout, and the long ones wrap in a narrow box.
const TEXTS: [&str; 5] = [
    "10",
    "18",
    "8181",
    "a longer one",
    "one that takes more room",
];

/// Rules that ask for the size of the container around a node.
const RULES: &str = "
    @container side (min-width: 40px) { .note { font-size: 11px; } }
    @container side (min-width: 70px) { .dot { width: 23px !important; } }
    @container side (max-width: 60px) { .box { padding-left: 7px; } }
    @container side (min-height: 25px) { .note { font-size: 19px; } }
    @container side (max-height: 35px) { .dot { height: 9px !important; } }";

/// What never changes about a node.
#[derive(Clone, Debug)]
struct Shape {
    /// The node it lies in, counted round and round through those before it.
    parent: usize,
    /// Whether both sides are fixed, so that the node is laid out alone.
    fixed: bool,
    absolute: bool,
    row: bool,
    /// Whether it moves its children by its scroll also while it does not scroll.
    /// Its bounds then have no end, which hides those of everything around it.
    loose: bool,
    border: f32,
    /// The edge of the scroll view around it that it stays at.
    sticky: Option<Edge>,
    /// The axes on which it keeps its size whatever is in it.
    container: Option<ContainerAxis>,
    drawing: Option<Place>,
}

/// Where the drawing of a node lies.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// With the content, which scrolls.
    Content,
    /// At one place, also while the content scrolls.
    Still,
}

/// One operation of a drawing.
#[derive(Clone, Copy, Debug)]
struct Mark {
    at: (f32, f32),
    side: f32,
    color: Color,
    is_round: bool,
}

const MARK: Mark = Mark {
    at: (4.0, 4.0),
    side: 6.0,
    color: Color::rgb(200, 30, 90),
    is_round: false,
};

/// How many operations a drawing has, of which the last two stay inside its
/// border.
const MARKS: usize = 5;

/// A widget that draws a fixed number of marks.
struct Drawing([Mark; MARKS]);

impl Mark {
    fn op(&self, origin: Point) -> PaintOp {
        let (x, y) = (origin.x + self.at.0, origin.y + self.at.1);
        let rect = Rect::new(x, y, x + self.side, y + self.side);
        let brush = brush(self.color, rect);
        if self.is_round {
            let (radius, width) = (Corners::all(3.0), 1.5);
            PaintOp::StrokeRect {
                rect,
                radius,
                width,
                brush,
            }
        } else {
            let radius = Corners::ZERO;
            PaintOp::FillRect {
                rect,
                radius,
                brush,
            }
        }
    }
}

impl Widget for Drawing {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let under = &self.0[..MARKS - 2];
        out.extend(under.iter().map(|mark| mark.op(cx.rect.origin())));
    }

    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let over = &self.0[MARKS - 2..];
        out.extend(over.iter().map(|mark| mark.op(cx.rect.origin())));
    }
}

struct MarksKey;

/// What the changes set.
#[derive(Clone, Debug)]
struct Look {
    width: f32,
    height: f32,
    overflow: Overflow,
    scroll: f32,
    hidden: bool,
    /// How far below the node its shadow lies, and how blurred it is.
    shadow: Option<(f32, f32)>,
    /// How far the node lies from what is before it, or from the corner of its
    /// parent when it is absolute.
    away: f32,
    text: usize,
    /// How many small boxes it has.
    dots: usize,
    opacity: f32,
    marks: [Mark; MARKS],
}

const PLAIN: Shape = Shape {
    parent: 0,
    fixed: false,
    absolute: false,
    row: false,
    loose: false,
    border: 0.0,
    sticky: None,
    container: None,
    drawing: None,
};

const STILL: Look = Look {
    width: 60.0,
    height: 20.0,
    overflow: Overflow::Visible,
    scroll: 0.0,
    hidden: false,
    shadow: None,
    away: 0.0,
    text: 0,
    dots: 0,
    opacity: 1.0,
    marks: [MARK; MARKS],
};

fn any_shape() -> impl Strategy<Value = Shape> {
    let flags = (
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.15),
        any::<bool>(),
        prop::bool::weighted(0.05),
    );
    let container = prop_oneof![
        6 => Just(None),
        2 => Just(Some(ContainerAxis::Inline)),
        1 => Just(Some(ContainerAxis::Block)),
        2 => Just(Some(ContainerAxis::Both)),
    ];
    let edge = prop_oneof![
        4 => Just(Edge::Top),
        2 => Just(Edge::Bottom),
        1 => Just(Edge::Start),
    ];
    let sticky = prop::option::weighted(0.35, edge);
    let drawing = prop_oneof![
        1 => Just(None),
        2 => Just(Some(Place::Content)),
        1 => Just(Some(Place::Still)),
    ];
    let kinds = (container, sticky, drawing);
    let shape = (any::<usize>(), flags, 0u8..3, kinds);
    shape.prop_map(
        |(parent, flags, border, (container, sticky, drawing))| Shape {
            parent,
            fixed: flags.0,
            absolute: flags.1,
            row: flags.2,
            loose: flags.3,
            border: f32::from(border),
            sticky,
            container,
            drawing,
        },
    )
}

fn any_overflow() -> impl Strategy<Value = Overflow> {
    prop_oneof![
        5 => Just(Overflow::Visible),
        1 => Just(Overflow::Clip),
        2 => Just(Overflow::Scroll),
    ]
}

fn any_shadow() -> impl Strategy<Value = Option<(f32, f32)>> {
    prop::option::weighted(0.4, (-60.0f32..60.0, 0.0f32..6.0))
}

/// Offsets, of which some are whole pixels at every scale.
fn any_scroll() -> impl Strategy<Value = f32> {
    prop_oneof![
        0.0f32..120.0,
        (0u8..30).prop_map(|step| f32::from(step) * 4.0)
    ]
}

fn any_mark() -> impl Strategy<Value = Mark> {
    let place = (-6.0f32..50.0, -6.0f32..40.0);
    let color = (any::<u8>(), prop_oneof![Just(255u8), Just(120)]);
    (place, 0.0f32..16.0, color, any::<bool>()).prop_map(|(at, side, (shade, alpha), is_round)| {
        Mark {
            at,
            side,
            color: Color::rgba(shade, 90, 255 - shade, alpha),
            is_round,
        }
    })
}

fn any_look() -> impl Strategy<Value = Look> {
    (
        (20.0f32..110.0, 12.0f32..60.0, any_overflow(), any_scroll()),
        (prop::bool::weighted(0.1), any_shadow(), -30.0f32..60.0),
        (
            0..TEXTS.len(),
            0usize..8,
            prop_oneof![4 => Just(1.0f32), 1 => Just(0.5), 1 => Just(0.0)],
            prop::array::uniform5(any_mark()),
        ),
    )
        .prop_map(
            |(sides, (hidden, shadow, away), (text, dots, opacity, marks))| Look {
                width: sides.0,
                height: sides.1,
                overflow: sides.2,
                scroll: sides.3,
                hidden,
                shadow,
                away,
                text,
                dots,
                opacity,
                marks,
            },
        )
}

#[derive(Clone, Debug)]
enum Change {
    Text(usize),
    Dots(usize),
    Shadow(Option<(f32, f32)>),
    Away(f32),
    Scroll(f32),
    Hidden(bool),
    Size(f32, f32),
    Overflow(Overflow),
    Opacity(f32),
    Mark(usize, Mark),
}

fn any_change() -> impl Strategy<Value = Change> {
    prop_oneof![
        4 => (0..TEXTS.len()).prop_map(Change::Text),
        5 => (0usize..8).prop_map(Change::Dots),
        3 => any_shadow().prop_map(Change::Shadow),
        3 => (-60.0f32..90.0).prop_map(Change::Away),
        5 => any_scroll().prop_map(Change::Scroll),
        8 => (0..MARKS, any_mark()).prop_map(|(at, mark)| Change::Mark(at, mark)),
        2 => any::<bool>().prop_map(Change::Hidden),
        1 => (20.0f32..110.0, 12.0f32..60.0).prop_map(|(width, height)| Change::Size(width, height)),
        1 => any_overflow().prop_map(Change::Overflow),
        1 => prop_oneof![Just(1.0f32), Just(0.5), Just(0.0)].prop_map(Change::Opacity),
    ]
}

/// Changes of how much room a text has beside the small boxes of its row.
fn crowding_change() -> impl Strategy<Value = Change> {
    prop_oneof![
        3 => (0usize..3).prop_map(Change::Dots),
        1 => (0..TEXTS.len()).prop_map(Change::Text),
        1 => (90.0f32..105.0).prop_map(|width| Change::Size(width, 20.0)),
    ]
}

/// Changes that leave the size of everything as it is, for the content of a view
/// that scrolls.
fn still_change() -> impl Strategy<Value = Change> {
    prop_oneof![
        8 => (0..MARKS, any_mark()).prop_map(|(at, mark)| Change::Mark(at, mark)),
        2 => (0usize..3).prop_map(Change::Text),
        1 => any_shadow().prop_map(Change::Shadow),
        1 => prop_oneof![Just(1.0f32), Just(0.5)].prop_map(Change::Opacity),
    ]
}

impl Change {
    fn apply(&self, look: &mut Look) {
        match *self {
            Change::Text(text) => look.text = text,
            Change::Dots(dots) => look.dots = dots,
            Change::Shadow(shadow) => look.shadow = shadow,
            Change::Away(away) => look.away = away,
            Change::Scroll(scroll) => look.scroll = scroll,
            Change::Hidden(hidden) => look.hidden = hidden,
            Change::Size(width, height) => (look.width, look.height) = (width, height),
            Change::Overflow(overflow) => look.overflow = overflow,
            Change::Opacity(opacity) => look.opacity = opacity,
            Change::Mark(at, mark) => look.marks[at] = mark,
        }
    }
}

/// The nodes that a press reached, by their place and that of a small box.
type Pressed = Rc<RefCell<Vec<(usize, Option<usize>)>>>;

struct Scene {
    harness: Harness,
    looks: Vec<RwSignal<Look>>,
    pressed: Pressed,
}

fn color(at: usize) -> Color {
    let channel = |by: usize| (50 + at * by % 190) as u8;
    Color::rgb(channel(67), channel(101), channel(43))
}

fn node(
    at: usize,
    shapes: &[Shape],
    looks: &[RwSignal<Look>],
    pressed: &Pressed,
) -> Element<Panel> {
    let shape = &shapes[at];
    let look = looks[at].clone();
    fn read<T: 'static>(
        look: &RwSignal<Look>,
        get: fn(&Look) -> T,
    ) -> impl Fn() -> T + Clone + 'static {
        let look = look.clone();
        move || look.with(get)
    }
    let (width, height) = (
        read(&look, |look| look.width),
        read(&look, |look| look.height),
    );
    let away = read(&look, |look| look.away);
    let loose = shape.loose;
    let scroll = read(&look, |look| (look.overflow, look.scroll));
    let scroll = move || {
        let (overflow, y) = scroll();
        let moves = loose || overflow == Overflow::Scroll;
        Point {
            x: 0.0,
            y: if moves { y } else { 0.0 },
        }
    };
    let log = Rc::clone(pressed);
    let mut node = panel()
        .class("box")
        .background(color(at))
        .border(shape.border)
        .border_color(Color::BLACK)
        .overflow(read(&look, |look| look.overflow))
        .scroll_offset(scroll)
        .hidden(read(&look, |look| look.hidden))
        .opacity(read(&look, |look| look.opacity))
        .shadows(read(&look, |look| {
            let shadow = |(y, blur)| Shadow::new(Point { x: 3.0, y }, blur, Color::rgb(20, 0, 60));
            look.shadow
                .into_iter()
                .map(shadow)
                .collect::<Rc<[Shadow]>>()
        }))
        .on_pointer_down(move |_| log.borrow_mut().push((at, None)));
    if let Some(gradient) = in_place_of(color(at)) {
        node = node
            .background_gradient(gradient.clone())
            .border_gradient(gradient);
    }
    if shape.fixed {
        node = node
            .width(move || px(width()))
            .height(move || px(height()))
            .shrink(0.0);
    }
    if let Some(edge) = shape.sticky {
        node = node.sticky(edge);
    }
    if let Some(axis) = shape.container {
        node = node.container("side", axis);
    }
    if shape.row {
        node = node.direction(Direction::Row);
    } else {
        node = node.direction(Direction::Column);
    }
    node = if shape.absolute {
        node.absolute().inset(move || Edges {
            top: px(away()),
            right: Length::Auto,
            bottom: Length::Auto,
            left: px(9.0),
        })
    } else {
        node.margin_edges(move || Edges {
            top: away(),
            ..Edges::all(1.0)
        })
    };
    let count = read(&look, |look| (0..look.dots).collect::<Vec<_>>());
    let log = Rc::clone(pressed);
    let dots = for_each(
        count,
        |dot| *dot,
        move |dot| {
            let log = Rc::clone(&log);
            panel()
                .class("dot")
                .width(px(14.0))
                .height(px(17.0))
                .shrink(0.0)
                .background(color(at + 17 * (dot + 1)))
                .on_pointer_down(move |_| log.borrow_mut().push((at, Some(dot))))
        },
    );
    let mut note = label(read(&look, |look| TEXTS[look.text].to_owned())).class("note");
    if let Some(gradient) = in_place_of(color(at + 1)) {
        note = note.text_gradient(gradient);
    }
    node = node.child(note).child(dots.column());
    if let Some(place) = shape.drawing {
        let marks = read(&look, |look| look.marks);
        let drawing = Element::new(Drawing([MARK; MARKS]))
            .bind(MarksKey, marks, |drawing, marks| {
                drawing.0 = marks;
                Dirty::Paint
            })
            .width(px(44.0))
            .height(px(34.0))
            .shrink(0.0)
            .border(2.0);
        node = node.child(match place {
            Place::Content => drawing,
            Place::Still => drawing.absolute().inset(Edges {
                top: px(3.0),
                right: Length::Auto,
                bottom: Length::Auto,
                left: px(12.0),
            }),
        });
    }
    for (child, shape) in shapes.iter().enumerate().skip(at + 1) {
        if shape.parent % child == at {
            node = node.child(self::node(child, shapes, looks, pressed));
        }
    }
    node
}

impl Scene {
    fn new(shapes: &[Shape], looks: Vec<Look>, scale: f32) -> Scene {
        TextSystem::bundled_only().install();
        let looks: Vec<_> = looks.into_iter().map(RwSignal::new).collect();
        let pressed = Pressed::default();
        let (shapes, shown, log) = (shapes.to_vec(), looks.clone(), Rc::clone(&pressed));
        let has_container = shapes.iter().any(|shape| shape.container.is_some());
        let mut harness = Harness::new(VIEW.0, VIEW.1, scale, move || {
            panel()
                .width(px(VIEW.0))
                .height(px(VIEW.1))
                .child(node(0, &shapes, &shown, &log))
        });
        if has_container {
            harness
                .app()
                .add_stylesheet(Stylesheet::parse("app.css", RULES));
        }
        Scene {
            harness,
            looks,
            pressed,
        }
    }

    /// What a press reaches at places all over the window.
    fn presses(&mut self) -> Vec<Vec<(usize, Option<usize>)>> {
        let places = (0..48).map(|at| Point {
            x: (at % 6) as f32 * 27.0 + 6.0,
            y: (at / 6) as f32 * 18.0 + 5.0,
        });
        places
            .map(|place| {
                self.harness.click(place);
                self.pressed.take()
            })
            .collect()
    }
}

/// What turns one frame into the next.
#[derive(Clone, Default)]
struct Step {
    damage: Vec<PixelRect>,
    copies: Vec<PixelMove>,
    raster: Vec<PixelRect>,
}

/// Window buffers that take turns, so that each one holds the frame before the
/// last. The first two draw the damage of both frames, and the others move
/// pixels where a frame allows it.
struct Buffers {
    renderer: XrgbRenderer,
    drawn: [Vec<u32>; 2],
    moved: [Vec<u32>; 2],
    whole: Vec<u32>,
    before: Option<Step>,
    turn: usize,
}

impl Buffers {
    fn new(harness: &mut Harness) -> Buffers {
        let (width, height) = harness.app().surface_size();
        let empty = vec![0; width as usize * height as usize];
        Buffers {
            renderer: XrgbRenderer::new(width, height),
            drawn: [empty.clone(), empty.clone()],
            moved: [empty.clone(), empty.clone()],
            whole: empty,
            before: None,
            turn: 0,
        }
    }

    /// Brings the next two buffers to the last frame of `harness` and compares
    /// them with a whole repaint.
    fn check(&mut self, harness: &Harness, damage: &[PixelRect], clear_color: Color, scale: f32) {
        let whole = [PixelRect {
            x: 0,
            y: 0,
            width: self.renderer.width(),
            height: self.renderer.height(),
        }];
        let externals = ExternalTable::default();
        let frame = |damage| FrameOutput {
            list: harness.list(),
            externals: &externals,
            damage,
            full: false,
            clear_color,
            scale,
        };
        self.renderer.render_into(&frame(&whole), &mut self.whole);
        let moves = harness.list().moves().filter(|_| !damage.is_empty());
        let step = Step {
            damage: damage.to_vec(),
            copies: moves.map_or(Vec::new(), |moves| moves.copies.clone()),
            raster: moves.map_or(damage, |moves| &moves.raster).to_vec(),
        };
        let (drawn, moved) = (&mut self.drawn[self.turn], &mut self.moved[self.turn]);
        if let Some(before) = self.before.replace(step.clone()) {
            let damage = [before.damage, step.damage].concat();
            self.renderer.render_into(&frame(&damage), drawn);
            let mut raster = [&before.raster[..], &step.raster].concat();
            for copy in &step.copies {
                let parts = before
                    .raster
                    .iter()
                    .filter_map(|drawn| drawn.intersect(copy.source));
                raster.extend(parts.map(|part| PixelRect {
                    x: part.x.wrapping_add_signed(copy.dx),
                    y: part.y.wrapping_add_signed(copy.dy),
                    ..part
                }));
            }
            let copies = [before.copies, step.copies].concat();
            self.renderer
                .render_into_copied(&frame(&raster), moved, &copies);
        } else {
            self.drawn.fill(self.whole.clone());
            self.moved.fill(self.whole.clone());
        }
        assert!(
            self.drawn[self.turn] == self.whole,
            "the drawn buffer is stale"
        );
        assert!(
            self.moved[self.turn] == self.whole,
            "the moved buffer is stale"
        );
        self.turn = 1 - self.turn;
    }
}

fn check(
    shapes: &[Shape],
    looks: Vec<Look>,
    frames: &[Vec<(usize, Change)>],
    scale: f32,
    has_pieces: bool,
) {
    let mut scene = Scene::new(shapes, looks, scale);
    let mut pieces = Pieces::default();
    if has_pieces {
        scene.harness.app().mark_pieces();
    }
    let report = scene.harness.frame();
    let mut buffers = Buffers::new(&mut scene.harness);
    buffers.check(&scene.harness, &report.damage, report.clear_color, scale);
    for changes in frames {
        for (at, change) in changes {
            scene.looks[at % shapes.len()].update(|look| change.apply(look));
        }
        let report = scene.harness.frame();
        pieces.check(scene.harness.list());
        buffers.check(&scene.harness, &report.damage, report.clear_color, scale);
        scene.harness.assert_matches_full_repaint();
        let looks = scene.looks.iter().map(|look| look.get()).collect();
        let mut fresh = Scene::new(shapes, looks, scale);
        fresh.harness.frame();
        assert_eq!(scene.harness.layout_dump(), fresh.harness.layout_dump());
        scene.harness.assert_matches(&fresh.harness);
        assert_eq!(scene.presses(), fresh.presses());
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/proptest-regressions/fixed_boxes.txt"
        )))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn changes_in_fixed_boxes_show_and_take_presses_as_in_a_fresh_mount(
        nodes in prop::collection::vec((any_shape(), any_look()), 2..8),
        frames in prop::collection::vec(
            prop::collection::vec((any::<usize>(), any_change()), 1..3),
            1..8,
        ),
        scale in prop_oneof![Just(1.0f32), Just(1.25), Just(2.0)],
        has_pieces in any::<bool>(),
    ) {
        let (shapes, looks): (Vec<_>, Vec<_>) = nodes.into_iter().unzip();
        check(&shapes, looks, &frames, scale, has_pieces);
    }

    #[test]
    fn drawings_that_change_while_they_scroll_show_as_in_a_fresh_mount(
        rows in prop::collection::vec((prop::array::uniform5(any_mark()), 0usize..4), 4..9),
        over in any::<bool>(),
        border in 0u8..3,
        frames in prop::collection::vec(
            (
                prop::option::weighted(0.8, 0u8..16),
                prop::collection::vec((any::<usize>(), still_change()), 0..4),
            ),
            2..9,
        ),
        scale in prop_oneof![Just(1.0f32), Just(1.25), Just(2.0)],
    ) {
        let view = Shape {
            fixed: true,
            drawing: over.then_some(Place::Still),
            border: f32::from(border),
            ..PLAIN
        };
        let row = Shape { fixed: true, drawing: Some(Place::Content), ..PLAIN };
        let mut shapes = vec![row; rows.len() + 1];
        shapes[0] = view;
        let mut looks = vec![Look {
            width: 160.0,
            height: 140.0,
            overflow: Overflow::Scroll,
            ..STILL
        }];
        looks.extend(rows.into_iter().map(|(marks, dots)| Look {
            width: 140.0,
            height: 40.0,
            marks,
            dots,
            ..STILL
        }));
        let frames: Vec<Vec<_>> = frames
            .into_iter()
            .map(|(scroll, mut changes)| {
                let scroll = scroll.map(|step| Change::Scroll(f32::from(step) * 4.0));
                changes.extend(scroll.map(|scroll| (0, scroll)));
                changes
            })
            .collect();
        check(&shapes, looks, &frames, scale, false);
    }

    #[test]
    fn a_text_in_a_crowded_row_breaks_into_the_lines_of_a_fresh_mount(
        looks in prop::collection::vec((90.0f32..105.0, 0..TEXTS.len(), 0usize..3), 1..4),
        fixed in any::<bool>(),
        frames in prop::collection::vec(
            prop::collection::vec((any::<usize>(), crowding_change()), 1..3),
            1..8,
        ),
        scale in prop_oneof![Just(1.0f32), Just(1.25), Just(2.0)],
    ) {
        let row = Shape { fixed, row: true, ..PLAIN };
        let looks: Vec<_> = looks
            .into_iter()
            .map(|(width, text, dots)| Look { width, text, dots, ..STILL })
            .collect();
        check(&vec![row; looks.len()], looks, &frames, scale, false);
    }
}

#[test]
fn content_that_grows_out_of_nested_fixed_boxes_shows_and_takes_presses() {
    let shape = |parent| Shape {
        parent,
        fixed: true,
        ..PLAIN
    };
    let look = STILL;
    let shapes = [shape(0), shape(0), shape(1)];
    let mut scene = Scene::new(&shapes, vec![look; 3], 1.0);
    scene.harness.frame();
    let low = Point { x: 10.0, y: 120.0 };
    scene.harness.click(low);
    assert!(scene.pressed.take().is_empty());
    let before = scene.harness.pixel(10, 120);
    scene.looks[2].update(|look| look.dots = 7);
    scene.harness.frame();
    assert_ne!(scene.harness.pixel(10, 120), before);
    scene.harness.click(low);
    assert!(matches!(scene.pressed.take()[..], [(2, Some(_)), ..]));
}
