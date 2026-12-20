//! Mirrors docs/index.md and README.md: the Rust samples for the checkout.
//!
//! The page's complete program targets the published release, so
//! docs/check/release holds it. This is the same program for the checkout,
//! with the setup closure the page shows for it. The page is the source of
//! truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]


use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let count = RwSignal::new(0_u32);
    let press = count.clone();
    let shown = count.clone();
    let increment = move || press.update(|count| *count += 1);

    run_with(
        WindowOptions {
            clear_color: Color::rgb(16, 17, 21).into(),
            ..WindowOptions::new("Counter", Size::new(280.0, 140.0))
        },
        move || {
            column()
                .padding(px(24.0))
                .gap(Size::new(0.0, 12.0))
                .align_items(Align::Center)
                .child(button("Count up").primary().on_press(increment))
                .child(label(move || format!("Clicked {} times", shown.get())))
        },
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
