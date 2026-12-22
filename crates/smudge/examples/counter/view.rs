//! The counter's view.

use smudge::prelude::*;

/// Shows a button and how often it was pressed.
pub(super) fn counter() -> Element<Panel> {
    let count = RwSignal::new(0_u32);
    let press = count.clone();
    column()
        .padding(px(24.0))
        .gap(Size::new(0.0, 12.0))
        .align_items(Align::Center)
        .child(
            button("Count up")
                .primary()
                .on_press(move || press.update(|count| *count += 1)),
        )
        .child(label(move || format!("Clicked {} times", count.get())))
}
