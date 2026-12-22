use super::{REACH, ShadowKey};
use crate::draw::ShadowShape;

/// Samples a mask between its pixels, at a distance from the outer corner.
fn sample(key: ShadowKey, mask: &[u8], across: f32, down: f32) -> f32 {
    let (columns, rows) = key.size();
    let (width, height) = key.span();
    let place = |distance: f32, span: f32, pixels: u32| {
        let at = (distance / span).clamp(0.0, 1.0) * (pixels - 1) as f32;
        let first = (at as u32).min(pixels - 2);
        (first as usize, at - first as f32)
    };
    let (x, right) = place(across, width, columns);
    let (y, below) = place(down, height, rows);
    let pixel = |x: usize, y: usize| f32::from(mask[y * columns as usize + x]);
    let row = |y| pixel(x, y) * (1.0 - right) + pixel(x + 1, y) * right;
    row(y) * (1.0 - below) + row(y + 1) * below
}

#[test]
fn a_stretched_mask_is_the_shadow_whatever_its_size() {
    let lengths = [
        0.05_f32, 0.4, 1.0, 1.7, 2.9, 4.3, 5.9, 6.1, 7.7, 11.0, 23.0, 60.0,
    ];
    for (width, height) in lengths.iter().flat_map(|w| lengths.map(|h| (*w, h))) {
        for round in [0.0_f32, 0.2, 0.55, 1.0] {
            let radius = round * width.min(height) / 2.0;
            let key = ShadowKey::new(width, height, radius).expect("a small mask");
            let mask = key.mask();
            let shape = ShadowShape::new(width, height, radius, 1.0);
            let (across, down) = (width / 2.0 + REACH, height / 2.0 + REACH);
            for step in 0..40 * 40 {
                let x = (step % 40) as f32 / 39.3 * across;
                let y = (step / 40) as f32 / 39.3 * down;
                let expected = shape.coverage(across - x, down - y) * 255.0;
                let found = sample(key, &mask, x, y);
                assert!(
                    (found - expected).abs() <= 2.0,
                    "{found} for {expected} at {x}, {y} of {width} by {height}, {radius}"
                );
            }
        }
    }
}

#[test]
fn large_shadows_with_one_blur_share_a_small_mask() {
    let key = ShadowKey::new(40.0, 300.0, 2.0).expect("a small mask");
    assert_eq!(Some(key), ShadowKey::new(4000.0, 90.0, 2.0));
    let (columns, rows) = key.size();
    assert!(columns <= 48 && rows <= 48, "{columns} by {rows}");
    assert_ne!(Some(key), ShadowKey::new(40.0, 300.0, 3.0));
    assert_ne!(Some(key), ShadowKey::new(40.0, 2.0, 2.0));
}
