use std::rc::Rc;

use smudge_core::geometry::{Color, Corners, Point};
use smudge_core::style::{Edges, Shadow};
use smudge_core::window::WindowShape;

use super::{BETWEEN, Span, around, depth, reach, shadow, spans};

fn shape(radius: f32) -> Rc<WindowShape> {
    let layer = |y: f32, blur: f32, alpha: u8| Shadow {
        offset: Point { x: 0.0, y },
        blur,
        spread: 2.0,
        color: Color::rgba(0, 0, 0, alpha).into(),
    };
    Rc::new(WindowShape {
        corners: Corners::all(radius),
        shadows: vec![layer(1.0, 4.0, 60), layer(3.0, 14.0, 50)],
        opaque: true,
    })
}

/// Returns the pieces around a window of `size`, and the size of the one in the
/// picture.
fn pieces(
    shape: &WindowShape,
    size: (i32, i32),
    tiled: [bool; 4],
) -> (Vec<(Span, Span)>, (i32, i32)) {
    let out = reach(&shape.shadows);
    let deep = depth(shape);
    let casts = |length: i32| length.min(2 * deep + BETWEEN);
    let [top, right, bottom, left] = tiled;
    let columns = [(out.left, left), (out.right, right)];
    let rows = [(out.top, top), (out.bottom, bottom)];
    let columns = spans(size.0, casts(size.0), columns, deep);
    let rows = spans(size.1, casts(size.1), rows, deep);
    (around(&columns, &rows), (casts(size.0), casts(size.1)))
}

fn covers(piece: &(Span, Span), x: i32, y: i32) -> bool {
    let (column, row) = piece;
    (column.at..column.at + column.length).contains(&x)
        && (row.at..row.at + row.length).contains(&y)
}

#[test]
fn the_pieces_cover_all_around_a_window_exactly_once() {
    let shape = shape(15.0);
    let out = reach(&shape.shadows);
    for size in [(1, 1), (7, 90), (60, 61), (400, 300), (130, 20)] {
        for sides in 0..16 {
            let tiled = [1, 2, 4, 8].map(|bit| sides & bit != 0);
            let (pieces, _) = pieces(&shape, size, tiled);
            assert!(pieces.len() <= 8);
            let [top, right, bottom, left] = tiled;
            let beyond = |far: i32, tiled: bool| if tiled { 0 } else { far };
            for y in -40..size.1 + 40 {
                for x in -40..size.0 + 40 {
                    let count = pieces.iter().filter(|piece| covers(piece, x, y)).count();
                    let is_inside = (0..size.0).contains(&x) && (0..size.1).contains(&y);
                    let is_near = (-beyond(out.left, left)..size.0 + beyond(out.right, right))
                        .contains(&x)
                        && (-beyond(out.top, top)..size.1 + beyond(out.bottom, bottom))
                            .contains(&y);
                    let place = format!("{x} {y} of {size:?} tiled {tiled:?}");
                    if is_inside {
                        assert!(count <= 1, "{place}");
                    } else {
                        assert_eq!(count, usize::from(is_near), "{place}");
                    }
                }
            }
        }
    }
}

#[test]
fn stretched_pieces_look_like_the_shadow_of_the_whole_window() {
    let shape = shape(15.0);
    let out = reach(&shape.shadows);
    for size in [(300, 200), (90, 260), (30, 25)] {
        let (pieces, casts) = pieces(&shape, size, [false; 4]);
        let (small, picture) = shadow(&shape, casts, out, 1.0);
        let (large, wanted) = shadow(&shape, size, out, 1.0);
        let mut seen = 0;
        for y in -out.top..size.1 + out.bottom {
            for x in -out.left..size.0 + out.right {
                let Some((column, row)) = pieces.iter().find(|piece| covers(piece, x, y)) else {
                    continue;
                };
                let within = |span: &Span, at: i32| {
                    let along = if span.takes == span.length {
                        at - span.at
                    } else {
                        0
                    };
                    (span.from + along) as usize
                };
                let shown = picture[within(row, y) * small.width as usize + within(column, x)];
                let at = (y + out.top) as usize * large.width as usize + (x + out.left) as usize;
                let far = (shown >> 24).abs_diff(wanted[at] >> 24);
                assert!(
                    far <= 2,
                    "{x} {y} of {size:?}: {shown:x} for {:x}",
                    wanted[at]
                );
                seen += usize::from(shown != 0);
            }
        }
        assert!(seen > 1000, "{size:?} shows {seen}");
    }
}

#[test]
fn no_shadow_is_behind_the_window_but_at_its_corners() {
    let shape = shape(15.0);
    let out = reach(&shape.shadows);
    let (extent, pixels) = shadow(&shape, (100, 80), out, 2.0);
    let at = |x: i32, y: i32| {
        let (x, y) = ((x + out.left) * 2, (y + out.top) * 2);
        pixels[(y as u32 * extent.width + x as u32) as usize] >> 24
    };
    for (x, y) in [(2, 40), (50, 2), (50, 40), (97, 40), (50, 77), (20, 2)] {
        assert_eq!(at(x, y), 0, "{x} {y}");
    }
    for (x, y) in [(-1, 40), (50, -1), (100, 40), (50, 80), (0, 0), (99, 79)] {
        assert!(at(x, y) > 0, "{x} {y}");
    }
}

#[test]
fn a_shadow_that_is_offset_reaches_further_to_one_side() {
    let shadow = Shadow {
        offset: Point { x: -3.0, y: 5.0 },
        blur: 4.0,
        spread: 1.0,
        color: Color::rgb(0, 0, 0).into(),
    };
    let reach = reach(&[shadow]);
    let wanted = Edges {
        top: 2,
        right: 4,
        bottom: 12,
        left: 10,
    };
    assert_eq!(reach, wanted);
}

#[test]
fn a_huge_shadow_and_a_missing_one_stay_within_bounds() {
    let mut huge = shape(5000.0);
    Rc::make_mut(&mut huge).shadows[0].blur = 9000.0;
    assert_eq!(reach(&huge.shadows).top, 256);
    assert_eq!(depth(&huge), 256);
    assert_eq!(reach(&[]), Edges::all(0));
}
