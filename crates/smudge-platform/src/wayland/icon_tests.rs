use smudge_core::image::Image;

use super::sides;

const RED: [u8; 4] = [255, 0, 0, 255];

fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> Image {
    Image::from_premultiplied_rgba(width, height, pixels.concat()).expect("the pixels fit")
}

#[test]
fn an_icon_comes_whole_and_smaller_at_every_scale() {
    let icon = image(64, 32, &[RED; 64 * 32]);
    let all = sides(&icon, &[16, 48, 0, 64, 4096], 2);
    assert_eq!(all, [(64, 1), (16, 1), (32, 2), (48, 1)]);
}
