use super::*;

const INTERLACED: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0xd, 0xa, 0x1a, 0xa, 0x0, 0x0, 0x0, 0xd, 0x49, 0x48, 0x44, 0x52, 0x0,
    0x0, 0x0, 0x8, 0x0, 0x0, 0x0, 0x8, 0x8, 0x0, 0x0, 0x0, 0x1, 0x96, 0x63, 0xd1, 0xc1, 0x0, 0x0,
    0x0, 0x12, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8, 0xcf, 0x0, 0x84, 0x8, 0x44, 0x88,
    0x20, 0xc0, 0x0, 0x0, 0x40, 0x8d, 0x3f, 0xc1, 0xb2, 0x53, 0x3c, 0x3f, 0x0, 0x0, 0x0, 0x0, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn png_bytes(width: u32, height: u32, pixels: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("write a PNG header");
    if let Some(pixels) = pixels {
        writer.write_image_data(pixels).expect("write PNG pixels");
        writer.finish().expect("finish writing PNG");
    } else {
        drop(writer);
    }
    bytes
}

#[test]
fn scaling_a_checkerboard_averages_each_source_block() {
    let source = Raster::new(2, 2).expect("valid raster");
    let target = source.fit(4).expect("one pixel fits");
    assert_eq!((target.width(), target.height()), (1, 1));
    let canvas = [
        255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 255, 255, 0, 0, 255,
    ];
    let image = source.straight(target, &canvas).expect("scaled");
    assert_eq!((image.width(), image.height()), (1, 1));
    assert_eq!(image.natural_size(), (2, 2));
    assert_eq!(image.pixels(), &[128, 0, 128, 255]);
}

#[test]
fn fractional_coverage_averages_by_area() {
    let source = Raster::new(3, 1).expect("valid raster");
    let target = source.fit(8).expect("two pixels fit");
    assert_eq!((target.width(), target.height()), (2, 1));
    let canvas = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255];
    let image = source.straight(target, &canvas).expect("scaled");
    assert_eq!(image.pixels(), &[170, 85, 0, 255, 0, 85, 170, 255]);
}

#[test]
fn a_transparent_neighbor_does_not_darken_a_scaled_edge() {
    let source = Raster::new(2, 1).expect("valid raster");
    let target = source.fit(4).expect("one pixel fits");
    let canvas = [200, 0, 0, 128, 0, 0, 0, 0];
    let image = source.straight(target, &canvas).expect("scaled");
    assert_eq!(image.pixels(), &[50, 0, 0, 64]);
}

#[test]
fn an_unscaled_raster_converts_pixels_like_straight_input() {
    let source = Raster::new(2, 1).expect("valid raster");
    let canvas = [255, 120, 20, 128, 0, 0, 255, 200];
    let image = source.straight(source, &canvas).expect("converted");
    let expected = Image::from_straight_rgba(2, 1, canvas.to_vec()).expect("valid pixels");
    assert_eq!(image.pixels(), expected.pixels());
    assert_eq!(image.pixels(), &[128, 60, 10, 128, 0, 0, 200, 200]);
    assert_eq!(image.natural_size(), (2, 1));
}

#[test]
fn fitting_keeps_the_largest_raster_the_budget_holds() {
    let cases = [
        ((16_384, 16_384), MAX_RGBA_BYTES, (4_096, 4_096)),
        ((3, 1), 8, (2, 1)),
        ((8, 8), 16, (2, 2)),
        ((5, 3), 24, (3, 1)),
        ((10, 10), 4, (1, 1)),
        ((16_384, 1), 8, (2, 1)),
    ];
    for ((width, height), allowed, (fit_width, fit_height)) in cases {
        let raster = Raster::new(width, height).expect("valid raster");
        let fit = raster.fit(allowed).expect("a raster fits");
        assert_eq!(
            (fit.width(), fit.height()),
            (fit_width, fit_height),
            "{width}x{height} within {allowed} bytes"
        );
        assert!(fit.len() <= allowed);
    }
}

#[test]
fn fitting_never_enlarges_and_never_rounds_to_zero() {
    let raster = Raster::new(6, 4).expect("valid raster");
    let fit = raster.fit(10_000).expect("unchanged");
    assert_eq!((fit.width(), fit.height()), (6, 4));
    let raster = Raster::new(2_000, 1).expect("valid raster");
    let fit = raster.fit(40).expect("fits");
    assert_eq!(fit.height(), 1);
    assert!(fit.width() >= 1);
}

#[test]
fn a_budget_under_one_pixel_is_refused() {
    let raster = Raster::new(2, 2).expect("valid raster");
    assert_eq!(raster.fit(3), Err(ImageError::TooLarge));
}

#[test]
fn a_raster_is_rejected_at_zero_or_oversize_sides() {
    assert_eq!(Raster::new(0, 1), Err(ImageError::Corrupt));
    assert_eq!(Raster::new(1, 0), Err(ImageError::Corrupt));
    assert_eq!(Raster::new(16_385, 1), Err(ImageError::TooLarge));
    assert_eq!(Raster::new(1, 16_385), Err(ImageError::TooLarge));
    assert_eq!(
        Raster::new(1, 2).expect("valid raster").full(Budgets {
            full: 7,
            ..Budgets::default()
        }),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn a_non_interlaced_png_loads_scaled_without_a_full_frame_buffer() {
    let bytes = png_bytes(8, 8, Some(&[255u8; 256]));
    let budgets = Budgets {
        retained: 32,
        full: 128,
        ..Budgets::default()
    };
    let decoded = decode_with_budgets(&bytes, budgets).expect("the row path streams");
    assert_eq!(decoded.first.natural_size(), (8, 8));
    assert_eq!((decoded.first.width(), decoded.first.height()), (2, 2));
    assert_eq!(decoded.first.pixels(), [255u8; 16].as_slice());
}

#[test]
fn an_interlaced_png_of_the_same_size_is_refused() {
    let budgets = Budgets {
        retained: 32,
        full: 128,
        ..Budgets::default()
    };
    assert_eq!(
        decode_with_budgets(INTERLACED, budgets).err(),
        Some(ImageError::TooLarge)
    );
}

#[test]
fn the_full_loader_refuses_what_the_retained_budget_cannot_hold() {
    let bytes = png_bytes(8, 8, Some(&[255u8; 256]));
    let budgets = |resolution| Budgets {
        resolution,
        retained: 32,
        full: 128,
        ..Budgets::default()
    };
    assert_eq!(
        decode_with_budgets(&bytes, budgets(Resolution::Full)).err(),
        Some(ImageError::TooLarge)
    );
    assert_eq!(
        decode_with_budgets(&bytes, budgets(Resolution::Preview)).err(),
        None
    );
}

#[test]
fn encoded_input_over_the_cap_is_refused() {
    let bytes = vec![0u8; MAX_INPUT_BYTES + 1];
    assert_eq!(decode(&bytes).err(), Some(ImageError::TooLarge));
}
