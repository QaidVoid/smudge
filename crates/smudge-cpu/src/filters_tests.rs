use super::*;

fn blurred(pixels: &[u8], input: PixelRect, output: PixelRect, boxes: Boxes) -> Vec<u8> {
    let (width, height) = (input.width as usize, input.height as usize);
    let step = boxes.step as usize;
    let (mut cells, mut other, mut sums) = (pixels.to_vec(), Vec::new(), Vec::new());
    if step > 1 {
        shrink(pixels, width, height, step, &mut cells);
    }
    let count = (width.div_ceil(step), height.div_ceil(step));
    blur(&mut cells, &mut other, &mut sums, count, boxes);
    grow(&cells, input, step, output, &mut sums, &mut other);
    other
}

/// The part of `pixels`, which cover `whole`, that `part` covers.
fn cut(pixels: &[u8], whole: PixelRect, part: PixelRect) -> Vec<u8> {
    let row = whole.width as usize * 4;
    (part.y - whole.y..part.y - whole.y + part.height)
        .flat_map(|y| {
            let start = y as usize * row + (part.x - whole.x) as usize * 4;
            pixels[start..start + part.width as usize * 4]
                .iter()
                .copied()
        })
        .collect()
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

/// Returns numbers that look random and are the same in every run.
fn numbers(mut state: u64) -> impl FnMut(u32) -> u32 {
    move |below| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 33) as u32 % below
    }
}

#[test]
fn a_part_has_the_bytes_of_the_whole_when_its_support_is_there() {
    for seed in 1..200 {
        let mut next = numbers(seed * 0x9E37_79B9);
        let whole = rect(0, 0, 128 - next(4), 80 - next(4));
        let boxes = Boxes::new(f64::from(next(1200) + 10) / 100.0).expect("the picture blurs");
        let pixels: Vec<u8> = (0..whole.width * whole.height * 4)
            .map(|_| if next(4) == 0 { 255 } else { next(256) as u8 })
            .collect();
        let output = rect(next(100), next(60), next(25) + 1, next(17) + 1);
        let support = boxes.support();
        let x = output.x.saturating_sub(support) & !3;
        let y = output.y.saturating_sub(support) & !3;
        let right = (output.x + output.width + support)
            .next_multiple_of(4)
            .min(whole.width);
        let bottom = (output.y + output.height + support)
            .next_multiple_of(4)
            .min(whole.height);
        let input = rect(x, y, right - x, bottom - y);
        let full = blurred(&pixels, whole, output, boxes);
        let part = blurred(&cut(&pixels, whole, input), input, output, boxes);
        assert!(full == part, "{boxes:?} {output:?}");
    }
}

#[test]
fn one_color_stays_that_color() {
    let whole = rect(0, 0, 21, 13);
    for step in 1..400u32 {
        let boxes = Boxes::new(f64::from(step) / 5.0).expect("the picture blurs");
        let pixels = [step as u8, 255, 0, (step * 7) as u8].repeat(21 * 13);
        assert_eq!(blurred(&pixels, whole, whole, boxes), pixels, "{boxes:?}");
    }
}

#[test]
fn a_growing_blur_never_jumps() {
    let whole = rect(0, 0, 96, 64);
    let pixels: Vec<u8> = (0..64u32)
        .flat_map(|y| (0..96u32).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            [if x.abs_diff(48) < 14 && y.abs_diff(32) < 9 {
                255
            } else {
                0
            }; 4]
        })
        .collect();
    let mut before = None;
    for hundredth in 100..1000 {
        let boxes = Boxes::new(f64::from(hundredth) / 100.0).expect("the picture blurs");
        let now = blurred(&pixels, whole, whole, boxes);
        if let Some(before) = before.replace(now.clone()) {
            let most = now.iter().zip(&before).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(most <= Some(8), "{most:?} at {hundredth}");
        }
    }
}
