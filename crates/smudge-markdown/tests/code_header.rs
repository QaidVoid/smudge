//! The header a code block shows with `MarkdownOptions::code_header`, driven
//! through the headless harness with the bundled fonts.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::Point;
use smudge_core::input::{Key, Modifiers};
use smudge_core::style::pct;
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge_test::Harness;
use smudge_text::TextSystem;

/// A harness that shows `text` with code headers on, with a memory
/// clipboard installed.
fn view_of(text: &str) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(text);
    let mut harness = Harness::new(400.0, 160.0, 1.0, move || {
        markdown(&source, MarkdownOptions::default().code_header(true))
            .width(pct(100.0))
            .height(pct(100.0))
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    (harness, clipboard)
}

#[test]
fn the_copy_button_puts_the_block_s_text_on_the_clipboard() {
    let (mut harness, mut clipboard) =
        view_of("```rust\nfn main() {\n\n    run();\n}\n```\n\nAfter the code.\n");
    harness.click(Point { x: 360.0, y: 27.0 });
    harness.frame();
    assert_eq!(
        clipboard.get().as_deref(),
        Some("fn main() {\n\n    run();\n}")
    );
}

#[test]
fn a_code_block_with_its_header_draws_as_designed() {
    let (mut harness, _) = view_of("```plain\nlet answer = 42;\nprintln!(\"{answer}\");\n```\n");
    harness.frame();
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_drag_past_the_end_of_short_lines_selects_them_under_a_header() {
    let (mut harness, mut clipboard) = view_of("```\nfirst\n\nthird\n```\n");
    let mut lines = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.rsplit("::").next() == Some("RichText") {
            lines.push(rect);
        }
    });
    harness.button_down(Point {
        x: lines[0].x0,
        y: (lines[0].y0 + lines[0].y1) / 2.0,
    });
    harness.frame();
    let end = Point {
        x: 399.0,
        y: (lines[2].y0 + lines[2].y1) / 2.0,
    };
    harness.move_to(end);
    harness.button_up(end);
    harness.frame();
    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from("c")), command);
    harness.frame();
    assert_eq!(clipboard.get().as_deref(), Some("first\n\nthird"));
}
