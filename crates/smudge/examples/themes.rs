//! Switch the gallery's appearance without rebuilding the controls.
//!
//! Run `cargo run -p smudge --example themes`. Tab to Theme, press Enter,
//! move with the arrow keys and press Enter to apply a sheet.
//!
//! To try one as a desktop theme instead of an app sheet, run
//! `SMUDGE_THEME=crates/smudge/examples/themes/paper.css cargo run -p smudge --example gallery`
//! from the workspace root. The gallery leaves the desktop palette in place.

use smudge::core::{App, stylesheet::Stylesheet};
use smudge::prelude::*;
use smudge::widgets::dropdown;

#[path = "gallery/view.rs"]
mod view;

const THEMES: [(&str, &str, &str); 3] = [
    ("Slate", "slate.css", include_str!("themes/slate.css")),
    ("Paper", "paper.css", include_str!("themes/paper.css")),
    (
        "High contrast",
        "high-contrast.css",
        include_str!("themes/high-contrast.css"),
    ),
];

fn page(selected: RwSignal<usize>) -> Element<Panel> {
    let picker = dropdown(
        || {
            THEMES
                .iter()
                .map(|(name, ..)| String::from(*name))
                .collect()
        },
        selected,
    )
    .accessible_label("Theme");
    view::gallery_page(&view::Gallery::new(), Some(picker))
}

fn configure(app: &mut App, selected: RwSignal<usize>) {
    let sheets = THEMES.map(|(_, file, css)| Stylesheet::parse(file, css));
    app.bind_stylesheet(move || sheets[selected.get()].clone());
}

fn main() -> Result<(), PlatformError> {
    let selected = RwSignal::new(0);
    let choice = selected.clone();
    run_with(
        WindowOptions {
            title: String::from("Smudge themes"),
            size: Size {
                width: 900.0,
                height: 1000.0,
            },
            ..WindowOptions::default()
        },
        move || page(choice),
        move |app| configure(app, selected),
    )
}

#[cfg(all(test, feature = "bundled-fonts"))]
#[path = "themes/themes_tests.rs"]
mod tests;
