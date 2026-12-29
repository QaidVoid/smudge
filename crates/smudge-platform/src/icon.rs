//! The icon of a window at the sizes that a window system asks for.

use smudge_core::image::Image;

/// Returns the pixels of `image` in the middle of a transparent square whose sides are
/// `side` pixels long. Each of them is the mean of what it covers. The square is at
/// most as large as the image.
pub(crate) fn square(image: &Image, side: u32) -> Vec<u32> {
    let (width, height) = (u64::from(image.width()), u64::from(image.height()));
    let (whole, side) = (width.max(height), u64::from(side));
    let (left, top) = ((whole - width) / 2, (whole - height) / 2);
    let (pixels, _) = image.pixels().as_chunks::<4>();
    // Both squares are `whole * side` units wide, so every share is a whole number.
    let shares = |at: u64, before: u64, length: u64| {
        let (start, end) = (at * whole, (at + 1) * whole);
        (start / side..end.div_ceil(side)).filter_map(move |one| {
            let inside = one.checked_sub(before).filter(|one| *one < length)?;
            let share = end.min((one + 1) * side) - start.max(one * side);
            Some((inside, share))
        })
    };
    let mut square = Vec::with_capacity((side * side) as usize);
    for row in 0..side {
        for column in 0..side {
            let mut sums = [0; 4];
            for (y, high) in shares(row, top, height) {
                for (x, wide) in shares(column, left, width) {
                    let pixel = pixels[(y * width + x) as usize];
                    for (sum, channel) in sums.iter_mut().zip(pixel) {
                        *sum += u64::from(channel) * high * wide;
                    }
                }
            }
            let area = whole * whole;
            let [red, green, blue, alpha] = sums.map(|sum| ((sum + area / 2) / area) as u32);
            square.push(alpha << 24 | red << 16 | green << 8 | blue);
        }
    }
    square
}

#[cfg(test)]
#[path = "icon_tests.rs"]
mod tests;
