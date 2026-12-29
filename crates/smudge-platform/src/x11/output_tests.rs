use super::*;

#[test]
fn only_a_sensible_resolution_scales_a_window() {
    assert_eq!(text_scale(b"Xft.dpi: 192"), Some(2.0));
    assert_eq!(text_scale(b"Xft.antialias: 1\nXft.dpi:\t120\n"), Some(1.25));
    for senseless in [
        "",
        "Xft.dpi",
        "Xft.dpi: NaN",
        "Xft.dpi: -96",
        "Xft.dpi: 0",
        "Xft.dpi: 1e30",
    ] {
        assert_eq!(text_scale(senseless.as_bytes()), None, "{senseless}");
    }
}
