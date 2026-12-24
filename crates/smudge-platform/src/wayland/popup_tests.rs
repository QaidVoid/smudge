use smudge_core::geometry::{Rect, Size};
use smudge_core::style::WritingDirection;
use smudge_core::window::{PopupAlign, PopupPlace, PopupSide};
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity,
};

use super::{physical, sides, whole, within};
use crate::wayland::outputs::SCALE_STEPS;

const NAN: f32 = f32::NAN;
const INFINITY: f32 = f32::INFINITY;

const SIDES: [PopupSide; 4] = [
    PopupSide::Below,
    PopupSide::Above,
    PopupSide::After,
    PopupSide::Before,
];

const DIRECTIONS: [WritingDirection; 2] =
    [WritingDirection::LeftToRight, WritingDirection::RightToLeft];

/// Returns every place beside `anchor`.
fn places(anchor: Rect) -> impl Iterator<Item = PopupPlace> {
    let aligns = [PopupAlign::Start, PopupAlign::End];
    let each = SIDES.into_iter().flat_map(move |side| {
        let place = PopupPlace::new(anchor).side(side);
        aligns.map(|align| place.align(align))
    });
    each.flat_map(|place| DIRECTIONS.map(|direction| place.direction(direction)))
}

/// Puts a popup of `size` where a compositor with room on every side does.
fn put(place: &PopupPlace, size: (f32, f32)) -> Rect {
    let [x, y, width, height] = within(place.anchor, (1000, 1000)).map(|length| length as f32);
    let (anchor, gravity, _) = sides(place);
    let (right, bottom) = match anchor {
        Anchor::TopLeft => (0.0, 0.0),
        Anchor::TopRight => (width, 0.0),
        Anchor::BottomLeft => (0.0, height),
        _ => (width, height),
    };
    let (left, up) = match gravity {
        Gravity::TopLeft => (size.0, size.1),
        Gravity::TopRight => (0.0, size.1),
        Gravity::BottomLeft => (size.0, 0.0),
        _ => (0.0, 0.0),
    };
    let (x, y) = (x + right - left, y + bottom - up);
    Rect::new(x, y, x + size.0, y + size.1)
}

#[test]
fn a_popup_goes_where_every_backend_puts_it() {
    let room = Rect::new(0.0, 0.0, 1000.0, 1000.0);
    for (right, bottom) in [
        (460.0, 330.0),
        (400.0, 300.0),
        (460.0, 300.0),
        (400.0, 330.0),
    ] {
        for place in places(Rect::new(400.0, 300.0, right, bottom)) {
            let there = place.place(Size::new(120.0, 80.0), room);
            assert_eq!(put(&place, (120.0, 80.0)), there, "{place:?}");
        }
    }
}

#[test]
fn a_popup_without_room_flips_along_its_side_only() {
    let (x, y) = (ConstraintAdjustment::FlipX, ConstraintAdjustment::FlipY);
    let flips = |place: &PopupPlace| {
        let (_, _, adjustment) = sides(place);
        adjustment & (x | y)
    };
    for place in places(Rect::new(400.0, 300.0, 460.0, 330.0)) {
        let beside = matches!(place.side, PopupSide::After | PopupSide::Before);
        assert_eq!(flips(&place), if beside { x } else { y }, "{place:?}");
    }
    for place in places(Rect::new(400.0, 300.0, 400.0, 300.0)) {
        assert_eq!(flips(&place), x | y, "{place:?}");
    }
}

#[test]
fn an_anchor_is_never_empty_and_never_outside() {
    for (anchor, wanted) in [
        (Rect::new(10.4, 4.6, 40.2, 20.0), [10, 4, 31, 16]),
        (Rect::new(10.0, 4.0, 10.0, 4.0), [10, 4, 1, 1]),
        (Rect::new(-20.0, -9.0, -5.0, -2.0), [0, 0, 1, 1]),
        (Rect::new(290.0, 40.0, 420.0, 50.0), [290, 31, 10, 1]),
        (Rect::new(400.0, 40.0, 420.0, 50.0), [299, 31, 1, 1]),
        (Rect::new(NAN, 4.0, 40.0, 20.0), [0, 4, 40, 16]),
        (Rect::new(10.0, 4.0, NAN, NAN), [10, 4, 1, 1]),
        (Rect::new(NAN, NAN, NAN, NAN), [0, 0, 1, 1]),
        (Rect::new(-INFINITY, 4.0, INFINITY, 20.0), [0, 4, 300, 16]),
        (Rect::new(INFINITY, 4.0, -INFINITY, 20.0), [299, 4, 1, 16]),
    ] {
        assert_eq!(within(anchor, (300, 32)), wanted, "{anchor:?}");
    }
    assert_eq!(within(Rect::new(1.0, 1.0, 2.0, 2.0), (0, 0)), [0, 0, 1, 1]);
}

#[test]
fn a_popup_has_a_size_whatever_its_content_says() {
    for length in [NAN, -5.0, 0.0, INFINITY] {
        let (width, height) = whole(Size::new(length, 60.0), SCALE_STEPS);
        assert!((1..=0x8000).contains(&width), "{length} is {width}");
        assert_eq!(height, 60);
    }
}

#[test]
fn the_content_fits_at_every_scale() {
    for scale in SCALE_STEPS / 2..SCALE_STEPS * 3 {
        let factor = scale as f32 / SCALE_STEPS as f32;
        for quarters in 1..1200 {
            let wanted = quarters as f32 / 4.0;
            let (width, _) = whole(Size::new(wanted, 1.0), scale);
            let room = physical(width, scale) as f32 / factor;
            assert!(room + 0.011 >= wanted, "{wanted} at {factor} has {room}");
            assert!((width as f32) < wanted + 2.0, "{wanted} at {factor}");
        }
    }
}
