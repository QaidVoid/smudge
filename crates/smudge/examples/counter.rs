//! A counter driven by one shared signal.
//!
//! Run with `cargo run -p smudge --example counter`.
use smudge::core::theme::ColorScheme;
use smudge::prelude::*;

#[path = "counter/view.rs"]
mod view;

use view::counter;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Counter")
            .size(Size::new(280.0, 140.0))
            .clear_color(Color::rgb(16, 17, 21)),
        counter,
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
