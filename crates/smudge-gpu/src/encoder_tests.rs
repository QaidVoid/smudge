//! Tests for display list encoding and visibility.

use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{
    DisplayList, External, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
};

use super::{Encoder, Visibility, downscale, fitted_side, fitted_size};

/// A display list that draws each of `images` once.
fn list_of(images: &[&Image]) -> DisplayList {
    let mut list = DisplayList::new();
    for image in images {
        list.push_op(PaintOp::Image {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            radius: Corners::ZERO,
            image: (*image).clone(),
            tint: None,
        });
    }
    list.finish();
    list
}

/// The side of the square surface the tests encode for.
const SURFACE: u32 = 64;

/// A frame of `list` at scale 1.
fn frame_of<'a>(list: &'a DisplayList, externals: &'a ExternalTable) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals,
        damage: &[],
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    }
}

/// Encodes one frame of `list` for the test surface.
fn encode(encoder: &mut Encoder, list: &DisplayList) {
    encoder.encode(&frame_of(list, &ExternalTable::default()), SURFACE, SURFACE);
}

/// A display list that draws `image` over `rect`, inside a clip of `clip`
/// when one is given.
fn list_drawing(image: &Image, rect: Rect, clip: Option<Rect>) -> DisplayList {
    let mut list = DisplayList::new();
    if let Some(clip) = clip {
        list.push_clip(clip);
    }
    list.push_op(PaintOp::Image {
        rect,
        radius: Corners::ZERO,
        image: image.clone(),
        tint: None,
    });
    if clip.is_some() {
        list.pop_clip();
    }
    list.finish();
    list
}

/// Returns whether the encoder holds a brush of `image` at any size.
fn cached(encoder: &Encoder, image: &Image) -> bool {
    encoder
        .images
        .brushes
        .keys()
        .any(|(id, _)| *id == image.id())
}

/// A fresh two-pixel image with an id of its own.
fn image() -> Image {
    Image::from_premultiplied_rgba(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255])
        .expect("two pixels fill the buffer")
}

#[test]
fn base_and_overlay_frames_use_their_own_external_fallbacks() {
    let with_fallback = |source_id, fallback: &Image| {
        let mut externals = ExternalTable::default();
        let id = externals.insert(Rc::new(External::new(
            source_id,
            0,
            Some(fallback.clone()),
            None,
        )));
        let mut list = DisplayList::new();
        list.push_op(PaintOp::External {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            radius: Corners::ZERO,
            id,
        });
        list.finish();
        (list, externals)
    };
    let base = image();
    let over = image();
    let (base_list, base_externals) = with_fallback(1, &base);
    let (over_list, over_externals) = with_fallback(2, &over);
    let frame = FrameOutput {
        list: &base_list,
        externals: &base_externals,
        damage: &[],
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    };
    let mut encoder = Encoder::new(8192);
    encoder.encode(&frame, SURFACE, SURFACE);
    assert!(cached(&encoder, &base));
    assert!(!cached(&encoder, &over));

    let overlay = FrameOutput {
        list: &over_list,
        externals: &over_externals,
        ..frame
    };
    encoder.append(&overlay, SURFACE, SURFACE);
    assert!(cached(&encoder, &over));
}

#[test]
fn an_image_stays_cached_for_two_unused_frames_and_leaves_on_the_third() {
    let kept = image();
    let dropped = image();
    let mut encoder = Encoder::new(8192);
    encode(&mut encoder, &list_of(&[&kept, &dropped]));
    assert!(cached(&encoder, &dropped));

    let without = list_of(&[&kept]);
    for frame in 1..=2 {
        encode(&mut encoder, &without);
        assert!(
            cached(&encoder, &dropped),
            "unused for {frame} frames, the image is still cached"
        );
    }
    encode(&mut encoder, &without);
    assert!(
        !cached(&encoder, &dropped),
        "unused for three frames, the image leaves the cache"
    );
    assert!(cached(&encoder, &kept), "an image drawn every frame stays");
    assert_eq!(encoder.images.brushes.len(), 1);
}

#[test]
fn an_evicted_image_is_cached_again_under_its_own_id() {
    let image = image();
    let mut encoder = Encoder::new(8192);
    encode(&mut encoder, &list_of(&[&image]));
    for _ in 0..3 {
        encode(&mut encoder, &list_of(&[]));
    }
    assert!(encoder.images.brushes.is_empty());
    encode(&mut encoder, &list_of(&[&image]));
    let (brush, _) = &encoder.images.brushes[&(image.id(), 2)];
    assert_eq!(brush.image.data.data(), image.pixels());
}

