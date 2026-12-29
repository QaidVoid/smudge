use super::*;

const MIDDLE: Point = Point { x: 50.0, y: 20.0 };

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
}

#[test]
fn a_node_is_scaled_then_skewed_then_rotated_then_moved() {
    let all = Transform::new()
        .translate(7.0, -3.0)
        .rotate(30.0)
        .skew(20.0, 0.0)
        .scale_xy(2.0, 0.5);
    let one_by_one = [
        Transform::new().scale_xy(2.0, 0.5),
        Transform::new().skew(20.0, 0.0),
        Transform::new().rotate(30.0),
        Transform::new().translate(7.0, -3.0),
    ];
    let steps = one_by_one
        .iter()
        .fold(Affine::IDENTITY, |map, step| map.then(step.around(MIDDLE)));
    for at in [Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 40.0 }] {
        assert!(near(all.around(MIDDLE).point(at), steps.point(at)));
    }
}

#[test]
fn a_rotation_goes_clockwise_around_its_origin() {
    let map = Transform::new().rotate(90.0).around(MIDDLE);
    assert_eq!(map.point(MIDDLE), MIDDLE);
    let right = Point { x: 60.0, y: 20.0 };
    assert_eq!(map.point(right), Point { x: 50.0, y: 30.0 });
}

#[test]
fn what_leads_back_undoes_a_map() {
    let map = Transform::new().rotate(33.0).skew(10.0, 25.0).scale(0.2);
    let map = map.around(MIDDLE);
    let back = map.inverse().expect("nothing is flattened");
    let at = Point { x: 12.0, y: 34.0 };
    assert!(near(back.point(map.point(at)), at));
}

#[test]
fn what_flattens_or_is_not_finite_has_no_way_back() {
    let flat = [
        Transform::new().scale(0.0),
        Transform::new().scale_xy(1.0, 0.0),
        Transform::new().skew(45.0, 45.0),
    ];
    for transform in flat {
        assert_eq!(transform.around(MIDDLE).inverse(), None, "{transform:?}");
    }
    let broken = Affine {
        dx: f32::NAN,
        ..Affine::IDENTITY
    };
    assert_eq!(broken.inverse(), None);
}

#[test]
fn a_number_that_is_none_counts_as_unset_and_a_huge_one_stays_finite() {
    let unset = Transform::new().rotate(f32::NAN).scale(f32::NAN);
    assert_eq!(unset.around(MIDDLE), Affine::IDENTITY);
    let huge = Transform::new()
        .translate(f32::INFINITY, f32::NEG_INFINITY)
        .rotate(f32::MAX)
        .scale(f32::INFINITY);
    assert!(huge.around(MIDDLE).is_finite());
}

#[test]
fn only_a_move_leaves_everything_upright() {
    let by = Point { x: 3.5, y: -1.0 };
    assert_eq!(Affine::translation(by).moved(), Some(by));
    assert_eq!(Transform::new().rotate(1.0).around(MIDDLE).moved(), None);
    assert_eq!(Affine::scaling(2.0).moved(), None);
}
