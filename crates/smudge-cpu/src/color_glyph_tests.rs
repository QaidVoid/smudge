//! Tests for the gradients a color glyph's paint refuses.

use skrifa::color::{Brush, ColorStop, Extend};
use skrifa::raw::types::Point;
use tiny_skia::Transform;

use super::malformed;

const STOPS: &[ColorStop] = &[
    ColorStop {
        offset: 0.0,
        palette_index: 0,
        alpha: 1.0,
    },
    ColorStop {
        offset: 1.0,
        palette_index: 0,
        alpha: 1.0,
    },
];

fn radial(r0: f32, x: f32) -> Brush<'static> {
    Brush::RadialGradient {
        c0: Point::new(x, 0.0),
        r0,
        c1: Point::new(10.0, 0.0),
        r1: 20.0,
        color_stops: STOPS,
        extend: Extend::Pad,
    }
}

#[test]
fn gradients_with_broken_geometry_fail_the_paint() {
    let identity = Transform::identity();
    assert!(!malformed(&radial(0.0, 0.0), identity));
    assert!(malformed(&radial(-1.0, 0.0), identity), "negative radius");
    assert!(
        malformed(&radial(0.0, f32::NAN), identity),
        "non-finite center"
    );
    assert!(
        malformed(
            &radial(0.0, 0.0),
            Transform::from_row(1.0, 2.0, 2.0, 4.0, 0.0, 0.0)
        ),
        "a transform that flattens the gradient"
    );
    let solid = Brush::Solid {
        palette_index: 0,
        alpha: 1.0,
    };
    assert!(!malformed(
        &solid,
        Transform::from_row(0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
    ));
}

#[test]
fn a_png_claiming_another_size_is_refused_before_its_pixels_are_allocated() {
    use skrifa::MetadataProvider as _;
    use skrifa::bitmap::BitmapData;

    for (claimed, expected) in [((3000, 3000), false), ((1, 1), false), ((0, 0), true)] {
        let font = if expected {
            smudge_test::CBDT_FONT.to_vec()
        } else {
            smudge_test::resize_cbdt_images(smudge_test::CBDT_FONT, claimed.0, claimed.1)
                .expect("the font has CBDT")
        };
        let face = skrifa::FontRef::new(&font).expect("the face parses");
        let strikes = face.bitmap_strikes();
        let bitmap = strikes
            .iter()
            .find_map(|strike| strike.get(skrifa::GlyphId::new(1)))
            .expect("the emoji has a bitmap");
        let BitmapData::Png(data) = bitmap.data else {
            panic!("the test font stores PNG bitmaps");
        };
        assert_eq!(
            super::png_reader(data, bitmap.width, bitmap.height).is_some(),
            expected,
            "a header claiming {claimed:?}"
        );
    }
}
