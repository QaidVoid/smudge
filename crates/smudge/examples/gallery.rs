//! A window that shows the library's widgets and controls in their
//! states, in both built-in themes.
//!
//! Run with `cargo run --example gallery -p smudge`, then:
//!
//! - flip the Dark theme and the Right to left switches at the top, and
//!   watch every control repaint in the other theme or direction;
//! - uncheck Lock controls to unlock the disabled specimens, and uncheck
//!   Mark invalid to clear the invalid ones;
//! - open the dropdowns and the color picker, rest on the Rest here
//!   button for its tooltip, right click the context menu card, open the
//!   dialog, and report a save or a failure for a toast;
//! - walk the whole page with Tab alone, then read it with a screen
//!   reader.

use smudge::prelude::*;

#[path = "gallery/view.rs"]
mod view;

fn main() -> Result<(), PlatformError> {
    let gallery = view::Gallery::new();
    let dark = gallery.dark.clone();
    run_with(
        WindowOptions {
            title: String::from("Smudge gallery"),
            size: Size {
                width: 900.0,
                height: 1000.0,
            },
            clear_color: Color::rgb(16, 17, 21).into(),
            ..WindowOptions::default()
        },
        move || view::gallery_page(&gallery, None),
        move |app| {
            app.bind_color_scheme(move || {
                Some(if dark.get() {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                })
            })
        },
    )
}
