//! The complete bundled palette, independently captured before scope migration.

use std::fmt::Write as _;

use smudge_core::geometry::Color;
use smudge_core::theme::{ColorToken, Theme};

#[test]
fn both_bundled_palettes_preserve_every_color_radius_and_spacing_value() {
    let mut actual = String::new();
    for (label, theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
        assert_eq!(
            theme.color(ColorToken::WINDOW),
            if label == "light" {
                Color::WHITE
            } else {
                theme.color(ColorToken::SURFACE)
            }
        );
        assert_eq!(
            theme.color(ColorToken::SELECTION),
            if label == "light" {
                Color::rgba(0, 95, 204, 96)
            } else {
                Color::rgba(77, 163, 255, 96)
            }
        );
        let mut colors: Vec<_> = theme
            .colors()
            .filter(|(name, _)| !matches!(*name, "window" | "selection"))
            .collect();
        colors.sort_unstable_by_key(|(name, _)| *name);
        for (name, value) in colors {
            let name = name.replace('-', "_");
            writeln!(
                &mut actual,
                "{label}\tcolor\t{name}\t{:02x}{:02x}{:02x}{:02x}",
                value.r, value.g, value.b, value.a
            )
            .expect("writing to a string succeeds");
        }
        let mut radii: Vec<_> = theme.radii().collect();
        radii.sort_unstable_by_key(|(name, _)| *name);
        for (name, value) in radii {
            let name = name
                .strip_prefix("radius-")
                .expect("fixture setup succeeds");
            writeln!(
                &mut actual,
                "{label}\tradius\t{name}\t{:08x}",
                value.to_bits()
            )
            .expect("writing to a string succeeds");
        }
        let mut spaces: Vec<_> = theme.spaces().collect();
        spaces.sort_unstable_by_key(|(name, _)| *name);
        for (name, value) in spaces {
            let name = name.replace('-', "_");
            writeln!(
                &mut actual,
                "{label}\tspace\t{name}\t{:08x}",
                value.to_bits()
            )
            .expect("writing to a string succeeds");
        }
    }
    assert_eq!(actual, include_str!("fixtures/theme-palette.tsv"));
}
