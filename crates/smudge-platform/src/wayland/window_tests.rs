use smudge_core::geometry::Size;
use smudge_core::style::Edges;
use smudge_core::window::{ExclusiveZone, LayerAttributes};

use super::{physical, wished, zone};

const NONE: Edges<bool> = Edges::all(false);
const SIZE: Size = Size {
    width: 300.0,
    height: 32.0,
};

fn stuck_to(anchor: Edges<bool>) -> LayerAttributes {
    LayerAttributes::new()
        .anchor(anchor)
        .exclusive_zone(ExclusiveZone::Auto)
}

#[test]
fn a_size_is_left_open_only_between_two_edges() {
    let wide = Edges {
        left: true,
        right: true,
        ..NONE
    };
    let high = Edges {
        top: true,
        bottom: true,
        ..NONE
    };
    for (anchor, size) in [
        (NONE, (300, 32)),
        (Edges { left: true, ..NONE }, (300, 32)),
        (Edges { top: true, ..wide }, (0, 32)),
        (wide, (0, 32)),
        (high, (300, 0)),
        (Edges::all(true), (0, 0)),
    ] {
        assert_eq!(wished(SIZE, anchor), size, "{anchor:?}");
    }
    let nothing = Size::new(0.0, f32::NAN);
    assert_eq!(
        wished(nothing, NONE),
        (1, 1),
        "an open size is an error there"
    );
}

#[test]
fn a_surface_reserves_its_thickness_only_along_one_edge() {
    let top = Edges { top: true, ..NONE };
    let left = Edges { left: true, ..NONE };
    for (anchor, reserved) in [
        (top, 32),
        (
            Edges {
                left: true,
                right: true,
                ..top
            },
            32,
        ),
        (left, 300),
        (
            Edges {
                top: true,
                bottom: true,
                ..left
            },
            300,
        ),
        (NONE, 0),
        (Edges { left: true, ..top }, 0),
        (
            Edges {
                bottom: true,
                ..top
            },
            0,
        ),
        (Edges::all(true), 0),
    ] {
        assert_eq!(zone(&stuck_to(anchor), SIZE), reserved, "{anchor:?}");
    }
    let asks = |wish| zone(&stuck_to(top).exclusive_zone(wish), SIZE);
    assert_eq!(asks(ExclusiveZone::Pixels(7)), 7);
    assert_eq!(asks(ExclusiveZone::Pixels(u32::MAX)), i32::MAX);
    assert_eq!(asks(ExclusiveZone::None), 0);
    assert_eq!(asks(ExclusiveZone::Ignore), -1);
}

#[test]
fn a_length_rounds_half_a_pixel_up() {
    assert_eq!(physical(33, 180), 50);
    assert_eq!(physical(1280, 150), 1600);
    assert_eq!(physical(u32::MAX, 240), u32::MAX);
}
