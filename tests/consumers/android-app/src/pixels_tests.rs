use super::*;

/// The layout is 86 wide, which is 225.75 of the 227 pixels.
const SURFACE: Surface = Surface {
    width: 227,
    height: 100,
    scale: 2.625,
    jagged: false,
    blurs: true,
};

#[test]
fn only_what_ends_with_the_layout_is_drawn_to_the_end_of_the_surface() {
    let fill = |right: f32| PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, right, 9.0),
        radius: Corners::ZERO,
        brush: Color::BLACK.into(),
    };
    let far = Point { x: 40.0, y: 0.0 };
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 86.0, 10.0));
    list.push_offset(far);
    list.push_op(fill(46.0));
    list.push_op(fill(226.0 / 2.625 - 40.0));
    list.pop_offset();
    list.pop_clip();
    list.finish();

    let ends = as_a_window_shows(&list, SURFACE);
    let ends = ends.items().iter().filter_map(|item| match item {
        DisplayItem::PushClip(rect) => Some(rect.x1),
        DisplayItem::Op(op) => Some(op.bounds().x1 + 40.0),
        _ => None,
    });
    let pixels: Vec<f32> = ends.map(|end| end * 2.625).collect();
    assert_eq!(pixels, [227.0, 227.0, 226.0]);
}
