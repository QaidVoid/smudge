use smudge_core::brush::{Extend, Gradient};
use smudge_core::geometry::{Color, Point};

use super::Shade;

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// The colors at these places of a gradient ten pixels long.
fn along(gradient: Gradient, places: &[f32]) -> Vec<[u8; 4]> {
    let shade = Shade::new(&gradient);
    places.iter().map(|x| shade.at(at(*x, 3.0))).collect()
}

fn ten() -> Gradient {
    Gradient::linear(at(0.0, 0.0), at(10.0, 0.0))
}

#[test]
fn colors_mix_with_their_alpha() {
    let opaque = ten().with_stop(0.0, RED).with_stop(1.0, BLUE);
    let [middle] = along(opaque, &[5.0])[..] else {
        panic!("one color");
    };
    assert!(middle[0].abs_diff(128) <= 1 && middle[2].abs_diff(128) <= 1);
    let fading = ten().with_stop(0.0, RED).with_stop(1.0, Color::TRANSPARENT);
    let [middle] = along(fading, &[5.0])[..] else {
        panic!("one color");
    };
    assert_eq!(middle[0], middle[3], "no darker than red at half its alpha");
}

#[test]
fn stops_inside_the_ends_and_at_one_place_keep_their_edges() {
    let hard = ten()
        .with_stop(0.4, RED)
        .with_stop(0.6, RED)
        .with_stop(0.6, BLUE);
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let found = along(hard, &[-5.0, 0.0, 3.0, 5.9, 6.1, 10.0, 30.0]);
    assert_eq!(found, [red, red, red, red, blue, blue, blue]);
}

#[test]
fn several_colors_at_an_end_leave_the_outer_one_beyond_it() {
    let gradient = ten().with_stop(0.0, BLUE).with_stop(0.0, RED);
    let gradient = gradient.with_stop(1.0, RED).with_stop(1.0, BLUE);
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let found = along(gradient, &[-5.0, 0.1, 9.9, 10.0, 30.0]);
    assert_eq!(found, [blue, red, red, blue, blue]);
}

#[test]
fn far_places_keep_their_colors() {
    let stops = |gradient: Gradient| gradient.with_stop(0.0, RED).with_stop(1.0, BLUE);
    let middle = Shade::new(&stops(ten())).at(at(5.0, 0.0));
    let radial = Shade::new(&stops(Gradient::radial(at(1.0e20, 0.0), 2.0e20)));
    assert_eq!(radial.at(at(3.0, 3.0)), middle);
    let linear = Gradient::linear(at(-1.0e20, 0.0), at(1.0e20, 0.0));
    assert_eq!(Shade::new(&stops(linear)).at(at(3.0, 3.0)), middle);
}

#[test]
fn the_colors_go_on_beyond_the_ends_as_asked() {
    let gradient = ten().with_stop(0.0, RED).with_stop(1.0, BLUE);
    let places = [-2.5, 12.5, 22.5];
    let repeated = along(gradient.clone().with_extend(Extend::Repeat), &places);
    assert_eq!(repeated, along(gradient.clone(), &[7.5, 2.5, 2.5]));
    let reflected = along(gradient.clone().with_extend(Extend::Reflect), &places);
    assert_eq!(reflected, along(gradient, &[2.5, 7.5, 2.5]));
}

#[test]
fn a_radial_and_a_conic_gradient_count_from_their_center() {
    let stops = |gradient: Gradient| gradient.with_stop(0.0, RED).with_stop(1.0, BLUE);
    let line = Shade::new(&stops(ten()));
    let radial = Shade::new(&stops(Gradient::radial(at(50.0, 50.0), 10.0)));
    assert_eq!(radial.at(at(53.0, 46.0)), line.at(at(5.0, 0.0)));
    let down = std::f32::consts::FRAC_PI_2;
    let conic = Shade::new(&stops(Gradient::conic(at(50.0, 50.0), down)));
    assert_eq!(conic.at(at(40.0, 50.0)), line.at(at(2.5, 0.0)), "left");
    assert_eq!(conic.at(at(60.0, 50.0)), line.at(at(7.5, 0.0)), "right");
}

#[test]
fn a_hard_edge_lies_at_the_nearest_color_of_the_ramp() {
    let hard = |gradient: Gradient| {
        let gradient = gradient.with_stop(0.0, RED).with_stop(0.6, RED);
        gradient.with_stop(0.6, BLUE).with_stop(1.0, BLUE)
    };
    let (before, after) = (306.4 / 511.0, 306.6 / 511.0);
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let colors = |gradient: &Gradient, place: fn(f32) -> Point| {
        let shade = Shade::new(gradient);
        [before, after].map(|offset| shade.at(place(offset)))
    };
    let radial = Gradient::radial(at(0.0, 0.0), 10.0);
    for gradient in [hard(ten()), hard(radial)] {
        assert_eq!(
            colors(&gradient, |along| at(along * 10.0, 0.0)),
            [red, blue]
        );
        let next = |along: f32| at(10.0 + along * 10.0, 0.0);
        let repeated = gradient.clone().with_extend(Extend::Repeat);
        assert_eq!(colors(&repeated, next), [red, blue]);
        let back = |along: f32| at(20.0 - along * 10.0, 0.0);
        let reflected = gradient.with_extend(Extend::Reflect);
        assert_eq!(colors(&reflected, back), [red, blue]);
    }
    let conic = hard(Gradient::conic(at(0.0, 0.0), 0.0));
    let around = |along: f32| {
        let (y, x) = (along * std::f32::consts::TAU).sin_cos();
        at(100.0 * x, 100.0 * y)
    };
    assert_eq!(colors(&conic, around), [red, blue]);
}