#[test]
fn repeated_rounded_draws_reference_the_same_image_upload() {
    use vello::low_level::vello_encoding::Patch;

    let source = image();
    let mut encoder = Encoder::new(SURFACE);
    let mut upload_id = |radius| {
        let mut list = DisplayList::new();
        list.push_op(PaintOp::Image {
            rect: Rect::new(0.5, 0.0, 16.5, 16.0),
            radius: Corners::all(radius),
            image: source.clone(),
            tint: None,
        });
        list.finish();
        encode(&mut encoder, &list);
        let encoding = encoder.scene().encoding();
        assert_eq!(encoding.n_paths, 1, "the image has one boundary");
        let [Patch::Image { image, .. }] = encoding.resources.patches.as_slice() else {
            panic!("the scene must reference one image upload");
        };
        image.data.id()
    };
    assert_eq!(upload_id(2.0), upload_id(4.0));
}

#[test]
fn the_brush_shares_the_image_pixels_instead_of_copying_them() {
    let image = image();
    let mut encoder = Encoder::new(8192);
    encode(&mut encoder, &list_of(&[&image]));
    let (brush, _) = &encoder.images.brushes[&(image.id(), 2)];
    assert_eq!(
        brush.image.data.data().as_ptr(),
        image.pixels().as_ptr(),
        "the blob points at the image's own buffer"
    );
}

#[test]
fn an_image_within_the_limit_keeps_its_size() {
    assert_eq!(fitted_size(100, 40, 8192), (100, 40));
    assert_eq!(fitted_size(8192, 8192, 8192), (8192, 8192));
}

#[test]
fn an_oversized_image_fits_its_longer_side_and_keeps_the_aspect_ratio() {
    assert_eq!(fitted_size(9000, 400, 8192), (8192, 364));
    assert_eq!(fitted_size(400, 9000, 8192), (364, 8192));
    assert_eq!(fitted_size(10_000, 10_000, 2048), (2048, 2048));
    assert_eq!(fitted_size(3000, 1500, 2048), (2048, 1024));
}

#[test]
fn a_sliver_never_shrinks_below_one_pixel() {
    assert_eq!(fitted_size(100_000, 1, 8192), (8192, 1));
    assert_eq!(fitted_size(u32::MAX, u32::MAX, 8192), (8192, 8192));
}

#[test]
fn downscaling_averages_the_block_each_pixel_covers() {
    // Four by two pixels to two by one: each target pixel averages a two by
    // two block, rounded to the nearest value.
    let pixels = [
        [10, 0, 0, 255],
        [20, 0, 0, 255],
        [0, 0, 0, 0],
        [0, 0, 100, 100],
        [30, 0, 0, 255],
        [41, 0, 0, 255],
        [0, 0, 0, 0],
        [0, 0, 101, 101],
    ]
    .concat();
    assert_eq!(
        downscale(&pixels, 4, 2, 2, 1),
        [25, 0, 0, 255, 0, 0, 50, 50]
    );
}

#[test]
fn an_oversized_image_is_cached_at_its_fitted_size() {
    let wide = Image::from_premultiplied_rgba(40, 10, vec![255; 40 * 10 * 4])
        .expect("the pixels fill the buffer");
    let mut encoder = Encoder::new(16);
    encode(&mut encoder, &list_of(&[&wide]));
    let (brush, _) = &encoder.images.brushes[&(wide.id(), 16)];
    assert_eq!((brush.image.width, brush.image.height), (16, 4));
    assert_eq!(brush.image.data.data(), &[255; 16 * 4 * 4][..]);
}

#[test]
fn an_image_outside_its_clip_is_left_out_of_the_atlas() {
    let image = image();
    let mut encoder = Encoder::new(8192);
    let clip = Some(Rect::new(0.0, 0.0, 16.0, 16.0));
    encode(
        &mut encoder,
        &list_drawing(&image, Rect::new(20.0, 20.0, 28.0, 28.0), clip),
    );
    assert!(
        !cached(&encoder, &image),
        "a clipped-out image is not handed over"
    );

    encode(
        &mut encoder,
        &list_drawing(&image, Rect::new(12.0, 12.0, 20.0, 20.0), clip),
    );
    assert!(
        cached(&encoder, &image),
        "a partly visible image is handed over"
    );
}

