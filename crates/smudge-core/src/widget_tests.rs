use std::cell::RefCell;

use crate::geometry::{Color, Corners, Rect};
use crate::paint::PaintOp;
use crate::style::{Edges, Style};
use crate::theme::{CornerRadii, Theme};
use crate::widget::{PaintCx, Panel, Widget};

/// The rectangle the tests paint into.
fn rect() -> Rect {
    Rect::new(0.0, 0.0, 40.0, 20.0)
}

/// Paints a panel with `style` and returns the operations it emitted.
fn paint(style: &Style) -> Vec<PaintOp> {
    let mut ops = Vec::new();
    Panel.paint(
        &PaintCx::synthetic(
            rect(),
            rect(),
            style,
            &Theme::light(),
            0.0,
            false,
            &RefCell::default(),
        ),
        &mut ops,
    );
    ops
}

#[test]
fn a_panel_paints_its_background_and_border() {
    let mut style = Style::default();
    style.paint.background = Some(Color::WHITE.into());
    style.paint.border_color = Some(Color::BLACK.into());
    style.paint.corner_radius = CornerRadii::all(4.0).into();
    style.layout.border_width = Edges::all(2.0).into();

    assert_eq!(
        paint(&style),
        vec![
            PaintOp::FillRect {
                rect: rect(),
                radius: Corners::all(4.0),
                brush: Color::WHITE.into(),
            },
            PaintOp::StrokeRect {
                rect: rect(),
                radius: Corners::all(4.0),
                width: 2.0,
                brush: Color::BLACK.into(),
            },
        ]
    );
}

#[test]
fn a_panel_without_paint_properties_paints_nothing() {
    assert!(paint(&Style::default()).is_empty());
}

#[test]
fn a_panel_border_with_different_sides_draws_each_side_at_its_width() {
    let mut style = Style::default();
    style.paint.border_color = Some(Color::BLACK.into());
    let widths = Edges {
        top: 1.0,
        right: 4.0,
        bottom: 2.0,
        left: 3.0,
    };
    style.layout.border_width = widths.into();

    assert_eq!(
        paint(&style),
        vec![PaintOp::StrokeSides {
            rect: rect(),
            radius: Corners::ZERO,
            widths,
            brush: Color::BLACK.into(),
        }]
    );
}

#[test]
fn a_panel_border_without_width_paints_nothing() {
    let mut style = Style::default();
    style.paint.border_color = Some(Color::BLACK.into());

    assert!(
        paint(&style).is_empty(),
        "a border color with no width is invisible"
    );
}
