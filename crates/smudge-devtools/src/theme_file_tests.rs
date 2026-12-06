use smudge_core::geometry::Color;
use smudge_core::theme::{ColorToken, RadiusToken, SpaceToken, Theme};

use super::{apply_theme_file, theme_file};

#[test]
fn good_lines_set_their_tokens_and_the_others_are_reported() {
    let mut theme = Theme::dark();
    let before = theme.clone();
    let skipped = apply_theme_file(
        "# a comment\n\naccent = #e07a3a\nsurface = #10203040\nglow = #ffffff\nborder = #zz0000\nnonsense\nmedium = 7.5\n",
        &mut theme,
    );
    assert_eq!(
        theme.color(ColorToken::ACCENT),
        Color::rgb(0xe0, 0x7a, 0x3a)
    );
    assert_eq!(
        theme.color(ColorToken::SURFACE),
        Color::rgba(0x10, 0x20, 0x30, 0x40)
    );
    assert_eq!(
        theme.color(ColorToken::BORDER),
        before.color(ColorToken::BORDER),
        "a bad value leaves the token alone"
    );
    assert_eq!(theme.radius(RadiusToken::MEDIUM), 7.5);
    assert_eq!(theme.space, before.space);
    assert_eq!(
        skipped,
        [
            "line 5: the theme has no token `glow`",
            "line 6: `#zz0000` is not a color like #rrggbb or #rrggbbaa",
            "line 7: `nonsense` is not `token = value`",
        ]
    );
}

#[test]
fn a_written_theme_reads_back_as_the_same_theme() {
    let mut theme = Theme::light();
    if let Some(color) = theme.colors.values_mut().next() {
        *color = Color::rgba(1, 2, 3, 4);
    }
    if let Some(radius) = theme.radii.values_mut().next() {
        *radius = 7.5;
    }
    theme.space.insert(SpaceToken::MEDIUM.0, 9.25);
    let mut read = Theme::dark();
    let skipped = apply_theme_file(&theme_file(&theme), &mut read);
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(read.colors, theme.colors);
    assert_eq!(read.radii, theme.radii);
    assert_eq!(read.space, theme.space);
}

#[test]
fn spacing_edits_accept_plain_numbers_and_leave_other_tokens_alone() {
    let mut theme = Theme::dark();
    let before = theme.clone();
    let skipped = apply_theme_file(
        "space_medium = 10.5\nspace_small = NaN\nspace_large = 12px\n",
        &mut theme,
    );
    assert_eq!(theme.space(SpaceToken::MEDIUM), 10.5);
    assert_eq!(
        theme.space(SpaceToken::SMALL),
        before.space(SpaceToken::SMALL)
    );
    assert_eq!(
        theme.space(SpaceToken::LARGE),
        before.space(SpaceToken::LARGE)
    );
    assert_eq!(theme.radii, before.radii);
    assert_eq!(
        skipped,
        [
            "line 2: `NaN` is not a number",
            "line 3: `12px` is not a number",
        ]
    );
}
