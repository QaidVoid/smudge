use proptest::prelude::*;

use super::*;

/// The variance of a picture that is blurred by `boxes`, in physical pixels.
fn variance(boxes: Boxes) -> f64 {
    let (half, edge) = (f64::from(boxes.half), f64::from(boxes.edge) / 64.0);
    let whole = half * (half + 1.0) * (2.0 * half + 1.0) / 3.0;
    let one = (whole + 2.0 * edge * (half + 1.0).powi(2)) / (2.0 * half + 1.0 + 2.0 * edge);
    let step = f64::from(boxes.step);
    3.0 * one * step * step + (step * step - 1.0) / 4.0
}

proptest! {
    #[test]
    fn the_boxes_blur_as_much_as_was_asked_for(deviation in 0.3f64..256.0) {
        let boxes = Boxes::new(deviation).expect("the picture blurs");
        // The edge is rounded to 64ths, which moves the variance by this much.
        let (next, step) = (f64::from(boxes.half + 1), f64::from(boxes.step));
        let rounding = 0.05 * next * next / (2.0 * next - 1.0) * step * step;
        let off = variance(boxes) - deviation * deviation;
        prop_assert!(off.abs() < rounding, "{off} {boxes:?}");
        prop_assert!(boxes.edge <= 64);
        prop_assert!(boxes.support() >= 3 * (boxes.half + 1) * boxes.step);
        prop_assert_eq!(boxes.support() % 4, 0);
    }

    #[test]
    fn a_box_over_one_color_gives_that_color(deviation in 0.05f64..256.0, color in 0u32..=255) {
        let boxes = Boxes::new(deviation).expect("the picture blurs");
        let sum = u64::from(color * (2 * boxes.half + 1) * 64 + 2 * color * boxes.edge);
        let sum = sum * u64::from(boxes.share()) + (1 << 23);
        prop_assert!(sum <= u64::from(u32::MAX), "the sum leaves 32 bits");
        prop_assert_eq!(sum >> 24, u64::from(color));
    }

    #[test]
    fn the_weights_of_a_small_blur_have_its_radius(deviation in 0.05f64..2.99) {
        let boxes = Boxes::new(deviation).expect("the picture blurs");
        let weights = boxes.weights().expect("the boxes are small");
        let sides: u32 = weights[1..].iter().sum();
        prop_assert_eq!(weights[0] + 2 * sides, 1 << 16);
        let spread = (weights.iter().enumerate())
            .map(|(at, weight)| 2.0 * (at * at) as f64 * f64::from(*weight) / 65536.0);
        prop_assert!((spread.sum::<f64>() - variance(boxes)).abs() < 0.01);
        let reach = 3 * (boxes.half as usize + 1);
        prop_assert!(weights.iter().skip(reach + 1).all(|weight| *weight == 0));
    }

    #[test]
    fn a_filter_of_any_numbers_stays_finite(
        numbers in prop::collection::vec(any::<f32>(), 5),
    ) {
        let filter = Filter::new().blur(numbers[0]).brightness(numbers[1]);
        let filter = filter.contrast(numbers[2]).saturate(numbers[3]).grayscale(numbers[4]);
        let mut pixels = [200, 100, 50, 220, 0, 0, 0, 0];
        if let Some(tint) = filter.tint() {
            tint.apply(&mut pixels);
        }
        prop_assert!(pixels[..3].iter().all(|color| *color <= 220));
        prop_assert_eq!(&pixels[4..], &[0; 4]);
        prop_assert!(filter.parts[0] <= MOST_BLUR);
    }
}

fn tinted(filter: Filter, mut pixel: [u8; 4]) -> [u8; 4] {
    if let Some(tint) = filter.tint() {
        tint.apply(&mut pixel);
    }
    pixel
}

#[test]
fn colors_change_as_on_the_web() {
    let color = [200, 100, 50, 255];
    let new = Filter::new;
    assert_eq!(tinted(new().brightness(0.5), color), [100, 50, 25, 255]);
    assert_eq!(tinted(new().brightness(2.0), color), [255, 200, 100, 255]);
    assert_eq!(tinted(new().contrast(0.0), color), [128, 128, 128, 255]);
    assert_eq!(tinted(new().contrast(2.0), color), [255, 73, 0, 255]);
    assert_eq!(tinted(new().grayscale(1.0), color), [118, 118, 118, 255]);
    assert_eq!(tinted(new().saturate(1.0), color), color);
}

#[test]
fn colors_change_in_the_order_of_the_calls() {
    let color = [100, 100, 100, 255];
    let bright_first = Filter::new().brightness(0.5).contrast(2.0);
    let contrast_first = Filter::new().contrast(2.0).brightness(0.5);
    assert_eq!(tinted(bright_first, color), [0, 0, 0, 255]);
    assert_eq!(tinted(contrast_first, color), [36, 36, 36, 255]);
}

#[test]
fn a_translucent_color_changes_as_the_opaque_one_does() {
    let half = tinted(Filter::new().contrast(0.0), [100, 50, 25, 128]);
    assert_eq!(half, [64, 64, 64, 128]);
}
