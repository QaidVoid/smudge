//! Tests for the checks that keep corrupt color tables away from vello.

use std::sync::Arc;

use smudge_core::paint::FontBlob;

use super::ColorChecks;

fn blob(data: Vec<u8>, id: u64) -> FontBlob {
    FontBlob {
        id,
        data: Arc::new(data),
        index: 0,
    }
}

/// The glyphs of the COLR test font: the two COLRv1 emoji, the COLRv0 star
/// and a layer glyph with only an outline.
const COLR_GLYPHS: [u32; 4] = [1, 2, 3, 4];

/// The glyphs of the CBDT test font: the heart and the grinning face.
const CBDT_GLYPHS: [u32; 2] = [1, 2];

/// The offset inside the COLR table of the test font where the offsets of
/// its layer list start, so flipping from there breaks the layers of each
/// COLRv1 glyph while the glyph itself still resolves.
fn layers_start() -> usize {
    let colr = smudge_test::table(smudge_test::COLR_FONT, b"COLR").expect("the font has COLR");
    let read_u32 =
        |at: usize| u32::from_be_bytes(colr[at..at + 4].try_into().expect("four bytes")) as usize;
    read_u32(18) + 4
}

#[test]
fn clean_color_glyphs_go_to_vello() {
    let mut checks = ColorChecks::default();
    let colr = blob(smudge_test::COLR_FONT.to_vec(), 1);
    let cbdt = blob(smudge_test::CBDT_FONT.to_vec(), 2);
    assert!(!checks.plain(&colr) && !checks.plain(&cbdt));
    for glyph in COLR_GLYPHS {
        assert!(checks.drawable(&colr, &[], glyph), "COLR glyph {glyph}");
    }
    for glyph in CBDT_GLYPHS {
        assert!(checks.drawable(&cbdt, &[], glyph), "CBDT glyph {glyph}");
    }
}

#[test]
fn glyphs_whose_color_tables_are_corrupt_are_kept_from_vello() {
    let mut checks = ColorChecks::default();
    let flipped = |font: &[u8], tag: &[u8; 4], start: usize| {
        smudge_test::flip_table_bytes(font, tag, start, 1).expect("the font has the table")
    };
    let broken_paint = blob(flipped(smudge_test::COLR_FONT, b"COLR", layers_start()), 3);
    let broken_palette = blob(flipped(smudge_test::COLR_FONT, b"CPAL", 0), 4);
    let broken_png = blob(
        smudge_test::break_cbdt_images(smudge_test::CBDT_FONT).expect("the font has CBDT"),
        5,
    );
    for glyph in [1, 2] {
        assert!(
            !checks.drawable(&broken_paint, &[], glyph),
            "COLR glyph {glyph}"
        );
    }
    for glyph in [1, 2, 3] {
        assert!(
            !checks.drawable(&broken_palette, &[], glyph),
            "CPAL glyph {glyph}"
        );
    }
    assert!(
        checks.drawable(&broken_palette, &[], 4),
        "a glyph with no color data needs no palette"
    );
    for glyph in CBDT_GLYPHS {
        assert!(
            !checks.drawable(&broken_png, &[], glyph),
            "CBDT glyph {glyph}"
        );
    }
}

#[test]
fn bitmaps_whose_png_claims_another_size_are_kept_from_vello() {
    let mut checks = ColorChecks::default();
    for (index, (width, height)) in [(3000, 3000), (u32::MAX, 1), (1, 1)]
        .into_iter()
        .enumerate()
    {
        let font = smudge_test::resize_cbdt_images(smudge_test::CBDT_FONT, width, height)
            .expect("the font has CBDT");
        let font = FontBlob {
            id: 900 + index as u64,
            data: Arc::new(font),
            index: 0,
        };
        for glyph in [1, 2] {
            assert!(
                !checks.drawable(&font, &[], glyph),
                "glyph {glyph} claiming {width} by {height}"
            );
        }
    }
}

#[test]
fn gradients_the_cpu_refuses_keep_a_glyph_from_vello() {
    use skrifa::color::{Brush, ColorPainter, ColorStop, Extend, Transform};
    use skrifa::raw::types::Point;

    use super::Checker;

    let stops = [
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
    let radial = |r0: f32, x: f32| Brush::RadialGradient {
        c0: Point::new(x, 0.0),
        r0,
        c1: Point::new(10.0, 0.0),
        r1: 20.0,
        color_stops: &stops,
        extend: Extend::Pad,
    };
    let verdict = |flatten: bool, brush: Brush<'_>| {
        let mut checker = Checker {
            valid: true,
            transforms: vec![Transform::default()],
        };
        if flatten {
            checker.push_transform(Transform {
                xx: 1.0,
                yx: 2.0,
                xy: 2.0,
                yy: 4.0,
                dx: 0.0,
                dy: 0.0,
            });
        }
        checker.fill(brush);
        checker.valid
    };
    assert!(verdict(false, radial(0.0, 0.0)));
    assert!(!verdict(false, radial(-1.0, 0.0)), "negative radius");
    assert!(
        !verdict(false, radial(0.0, f32::INFINITY)),
        "non-finite center"
    );
    assert!(
        !verdict(true, radial(0.0, 0.0)),
        "a transform that flattens it"
    );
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
