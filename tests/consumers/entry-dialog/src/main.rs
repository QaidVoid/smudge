//! A dialog that asks for a line of text and prints it.
//!
//! Run with `cargo run` in this folder.

use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let value = RwSignal::new(String::new());
    let entered = value.clone();
    run(
        WindowOptions::new("Entry", Size::new(360.0, 140.0)),
        move || {
            column()
                .padding(px(16.0))
                .gap(Size::new(0.0, 12.0))
                .child(label("Enter your name:"))
                .child(text_input(value))
                .child(
                    row()
                        .gap(Size::new(8.0, 0.0))
                        .justify_content(Justify::End)
                        .child(button("Cancel").on_press(smudge::commands::close))
                        .child(button("OK").primary().on_press(move || {
                            println!("{}", entered.get());
                            smudge::commands::close();
                        })),
                )
        },
    )
}
