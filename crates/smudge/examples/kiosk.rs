//! The form of the `form` example, full screen on a display without any window system.
//!
//! Log in on a text terminal, which Ctrl+Alt+F3 shows on most systems, and run
//! `cargo run --example kiosk -p smudge --features kms` there. The button below the form
//! ends it, and so does Escape. Inside of a desktop it only says that one runs.

#[cfg(target_os = "linux")]
#[path = "form/view.rs"]
mod view;

#[cfg(target_os = "linux")]
fn main() -> Result<(), smudge::kms::PlatformError> {
    use smudge::commands;
    use smudge::core::input::{Handled, Key};
    use smudge::core::theme::ColorScheme;
    use smudge::core::window::WindowAttributes;
    use smudge::kms::{self, KmsOptions};
    use smudge::prelude::*;

    let options = KmsOptions {
        window: WindowAttributes::new().clear_color(view::CLEAR).into(),
        ..KmsOptions::default()
    };
    let kiosk = || {
        let (name, email) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
        column()
            .align_items(Align::Center)
            .gap(12.0)
            .child(
                panel()
                    .width(px(view::WINDOW_SIZE.width))
                    .child(view::form(name, email)),
            )
            .child(button("End").on_press(commands::close))
            .on_key_capture(|event| {
                if event.key != Key::Escape {
                    return Handled::No;
                }
                commands::close();
                Handled::Yes
            })
    };
    kms::run_with(options, kiosk, |app| {
        app.set_color_scheme(Some(ColorScheme::Dark));
    })
}

#[cfg(not(target_os = "linux"))]
fn main() {}
