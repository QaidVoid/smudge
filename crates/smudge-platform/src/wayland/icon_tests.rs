use smudge_core::image::Image;

use super::{sides, square};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> Image {
    Image::from_premultiplied_rgba(width, height, pixels.concat()).expect("the pixels fit")
}

#[test]
fn an_icon_comes_whole_and_smaller_at_every_scale() {
    let icon = image(64, 32, &[RED; 64 * 32]);
    let all = sides(&icon, &[16, 48, 0, 64, 4096], 2);
    assert_eq!(all, [(64, 1), (16, 1), (32, 2), (48, 1)]);
}

#[test]
fn an_icon_that_is_no_square_stands_in_the_middle() {
    let wide = image(2, 1, &[RED, BLUE]);
    assert_eq!(square(&wide, 2), [0xffff_0000, 0xff00_00ff, 0, 0]);
    let high = image(1, 3, &[RED, RED, BLUE]);
    let middle = [0, 0xffff_0000, 0, 0, 0xffff_0000, 0, 0, 0xff00_00ff, 0];
    assert_eq!(square(&high, 3), middle);
}

#[test]
fn a_smaller_icon_mixes_the_pixels_that_it_covers() {
    let icon = image(3, 3, &[RED, RED, RED, RED, RED, RED, BLUE, BLUE, [0; 4]]);
    let small = square(&icon, 2);
    assert_eq!(small[..2], [0xffff_0000; 2]);
    assert_eq!(small[2], 0xff55_00aa);
    assert_eq!(small[3], 0x8e55_0039);
}