#[test]
fn an_image_past_the_surface_is_left_out_of_the_atlas() {
    let image = image();
    let mut encoder = Encoder::new(8192);
    encode(
        &mut encoder,
        &list_drawing(&image, Rect::new(70.0, 0.0, 90.0, 8.0), None),
    );
    assert!(!cached(&encoder, &image));
}

#[test]
fn an_image_with_a_non_finite_rect_is_left_out() {
    let image = image();
    let mut encoder = Encoder::new(8192);
    for rect in [
        Rect::new(0.0, 0.0, f32::INFINITY, 8.0),
        Rect::new(f32::NEG_INFINITY, 0.0, 8.0, 8.0),
        Rect::new(0.0, 0.0, 8.0, f32::NAN),
    ] {
        encode(&mut encoder, &list_drawing(&image, rect, None));
        assert!(!cached(&encoder, &image), "{rect:?} draws nothing");
    }
}

#[test]
fn a_large_image_is_cached_at_the_power_of_two_above_its_drawn_size() {
    let photo = Image::from_premultiplied_rgba(400, 300, vec![200; 400 * 300 * 4])
        .expect("the pixels fill the buffer");
    let mut encoder = Encoder::new(8192);
    encode(
        &mut encoder,
        &list_drawing(&photo, Rect::new(4.0, 4.0, 40.0, 31.0), None),
    );
    let (brush, _) = &encoder.images.brushes[&(photo.id(), 64)];
    assert_eq!((brush.image.width, brush.image.height), (64, 48));
}

#[test]
fn the_fitted_side_keeps_a_texel_per_drawn_pixel_on_both_axes() {
    assert_eq!(fitted_side(400, 300, 36.0, 27.0, 8192), 64);
    assert_eq!(fitted_side(400, 300, 64.0, 10.0, 8192), 64);
    assert_eq!(fitted_side(400, 300, 65.0, 10.0, 8192), 128);
    // Stretched across: the short side of the image needs 200 texels, so
    // the long side keeps its full 4000.
    assert_eq!(fitted_side(4000, 100, 100.0, 200.0, 8192), 4000);
}

#[test]
fn the_fitted_side_never_exceeds_the_image_or_the_limit() {
    assert_eq!(fitted_side(40, 30, 500.0, 375.0, 8192), 40);
    assert_eq!(fitted_side(9000, 400, 9000.0, 400.0, 8192), 8192);
    assert_eq!(fitted_side(9000, 400, 1.0e30, 1.0, 2048), 2048);
    assert_eq!(fitted_side(9000, 400, f64::NAN, f64::NAN, 2048), 2048);
}

/// A display list that draws every glyph id below 16 of `font` at three
/// sizes, black.
fn glyphs_of(font: Vec<u8>, id: u64) -> DisplayList {
    let font = smudge_core::paint::FontBlob {
        id,
        data: std::sync::Arc::new(font),
        index: 0,
    };
    let mut list = DisplayList::new();
    for size in [12.0, 40.0, 130.0] {
        list.push_op(PaintOp::Glyphs(std::sync::Arc::new(
            smudge_core::paint::GlyphRun {
                font: font.clone(),
                size,
                color: Color::BLACK,
                glyphs: (0..16)
                    .map(|id| smudge_core::paint::PositionedGlyph {
                        id,
                        x: id as f32 * 4.0,
                        y: 40.0,
                    })
                    .collect(),
                embolden: 1.0,
                skew: 10.0,
                coords: Vec::new(),
                ink_bounds: Rect::new(0.0, 0.0, 64.0, 64.0),
            },
        )));
    }
    list.finish();
    list
}

#[test]
fn encoding_fonts_with_corrupt_color_tables_never_panics() {
    let colr = smudge_test::table(smudge_test::COLR_FONT, b"COLR").expect("the font has COLR");
    let layers = u32::from_be_bytes(colr[18..22].try_into().expect("four bytes")) as usize;
    let mut fonts = vec![
        smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"COLR", layers + 4, 1),
        smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"CPAL", 8, usize::MAX),
        smudge_test::set_table_length(smudge_test::COLR_FONT, b"head", 8),
        smudge_test::set_table_length(smudge_test::CBDT_FONT, b"head", 8),
        smudge_test::break_cbdt_images(smudge_test::CBDT_FONT),
    ];
    for (font, tag) in [
        (smudge_test::COLR_FONT, b"COLR"),
        (smudge_test::COLR_FONT, b"CPAL"),
        (smudge_test::CBDT_FONT, b"CBDT"),
        (smudge_test::CBDT_FONT, b"CBLC"),
    ] {
        let deep = if tag == b"COLR" {
            layers..layers + 64
        } else {
            0..0
        };
        for start in (0..24).chain(deep) {
            for step in [3, 7, 29, 101] {
                fonts.push(smudge_test::flip_table_bytes(font, tag, start, step));
            }
        }
    }
    let mut encoder = Encoder::new(4096);
    for (id, font) in fonts.into_iter().enumerate() {
        let font = font.expect("the font has the table");
        encode(&mut encoder, &glyphs_of(font, 1000 + id as u64));
    }
}

