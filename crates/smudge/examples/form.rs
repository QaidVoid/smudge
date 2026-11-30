//! A form whose labels sit in one column and whose fields sit in another,
//! aligned across rows by a grid: two inputs, a plan to pick and a submit
//! button, with a live preview, showing how a two-way input binding feeds
//! the widgets around it.
//!
//! Run with `cargo run --example form -p smudge`.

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
            clear_color: CLEAR,
            ..WindowOptions::default()
        },
        || form(RwSignal::new(String::new()), RwSignal::new(String::new())),
        |app| app.set_theme(Theme::dark()),
    )
}

#[cfg(all(test, feature = "bundled-fonts"))]
#[path = "form/form_tests.rs"]
mod tests;
