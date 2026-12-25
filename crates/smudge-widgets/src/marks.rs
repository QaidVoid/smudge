//! Small marks the widgets draw as paths, in the text color of their node: a
//! check mark, chevrons and the symbols on the buttons of a window.

use std::cell::RefCell;
use std::sync::Arc;

use smudge_core::element::Element;
use smudge_core::geometry::{Point, Rect};
use smudge_core::paint::PaintOp;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::widget::{PaintCx, Widget};

/// The shape of a [`Mark`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A tick.
    Check,
    /// A chevron that points down.
    Down,
    /// A chevron that points up.
    Up,
    /// The line of a minimize button.
    Minimize,
    /// The window of a maximize button.
    Maximize,
    /// The two windows of a restore button.
    Restore,
    /// The cross of a close button.
    Close,
}

/// A small mark drawn as a stroked path across its content box.
pub(crate) struct Mark {
    /// What the mark draws.
    shape: Shape,
    /// The mark drawn last, with the box and the stroke it was drawn for,
    /// which a paint of the same box and stroke draws again.
    drawn: RefCell<Option<(Rect, Stroke, PaintOp)>>,
}

impl Widget for Mark {
    /// Strokes the mark in the node's computed text color, with the width,
    /// the cap and the join of its style.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let own = match self.shape {
            Shape::Check => 1.8,
            Shape::Down | Shape::Up => 1.5,
            _ => 1.2,
        };
        let stroke = cx.style.paint.styled_stroke(
            Stroke::new(own, cx.text().color)
                .with_cap(LineCap::Round)
                .with_join(LineJoin::Round),
        );
        let area = cx.content;
        let mut drawn = self.drawn.borrow_mut();
        if let Some((rect, line, op)) = &*drawn
            && *rect == area
            && *line == stroke
        {
            out.push(op.clone());
            return;
        }
        let at = |x: f32, y: f32| Point {
            x: area.x0 + x * area.width(),
            y: area.y0 + y * area.height(),
        };
        let line = |points: &[Point]| Path::polyline(points.iter().copied());
        let path = match self.shape {
            Shape::Check => line(&[at(0.15, 0.55), at(0.4, 0.78), at(0.85, 0.25)]),
            Shape::Down => line(&[at(0.2, 0.35), at(0.5, 0.65), at(0.8, 0.35)]),
            Shape::Up => line(&[at(0.2, 0.65), at(0.5, 0.35), at(0.8, 0.65)]),
            Shape::Minimize => line(&[at(0.15, 0.5), at(0.85, 0.5)]),
            Shape::Maximize => Path::polygon([
                at(0.15, 0.15),
                at(0.85, 0.15),
                at(0.85, 0.85),
                at(0.15, 0.85),
            ]),
            Shape::Restore => {
                let front = Path::polygon([
                    at(0.15, 0.35),
                    at(0.65, 0.35),
                    at(0.65, 0.85),
                    at(0.15, 0.85),
                ]);
                let behind = front.move_to(at(0.35, 0.15)).line_to(at(0.85, 0.15));
                behind.line_to(at(0.85, 0.65))
            }
            Shape::Close => {
                let falling = line(&[at(0.18, 0.18), at(0.82, 0.82)]);
                falling.move_to(at(0.82, 0.18)).line_to(at(0.18, 0.82))
            }
        };
        let op = PaintOp::Path(Arc::new(PathPaint::stroked(path, stroke.clone())));
        out.push(op.clone());
        *drawn = Some((area, stroke, op));
    }
}

/// Builds a `mark` of the given shape.
pub(crate) fn mark(shape: Shape) -> Element<Mark> {
    Element::new(Mark {
        shape,
        drawn: RefCell::new(None),
    })
    .style_name("mark")
}