#[test]
fn an_opacity_layer_keeps_its_geometry_under_a_fractional_clip() {
    let mut encoder = Encoder::new(SURFACE);
    let mut geometry = |use_group| {
        let mut list = DisplayList::new();
        list.push_clip(Rect::new(0.5, 1.25, 16.0, 24.0));
        if use_group {
            list.push_group(0.5);
            list.pop_group();
        } else {
            let side = SURFACE as f32;
            list.push_clip(Rect::new(0.0, 0.0, side, side));
            list.pop_clip();
        }
        list.pop_clip();
        list.finish();
        encode(&mut encoder, &list);
        encoder.scene().encoding().path_data.clone()
    };
    assert_eq!(geometry(true), geometry(false));
}

fn empty_rects() -> [Rect; 6] {
    [
        Rect::new(12.0, 2.0, 2.0, 12.0),
        Rect::new(2.0, 12.0, 12.0, 2.0),
        Rect::new(2.5, 2.0, 2.5, 12.0),
        Rect::new(2.0, 2.5, 12.0, 2.5),
        Rect::new(f32::NAN, 2.0, 12.0, 12.0),
        Rect::new(2.0, 2.0, 12.0, f32::NAN),
    ]
}

#[test]
fn empty_fills_encode_no_shape() {
    let mut list = DisplayList::new();
    for rect in empty_rects() {
        for radius in [Corners::ZERO, Corners::all(2.0)] {
            list.push_op(PaintOp::FillRect {
                rect,
                radius,
                color: Color::BLACK,
            });
        }
    }
    list.finish();
    let mut encoder = Encoder::new(SURFACE);
    encode(&mut encoder, &list);
    assert_eq!(encoder.scene().encoding().n_paths, 0);
}

#[test]
fn borders_with_empty_outer_rectangles_encode_no_shape() {
    let mut list = DisplayList::new();
    for rect in empty_rects() {
        let radius = Corners::all(2.0);
        list.push_op(PaintOp::StrokeRect {
            rect,
            radius,
            width: 2.0,
            color: Color::BLACK,
        });
        list.push_op(PaintOp::StrokeSides {
            rect,
            radius,
            widths: smudge_core::style::Edges::xy(2.0, 1.0),
            color: Color::BLACK,
        });
    }
    list.finish();
    let mut encoder = Encoder::new(SURFACE);
    encode(&mut encoder, &list);
    assert_eq!(encoder.scene().encoding().n_paths, 0);
}

#[test]
fn empty_clips_hide_views_until_the_matching_pop() {
    let mut visibility = Visibility::default();
    visibility.reset(1.5, (SURFACE, SURFACE));
    visibility.push_offset(Point { x: 3.25, y: 1.5 });
    let sliver = Rect::new(7.25, 2.0, 7.5, 12.0);
    let outside = Rect::new(8.0, 2.0, 12.0, 12.0);
    visibility.push_clip(sliver);
    let shown = visibility.shown(sliver);
    assert!(shown.is_some());
    for rect in empty_rects() {
        visibility.push_clip(rect);
        visibility.push_clip(sliver);
        assert!(visibility.shown(sliver).is_none(), "{rect:?}");
        visibility.pop_clip();
        assert!(visibility.shown(sliver).is_none(), "{rect:?}");
        visibility.pop_clip();
        assert_eq!(visibility.shown(sliver), shown);
        assert!(visibility.shown(outside).is_none());
    }
    visibility.pop_clip();
    assert!(visibility.shown(outside).is_some());
}

/// How many frames in a row a font can go unused before it is released.
const FONT_FRAMES: usize = 64;

/// A copy of a font without color glyphs under `id`, selecting face `index`.
fn font_copy(id: u64, index: u32) -> FontBlob {
    FontBlob {
        id,
        data: Arc::new(smudge_test::VARIABLE_FONT.to_vec()),
        index,
    }
}

