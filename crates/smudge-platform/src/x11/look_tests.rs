use super::*;

fn written(layout: Layout, row: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    layout.write(row, &mut out);
    out
}

#[test]
fn each_color_takes_the_nearest_value_of_a_smaller_one() {
    let layout = Layout {
        bytes: 2,
        pad: 4,
        order: ImageOrder::LSB_FIRST,
        masks: [0xf800, 0x7e0, 0x1f],
    };
    let white = written(layout, &[0xffff_ffff]);
    assert_eq!(white, [0xff, 0xff, 0, 0], "a row ends at its padding");
    let red = written(layout, &[0xff_0000, 0x80_0000]);
    assert_eq!(red, [0, 0xf8, 0, 0x80]);
}

#[test]
fn the_order_of_the_server_decides_the_bytes() {
    let layout = Layout {
        bytes: 3,
        pad: 1,
        order: ImageOrder::MSB_FIRST,
        masks: COLORS,
    };
    assert_eq!(written(layout, &[0x01_0203]), [1, 2, 3]);
    let layout = Layout {
        order: ImageOrder::LSB_FIRST,
        ..layout
    };
    assert_eq!(written(layout, &[0x01_0203]), [3, 2, 1]);
}
