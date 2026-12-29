//! Gradients in styles, from builders and stylesheets to the operations.

use smudge_core::brush::{BoxGradient, Brush, Extend, GradientShape};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Overflow, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, Theme};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::Harness;

const RED: Color = Color::rgb(255, 0, 0);
const GREEN: Color = Color::rgb(0, 200, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn mount(css: &str, root: impl FnOnce() -> Element<Panel> + 'static) -> Harness {
    let sheet = Stylesheet::parse("gradients.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let mut harness = Harness::new(100.0, 50.0, 1.0, root);
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness
}

fn ops(harness: &Harness) -> Vec<PaintOp> {
    let items = harness.list().items().iter();
    let ops = items.filter_map(|item| match item {
        DisplayItem::Op(op) => Some(op.clone()),
        _ => None,
    });
    ops.collect()
}

fn fills(harness: &Harness) -> Vec<Brush> {
    let ops = ops(harness).into_iter();
    let brushes = ops.filter_map(|op| match op {
        PaintOp::FillRect { brush, .. } => Some(brush),
        _ => None,
    });
    brushes.collect()
}

/// The colors of the only fill.
fn colors(harness: &Harness) -> Vec<Color> {
    let [brush] = &fills(harness)[..] else {
        panic!("one fill, not {:?}", ops(harness));
    };
    match brush {
        Brush::Solid(color) => vec![*color],
        _ => {
            let gradient = brush.gradient().expect("a gradient");
            gradient.stops().iter().map(|stop| stop.color).collect()
        }
    }
}

fn sized() -> Element<Panel> {
    panel().width(px(100.0)).height(px(50.0))
}

fn two() -> BoxGradient {
    BoxGradient::linear(90.0).with_color(RED).with_color(BLUE)
}

/// Fills its box with what its text is painted with.
struct Ink;

impl Widget for Ink {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Default::default(),
            brush: cx.text_brush(),
        });
    }
}

#[test]
fn a_background_and_a_border_span_the_box_of_their_node() {
    let css = ".box { background: linear-gradient(to right, red, blue 80%);
                      border: 2px solid repeating-linear-gradient(90deg, red, blue 10px); }";
    let harness = mount(css, || {
        panel()
            .padding(px(10.0))
            .child(panel().width(px(60.0)).height(px(20.0)).class("box"))
    });
    let [
        PaintOp::FillRect { rect, brush, .. },
        PaintOp::StrokeRect { brush: border, .. },
    ] = &ops(&harness)[..]
    else {
        panic!("a fill and a border, not {:?}", ops(&harness));
    };
    assert_eq!(*rect, Rect::new(10.0, 10.0, 70.0, 30.0));
    let shape = |brush: &Brush| {
        let gradient = brush.gradient().expect("a gradient");
        let GradientShape::Linear { start, end } = gradient.shape() else {
            panic!("a linear gradient");
        };
        (start.x.round(), end.x.round(), gradient.extend())
    };
    assert_eq!(shape(brush), (10.0, 70.0, Extend::Pad));
    assert_eq!(shape(border), (10.0, 20.0, Extend::Repeat));
}

#[test]
fn the_winner_paints_alone_whether_it_is_a_color_or_a_gradient() {
    let paints = [
        (
            ".box { background: linear-gradient(red, blue); }",
            vec![RED, BLUE],
        ),
        (
            ".box { background: linear-gradient(red, blue); } .box { background-color: rgb(0 200 0); }",
            vec![GREEN],
        ),
        (
            ".box { background: rgb(0 200 0); } .box { background: linear-gradient(red, blue); }",
            vec![RED, BLUE],
        ),
        (
            ":root { --a: red; --all: linear-gradient(var(--a), blue); } .box { background: var(--all); }",
            vec![RED, BLUE],
        ),
        (
            ".box { color: red; background: linear-gradient(currentColor, blue); }",
            vec![RED, BLUE],
        ),
        (
            ".box { background: linear-gradient(red, blue); } .box { background: initial; }",
            vec![],
        ),
    ];
    for (css, expected) in paints {
        let harness = mount(css, || sized().class("box"));
        if expected.is_empty() {
            assert!(fills(&harness).is_empty(), "{css}");
        } else {
            assert_eq!(colors(&harness), expected, "{css}");
        }
    }
    let harness = mount(".box { background: rgb(0 200 0); }", || {
        sized().class("box").background_gradient(two())
    });
    assert_eq!(colors(&harness), [RED, BLUE], "the builder wins");
}

#[test]
fn a_state_switches_between_a_gradient_and_a_color() {
    let mut harness = mount("", || {
        sized()
            .background(GREEN)
            .hover(|p| p.background_gradient(two()))
            .pressed(|p| p.background(BLUE))
    });
    let inside = Point { x: 5.0, y: 5.0 };
    assert_eq!(colors(&harness), [GREEN]);
    harness.move_to(inside);
    harness.frame();
    assert_eq!(colors(&harness), [RED, BLUE]);
    harness.button_down(inside);
    harness.frame();
    assert_eq!(colors(&harness), [BLUE]);
    harness.button_up(inside);
    harness.move_to(Point { x: -5.0, y: 5.0 });
    harness.frame();
    assert_eq!(colors(&harness), [GREEN]);
}

