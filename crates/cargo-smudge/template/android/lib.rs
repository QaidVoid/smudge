//! A counter: a button and a label over a count that lives in the window's
//! state. The desktop starts it through `src/main.rs`, and Android through
//! `android_main!`.

use smudge::prelude::*;

smudge::android_main!(main);

/// What the window keeps while the app runs, across every hot patch.
struct State {
    /// How many times the button was pressed.
    count: RwSignal<u32>,
}

/// Builds the window's contents from the state. Edit it while
/// `cargo smudge dev` runs, and the window follows each save.
fn view(state: &State) -> AnyElement {
    let count = state.count.clone();
    let shown = state.count.clone();
    column()
        .padding(px(24.0))
        .gap(Size::new(0.0, 12.0))
        .align_items(Align::Center)
        .child(
            button("Count up")
                .primary()
                .on_press(move || count.update(|count| *count += 1)),
        )
        .child(label(move || format!("Clicked {} times", shown.get())))
        .into_any()
}

/// Runs the app, from the binary on a desktop and from the activity on Android.
pub fn main() -> Result<(), PlatformError> {
    run_view(
        WindowOptions::new("Counter", Size::new(320.0, 160.0)).languages(["en"]),
        State {
            count: RwSignal::new(0),
        },
        view,
    )
}
