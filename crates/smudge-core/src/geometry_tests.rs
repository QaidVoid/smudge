use super::*;
use proptest::prelude::*;

fn any_rect() -> impl Strategy<Value = Rect> {
    (
        -1_000.0f32..1_000.0,
        -1_000.0f32..1_000.0,
        -1_000.0f32..1_000.0,
        -1_000.0f32..1_000.0,
    )
        .prop_map(|(x0, y0, x1, y1)| Rect::new(x0, y0, x1, y1))
}

fn any_non_empty_rect() -> impl Strategy<Value = Rect> {
    (
        -1_000.0f32..1_000.0,
        -1_000.0f32..1_000.0,
        0.001f32..2_000.0,
        0.001f32..2_000.0,
    )
        .prop_map(|(x, y, width, height)| {
            Rect::from_origin_size(Point { x, y }, Size { width, height })
        })
}

fn corners(rect: Rect) -> [Point; 4] {
    [
        Point {
            x: rect.x0,
            y: rect.y0,
        },
        Point {
            x: rect.x1,
            y: rect.y0,
        },
        Point {
            x: rect.x0,
            y: rect.y1,
        },
        Point {
            x: rect.x1,
            y: rect.y1,
        },
    ]
}

fn contains_rect(outer: Rect, inner: Rect) -> bool {
    !inner.is_empty()
        && inner.x0 >= outer.x0
        && inner.y0 >= outer.y0
        && inner.x1 <= outer.x1
        && inner.y1 <= outer.y1
}

proptest! {
    #[test]
    fn union_contains_every_corner_of_both_rects(
        a in any_non_empty_rect(),
        b in any_non_empty_rect(),
    ) {
        let union = a.union(b);
        for corner in corners(a).into_iter().chain(corners(b)) {
            prop_assert!(
                union.contains(corner),
                "union {:?} of {:?} and {:?} misses {:?}",
                union,
                a,
                b,
                corner
            );
        }
    }

    #[test]
    fn intersect_is_empty_or_inside_both_rects(a in any_rect(), b in any_rect()) {
        let intersection = a.intersect(b);
        if !intersection.is_empty() {
            prop_assert!(
                contains_rect(a, intersection),
                "intersection {:?} of {:?} and {:?} escapes the first",
                intersection,
                a,
                b
            );
            prop_assert!(
                contains_rect(b, intersection),
                "intersection {:?} of {:?} and {:?} escapes the second",
                intersection,
                a,
                b
            );
        }
    }

    #[test]
    fn from_logical_covers_every_pixel_the_rect_touches(
        rect in (-16.0f32..48.0, -16.0f32..48.0, -16.0f32..48.0, -16.0f32..48.0)
            .prop_map(|(x0, y0, x1, y1)| Rect::new(x0, y0, x1, y1)),
        scale in 0.5f32..4.0,
        surface_width in 1u32..64,
        surface_height in 1u32..64,
    ) {
        let scaled = Rect::new(
            rect.x0 * scale,
            rect.y0 * scale,
            rect.x1 * scale,
            rect.y1 * scale,
        );
        let covered = PixelRect::from_logical(rect, scale, surface_width, surface_height);
        for y in 0..surface_height {
            for x in 0..surface_width {
                let pixel = Rect::new(x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0);
                if scaled.intersect(pixel).is_empty() {
                    continue;
                }
                let touched = PixelRect { x, y, width: 1, height: 1 };
                prop_assert!(
                    covered.is_some_and(|covered| covered.contains_rect(touched)),
                    "damage {:?} misses pixel {:?} touched by {:?} at scale {}",
                    covered,
                    (x, y),
                    scaled,
                    scale
                );
            }
        }
    }

    #[test]
    fn from_logical_claims_no_pixel_for_a_rect_without_area(
        x in -16.0f32..48.0,
        y in -16.0f32..48.0,
        length in 0.0f32..32.0,
        inverted in 0.0f32..2.0,
        scale in 0.5f32..4.0,
        width in 0u32..64,
        height in 0u32..64,
    ) {
        for rect in [
            Rect::new(x, y, x - inverted, y + length),
            Rect::new(x, y, x + length, y - inverted),
        ] {
            prop_assert_eq!(PixelRect::from_logical(rect, scale, width, height), None);
        }
    }

    #[test]
    fn from_logical_never_extends_beyond_the_surface(
        rect in any_rect(),
        scale in 0.5f32..4.0,
        surface_width in 1u32..512,
        surface_height in 1u32..512,
    ) {
        if let Some(pixel_rect) = PixelRect::from_logical(rect, scale, surface_width, surface_height) {
            prop_assert!(pixel_rect.width > 0 && pixel_rect.height > 0, "empty damage {:?}", pixel_rect);
            prop_assert!(
                u64::from(pixel_rect.x) + u64::from(pixel_rect.width) <= u64::from(surface_width),
                "damage {:?} overflows the surface width {}",
                pixel_rect,
                surface_width
            );
            prop_assert!(
                u64::from(pixel_rect.y) + u64::from(pixel_rect.height) <= u64::from(surface_height),
                "damage {:?} overflows the surface height {}",
                pixel_rect,
                surface_height
            );
        }
    }
}

