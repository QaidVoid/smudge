use proptest::prelude::*;

use super::*;
use crate::element::Placement;
use crate::geometry::Point;

const ROOM: Rect = Rect::new(-50.0, -20.0, 350.0, 280.0);

fn directions() -> impl Strategy<Value = WritingDirection> {
    prop_oneof![
        Just(WritingDirection::LeftToRight),
        Just(WritingDirection::RightToLeft),
    ]
}

/// Moves a popup's place into the window whose corner is that of the room.
fn in_window(rect: Rect) -> Rect {
    Rect::new(
        rect.x0 - ROOM.x0,
        rect.y0 - ROOM.y0,
        rect.x1 - ROOM.x0,
        rect.y1 - ROOM.y0,
    )
}

proptest! {
    #[test]
    fn a_popup_goes_where_an_overlay_goes(
        (x, y) in (-80i32..380, -40i32..300),
        (anchor_width, anchor_height) in (1i32..120, 1i32..60),
        (width, height) in (1i32..400, 1i32..300),
        direction in directions(),
    ) {
        let [x, y] = [x, y].map(|at| at as f32);
        let anchor = Rect::new(x, y, x + anchor_width as f32, y + anchor_height as f32);
        let size = Size::new(width as f32, height as f32);
        let window = Size::new(ROOM.width(), ROOM.height());
        let place = PopupPlace::new(anchor).direction(direction);
        let pairs = [
            (place, Placement::Below),
            (place.side(PopupSide::Above), Placement::Above),
            (place.align(PopupAlign::End), Placement::BelowEnd),
            (
                place.side(PopupSide::Above).align(PopupAlign::End),
                Placement::AboveEnd,
            ),
            (place.side(PopupSide::After), Placement::After),
        ];
        for (place, placement) in pairs {
            let overlay = placement.place(in_window(anchor), size, window, direction);
            let popup = in_window(place.place(size, ROOM));
            prop_assert_eq!(Point { x: popup.x0, y: popup.y0 }, overlay);
            prop_assert_eq!(Size::new(popup.width(), popup.height()), size);
        }

        let pointer = PopupPlace::new(Rect::new(x, y, x, y)).direction(direction);
        let at = Point { x: 0.0, y: 0.0 };
        let point = in_window(Rect::new(x, y, x, y));
        let overlay = Placement::At(at).place(point, size, window, direction);
        let popup = in_window(pointer.place(size, ROOM));
        prop_assert_eq!(Point { x: popup.x0, y: popup.y0 }, overlay);
    }

    #[test]
    fn a_popup_stays_in_its_room(
        (x, y) in (-500i32..500, -500i32..500),
        (width, height) in (0i32..900, 0i32..900),
        side in prop_oneof![
            Just(PopupSide::Below),
            Just(PopupSide::Above),
            Just(PopupSide::After),
            Just(PopupSide::Before),
        ],
        align in prop_oneof![Just(PopupAlign::Start), Just(PopupAlign::End)],
        direction in directions(),
    ) {
        let [x, y] = [x, y].map(|at| at as f32);
        let anchor = Rect::new(x, y, x + 30.0, y + 10.0);
        let place = PopupPlace::new(anchor).side(side).align(align).direction(direction);
        let size = Size::new(width as f32, height as f32);
        let popup = place.place(size, ROOM);
        prop_assert!(popup.x0 >= ROOM.x0 && popup.x1 <= ROOM.x1);
        prop_assert!(popup.y0 >= ROOM.y0 && popup.y1 <= ROOM.y1);
        prop_assert_eq!(popup.width(), size.width.min(ROOM.width()));
        prop_assert_eq!(popup.height(), size.height.min(ROOM.height()));
    }
}

#[test]
fn a_popup_before_its_anchor_mirrors_and_lines_up_with_the_bottom() {
    let anchor = Rect::new(100.0, 100.0, 140.0, 120.0);
    let size = Size::new(60.0, 50.0);
    let before = PopupPlace::new(anchor)
        .side(PopupSide::Before)
        .align(PopupAlign::End);
    assert_eq!(
        before.place(size, ROOM),
        Rect::new(40.0, 70.0, 100.0, 120.0)
    );
    let mirrored = before.direction(WritingDirection::RightToLeft);
    assert_eq!(
        mirrored.place(size, ROOM),
        Rect::new(140.0, 70.0, 200.0, 120.0)
    );
}

#[test]
fn a_popup_stays_in_a_room_that_starts_far_away() {
    let room = Rect::new(-1.0e20, 0.0, -100.0, 100.0);
    let place = PopupPlace::new(Rect::new(-110.0, 10.0, -110.0, 10.0));
    let popup = place.place(Size::new(20.0, 20.0), room);
    assert!(popup.x0 >= room.x0 && popup.x1 <= room.x1, "{popup:?}");
}

proptest! {
    #[test]
    fn a_shadow_needs_no_room_and_moves_nothing(
        (x, y) in (-80i32..380, -40i32..300),
        (width, height) in (1i32..500, 1i32..400),
        shadow in [0i32..20, 0i32..20, 0i32..20, 0i32..20],
        direction in directions(),
    ) {
        let [x, y] = [x, y].map(|at| at as f32);
        let [top, right, bottom, left] = shadow.map(|length| length as f32);
        let place = PopupPlace::new(Rect::new(x, y, x + 40.0, y + 20.0)).direction(direction);
        let (width, height) = (width as f32, height as f32);
        let plain = place.place(Size::new(width, height), ROOM);
        let size = Size::new(width + left + right, height + top + bottom);
        let shaded = place.shadow(Edges { top, right, bottom, left }).place(size, ROOM);
        let around = Rect::new(
            plain.x0 - left,
            plain.y0 - top,
            plain.x1 + right,
            plain.y1 + bottom,
        );
        prop_assert_eq!(shaded, around);
    }
}