/// A display list that draws one glyph of each of `fonts`.
fn text_in(fonts: &[&FontBlob]) -> DisplayList {
    let mut list = DisplayList::new();
    for font in fonts {
        list.push_op(PaintOp::Glyphs(Arc::new(GlyphRun {
            font: (*font).clone(),
            size: 16.0,
            color: Color::BLACK,
            glyphs: vec![PositionedGlyph {
                id: 1,
                x: 4.0,
                y: 20.0,
            }],
            embolden: 0.0,
            skew: 0.0,
            coords: Vec::new(),
            ink_bounds: Rect::new(0.0, 0.0, 64.0, 64.0),
        })));
    }
    list.finish();
    list
}

/// The identity vello knows `font` by, if the encoder holds it.
fn identity(encoder: &Encoder, font: &FontBlob) -> Option<u64> {
    let (data, _) = encoder.fonts.get(&(font.id, font.index))?;
    data.as_ref().map(|data| data.data.id())
}

#[test]
fn unused_font_files_are_released() {
    let mut encoder = Encoder::new(SURFACE);
    let empty = DisplayList::new();
    let steady = font_copy(1, 0);
    let steady_text = text_in(&[&steady]);
    encode(&mut encoder, &steady_text);
    let kept = identity(&encoder, &steady).expect("the face parses");
    let mut released = Vec::new();
    for id in 2..200 {
        let valid = font_copy(id, 0);
        let invalid = font_copy(id, 9);
        released.push(Arc::downgrade(&valid.data));
        released.push(Arc::downgrade(&invalid.data));
        encode(&mut encoder, &text_in(&[&steady, &valid, &invalid]));
        assert!(encoder.fonts.len() <= 2 * (FONT_FRAMES + 1) + 1);
        assert_eq!(identity(&encoder, &steady), Some(kept));
    }
    for _ in 0..=FONT_FRAMES {
        encode(&mut encoder, &steady_text);
    }
    assert!(released.iter().all(|font| font.strong_count() == 0));
    assert_eq!(encoder.fonts.len(), 1);
    assert_eq!(identity(&encoder, &steady), Some(kept));

    let last = Arc::downgrade(&steady.data);
    drop((steady, steady_text));
    for _ in 0..FONT_FRAMES {
        encode(&mut encoder, &empty);
    }
    assert_eq!(last.strong_count(), 1);
    encode(&mut encoder, &empty);
    assert_eq!(last.strong_count(), 0);
}

#[test]
fn an_overlay_keeps_its_font_and_a_returning_font_draws_the_same() {
    let mut encoder = Encoder::new(SURFACE);
    let empty = DisplayList::new();
    let font = font_copy(1, 0);
    let text = text_in(&[&font]);
    let overlay = |encoder: &mut Encoder| {
        encode(encoder, &empty);
        encoder.append(
            &frame_of(&text, &ExternalTable::default()),
            SURFACE,
            SURFACE,
        );
        let resources = &encoder.scene().encoding().resources;
        let run = &resources.glyph_runs[0];
        (
            run.font.data.data().to_vec(),
            format!("{:?}", resources.glyphs),
        )
    };
    let drawn = overlay(&mut encoder);
    let kept = identity(&encoder, &font);
    assert!(kept.is_some());
    for _ in 0..2 * FONT_FRAMES {
        overlay(&mut encoder);
        assert_eq!(identity(&encoder, &font), kept);
    }
    for _ in 0..=FONT_FRAMES {
        encode(&mut encoder, &empty);
    }
    assert_eq!(identity(&encoder, &font), None);
    assert!(overlay(&mut encoder) == drawn);
}

#[test]
fn encoders_that_share_a_renderer_name_images_and_fonts_alike() {
    let photo =
        Image::from_premultiplied_rgba(64, 64, vec![200; 64 * 64 * 4]).expect("a valid image");
    let other =
        Image::from_premultiplied_rgba(64, 64, vec![100; 64 * 64 * 4]).expect("a valid image");
    let font = font_copy(7, 0);
    let ids = || {
        let mut encoder = Encoder::new(8192);
        encode(&mut encoder, &text_in(&[&font]));
        let (font, _) = &encoder.fonts[&(font.id, font.index)];
        let font = font.as_ref().expect("the font parses").data.id();
        let mut image = |image: &Image, drawn| {
            let brush = encoder.images.brush(image, drawn, drawn);
            brush.image.data.id()
        };
        [
            font,
            image(&photo, 64.0),
            image(&photo, 16.0),
            image(&other, 64.0),
        ]
    };
    let first = ids();
    assert_eq!(first, ids());
    assert!(first[1] != first[2] && first[1] != first[3]);
}
