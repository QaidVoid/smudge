//! Browser reports injected without a page or the user's preferences.

use super::{Color, read_accent};

#[test]
fn unsupported_accent_never_imports_the_pages_text_color() {
    for declaration in ["", "currentcolor", "inherit"] {
        let mut sampled = false;
        let accent = read_accent(declaration, || {
            sampled = true;
            Some("rgb(219, 21, 179)".into())
        });
        assert_eq!(accent, None);
        assert!(!sampled);
    }
}

#[test]
fn computed_accent_preserves_rgb_and_reports_an_opaque_color() {
    for (declaration, computed) in [
        ("AccentColor", "rgb(34, 136, 0)"),
        ("accentcolor", "rgba(34, 136, 0, 0.5)"),
    ] {
        assert_eq!(
            read_accent(declaration, || Some(computed.into())),
            Some(Color::rgb(34, 136, 0))
        );
    }
}

#[test]
fn an_unusable_computed_accent_falls_back_to_the_scheme() {
    assert_eq!(read_accent("AccentColor", || None), None);
    for invalid in [
        "AccentColor",
        "rgb(256, 20, 30)",
        "rgb(0, 20)",
        "rgb(0, 20, 30, 1)",
        "rgba(0, 20, 30)",
        "rgba(0, 20, 30, 0)",
        "rgba(0, 20, 30, NaN)",
        "color(display-p3 0.2 0.6 0)",
        "rgba(0, 20, 30, 1.1)",
        "hsl(0, 20, 30)",
    ] {
        assert_eq!(read_accent("AccentColor", || Some(invalid.into())), None);
    }
}
