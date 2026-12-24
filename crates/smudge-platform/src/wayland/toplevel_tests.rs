use smudge_core::geometry::Size;
use smudge_core::window::WindowAttributes;

use super::{LONGEST, short, sizes};

#[test]
fn a_window_starts_inside_its_limits() {
    let own = WindowAttributes::new().size(Size::new(300.0, 200.0));
    let (least, most) = (Size::new(400.0, 100.0), Size::new(600.0, 150.0));
    for (attributes, size, limits) in [
        (own.clone(), (300, 200), [(0, 0), (0, 0)]),
        (
            own.clone().min_size(least),
            (400, 200),
            [(400, 100), (0, 0)],
        ),
        (own.clone().max_size(most), (300, 150), [(0, 0), (600, 150)]),
        (
            own.clone().resizable(false),
            (300, 200),
            [(300, 200), (300, 200)],
        ),
        (
            own.clone().min_size(most).max_size(least),
            (600, 150),
            [(600, 150), (600, 150)],
        ),
        (
            own.size(Size::new(f32::NAN, -4.0)),
            (1, 1),
            [(0, 0), (0, 0)],
        ),
    ] {
        assert_eq!(sizes(&attributes), (size, limits), "{attributes:?}");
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
