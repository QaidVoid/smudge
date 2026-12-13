//! A form with two inputs, a plan picker, a submit button and a live
//! preview. The email field shows guidance until the value is invalid, then
//! shares the same error reason on screen and with a screen reader.
//!
//! Run with `cargo run --example form -p smudge`.

use smudge::core::theme::ColorScheme;
use smudge::prelude::*;

#[path = "form/view.rs"]
mod view;

use view::{CLEAR, WINDOW_SIZE, form};

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), PlatformError> {
    run_form()
}

#[cfg(target_arch = "wasm32")]
fn main() {}

/// Starts the browser form when the generated module loads.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start_web() -> Result<(), wasm_bindgen::JsValue> {
    run_form().map_err(|error| error.to_string().into())
}

fn run_form() -> Result<(), PlatformError> {
    run_with(
        WindowOptions {
            title: String::from("Smudge form"),
            size: WINDOW_SIZE,
            clear_color: CLEAR.into(),
            ..WindowOptions::default()
        },
        || form(RwSignal::new(String::new()), RwSignal::new(String::new())),
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}

#[cfg(all(test, feature = "bundled-fonts"))]
#[path = "form/form_tests.rs"]
mod tests;
