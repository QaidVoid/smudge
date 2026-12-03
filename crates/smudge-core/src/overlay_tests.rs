use crate::geometry::{Point, Rect, Size};

use super::Placement;
use crate::style::WritingDirection;

const LTR: WritingDirection = WritingDirection::LeftToRight;
const RTL: WritingDirection = WritingDirection::RightToLeft;

/// The window the placements are computed in.
const WINDOW: Size = Size {
    width: 200.0,
    height: 100.0,
};

/// An overlay's size.
const POPUP: Size = Size {
    width: 60.0,
    height: 40.0,
};

#[test]
fn below_opens_under_the_node_and_flips_above_without_room() {
    let high = Rect::new(10.0, 10.0, 50.0, 30.0);
    assert_eq!(
        Placement::Below.place(high, POPUP, WINDOW, LTR),
        Point { x: 10.0, y: 30.0 }
    );
    let low = Rect::new(10.0, 70.0, 50.0, 90.0);
    assert_eq!(
        Placement::Below.place(low, POPUP, WINDOW, LTR),
        Point { x: 10.0, y: 30.0 },
        "above the node"
    );
}

#[test]
fn after_opens_right_of_the_node_and_flips_left_at_the_edge() {
    let left = Rect::new(10.0, 10.0, 50.0, 30.0);
    assert_eq!(
        Placement::After.place(left, POPUP, WINDOW, LTR),
        Point { x: 50.0, y: 10.0 }
    );
    let right = Rect::new(120.0, 10.0, 160.0, 30.0);
    assert_eq!(
        Placement::After.place(right, POPUP, WINDOW, LTR),
        Point { x: 60.0, y: 10.0 }
    );
}

#[test]
fn a_point_opens_down_and_right_and_turns_where_the_window_ends() {
    let node = Rect::new(0.0, 0.0, 200.0, 100.0);
    assert_eq!(
        Placement::At(Point { x: 20.0, y: 20.0 }).place(node, POPUP, WINDOW, LTR),
        Point { x: 20.0, y: 20.0 }
    );
    assert_eq!(
        Placement::At(Point { x: 180.0, y: 90.0 }).place(node, POPUP, WINDOW, LTR),
        Point { x: 120.0, y: 50.0 },
        "up and to the left of the point"
    );
}

#[test]
fn an_overlay_shifts_along_to_stay_inside_the_window() {
    let wide = Size {
        width: 120.0,
        height: 40.0,
    };
    let node = Rect::new(150.0, 10.0, 190.0, 30.0);
    assert_eq!(
        Placement::Below.place(node, wide, WINDOW, LTR),
        Point { x: 80.0, y: 30.0 }
    );
    let tall = Size {
        width: 60.0,
        height: 140.0,
    };
    assert_eq!(
        Placement::Below.place(node, tall, WINDOW, LTR).y,
        0.0,
        "an overlay taller than the window starts at its top"
    );
}

#[test]
fn below_end_aligns_the_end_edges_in_both_directions() {
    let node = Rect::new(100.0, 10.0, 140.0, 30.0);
    assert_eq!(
        Placement::BelowEnd.place(node, POPUP, WINDOW, LTR),
        Point { x: 80.0, y: 30.0 },
        "right edges meet left to right"
    );
    assert_eq!(
        Placement::BelowEnd.place(node, POPUP, WINDOW, RTL),
        Point { x: 100.0, y: 30.0 },
        "left edges meet right to left"
    );
}

#[test]
fn above_end_aligns_the_end_edges_in_both_directions() {
    let node = Rect::new(100.0, 60.0, 140.0, 80.0);
    assert_eq!(
        Placement::AboveEnd.place(node, POPUP, WINDOW, LTR),
        Point { x: 80.0, y: 20.0 }
    );
    assert_eq!(
        Placement::AboveEnd.place(node, POPUP, WINDOW, RTL),
        Point { x: 100.0, y: 20.0 }
    );
}

#[test]
fn end_placements_flip_at_the_bottom_and_top_edges() {
    let low = Rect::new(100.0, 70.0, 140.0, 90.0);
    let high = Rect::new(100.0, 10.0, 140.0, 30.0);
    for direction in [LTR, RTL] {
        assert_eq!(
            Placement::BelowEnd.place(low, POPUP, WINDOW, direction).y,
            30.0,
            "no room below opens above"
        );
        assert_eq!(
            Placement::AboveEnd.place(high, POPUP, WINDOW, direction).y,
            30.0,
            "no room above opens below"
        );
    }
}

#[test]
fn end_placements_slide_inside_the_left_and_right_edges() {
    let left = Rect::new(0.0, 10.0, 30.0, 30.0);
    let right = Rect::new(170.0, 60.0, 200.0, 80.0);
    for placement in [Placement::BelowEnd, Placement::AboveEnd] {
        assert_eq!(
            placement.place(left, POPUP, WINDOW, LTR).x,
            0.0,
            "a left-to-right menu at the left edge slides right"
        );
        assert_eq!(
            placement.place(right, POPUP, WINDOW, RTL).x,
            140.0,
            "a right-to-left menu at the right edge slides left"
        );
        assert_eq!(placement.place(right, POPUP, WINDOW, LTR).x, 140.0);
        assert_eq!(placement.place(left, POPUP, WINDOW, RTL).x, 0.0);
    }
}
