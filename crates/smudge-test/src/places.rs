//! Display lists with places, and the same lists without them.
//!
//! A renderer must draw both alike, whatever the scale and the scroll.

use std::sync::Arc;

use smudge_core::brush::Gradient;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayItem, DisplayList, PaintOp};
use smudge_core::path::{Path, PathPaint};
use smudge_core::style::Edges;
use smudge_core::transform::Affine;

/// Returns `list` with its places added to the rectangles and positions of
/// its items, so that no item opens a place.
///
/// # Panics
///
/// Panics on an item it does not know, which must be added here.
pub fn without_places(list: &DisplayList) -> DisplayList {
    let mut flat = DisplayList::new();
    let mut place = Point::default();
    let mut places = Vec::new();
    for item in list.items() {
        match item {
            DisplayItem::Op(op) => flat.push_op(moved(op, place)),
            DisplayItem::PushClip(rect) => flat.push_clip(rect.translated(place)),
            DisplayItem::PushRoundedClip { rect, radii } => {
                flat.push_rounded_clip(rect.translated(place), *radii);
            }
            DisplayItem::PopClip => flat.pop_clip(),
            DisplayItem::PushOffset(by) => flat.push_offset(*by),
            DisplayItem::PopOffset => flat.pop_offset(),
            DisplayItem::PushPlace(by) => {
                places.push(place);
                place.x += by.x;
                place.y += by.y;
            }
            DisplayItem::PopPlace => place = places.pop().unwrap_or_default(),
            DisplayItem::PushGroup(opacity) => flat.push_group(*opacity),
            DisplayItem::PopGroup => flat.pop_group(),
            DisplayItem::PushTransform(map) => {
                places.push(place);
                flat.push_transform(map.then(Affine::translation(place)));
                place = Point::default();
            }
            DisplayItem::PopTransform => {
                flat.pop_transform();
                place = places.pop().unwrap_or_default();
            }
            DisplayItem::PushFilter(filter) => flat.push_filter(*filter),
            DisplayItem::Backdrop(filter) => flat.push_backdrop(*filter),
            DisplayItem::PopFilter => flat.pop_filter(),
            item => panic!("no place is known for {item:?}"),
        }
    }
    flat.finish();
    flat
}

/// Returns `op` moved by `by`.
fn moved(op: &PaintOp, by: Point) -> PaintOp {
    let mut op = op.clone();
    match &mut op {
        PaintOp::FillRect { rect, .. }
        | PaintOp::Shadow { rect, .. }
        | PaintOp::StrokeRect { rect, .. }
        | PaintOp::StrokeSides { rect, .. }
        | PaintOp::Image { rect, .. }
        | PaintOp::External { rect, .. } => *rect = rect.translated(by),
        PaintOp::InnerShadow { rect, hole, .. } => {
            *rect = rect.translated(by);
            *hole = hole.translated(by);
        }
        PaintOp::Glyphs { origin, .. } => {
            origin.x += by.x;
            origin.y += by.y;
        }
        PaintOp::Path(paint) => {
            *paint = Arc::new(PathPaint::clone(paint).translated(by));
        }
        op => panic!("no place is known for {op:?}"),
    }
    op
}

/// Returns a column of rows scrolled by `scroll`, each at a place of its own
/// and with a scrolled column of the same kind inside it.
///
/// The rows hold a shadow, a border, `text`, a path with a gradient and an
/// image, in groups and in square and rounded clips.
pub fn placed_rows(text: &PaintOp, scroll: Point) -> DisplayList {
    let mut list = DisplayList::new();
    let back = Point {
        x: -scroll.x,
        y: -scroll.y,
    };
    list.push_offset(back);
    for (row, y) in [(0, 3.0), (1, 30.0), (2, 57.0)] {
        list.push_place(Point { x: 0.0, y });
        draw_row(&mut list, text, row, 60.0);
        list.push_clip(Rect::new(60.0, 2.0, 118.0, 25.0));
        list.push_offset(Point {
            x: 60.0,
            y: back.y / 3.0,
        });
        for y in [1.0, 15.0] {
            list.push_place(Point { x: 0.0, y });
            draw_row(&mut list, text, row + 1, 50.0);
            list.pop_place();
        }
        list.pop_offset();
        list.pop_clip();
        list.pop_place();
    }
    list.pop_offset();
    list.finish();
    list
}

/// Returns a black line over the fifth row of pixels, at `place` in a column
/// scrolled by as much, so every `place` must draw the same.
pub fn line_at(place: f32) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_offset(Point { x: 0.0, y: -place });
    list.push_place(Point { x: 0.0, y: place });
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(0.0, 5.0, 50.0, 6.0),
        radius: Corners::ZERO,
        brush: Color::BLACK.into(),
    });
    list.pop_place();
    list.pop_offset();
    list.finish();
    list
}

/// Draws the content of one row, from its own top.
fn draw_row(list: &mut DisplayList, text: &PaintOp, row: u8, width: f32) {
    let area = Rect::new(2.0, 1.0, width, 26.0);
    let radius = Corners::all(f32::from(row) * 3.0);
    list.push_op(PaintOp::Shadow {
        rect: area,
        radius: 4.0,
        blur: 6.0,
        color: Color::rgba(0, 0, 0, 120),
    });
    list.push_op(PaintOp::FillRect {
        rect: area,
        radius,
        brush: Color::rgba(40, 90, 200, 130).into(),
    });
    list.push_rounded_clip(Rect::new(3.0, 2.0, width - 1.0, 24.0), Corners::all(5.0));
    list.push_op(text.clone());
    list.push_group(0.5);
    list.push_op(PaintOp::Path(Arc::new(PathPaint::filled(
        Path::new()
            .move_to(Point { x: 30.5, y: 3.0 })
            .line_to(Point { x: 45.0, y: 21.0 })
            .line_to(Point { x: 24.0, y: 17.5 })
            .close(),
        Gradient::linear(Point { x: 26.0, y: 4.0 }, Point { x: 42.0, y: 20.0 })
            .with_stop(0.0, Color::rgb(200, 30, 90))
            .with_stop(1.0, Color::rgb(40, 160, 90)),
    ))));
    let pixels = [200, 30, 30, 255, 30, 200, 30, 255];
    let image = Image::from_straight_rgba(2, 1, pixels.to_vec()).expect("two pixels");
    list.push_op(PaintOp::Image {
        rect: Rect::new(6.0, 8.0, 20.0, 19.0),
        radius,
        image,
        tint: None,
    });
    list.pop_group();
    list.pop_clip();
    list.push_op(PaintOp::StrokeRect {
        rect: area,
        radius,
        width: 1.0,
        brush: Color::BLACK.into(),
    });
    list.push_op(PaintOp::StrokeSides {
        rect: area,
        radius: Corners::ZERO,
        widths: Edges {
            top: 0.0,
            right: 0.0,
            bottom: 1.0,
            left: 2.0,
        },
        brush: Color::rgb(20, 120, 60).into(),
    });
}
