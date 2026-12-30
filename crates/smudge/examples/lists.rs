//! A 100,000-row virtual list behind a filter input: typing keeps only the
//! matching rows, and the list mounts only the rows near the viewport.
//!
//! Run with `cargo run --example lists -p smudge`.

use smudge::core::theme::ColorScheme;
use smudge::prelude::*;

#[path = "lists/view.rs"]
mod view;

use view::lists;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Smudge lists")
            .size(Size::new(420.0, 560.0))
            .clear_color(Color::rgb(16, 17, 21)),
        lists,
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
