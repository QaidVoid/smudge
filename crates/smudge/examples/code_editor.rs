//! An editor for source code with a status line that says where the caret is.
//!
//! Run `cargo run -p smudge --example code_editor --features
//! syntax-highlighting`. Tab indents, and Escape followed by Tab goes on to
//! the button that wraps the long lines.

use smudge::markdown::code_editor;
use smudge::prelude::*;
use smudge::text::CaretRange;

const SOURCE: &str = "\
/// Returns the words of `text` that are longer than `limit`.
fn long_words(text: &str, limit: usize) -> Vec<&str> {
    // This comment is long enough to go past the edge of a small window, so it shows what wrapping does.
    text.split_whitespace()
        .filter(|word| word.chars().count() > limit)
        .collect()
}

fn main() {
    let words = long_words(\"a few words and an extraordinary one\", 5);
    println!(\"{words:?}\");
}
";

fn app() -> impl IntoElement {
    let source = RwSignal::new(String::from(SOURCE));
    let selection = RwSignal::new(CaretRange::at(0));
    let wrap = RwSignal::new(false);

    let (text, caret) = (source.clone(), selection.clone());
    let place = move || {
        let caret = caret.get().caret;
        text.with(|text| {
            let before = text.get(..caret).unwrap_or(text);
            let start = before.rfind('\n').map_or(0, |at| at + 1);
            let line = before.matches('\n').count() + 1;
            let column = before[start..].chars().count() + 1;
            format!("Line {line}, column {column}")
        })
    };

    let wraps = wrap.clone();
    let editor = code_editor(source, "rust")
        .into_area()
        .wrap_lines(move || wraps.get())
        .selection(selection)
        .accessible_label("Source code")
        .autofocus()
        .min_height(px(0.0))
        .grow(1.0);

    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(editor)
        .child(
            row()
                .align_items(Align::Center)
                .gap(12.0)
                .padding(px(8.0))
                .child(label(place).grow(1.0))
                .child(
                    label("Escape, then Tab leaves the editor").text_color(ColorToken::TEXT_MUTED),
                )
                .child(button("Wrap lines").on_press(move || wrap.update(|wrap| *wrap = !*wrap))),
        )
}

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Code editor")
            .size(Size::new(760.0, 480.0)),
        app,
        |_| {},
    )
}
