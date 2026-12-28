//! Small marks the widgets draw as paths, in the text color of their node: a
//! check mark, chevrons, triangles and the symbols on the buttons of a window. A
//! stylesheet puts a shape of its own in their place with `mark-path`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::element::Element;
use smudge_core::geometry::{Point, Rect};
use smudge_core::paint::PaintOp;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::style::{MarkPath, WritingDirection};
use smudge_core::tree::Dirty;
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
    /// A chevron that points back, to where a line starts.
    Back,
    /// A chevron that points on, to where a line ends.
    Forward,
    /// The sheet of a calendar.
    Calendar,
    /// The face of a clock.
    Clock,
    /// The line of a minimize button.
    Minimize,
    /// The window of a maximize button.
    Maximize,
    /// The two windows of a restore button.
    Restore,
    /// The cross of a close button.
    Close,
    /// The magnifier of a search field.
    Search,
    /// The triangle of a closed section, which points to its opening side.
    Closed,
    /// The triangle of an open section, which points down.
    Opened,
    /// The triangle of a column that sorts up.
    Ascending,
    /// The triangle of a column that sorts down.
    Descending,
}

/// The mark drawn last, with what it was drawn for: the box, the stroke, whose
/// color a filled mark has too, and the shape of the stylesheet.
type Drawn = (Rect, Stroke, Option<Rc<MarkPath>>, PaintOp);

/// A small mark drawn as a stroked or filled path across its content box.
pub(crate) struct Mark {
    /// What the mark draws, or `None` for nothing.
    shape: Option<Shape>,
    /// What a paint for the same box, stroke and shape draws again.
    drawn: RefCell<Option<Drawn>>,
}

impl Widget for Mark {
    /// Draws the mark in the node's computed text color. A stroke has the
    /// width, the cap and the join of its style, and the `mark-path` of the
    /// style takes the place of the shape.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let Some(shape) = self.shape else {
            return;
        };
        let own = match shape {
            Shape::Check => 1.8,
            Shape::Minimize | Shape::Maximize | Shape::Restore | Shape::Close => 1.2,
            _ => 1.5,
        };
        let stroke = cx.style.paint.styled_stroke(
            Stroke::new(own, cx.text().color)
                .with_cap(LineCap::Round)
                .with_join(LineJoin::Round),
        );
        let mut area = cx.content;
        if matches!(shape, Shape::Closed | Shape::Back | Shape::Forward)
            && cx.writing_direction == WritingDirection::RightToLeft
        {
            (area.x0, area.x1) = (area.x1, area.x0);
        }
        let replaced = cx.style.paint.mark_path();
        let mut drawn = self.drawn.borrow_mut();
        if let Some((rect, line, path, op)) = &*drawn
            && *rect == area
            && *line == stroke
            && path.as_ref().map(Rc::as_ptr) == replaced.map(Rc::as_ptr)
        {
            out.push(op.clone());
            return;
        }
        let at = |x: f32, y: f32| Point {
            x: area.x0 + x * area.width(),
            y: area.y0 + y * area.height(),
        };
        let middle = at(0.5, 0.5);
        let line = |points: &[Point]| Path::polyline(points.iter().copied());
        let path = match shape {
            Shape::Check => line(&[at(0.15, 0.55), at(0.4, 0.78), at(0.85, 0.25)]),
            Shape::Down => line(&[at(0.2, 0.35), at(0.5, 0.65), at(0.8, 0.35)]),
            Shape::Up => line(&[at(0.2, 0.65), at(0.5, 0.35), at(0.8, 0.65)]),
            Shape::Back => line(&[at(0.65, 0.2), at(0.35, 0.5), at(0.65, 0.8)]),
            Shape::Forward => line(&[at(0.35, 0.2), at(0.65, 0.5), at(0.35, 0.8)]),
            Shape::Calendar => {
                let sheet = Path::polygon([at(0.1, 0.2), at(0.9, 0.2), at(0.9, 0.9), at(0.1, 0.9)]);
                let head = sheet.move_to(at(0.1, 0.45)).line_to(at(0.9, 0.45));
                let left = head.move_to(at(0.32, 0.05)).line_to(at(0.32, 0.2));
                left.move_to(at(0.68, 0.05)).line_to(at(0.68, 0.2))
            }
            Shape::Clock => {
                let face = (0..=24).map(|step| {
                    let turn = step as f32 * std::f32::consts::TAU / 24.0;
                    at(0.5 + 0.42 * turn.cos(), 0.5 + 0.42 * turn.sin())
                });
                let hands = Path::polyline(face).move_to(at(0.5, 0.25));
                hands.line_to(middle).line_to(at(0.68, 0.6))
            }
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
            Shape::Search => {
                let ring = (0..=16).map(|step| {
                    let turn =
                        std::f32::consts::FRAC_PI_4 + step as f32 * std::f32::consts::TAU / 16.0;
                    at(0.44 + 0.32 * turn.cos(), 0.44 + 0.32 * turn.sin())
                });
                Path::polyline(ring).line_to(at(0.9, 0.9))
            }
            Shape::Closed => {
                let ahead = if area.x1 < area.x0 { -1.0 } else { 1.0 };
                let back = area.x0 + ahead + (area.width() - ahead - ahead) * 0.2;
                Path::polygon([
                    Point {
                        x: back,
                        y: area.y0 + 1.0,
                    },
                    Point {
                        x: back,
                        y: area.y1 - 1.0,
                    },
                    Point {
                        x: area.x1 - ahead,
                        y: middle.y,
                    },
                ])
            }
            Shape::Opened => {
                let top = area.y0 + 1.0 + (area.height() - 2.0) * 0.2;
                Path::polygon([
                    Point {
                        x: area.x0 + 1.0,
                        y: top,
                    },
                    Point {
                        x: area.x1 - 1.0,
                        y: top,
                    },
                    Point {
                        x: middle.x,
                        y: area.y1 - 1.0,
                    },
                ])
            }
            Shape::Ascending | Shape::Descending => Path::polygon([
                Point {
                    x: area.x0 + 1.0,
                    y: middle.y,
                },
                Point {
                    x: area.x1 - 1.0,
                    y: middle.y,
                },
                Point {
                    x: middle.x,
                    y: if shape == Shape::Ascending {
                        area.y0 + 1.0
                    } else {
                        area.y1 - 1.0
                    },
                },
            ]),
        };
        let own = if matches!(
            shape,
            Shape::Closed | Shape::Opened | Shape::Ascending | Shape::Descending
        ) {
            PathPaint::filled(path, stroke.brush.clone())
        } else {
            PathPaint::stroked(path, stroke.clone())
        };
        let op = PaintOp::Path(Arc::new(cx.style.paint.styled_mark(area, own)));
        out.push(op.clone());
        *drawn = Some((area, stroke, replaced.cloned(), op));
    }
}

/// Builds a `mark` of the given shape.
pub(crate) fn mark(shape: Shape) -> Element<Mark> {
    Element::new(Mark {
        shape: Some(shape),
        drawn: RefCell::new(None),
    })
    .style_name("mark")
}

struct ShapeKey;

/// Builds a mark without a name that draws what `shape` returns.
#[track_caller]
pub(crate) fn mark_showing(shape: impl Fn() -> Option<Shape> + 'static) -> Element<Mark> {
    Element::new(Mark {
        shape: None,
        drawn: RefCell::new(None),
    })
    .bind(ShapeKey, shape, |mark, shape| {
        if mark.shape == shape {
            return Dirty::Clean;
        }
        mark.shape = shape;
        *mark.drawn.get_mut() = None;
        Dirty::Paint
    })
}
