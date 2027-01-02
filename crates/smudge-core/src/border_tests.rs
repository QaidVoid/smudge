use super::push_sides;
use crate::brush::Brush;
use crate::geometry::{Color, Corners, Rect};
use crate::paint::PaintOp;
use crate::style::Edges;

const RED: Color = Color::rgb(200, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 200);
const GLASS: Color = Color::rgba(0, 0, 200, 90);

fn drawn(widths: [f32; 4], colors: [Option<Color>; 4]) -> Vec<PaintOp> {
    let [top, right, bottom, left] = widths;
    let widths = Edges {
        top,
        right,
        bottom,
        left,
    };
    let [top, right, bottom, left] = colors.map(|color| color.map(Brush::from));
    let brushes = Edges {
        top,
        right,
        bottom,
        left,
    };
    let mut out = Vec::new();
    let rect = Rect::new(10.0, 10.0, 50.0, 40.0);
    push_sides(rect, Corners::all(8.0), widths, brushes, &mut out);
    out
}

fn kinds(ops: &[PaintOp]) -> String {
    let kind = |op: &PaintOp| match op {
        PaintOp::StrokeSides { .. } => 'w',
        PaintOp::Path(_) => 'p',
        _ => '?',
    };
    ops.iter().map(kind).collect()
}

#[test]
fn sides_of_one_color_are_one_shape() {
    let red = Some(RED);
    assert_eq!(kinds(&drawn([1.0; 4], [red; 4])), "w");
    let missing = [red, None, red, red];
    assert_eq!(kinds(&drawn([1.0, 0.0, 1.0, 1.0], missing)), "w");
    assert_eq!(
        kinds(&drawn([1.0; 4], missing)),
        "p",
        "three sides in a row"
    );
    let apart = [red, None, red, None];
    assert_eq!(kinds(&drawn([1.0; 4], apart)), "pp");
}

#[test]
fn an_opaque_border_lies_under_the_sides_that_differ() {
    let (red, blue) = (Some(RED), Some(BLUE));
    assert_eq!(kinds(&drawn([1.0; 4], [red, red, blue, red])), "wp");
    assert_eq!(kinds(&drawn([1.0; 4], [red, red, Some(GLASS), red])), "pp");
}

#[test]
fn a_side_without_a_width_a_color_or_any_alpha_draws_nothing() {
    let clear = Some(Color::TRANSPARENT);
    assert_eq!(drawn([1.0; 4], [None; 4]), []);
    assert_eq!(drawn([1.0; 4], [clear; 4]), []);
    assert_eq!(drawn([0.0, f32::NAN, -2.0, 0.0], [Some(RED); 4]), []);
    assert_eq!(
        kinds(&drawn([1.0; 4], [clear, None, Some(BLUE), clear])),
        "p"
    );
}

#[test]
fn no_side_leaves_the_box() {
    let rect = Rect::new(10.0, 10.0, 50.0, 40.0);
    for widths in [[1.0; 4], [30.0, 2.0, 30.0, 90.0], [6.0, 0.0, 9.0, 3.0]] {
        for side in 0..4 {
            let mut colors = [None; 4];
            colors[side] = Some(RED);
            for op in drawn(widths, colors) {
                let PaintOp::Path(path) = op else {
                    continue;
                };
                let bounds = path.bounds();
                let inside = bounds.x0 >= rect.x0 - 0.01
                    && bounds.y0 >= rect.y0 - 0.01
                    && bounds.x1 <= rect.x1 + 0.01
                    && bounds.y1 <= rect.y1 + 0.01;
                assert!(inside, "{widths:?} {side}: {bounds:?}");
            }
        }
    }
}
