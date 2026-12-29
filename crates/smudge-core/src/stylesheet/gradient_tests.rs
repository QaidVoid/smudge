use super::{CssLength, gradient};
use crate::brush::BoxGradient;
use crate::geometry::Color;
use crate::style::{Length, pct};

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn parsed(input: &str) -> Result<BoxGradient, String> {
    let gradient = gradient(input).expect("a gradient function")?;
    Ok(gradient.resolve(
        &|color| color.resolve(Color::BLACK, Color::BLACK, Color::WHITE),
        &|length| match length {
            CssLength::Px(length) => Length::px(length),
            CssLength::Percent(part) => pct(part),
            other => panic!("no such length: {other:?}"),
        },
    ))
}

fn ends(gradient: BoxGradient) -> BoxGradient {
    gradient.with_color(RED).with_color(BLUE)
}

#[test]
fn each_way_to_write_a_direction_is_read() {
    let written = [
        ("linear-gradient(red, blue)", 180.0),
        ("linear-gradient(to top, red, blue)", 0.0),
        ("linear-gradient(to left, red, blue)", -90.0),
        ("Linear-Gradient(/* right */ to RIGHT, red, blue)", 90.0),
        ("linear-gradient(0.25turn, red, blue)", 90.0),
        ("linear-gradient(100grad, red, blue)", 90.0),
        ("linear-gradient(-30deg, red, blue)", -30.0),
        ("linear-gradient(0, red, blue)", 0.0),
    ];
    for (input, angle) in written {
        assert_eq!(
            parsed(input),
            Ok(ends(BoxGradient::linear(angle))),
            "{input}"
        );
    }
    let corner = parsed("linear-gradient(to bottom right, red, blue)");
    assert_eq!(
        corner,
        parsed("linear-gradient(to right bottom, red, blue)")
    );
    assert_ne!(corner, parsed("linear-gradient(135deg, red, blue)"));
}

#[test]
fn places_and_repetition_are_read() {
    let stripes = BoxGradient::linear(90.0)
        .with_color_at(RED, Length::px(0.0))
        .with_color_at(RED, Length::px(4.0))
        .with_color_at(BLUE, pct(-20.0))
        .repeating();
    let input = "repeating-linear-gradient(90deg, red 0 4px, rgb(0, 0, 255) -20%)";
    assert_eq!(parsed(input), Ok(stripes));
    let disc = BoxGradient::radial()
        .with_radius(9.0)
        .with_center(pct(100.0), Length::px(3.0));
    let input = "radial-gradient(circle 9px at right 3px, red, blue)";
    assert_eq!(parsed(input), Ok(ends(disc)));
    let top = BoxGradient::radial().with_center(pct(50.0), pct(0.0));
    assert_eq!(
        parsed("radial-gradient(circle at top, red, blue)"),
        Ok(ends(top))
    );
    let turned = BoxGradient::conic(45.0)
        .with_center(pct(0.0), pct(50.0))
        .with_color(RED)
        .with_color_at(BLUE, pct(25.0));
    let input = "conic-gradient(from 45deg at left, red, blue 90deg)";
    assert_eq!(parsed(input), Ok(turned));
}

#[test]
fn what_no_renderer_draws_is_refused_by_its_name() {
    let refused = [
        ("linear-gradient(in oklab, red, blue)", "'in oklab'"),
        (
            "linear-gradient(to right in hsl longer hue, red, blue)",
            "'in hsl'",
        ),
        ("radial-gradient(red, blue)", "circle"),
        ("radial-gradient(ellipse at top, red, blue)", "circle"),
        (
            "radial-gradient(circle closest-side, red, blue)",
            "'closest-side'",
        ),
        (
            "repeating-conic-gradient(red, blue 20deg)",
            "'repeating-conic-gradient()'",
        ),
        ("mesh-gradient(red, blue)", "'mesh-gradient()'"),
        ("linear-gradient(red, 30%, blue)", "place without a color"),
        ("linear-gradient(red)", "two colors"),
        ("linear-gradient()", ""),
        ("linear-gradient(,)", ""),
        ("linear-gradient(red, blue,)", ""),
        ("linear-gradient(to, red, blue)", "side"),
        ("linear-gradient(to left right, red, blue)", "one side"),
        ("linear-gradient(red 1% 2% 3%, blue)", "two places"),
        ("conic-gradient(from, red, blue)", "angle"),
        ("conic-gradient(from 2deg red, red, blue)", "'at'"),
        ("radial-gradient(circle at, red, blue)", "'at'"),
        ("radial-gradient(circle at 1px 2px 3px, red, blue)", "'at'"),
        ("linear-gradient(1e99deg, red, blue)", ""),
    ];
    for (input, part) in refused {
        let error = parsed(input).expect_err(input);
        assert!(error.contains(part), "{input}: {error}");
    }
}

#[test]
fn a_color_is_no_gradient() {
    assert!(gradient("red").is_none());
    assert!(gradient("rgb(1, 2, 3)").is_none());
}
