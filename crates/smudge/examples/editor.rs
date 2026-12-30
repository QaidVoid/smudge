//! An editor's shell: a menu bar, a canvas with a context menu, and side
//! tabs of controls, tooltips and a dropdown.
//!
//! Run with `cargo run --example editor -p smudge`, then:
//!
//! - open the menus with the pointer or the keyboard, check View > Grid,
//!   and follow the submenu under File > Recent;
//! - right-click the canvas, or focus it and press the menu key or
//!   Shift+F10, for its context menu;
//! - pick a brush, its color, size and opacity in the side tabs, turn on
//!   snapping to the grid under Settings, and rest the pointer on the Clear
//!   button for its tooltip;
//! - with a screen reader, listen to the menus, the tabs and the controls.

use smudge::core::theme::ColorScheme;
use smudge::prelude::*;

#[path = "editor/view.rs"]
mod view;

use view::editor;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Editor")
            .size(Size::new(900.0, 600.0))
            .clear_color(Color::rgb(16, 17, 21)),
        editor,
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
