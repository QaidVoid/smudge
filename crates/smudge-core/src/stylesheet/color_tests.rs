use crate::geometry::Color;

use super::{CssColor, parse_color};

fn literal(source: &str) -> Color {
    match parse_color(source).expect("the CSS color is supported") {
        CssColor::Literal(color) => color,
        other => panic!("{source} should resolve without a style context, got {other:?}"),
    }
}

#[test]
fn literal_hex_names_and_rgb_forms_round_to_8_bit_channels() {
    let cases = [
        ("#aC2", Color::rgb(170, 204, 34)),
        ("#1Bca", Color::rgba(17, 187, 204, 170)),
        ("#1e0064", Color::rgb(30, 0, 100)),
        ("#C08030F0", Color::rgba(192, 128, 48, 240)),
        ("Aqua", Color::rgb(0, 255, 255)),
        ("LightSlateGray", Color::rgb(119, 136, 153)),
        ("lightslategrey", Color::rgb(119, 136, 153)),
        ("rebeccapurple", Color::rgb(102, 51, 153)),
        ("transparent", Color::TRANSPARENT),
        ("rgb(1.5, -20, 260)", Color::rgb(2, 0, 255)),
        ("rgba(20%, 50%, 100%, .5)", Color::rgba(51, 128, 255, 128)),
        ("rgb(10 50% 3e1 / 25%)", Color::rgba(10, 128, 30, 64)),
        ("rgb(255 -1 128/200%)", Color::rgb(255, 0, 128)),
    ];
    for (source, expected) in cases {
        assert_eq!(literal(source), expected, "{source}");
    }
}

#[test]
fn hue_forms_and_perceptual_colors_match_reference_values() {
    let cases = [
        ("hsl(214 77% 53%)", Color::rgb(43, 123, 227)),
        ("hsla(214deg, 77%, 53%, .2)", Color::rgba(43, 123, 227, 51)),
        ("hsl(-.25turn 100% 50%)", Color::rgb(128, 0, 255)),
        ("hsl(200grad 100% 50%)", Color::rgb(0, 255, 255)),
        (
            "hsl(3.141592653589793rad 100% 50%)",
            Color::rgb(0, 255, 255),
        ),
        ("oklab(59.965% 0.165 0.083)", Color::rgb(216, 69, 63)),
        ("oklab(59.965% 41.25% 20.75%)", Color::rgb(216, 69, 63)),
        ("oklch(64% .18 260 / 25%)", Color::rgba(69, 136, 247, 64)),
    ];
    for (source, expected) in cases {
        assert_eq!(literal(source), expected, "{source}");
    }
}

#[test]
fn color_mix_respects_the_interpolation_space_weights_and_alpha() {
    let cases = [
        ("color-mix(in srgb, red, blue)", Color::rgb(128, 0, 128)),
        (
            "color-mix(in srgb-linear, red, blue)",
            Color::rgb(188, 0, 188),
        ),
        ("color-mix(in oklab, red, blue)", Color::rgb(140, 83, 162)),
        (
            "color-mix(in srgb, red 37.65%, transparent)",
            Color::rgba(255, 0, 0, 96),
        ),
        (
            "color-mix(in srgb, red 10%, blue 30%)",
            Color::rgba(64, 0, 191, 102),
        ),
        (
            "color-mix(in srgb, red 100%, blue 100%)",
            Color::rgb(128, 0, 128),
        ),
        (
            "color-mix(in srgb, rgb(127.4999 0 0), black 0%)",
            Color::rgb(127, 0, 0),
        ),
        (
            "color-mix(in srgb, transparent, transparent)",
            Color::TRANSPARENT,
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(literal(source), expected, "{source}");
    }
}

#[test]
fn contextual_colors_and_nested_functions_resolve_against_each_node() {
    let current = Color::rgb(24, 24, 24);
    let accent = Color::rgb(255, 0, 0);
    let foreground = Color::BLACK;
    let cases = [
        ("CurrentColor", current),
        ("AccentColor", accent),
        ("AccentColorText", foreground),
        (
            "color-mix(in srgb, contrast-color(CurrentColor), AccentColor)",
            Color::rgb(255, 128, 128),
        ),
        (
            "color-mix(in srgb, AccentColor 37.65%, transparent)",
            Color::rgba(255, 0, 0, 96),
        ),
        ("contrast-color(AccentColorText)", Color::WHITE),
    ];
    for (source, expected) in cases {
        let parsed = parse_color(source).expect("the contextual color parses");
        assert_eq!(
            parsed.resolve(current, accent, foreground),
            expected,
            "{source}"
        );
    }
    assert_eq!(literal("contrast-color(#757575)"), Color::WHITE);
    assert_eq!(literal("contrast-color(#767676)"), Color::BLACK);
    assert_eq!(literal("contrast-color(transparent)"), Color::WHITE);
}

#[test]
fn malformed_or_unsupported_colors_do_not_accept_a_valid_prefix() {
    for source in [
        "#1",
        "#12345",
        "#123é",
        "rgb(1., 2, 3)",
        "rgb(1 e2 3)",
        "rgb(1e400 2 3)",
        "rgb(1 2 3) no",
        "rgb(255, 50%, 0)",
        "rgba(1, 2, 3 / 1)",
        "rgba(1 2 3//.4)",
        "hsl(20, 80%, 50)",
        "hsl (20 80% 50%)",
        "oklab(1e10000 0 0)",
        "oklch(.7 .2 30radish)",
        "oklab(.5,.1,.1)",
        "contrast-color(red, yellow)",
        "color-mix(in p3, red, yellow)",
        "color-mix(in srgb, red 0%, yellow 0%)",
        "color-mix(in srgb, red 110%, yellow)",
        "color-mix(in srgb, red, yellow, green)",
        "color-mix(in srgb, red, rgb(20 4 5)",
        "color-mix(in srgb, red, rgb(20 4 5)))",
    ] {
        assert!(parse_color(source).is_err(), "{source}");
    }
}

#[test]
fn color_function_depth_is_bounded() {
    let last_supported = format!("{}white{}", "contrast-color(".repeat(32), ")".repeat(32));
    assert!(parse_color(&last_supported).is_ok());
    let too_deep = format!("contrast-color({last_supported})");
    assert_eq!(
        parse_color(&too_deep),
        Err("color functions nest at most 32 levels deep")
    );
}

#[test]
fn color_spelling_hints_only_suggest_nearby_valid_tokens() {
    use super::color_hint;

    for (source, expected) in [
        ("redd", Some("red")),
        ("ligthgoldenrodyellow", Some("lightgoldenrodyellow")),
        (" CurrentColr ", Some("currentColor")),
        ("accentcolourtext", Some("AccentColorText")),
        ("rbg(25 50 75)", Some("rgb")),
        ("contrsat-color(white)", Some("contrast-color")),
        ("rgb(25 nonsense 75)", None),
        ("red", None),
        ("1e200", None),
        ("#redd", None),
        ("%%%", None),
        ("redd black", None),
        ("completely-unrelated", None),
    ] {
        assert_eq!(color_hint(source), expected, "{source}");
    }
    assert_eq!(color_hint(&"r".repeat(1_048_576)), None);
}
