use smudge_core::geometry::Size;

use super::{LONGEST, limits, short, within};

#[test]
fn a_window_starts_inside_its_limits() {
    let own = Size::new(300.0, 200.0);
    let (small, large) = (Size::new(400.0, 100.0), Size::new(600.0, 150.0));
    for (size, least, most, starts, told) in [
        (own, None, None, (300, 200), [(0, 0), (0, 0)]),
        (own, Some(small), None, (400, 200), [(400, 100), (0, 0)]),
        (own, None, Some(large), (300, 150), [(0, 0), (600, 150)]),
        (own, Some(large), Some(small), (600, 150), [(600, 150); 2]),
        (Size::new(f32::NAN, -4.0), None, None, (1, 1), [(0, 0); 2]),
    ] {
        assert_eq!(within(size, least, most), starts, "{size:?}");
        assert_eq!(limits(least, most), told);
    }
}

#[test]
fn a_text_for_the_compositor_fits_into_a_message() {
    assert_eq!(short("Set\0tings"), "Settings");
    let long = "ü".repeat(LONGEST);
    let cut = short(&long);
    assert!(cut.len() <= LONGEST && long.starts_with(&cut));
    assert!(cut.len() > LONGEST - 2, "nothing more than needed is lost");
}
