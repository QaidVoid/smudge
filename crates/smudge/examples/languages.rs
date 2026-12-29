//! An app in English, German, Swiss German and Arabic. A menu chooses the
//! language, or leaves it to the system, and every text, number, date and name
//! for a screen reader follows, as does the direction.
//!
//! Run with `cargo run --example languages -p smudge --features
//! locale,system-fonts`. The fonts of the system have the Arabic letters.

use smudge::prelude::*;

#[path = "languages/view.rs"]
mod view;

fn main() -> Result<(), PlatformError> {
    let chosen = RwSignal::new(0);
    let shown = chosen.clone();
    run_with(
        WindowOptions::new("Languages", view::WINDOW_SIZE).languages(view::texts::LANGUAGES),
        move || view::page(chosen.clone()),
        move |app| view::setup(app, shown),
    )
}

#[cfg(all(test, feature = "bundled-fonts"))]
#[path = "languages/languages_tests.rs"]
mod tests;
