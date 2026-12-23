use super::{Brush, Extend, Gradient, GradientShape};
use crate::geometry::{Color, Point};

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn color(gradient: Gradient) -> Option<Color> {
    Brush::from(gradient).color()
}

#[test]
fn a_gradient_without_two_places_is_one_color() {
    let line = Gradient::linear(at(0.0, 0.0), at(10.0, 0.0));
    assert_eq!(color(line.clone()), Some(Color::TRANSPARENT), "no stops");
    assert_eq!(color(line.clone().with_stop(0.7, RED)), Some(RED));
    assert_eq!(color(line.with_stop(0.0, RED).with_stop(1.0, BLUE)), None);
    for short in [
        Gradient::linear(at(4.0, 4.0), at(4.0, 4.0)),
        Gradient::radial(at(4.0, 4.0), 0.0),
        Gradient::radial(at(4.0, 4.0), -3.0),
    ] {
        let short = short.with_stop(0.0, RED).with_stop(1.0, BLUE);
        assert_eq!(color(short), Some(BLUE), "only what lies beyond the end");
    }
    for wrong in [
        Gradient::linear(at(f32::NAN, 0.0), at(1.0, 0.0)),
        Gradient::radial(at(0.0, 0.0), f32::INFINITY),
        Gradient::conic(at(0.0, 0.0), f32::NAN),
    ] {
        let wrong = Brush::from(wrong.with_stop(0.0, RED).with_stop(1.0, BLUE));
        assert_eq!(wrong.color(), Some(Color::TRANSPARENT));
        assert!(!wrong.draws());
    }
}

#[test]
fn a_gradient_far_away_or_turned_often_still_draws() {
    let far = Gradient::radial(at(2.0e38, 2.0e38), 1.0);
    assert_eq!(color(far.with_stop(0.0, RED).with_stop(1.0, BLUE)), None);
    let GradientShape::Conic { angle, .. } = Gradient::conic(at(0.0, 0.0), 1.0e9).shape() else {
        panic!("a conic gradient");
    };
    assert!(angle.abs() < std::f32::consts::TAU, "{angle}");
}

#[test]
fn stops_stay_in_order_between_zero_and_one() {
    let gradient = Gradient::conic(at(0.0, 0.0), 0.0)
        .with_stop(-3.0, RED)
        .with_stop(0.6, BLUE)
        .with_stop(0.2, RED)
        .with_stop(f32::NAN, BLUE)
        .with_stop(7.0, RED);
    let offsets: Vec<f32> = gradient.stops().iter().map(|stop| stop.offset).collect();
    assert_eq!(offsets, [0.0, 0.6, 0.6, 0.6, 1.0]);
}

#[test]
fn a_moved_brush_keeps_its_colors() {
    let gradient = Gradient::radial(at(1.0, 2.0), 5.0)
        .with_stop(0.0, RED)
        .with_stop(1.0, BLUE)
        .with_extend(Extend::Reflect);
    let moved = Brush::from(gradient.clone()).translated(at(10.0, -2.0));
    let moved = moved.gradient().expect("a gradient");
    let shape = GradientShape::Radial {
        center: at(11.0, 0.0),
        radius: 5.0,
    };
    assert_eq!(moved.shape(), shape);
    assert_eq!(moved.stops(), gradient.stops());
    assert_eq!(moved.extend(), Extend::Reflect);
}