#[test]
fn a_signal_and_a_theme_change_a_gradient() {
    let (end, dark) = (RwSignal::new(BLUE), RwSignal::new(false));
    let (read, night) = (end.clone(), dark.clone());
    let mut harness = Harness::new(100.0, 50.0, 1.0, move || {
        sized().background_gradient(move || {
            let gradient = BoxGradient::linear(0.0).with_color(ColorToken::ACCENT);
            gradient.with_color(read.get())
        })
    });
    let schemes = [ColorScheme::Light, ColorScheme::Dark];
    let scheme = move || Some(schemes[usize::from(night.get())]);
    harness.app().bind_color_scheme(scheme);
    harness.frame();
    let accent = |theme: Theme| theme.color(ColorToken::ACCENT);
    let light = accent(Theme::light());
    assert_eq!(colors(&harness), [light, BLUE]);
    end.set(GREEN);
    assert!(!harness.frame().damage.is_empty());
    assert_eq!(colors(&harness), [light, GREEN]);
    dark.set(true);
    harness.frame();
    assert_eq!(colors(&harness), [accent(Theme::dark()), GREEN]);
}

#[test]
fn text_has_a_gradient_itself_and_its_descendants_the_first_color() {
    let ink = || Element::new(Ink).width(px(20.0)).height(px(20.0));
    let css = ".title { color: linear-gradient(90deg, transparent, red, blue); }";
    let harness = mount(css, move || {
        panel()
            .child(ink().class("title").padding(px(4.0)))
            .child(panel().class("title").child(ink()))
    });
    let [own, inherited] = &fills(&harness)[..] else {
        panic!("two fills");
    };
    let shape = own.gradient().expect("a gradient").shape();
    let GradientShape::Linear { start, end } = shape else {
        panic!("a linear gradient");
    };
    assert_eq!(
        (start.x.round(), end.x.round()),
        (4.0, 16.0),
        "the content box"
    );
    assert_eq!(*inherited, Brush::Solid(RED));
}

/// Scrolls a panel of rows with gradients by 8 logical pixels over `under` at a
/// scale, and returns how many pixels are drawn again when the others move.
fn drawn_after_a_scroll(scale: f32, under: BoxGradient) -> Option<u64> {
    let at = RwSignal::new(0.0);
    let read = at.clone();
    let mut harness = Harness::new(400.0, 500.0, scale, move || {
        let row = |index: u32| {
            let row = panel().height(px(20.0)).shrink(0.0).padding(px(3.0));
            row.child(
                panel()
                    .width(px(290.0))
                    .height(px(6.0 + (index % 8) as f32))
                    .background_gradient(two()),
            )
        };
        panel()
            .width(px(300.0))
            .height(px(400.0))
            .column()
            .overflow(Overflow::Scroll)
            .background_gradient(under)
            .scroll_offset(move || Point {
                x: 0.0,
                y: read.get(),
            })
            .children((0..40).map(row).collect::<Vec<_>>())
    });
    harness.frame();
    at.set(8.0);
    harness.frame();
    let moves = harness.list().moves()?;
    Some(moves.raster.iter().map(|rect| rect.area()).sum())
}

#[test]
fn a_gradient_moves_with_its_row_and_one_behind_the_rows_is_drawn_again() {
    let even = BoxGradient::linear(0.0).with_color(GREEN);
    let moved = drawn_after_a_scroll(1.0, even).expect("the rows move");
    assert!(moved < 30_000, "{moved} pixels");
    let still = drawn_after_a_scroll(1.0, two());
    assert!(
        still.is_none_or(|drawn| drawn >= 100_000),
        "{still:?} pixels"
    );
}

#[test]
fn a_gradient_is_drawn_again_where_its_places_are_rounded() {
    let even = BoxGradient::linear(0.0).with_color(GREEN);
    let drawn = drawn_after_a_scroll(1.25, even);
    assert!(
        drawn.is_none_or(|drawn| drawn >= 70_000),
        "{drawn:?} pixels"
    );
}

#[test]
fn only_a_gradient_of_opaque_colors_is_opaque() {
    let brush = |gradient: BoxGradient| {
        let area = Rect::new(0.0, 0.0, 9.0, 9.0);
        Brush::from(gradient.resolve(area, &Theme::light()))
    };
    assert!(brush(two()).is_opaque());
    assert!(!brush(two().with_color(Color::TRANSPARENT)).is_opaque());
    assert!(!brush(BoxGradient::linear(0.0)).is_opaque());
}