#[test]
fn union_ignores_an_empty_rect() {
    let rect = Rect::new(1.0, 2.0, 3.0, 4.0);
    assert_eq!(rect.union(Rect::default()), rect);
    assert_eq!(Rect::default().union(rect), rect);
    assert!(Rect::default().union(Rect::default()).is_empty());
}

#[test]
fn pixel_union_ignores_an_empty_rect() {
    let rect = PixelRect {
        x: 10,
        y: 20,
        width: 5,
        height: 5,
    };
    assert_eq!(PixelRect::default().union(rect), rect);
    assert_eq!(rect.union(PixelRect::default()), rect);
}

#[test]
fn from_logical_returns_none_for_an_unusable_scale() {
    let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
    for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(PixelRect::from_logical(rect, scale, 50, 50), None);
    }
}

#[test]
fn from_logical_returns_none_for_a_rect_outside_the_surface() {
    let right_of_surface = Rect::new(100.0, 100.0, 200.0, 200.0);
    let left_of_surface = Rect::new(-200.0, -200.0, -100.0, -100.0);
    assert_eq!(PixelRect::from_logical(right_of_surface, 1.0, 50, 50), None);
    assert_eq!(PixelRect::from_logical(left_of_surface, 1.0, 50, 50), None);
}

#[test]
fn from_logical_returns_none_for_a_non_finite_coordinate() {
    let nan_x0 = Rect::new(f32::NAN, 0.0, 10.0, 10.0);
    let infinite_x1 = Rect::new(0.0, 0.0, f32::INFINITY, 10.0);
    assert_eq!(PixelRect::from_logical(nan_x0, 1.0, 50, 50), None);
    assert_eq!(PixelRect::from_logical(infinite_x1, 1.0, 50, 50), None);
}

#[test]
fn from_logical_returns_none_for_a_zero_width_rect() {
    let zero_width = Rect::new(10.0, 10.0, 10.0, 20.0);
    let zero_height = Rect::new(10.0, 10.0, 20.0, 10.0);
    assert_eq!(PixelRect::from_logical(zero_width, 1.0, 50, 50), None);
    assert_eq!(PixelRect::from_logical(zero_height, 1.0, 50, 50), None);
}

