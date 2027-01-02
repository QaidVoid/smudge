use super::*;
use smudge_core::geometry::{Corners, Rect};

fn shape(rect: Rect, radius: f32) -> Shape {
    Shape::new(rect, Corners::all(radius), 1.0).expect("a rectangle with an area")
}

#[test]
fn the_clear_run_of_a_row_is_where_the_whole_formula_covers_nothing() {
    for (deviation, radius) in [(0.0, 6.0), (1.0, 0.0), (4.0, 6.0), (9.0, 20.0)] {
        let outer = Rect::new(4.5, 3.0, 196.0, 157.3);
        let hole = Rect::new(7.5, 9.0, 199.0, 163.3);
        let inset = InsetShape::new(shape(outer, radius), Some(shape(hole, radius)), deviation);
        let mut cleared = 0;
        for y in 0..160 {
            let row = inset.row(y);
            for x in row.clear().filter(|x| *x < 200) {
                cleared += 1;
                assert_eq!(row.coverage(x), 0.0, "{x}, {y} at {deviation}");
                if deviation > 0.0 {
                    let soft = ShadowShape::new(191.5, 154.3, radius, deviation);
                    let (across, down) = (x as f32 + 0.5 - 103.25, y as f32 + 0.5 - 86.15);
                    let left = 1.0 - soft.coverage(across.abs(), down.abs());
                    assert!(left < 0.5 / 255.0, "{left} at {x}, {y} for {deviation}");
                }
            }
        }
        assert!(cleared > 1000, "{cleared} at {deviation}");
    }
}

#[test]
fn a_shadow_stays_inside_and_fades_away_from_the_edge_that_casts_it() {
    let area = shape(Rect::new(10.0, 10.0, 90.0, 90.0), 0.0);
    let hole = shape(Rect::new(10.0, 16.0, 90.0, 96.0), 0.0);
    let inset = InsetShape::new(area, Some(hole), 3.0);
    let at = |x: u32, y: u32| inset.row(y).coverage(x);
    assert_eq!(at(50, 9), 0.0);
    assert_eq!(at(9, 50), 0.0);
    let down: Vec<f32> = (10..40).map(|y| at(50, y)).collect();
    assert!(down[0] > 0.9 && down.is_sorted_by(|above, below| above >= below));
    assert_eq!(down[29], 0.0);
    assert!(at(50, 89) < 0.05, "the far edge casts nothing");
}
