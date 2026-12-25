//! Layout containers: the row, the column, the stack and the spacer.
//!
//! All four are [`Panel`]s, so they take every style builder the core
//! defines. The containers only decide the defaults: which way their children
//! flow, and for the stack, how its children are placed.

use smudge_core::element::Element;
use smudge_core::geometry::Rect;
use smudge_core::paint::PaintOp;
#[cfg(feature = "grid")]
use smudge_core::style::{Display, Track};
use smudge_core::style::{Edges, LayoutProps, Length};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};

/// Creates a container that lays its children out horizontally in writing order.
///
/// The gap between adjacent children starts at zero; [`Element::gap`] sets
/// it.
///
/// ```
/// use smudge_core::style::px;
/// use smudge_widgets::{button, row};
///
/// let bar = row()
///     .gap(smudge_core::geometry::Size {
///         width: 8.0,
///         height: 0.0,
///     })
///     .child(button("Undo"))
///     .child(button("Redo").padding(px(8.0)));
/// ```
#[track_caller]
pub fn row() -> Element<Panel> {
    panel().row()
}

/// Creates a container that lays its children out top to bottom.
///
/// The gap between adjacent children starts at zero; [`Element::gap`] sets
/// it.
#[track_caller]
pub fn column() -> Element<Panel> {
    panel().column()
}

/// Creates a container that lays its children out in the cells of a grid.
///
/// The arguments name the column tracks. Children flow into the cells in
/// writing order and then top to bottom. They wrap onto a row of their own
/// when the columns run out. A row that no [`Element::grid_rows`] template
/// names is as tall as its tallest child, and a child takes one cell unless
/// [`Element::column_span`] or [`Element::row_span`] widens it. The gap
/// between tracks starts at zero; [`Element::gap`] sets it.
///
/// It needs the `grid` cargo feature, which is on by default. An app that
/// turns the default features off names it.
///
/// ```
/// use smudge_core::style::Track;
/// use smudge_widgets::{button, grid};
///
/// let form = grid([Track::Px(90.0), Track::Px(160.0)])
///     .gap(smudge_core::geometry::Size {
///         width: 12.0,
///         height: 8.0,
///     })
///     .child(button("Cancel"))
///     .child(button("Save"));
/// ```
#[cfg(feature = "grid")]
#[track_caller]
pub fn grid(columns: impl IntoIterator<Item = Track>) -> Element<Panel> {
    panel()
        .display(Display::Grid)
        .grid_columns(columns.into_iter().collect::<Vec<Track>>())
}

/// Creates a container whose children overlap.
///
/// Every child added to the stack is taken out of the flow and stretched to
/// the stack's own bounds, so the children paint on top of each other in the
/// order they were added and the last one covers the ones below it. Because
/// the children do not take part in the flow, they do not size the stack: a
/// stack sizes itself through its own style, such as a fixed
/// [`Element::size`], or through children that stay in the flow.
///
/// A child that sets [`Element::inset`] keeps that whole inset and is placed by
/// it, for example in a corner of the stack. An edge it leaves `auto` stays so.
/// An inset from a stylesheet does not count, because the stack's own inset is
/// an inline style, which wins over it.
///
/// A later [`Element::style_children`] patch that sets appearance without
/// changing the position or insets keeps the stack's layout for every layer.
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::style::px;
/// use smudge_widgets::stack;
///
/// let layered = stack()
///     .size(smudge_core::geometry::Size {
///         width: 100.0,
///         height: 60.0,
///     })
///     .child(smudge_core::widget::panel().background(Color::WHITE))
///     .child(smudge_core::widget::panel().background(Color::BLACK));
/// ```
#[track_caller]
pub fn stack() -> Element<Panel> {
    panel().style_children(|style, patch| {
        let patch = patch.absolute();
        if style.layout.inset == LayoutProps::default().inset {
            patch.inset(Edges::all(Length::px(0.0)))
        } else {
            patch
        }
    })
}

/// A panel that reports its rectangle and its content box whenever layout
/// changes one of them, before anything paints.
pub(crate) struct Measured(Box<dyn Fn(Rect, Rect)>);

impl Widget for Measured {
    fn laid_out(&mut self, rect: Rect, content: Rect) {
        (self.0)(rect, content);
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// Creates a panel that passes its rectangle and its content box to `report`.
#[track_caller]
pub(crate) fn measured(report: impl Fn(Rect, Rect) + 'static) -> Element<Measured> {
    Element::new(Measured(Box::new(report)))
}

/// Creates an empty box that takes the leftover space on the main axis.
///
/// Between two children of a [`row`](crate::row) it pushes them apart; inside
/// a [`column`](crate::column) it fills the space below the content.
#[track_caller]
pub fn spacer() -> Element<Panel> {
    panel().grow(1.0)
}