#[test]
fn from_logical_claims_no_pixel_for_an_empty_rect_at_fractional_edges() {
    let empty = [
        Rect::new(0.5, 0.0, 0.5, 1.0),
        Rect::new(0.6, 0.0, 0.5, 1.0),
        Rect::new(0.0, 0.5, 1.0, 0.5),
        Rect::new(0.0, 0.6, 1.0, 0.5),
        Rect::new(-0.5, -0.5, -0.5, 4.0),
    ];
    for rect in empty {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            assert_eq!(
                PixelRect::from_logical(rect, scale, 10, 10),
                None,
                "{rect:?} at {scale}"
            );
        }
    }
    let first_pixel = Some(PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    });
    for sliver in [Rect::new(0.5, 0.0, 0.6, 1.0), Rect::new(0.0, 0.5, 1.0, 0.6)] {
        assert_eq!(PixelRect::from_logical(sliver, 1.0, 10, 10), first_pixel);
        assert_eq!(PixelRect::from_logical(sliver, 1.0, 0, 10), None);
        assert_eq!(PixelRect::from_logical(sliver, 1.0, 10, 0), None);
    }
}

#[test]
fn from_logical_clamps_a_partly_visible_rect() {
    let rect = Rect::new(-10.0, -10.0, 5.0, 5.0);
    assert_eq!(
        PixelRect::from_logical(rect, 1.0, 20, 20),
        Some(PixelRect {
            x: 0,
            y: 0,
            width: 5,
            height: 5,
        })
    );
}

#[test]
fn from_logical_rounds_outward_at_a_fractional_scale() {
    let rect = Rect::new(1.0, 1.0, 2.0, 2.0);
    assert_eq!(
        PixelRect::from_logical(rect, 0.5, 10, 10),
        Some(PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        })
    );
}

/// A palette written as hue, saturation and lightness with the 8-bit color
/// each entry converts to.
const PALETTE: [(f32, f32, f32, Color); 17] = [
    (230.0, 0.15, 0.98, Color::rgb(249, 249, 251)),
    (230.0, 0.10, 0.95, Color::rgb(241, 241, 244)),
    (240.0, 0.10, 0.13, Color::rgb(30, 30, 36)),
    (230.0, 0.08, 0.45, Color::rgb(106, 109, 124)),
    (214.0, 0.77, 0.53, Color::rgb(43, 123, 227)),
    (230.0, 0.12, 0.85, Color::rgb(212, 214, 221)),
    (230.0, 0.10, 0.90, Color::rgb(227, 228, 232)),
    (155.0, 0.63, 0.38, Color::rgb(36, 158, 107)),
    (2.0, 0.58, 0.55, Color::rgb(207, 78, 74)),
    (220.0, 0.15, 0.09, Color::rgb(20, 22, 26)),
    (220.0, 0.12, 0.13, Color::rgb(29, 32, 37)),
    (220.0, 0.10, 0.93, Color::rgb(235, 237, 239)),
    (220.0, 0.08, 0.55, Color::rgb(131, 137, 149)),
    (214.0, 0.85, 0.65, Color::rgb(90, 156, 242)),
    (220.0, 0.12, 0.22, Color::rgb(49, 54, 63)),
    (220.0, 0.10, 0.18, Color::rgb(41, 44, 50)),
    (37.0, 0.70, 0.52, Color::rgb(218, 153, 47)),
];

#[test]
fn hsl_converts_a_palette() {
    for (hue, saturation, lightness, expected) in PALETTE {
        assert_eq!(
            Color::hsl(hue, saturation, lightness),
            expected,
            "hsl({hue}, {saturation}, {lightness})"
        );
    }
}

#[test]
fn hsl_gives_the_primaries_at_full_saturation() {
    const PRIMARIES: [(f32, (u8, u8, u8)); 6] = [
        (0.0, (255, 0, 0)),
        (60.0, (255, 255, 0)),
        (120.0, (0, 255, 0)),
        (180.0, (0, 255, 255)),
        (240.0, (0, 0, 255)),
        (300.0, (255, 0, 255)),
    ];
    for (hue, expected) in PRIMARIES {
        let color = Color::hsl(hue, 1.0, 0.5);
        assert_eq!((color.r, color.g, color.b), expected, "hue {hue}");
    }
}

