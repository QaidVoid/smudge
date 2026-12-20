//! Runs the counter's own `main` with a headless app in place of the window,
//! so the test sees the theme its setup closure selects.

use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::element::IntoElement;
use smudge::core::paint::{DisplayItem, PaintOp};
use smudge::prelude::*;

/// The colors of the text an app draws in its first frame.
fn text_colors<E: IntoElement>(
    build: impl FnOnce() -> E,
    configure: impl FnOnce(&mut App),
) -> Vec<Color> {
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(280.0, 140.0),
            scale: 1.0,
            clear_color: Color::rgb(16, 17, 21),
            repaint: RepaintMode::Damage,
        },
        build,
    );
    app.configure(configure);
    app.frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs(run)) => Some(run.color),
            _ => None,
        })
        .collect()
}

mod counter {
    use super::headless as run_with;

    include!("../src/main.rs");

    #[test]
    fn the_counter_selects_the_dark_theme() {
        main().expect("the headless app starts");
    }
}

/// Stands in for `run_with` and checks the theme the setup closure left.
fn headless<E: IntoElement>(
    _: WindowOptions,
    build: impl FnOnce() -> E,
    configure: impl FnOnce(&mut App),
) -> Result<(), PlatformError> {
    let colors = text_colors(build, configure);
    assert!(colors.contains(&Theme::dark().color(ColorToken::TEXT)));
    assert!(!colors.contains(&Theme::light().color(ColorToken::TEXT)));
    Ok(())
}

#[test]
fn a_scheme_report_alone_leaves_the_light_theme() {
    let colors = text_colors(
        || label("Clicked 0 times"),
        |app| app.set_color_scheme(ColorScheme::Dark),
    );
    assert_eq!(colors, [Theme::light().color(ColorToken::TEXT)]);
}
