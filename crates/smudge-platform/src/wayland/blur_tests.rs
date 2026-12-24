use proptest::prelude::*;
use smudge_core::geometry::{Corners, Rect};
use smudge_core::window::BlurRegion;

use super::{MOST, cover};

const FRAME: [u32; 4] = [3, 2, 40, 30];

fn covered(region: &BlurRegion, frame: [u32; 4]) -> Vec<[i32; 4]> {
    let mut rects = Vec::new();
    cover(region, frame, &mut rects);
    rects
}

fn holds([x, y, width, height]: [i32; 4], column: i32, row: i32) -> bool {
    (x..x + width).contains(&column) && (y..y + height).contains(&row)
}

/// Returns how far the point lies outside of `part` and its round `corners`, which is
/// less than zero inside.
fn outside(part: Rect, corners: Corners, (x, y): (f64, f64)) -> f64 {
    let [x0, y0, x1, y1] = [part.x0, part.y0, part.x1, part.y1].map(f64::from);
    let straight = (x0 - x).max(x - x1).max(y0 - y).max(y - y1);
    let limit = (x1 - x0).min(y1 - y0) / 2.0;
    let round = [
        (corners.top_left, x0, y0, 1.0, 1.0),
        (corners.top_right, x1, y0, -1.0, 1.0),
        (corners.bottom_left, x0, y1, 1.0, -1.0),
        (corners.bottom_right, x1, y1, -1.0, -1.0),
    ]
    .map(|(radius, x_edge, y_edge, x_way, y_way)| {
        let radius = f64::from(radius).clamp(0.0, limit);
        let across = x_edge + x_way * radius - x;
        let down = y_edge + y_way * radius - y;
        if across * x_way <= 0.0 || down * y_way <= 0.0 {
            return f64::NEG_INFINITY;
        }
        across.hypot(down) - radius
    });
    round.into_iter().fold(straight, f64::max)
}

/// Returns an edge or a radius from anywhere between no number at all and a place in a
/// window, which is where the edges of a broken part meet those of the window.
fn number() -> impl Strategy<Value = f32> {
    let far = [1e10, 1e30, f32::MAX, f32::INFINITY];
    let either = far.map(|number| [number, -number]).concat();
    prop_oneof![
        4 => -20.0..60.0_f32,
        3 => prop::sample::select(either),
        1 => Just(f32::NAN),
        1 => any::<f32>(),
    ]
}

fn corners() -> impl Strategy<Value = Corners> {
    let radius = || prop_oneof![Just(0.0_f32), -5.0..40.0_f32];
    (radius(), radius(), radius(), radius()).prop_map(
        |(top_left, top_right, bottom_right, bottom_left)| Corners {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        },
    )
}

proptest! {
    #[test]
    fn what_blurs_is_every_whole_pixel_inside_the_part(
        x in -10.0..45.0_f32,
        y in -10.0..35.0_f32,
        width in 0.1..60.0_f32,
        height in 0.1..60.0_f32,
        corners in corners(),
    ) {
        let part = Rect::new(x, y, x + width, y + height);
        let rects = covered(&BlurRegion::Parts(vec![(part, corners)]), FRAME);
        let whole = FRAME.map(|length| length as i32);
        for row in -12..50 {
            for column in -12..60 {
                let blurs = rects.iter().any(|rect| holds(*rect, column, row));
                let (left, top) = (f64::from(column), f64::from(row));
                let points = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
                let far = points
                    .map(|(right, down)| outside(part, corners, (left + right, top + down)))
                    .into_iter()
                    .fold(f64::NEG_INFINITY, f64::max);
                if !holds(whole, column, row) || far > 1e-6 {
                    prop_assert!(!blurs, "pixel {column} {row} blurs, {far} outside");
                } else if far < -1e-6 {
                    prop_assert!(blurs, "pixel {column} {row} is sharp");
                }
            }
        }
    }

    #[test]
    fn no_number_leads_out_of_the_window(
        edges in prop::array::uniform4(number()),
        radii in prop::array::uniform4(number()),
        frame in prop::array::uniform4(0..60_u32),
    ) {
        let part = Rect::new(edges[0], edges[1], edges[2], edges[3]);
        let corners = Corners {
            top_left: radii[0],
            top_right: radii[1],
            bottom_right: radii[2],
            bottom_left: radii[3],
        };
        let [left, top, width, height] = frame.map(i64::from);
        for region in [BlurRegion::Window(corners), BlurRegion::Parts(vec![(part, corners)])] {
            let rects = covered(&region, frame);
            prop_assert!(rects.len() <= MOST);
            for rect in rects {
                let [x, y, wide, high] = rect.map(i64::from);
                prop_assert!(wide > 0 && high > 0, "{rect:?}");
                prop_assert!(x >= left && x + wide <= left + width, "{rect:?}");
                prop_assert!(y >= top && y + high <= top + height, "{rect:?}");
            }
        }
    }
}

#[test]
fn a_part_without_a_place_blurs_nothing() {
    let wrong = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for edge in wrong {
        let part = Rect::new(edge, 0.0, 20.0, 20.0);
        let region = BlurRegion::Parts(vec![(part, Corners::ZERO)]);
        assert_eq!(covered(&region, FRAME), [[0; 4]; 0]);
    }
}

#[test]
fn a_corner_that_reaches_far_beyond_the_window_blurs_nothing() {
    let part = Rect::new(-1e30, 0.0, 10.0, 1e30);
    let region = BlurRegion::Parts(vec![(part, Corners::all(1e30))]);
    assert_eq!(covered(&region, [8, 4, 100, 60]), [[0; 4]; 0]);
}

#[test]
fn a_radius_that_is_no_number_leaves_a_square_corner() {
    for radius in [f32::NAN, f32::NEG_INFINITY, -4.0] {
        let region = BlurRegion::Window(Corners::all(radius));
        assert_eq!(covered(&region, FRAME), [[3, 2, 40, 30]]);
    }
    let most = covered(&BlurRegion::Window(Corners::all(f32::INFINITY)), FRAME);
    let half = covered(&BlurRegion::Window(Corners::all(15.0)), FRAME);
    assert_eq!(most, half);
}

#[test]
fn rows_of_one_length_are_one_rectangle() {
    let rects = covered(&BlurRegion::Window(Corners::all(8.0)), [0, 0, 1280, 800]);
    assert!(rects.contains(&[0, 8, 1280, 784]), "{rects:?}");
    assert!(rects.len() <= 17, "{rects:?}");
}

#[test]
fn a_region_of_very_many_parts_stays_small() {
    let part = |at: usize| Rect::new(0.0, at as f32, 20.0, at as f32 + 1.0);
    let parts = (0..100_000).map(|at| (part(at % 2 * 2), Corners::ZERO));
    let rects = covered(&BlurRegion::Parts(parts.collect()), [0, 0, 40, 30]);
    assert_eq!(rects.len(), MOST);
}
