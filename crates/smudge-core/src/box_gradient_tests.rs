use crate::brush::{BoxGradient, Extend, Gradient, GradientShape};
use crate::geometry::{Color, Point, Rect};
use crate::style::{Length, pct};
use crate::theme::{ColorToken, Theme};

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const AREA: Rect = Rect {
    x0: 10.0,
    y0: 20.0,
    x1: 110.0,
    y1: 60.0,
};

fn resolved(gradient: BoxGradient) -> Gradient {
    gradient.resolve(AREA, &Theme::light())
}

fn two(gradient: BoxGradient) -> Gradient {
    resolved(gradient.with_color(RED).with_color(BLUE))
}

/// The ends of a linear gradient in whole pixels.
fn ends(gradient: &Gradient) -> [i32; 4] {
    let GradientShape::Linear { start, end } = gradient.shape() else {
        panic!("a linear gradient, not {gradient:?}");
    };
    [start.x, start.y, end.x, end.y].map(|at| at.round() as i32)
}

fn offsets(gradient: &Gradient) -> Vec<i32> {
    let stops = gradient.stops().iter();
    stops
        .map(|stop| (stop.offset * 100.0).round() as i32)
        .collect()
}

#[test]
fn a_linear_gradient_spans_its_box_in_every_direction() {
    let at = |angle| ends(&two(BoxGradient::linear(angle)));
    assert_eq!(at(0.0), [60, 60, 60, 20], "up");
    assert_eq!(at(90.0), [10, 40, 110, 40], "right");
    assert_eq!(at(180.0), [60, 20, 60, 60], "down");
    assert_eq!(at(-90.0), at(270.0));
    assert_eq!(at(45.0), [25, 75, 95, 5], "the corners get the end colors");
}

#[test]
fn colors_without_a_place_lie_evenly_between_their_neighbors() {
    let four = BoxGradient::linear(90.0)
        .with_color(RED)
        .with_color(BLUE)
        .with_color(RED)
        .with_color_at(BLUE, pct(60.0));
    assert_eq!(offsets(&resolved(four)), [0, 20, 40, 60]);
}

#[test]
fn a_place_before_the_last_one_makes_a_hard_edge() {
    let hard = BoxGradient::linear(90.0)
        .with_color_at(RED, Length::px(50.0))
        .with_color_at(BLUE, pct(10.0));
    assert_eq!(offsets(&resolved(hard)), [50, 50]);
}

#[test]
fn places_outside_the_box_keep_their_colors_there() {
    let wide = BoxGradient::linear(90.0)
        .with_color_at(RED, pct(-50.0))
        .with_color_at(BLUE, pct(150.0));
    let wide = resolved(wide);
    assert_eq!(ends(&wide), [-40, 40, 160, 40]);
    assert_eq!(offsets(&wide), [0, 100]);
}

#[test]
fn a_repeating_gradient_starts_again_after_its_last_color() {
    let stripes = BoxGradient::linear(90.0)
        .with_color_at(RED, Length::px(10.0))
        .with_color_at(BLUE, Length::px(30.0))
        .repeating();
    let stripes = resolved(stripes);
    assert_eq!(stripes.extend(), Extend::Repeat);
    assert_eq!(ends(&stripes), [20, 40, 40, 40]);
}

#[test]
fn circles_reach_the_farthest_corner_or_their_radius() {
    let shape = |gradient| two(gradient).shape();
    let center = Point { x: 60.0, y: 40.0 };
    let radius = 50.0_f32.hypot(20.0);
    assert_eq!(
        shape(BoxGradient::radial()),
        GradientShape::Radial { center, radius }
    );
    let own = BoxGradient::radial()
        .with_center(Length::px(5.0), pct(100.0))
        .with_radius(8.0);
    let center = Point { x: 15.0, y: 60.0 };
    assert_eq!(
        shape(own),
        GradientShape::Radial {
            center,
            radius: 8.0
        }
    );
}

#[test]
fn a_conic_gradient_starts_at_the_top() {
    let GradientShape::Conic { angle, .. } = two(BoxGradient::conic(0.0)).shape() else {
        panic!("a conic gradient");
    };
    assert_eq!(angle, -std::f32::consts::FRAC_PI_2);
}

#[test]
fn tokens_take_the_colors_of_the_theme() {
    let gradient = BoxGradient::linear(0.0).with_color(ColorToken::ACCENT);
    let shown = |theme: &Theme| gradient.resolve(AREA, theme).stops()[0].color;
    for theme in [Theme::light(), Theme::dark()] {
        assert_eq!(shown(&theme), theme.color(ColorToken::ACCENT));
    }
}

#[test]
fn bad_numbers_and_empty_boxes_give_a_gradient_that_draws() {
    let odd = [
        f32::NAN,
        f32::INFINITY,
        -f32::INFINITY,
        f32::MAX,
        1.0e30,
        0.0,
        -7.0,
    ];
    let areas = [
        AREA,
        Rect::default(),
        Rect::new(5.0, 5.0, 5.0, 90.0),
        Rect::new(f32::NAN, 0.0, f32::INFINITY, 1.0),
    ];
    let theme = Theme::light();
    for number in odd {
        let gradients = [
            BoxGradient::linear(number),
            BoxGradient::radial().with_radius(number),
            BoxGradient::radial().with_center(Length::px(number), pct(number)),
            BoxGradient::conic(number),
        ];
        for gradient in gradients {
            for repeats in [false, true] {
                let mut gradient = gradient.clone();
                gradient.repeats = repeats;
                for count in 0..4 {
                    for area in areas {
                        let stops = gradient.resolve(area, &theme).stops().len();
                        assert_eq!(stops, count);
                    }
                    gradient = gradient.with_color_at(RED, pct(number));
                }
            }
        }
    }
}