#[test]
fn hsl_gives_gray_at_zero_saturation() {
    let white = Color::hsl(90.0, 0.0, 1.0);
    let black = Color::hsl(90.0, 0.0, 0.0);
    let gray = Color::hsl(90.0, 0.0, 0.5);
    assert_eq!((white.r, white.g, white.b, white.a), (255, 255, 255, 255));
    assert_eq!((black.r, black.g, black.b), (0, 0, 0));
    assert_eq!((gray.r, gray.g, gray.b), (128, 128, 128));
}

#[test]
fn hsl_wraps_the_hue() {
    for saturation in [0.0, 0.3, 1.0] {
        for lightness in [0.1, 0.5, 0.9] {
            assert_eq!(
                Color::hsl(370.0, saturation, lightness),
                Color::hsl(10.0, saturation, lightness),
                "a hue over 360 wraps"
            );
            assert_eq!(
                Color::hsl(-50.0, saturation, lightness),
                Color::hsl(310.0, saturation, lightness),
                "a negative hue wraps"
            );
        }
    }
}

#[test]
fn hsl_clamps_its_inputs_and_reads_non_finite_values_as_zero() {
    let white = Color::hsl(120.0, 1.5, 1.2);
    let black = Color::hsl(120.0, 0.5, -0.2);
    assert_eq!((white.r, white.g, white.b), (255, 255, 255));
    assert_eq!((black.r, black.g, black.b), (0, 0, 0));
    assert_eq!(
        Color::hsl(90.0, 1.5, 0.25),
        Color::hsl(90.0, 1.0, 0.25),
        "a saturation over 1 clamps to full"
    );
    assert_eq!(
        Color::hsl(0.0, -0.5, 0.5),
        Color::hsl(0.0, 0.0, 0.5),
        "a negative saturation clamps to none"
    );
    assert_eq!(
        Color::hsl(f32::NAN, 1.0, 0.7),
        Color::hsl(0.0, 1.0, 0.7),
        "a NaN hue reads as zero"
    );
    assert_eq!(
        Color::hsl(120.0, 1.0, f32::NAN),
        Color::BLACK,
        "a NaN lightness reads as black"
    );
    assert_eq!(
        Color::hsl(120.0, 1.0, f32::INFINITY),
        Color::BLACK,
        "an infinite lightness reads as zero too"
    );
    assert_eq!(
        Color::hsl(120.0, f32::NEG_INFINITY, 0.5),
        Color::hsl(120.0, 0.0, 0.5),
        "a negative infinite saturation reads as zero"
    );
    assert_eq!(
        Color::hsl(120.0, f32::INFINITY, 0.5),
        Color::hsl(120.0, 0.0, 0.5),
        "a positive infinite saturation reads as zero too"
    );
    assert_eq!(
        Color::hsl(f32::INFINITY, 1.0, 0.7),
        Color::hsl(0.0, 1.0, 0.7),
        "an infinite hue reads as zero"
    );
}

#[test]
fn hsla_keeps_its_alpha_and_hsl_builds_a_const() {
    const SKY: Color = Color::hsl(214.0, 0.77, 0.53);
    let translucent = Color::hsla(214.0, 0.77, 0.53, 77);
    assert_eq!(SKY, Color::rgb(43, 123, 227));
    assert_eq!(
        (translucent.r, translucent.g, translucent.b, translucent.a),
        (43, 123, 227, 77)
    );
    assert!(Color::hsl(0.0, 0.0, 0.0).is_opaque());
}

#[test]
fn logical_damage_stays_inside_a_surface_whose_f32_width_rounds_up() {
    let rect = PixelRect::from_logical(Rect::new(0.0, 0.0, 20_000_000.0, 1.0), 1.0, 16_777_219, 1);
    assert_eq!(
        rect,
        Some(PixelRect {
            x: 0,
            y: 0,
            width: 16_777_219,
            height: 1
        })
    );
}
