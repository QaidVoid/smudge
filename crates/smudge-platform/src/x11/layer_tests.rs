use smudge_core::geometry::Size;
use smudge_core::style::Edges;
use smudge_core::window::{ExclusiveZone, LayerAttributes};

use super::{Area, Edge, reserved, seat, strut};

const NONE: Edges<bool> = Edges {
    top: false,
    right: false,
    bottom: false,
    left: false,
};

fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
    Area {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn a_surface_sits_at_the_edges_that_it_sticks_to() {
    let room = area(1920, 120, 3840, 1200);
    let margin = Edges {
        top: 1.0,
        right: 2.0,
        bottom: 3.0,
        left: 4.0,
    };
    let sits = |anchor: Edges<bool>| {
        let layer = LayerAttributes::new().anchor(anchor).margin(margin);
        seat(&layer, Size::new(100.0, 30.0), room, 2.0)
    };
    let all = Edges::all(true);
    assert_eq!(sits(NONE), area(2780, 630, 2980, 690));
    assert_eq!(
        sits(Edges {
            bottom: false,
            ..all
        }),
        area(1928, 122, 3836, 182)
    );
    assert_eq!(
        sits(Edges {
            right: true,
            bottom: true,
            ..NONE
        }),
        area(3636, 1134, 3836, 1194)
    );
    assert_eq!(sits(all), area(1928, 122, 3836, 1194));
}

#[test]
fn a_surface_without_room_keeps_a_pixel() {
    let layer = LayerAttributes::new()
        .anchor(Edges::all(true))
        .margin(Edges::all(500.0));
    let seat = seat(&layer, Size::default(), area(0, 0, 800, 600), 1.0);
    assert_eq!(seat, area(500, 500, 501, 501));
}

#[test]
fn only_a_surface_docked_to_one_edge_reserves_space() {
    let depth = |anchor: Edges<bool>, zone: ExclusiveZone, top: f32| {
        let margin = Edges {
            top,
            ..Edges::all(0.0)
        };
        let layer = LayerAttributes::new()
            .anchor(anchor)
            .exclusive_zone(zone)
            .margin(margin);
        reserved(&layer, area(0, 0, 40, 60), 2.0)
    };
    let top = Edges { top: true, ..NONE };
    let auto = ExclusiveZone::Auto;
    assert_eq!(depth(top, auto, 4.0), Some((Edge::Top, 68)));
    assert_eq!(depth(top, auto, -30.0), None, "it is behind the edge");
    let pixels = ExclusiveZone::Pixels(10);
    assert_eq!(depth(top, pixels, 0.0), Some((Edge::Top, 20)));
    assert_eq!(depth(top, ExclusiveZone::Pixels(0), 5.0), None);
    assert_eq!(depth(top, ExclusiveZone::Ignore, 0.0), None);
    let left = Edges {
        right: false,
        ..Edges::all(true)
    };
    assert_eq!(depth(left, auto, 0.0), Some((Edge::Left, 40)));
    for anchor in [NONE, Edges::all(true), Edges { left: true, ..top }] {
        assert_eq!(depth(anchor, auto, 0.0), None);
    }
}

#[test]
fn a_space_that_another_monitor_would_lose_is_not_reserved() {
    let numbers =
        |edge, at: Area, others: &[Area], size| strut((edge, 30), at, others.iter().copied(), size);
    let alone = area(0, 0, 800, 600);
    let is = |edge: usize, values: [u32; 4], from: u32, to: u32| {
        let mut wanted = [0; 12];
        wanted[..4].copy_from_slice(&values);
        let at = 4 + 2 * edge;
        (wanted[at], wanted[at + 1]) = (from, to);
        Some(wanted)
    };
    let size = (800, 600);
    for (edge, wanted) in [
        (Edge::Left, is(0, [30, 0, 0, 0], 0, 599)),
        (Edge::Right, is(1, [0, 30, 0, 0], 0, 599)),
        (Edge::Top, is(2, [0, 0, 30, 0], 0, 799)),
        (Edge::Bottom, is(3, [0, 0, 0, 30], 0, 799)),
    ] {
        assert_eq!(numbers(edge, alone, &[], size), wanted, "{edge:?}");
    }

    let (tall, short) = (area(0, 0, 1920, 1200), area(1920, 120, 3840, 1200));
    let size = (3840, 1200);
    assert_eq!(
        numbers(Edge::Top, short, &[tall], size),
        is(2, [0, 0, 150, 0], 1920, 3839),
        "nobody sees what is above the shorter one"
    );
    assert_eq!(numbers(Edge::Left, short, &[tall], size), None);
    assert_eq!(numbers(Edge::Right, tall, &[short], size), None);

    let (upper, lower) = (area(0, 0, 1920, 1080), area(0, 1080, 1920, 2160));
    let size = (1920, 2160);
    assert_eq!(numbers(Edge::Top, lower, &[upper], size), None);
    assert_eq!(numbers(Edge::Bottom, upper, &[lower], size), None);
    assert_eq!(
        numbers(Edge::Bottom, lower, &[upper], size),
        is(3, [0, 0, 0, 30], 0, 1919)
    );
}
