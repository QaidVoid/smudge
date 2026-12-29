//! Tests for the planes that nodes with a transform open.

use super::*;
use crate::transform::Transform;

#[test]
fn a_point_has_to_pass_every_clip_around_a_plane() {
    let mut planes = Planes::default();
    let plane = Plane {
        owner: WidgetId::default(),
        around: 0,
        clip: Rect::new(50.0, 50.0, 110.0, 110.0),
        shift: Shift::default(),
        laid: Laid {
            by: Transform::new()
                .scale(3.0)
                .around(Point { x: 80.0, y: 80.0 }),
            blur: 0.0,
        },
    };
    let outer = planes.open(plane).expect("a number is free");
    let inner = Plane {
        around: outer,
        clip: OPEN,
        laid: Laid::FLAT,
        ..plane
    };
    let inner = planes.open(inner).expect("a number is free");
    let clip = Rect::new(60.0, 60.0, 100.0, 100.0);
    let holds = |x, y| planes.hold(inner, clip, Point { x, y });
    assert!(holds(55.0, 80.0));
    assert!(
        !holds(45.0, 80.0),
        "the clip around the outer node cuts here"
    );
    assert!(!holds(55.0, 115.0));
    assert!(!planes.hold(
        inner,
        Rect::new(78.0, 60.0, 90.0, 90.0),
        Point { x: 60.0, y: 80.0 }
    ));
}
