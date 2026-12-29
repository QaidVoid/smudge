use super::*;

#[test]
fn a_part_of_a_window_covers_every_pixel_that_it_touches() {
    let covered = |part: Rect, scale: f32| {
        let own = rectangle(part, scale)?;
        Some((own.x, own.y, own.width, own.height))
    };
    let part = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
    assert_eq!(covered(part(1.0, 2.0, 4.0, 6.0), 1.5), Some((1, 3, 5, 6)));
    assert_eq!(covered(part(4.0, 2.0, 1.0, 6.0), 1.0), None);
    let whole = (i16::MIN, i16::MIN, u16::MAX, u16::MAX);
    assert_eq!(covered(part(-1e30, -1e30, 1e30, 1e30), 2.0), Some(whole));
    assert_eq!(covered(part(f32::NAN, 0.0, f32::NAN, 9.0), 1.0), None);
}

#[test]
fn an_icon_has_its_colors_without_the_alpha() {
    assert_eq!(straight(0xffff_8000), 0xffff_8000);
    assert_eq!(straight(0x8040_0080), 0x8080_00ff);
    assert_eq!(straight(0), 0);
    assert_eq!(straight(0x01ff_ffff), 0x01ff_ffff);
}
