//! A main window that opens a tool window and a modal dialog.
//!
//! Run with `cargo run -p smudge --example windows`.
use smudge::commands;
use smudge::core::window::{SurfaceRole, ToplevelKind};
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let count = RwSignal::new(0_u32);
    run(
        WindowAttributes::new()
            .title("Windows")
            .size(Size::new(320.0, 200.0)),
        move || {
            let (shown, tools, reset) = (count.clone(), count.clone(), count);
            column()
                .padding(px(24.0))
                .gap(Size::new(0.0, 12.0))
                .child(label(move || format!("Clicked {} times", shown.get())))
                .child(button("Open the tools").on_press(move || open_tools(tools.clone())))
                .child(button("Start over").on_press(move || ask_to_reset(reset.clone())))
        },
    )
}

/// Opens a window whose button counts in the main window too.
fn open_tools(count: RwSignal<u32>) {
    let attributes = WindowAttributes::new()
        .title("Tools")
        .size(Size::new(240.0, 120.0));
    commands::open(attributes, move || {
        column()
            .padding(px(24.0))
            .child(button("Count up").on_press(move || count.update(|count| *count += 1)))
    });
}

/// Asks before the count goes back to zero, and keeps input from the main
/// window until there is an answer.
fn ask_to_reset(count: RwSignal<u32>) {
    let attributes = WindowAttributes::new()
        .title("Start over?")
        .size(Size::new(280.0, 120.0))
        .resizable(false)
        .role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true }));
    commands::open(attributes, move || {
        let reset = move || {
            count.set(0);
            commands::close();
        };
        row()
            .padding(px(24.0))
            .gap(Size::new(12.0, 0.0))
            .child(button("Start over").primary().on_press(reset))
            .child(button("Keep counting").on_press(commands::close))
    });
}
