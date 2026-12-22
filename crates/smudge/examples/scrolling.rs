//! Scroll views on both axes, nested in a page.
//!
//! Run with `cargo run --example scrolling -p smudge`, then:
//!
//! - Swipe sideways on a touchpad over the strip of cards, or hold Shift
//!   and turn the mouse wheel, and drag its thumb along the bottom.
//! - Turn the wheel over the strip without Shift. The page scrolls on.
//! - Scroll the grid both ways, with the wheel and both thumbs, and Tab
//!   through its cells to see each one brought into view.
//! - Scroll the long line sideways.

use smudge::core::theme::ColorScheme;
use smudge::prelude::*;

#[path = "scrolling/view.rs"]
mod view;

use view::scrolling;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Scrolling")
            .size(Size::new(720.0, 560.0))
            .clear_color(Color::rgb(16, 17, 21)),
        scrolling,
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
