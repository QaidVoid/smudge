//! Headless highlighting checks for streamed fenced code.

#![cfg(feature = "syntax-highlighting")]

use smudge_core::geometry::Color;
use smudge_core::style::pct;
use smudge_core::theme::{ColorToken, Theme};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown_blocks};
use smudge_test::Harness;
use smudge_text::TextSystem;

const SOURCE: &str = "```rust\nfn main() {\n    let n: u32 = 42;\n    println!(\"hello\");\n    // comment\n}\n```\n";

fn rendered(source: &str, theme: Theme) -> Harness {
    TextSystem::bundled_only().install();
    let text = MarkdownSource::new();
    text.push(source);
    let mut harness = Harness::new(280.0, 132.0, 1.0, move || {
        markdown_blocks(&text, MarkdownOptions::default()).width(pct(100.0))
    });
    harness.app().set_theme(theme);
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn changing_the_theme_recolors_code_without_layout() {
    let mut theme = Theme::light();
    let mut harness = rendered(SOURCE, theme.clone());
    let before = harness.png();
    theme
        .colors
        .insert(ColorToken::CODE_KEYWORD.0, Color::rgb(0, 0, 255));
    harness.app().set_theme(theme);
    let report = harness.frame();
    assert!(!report.layout_ran);
    assert_ne!(before, harness.png());
    harness.assert_matches_full_repaint();
}

#[test]
fn code_draws_in_the_light_theme() {
    insta::assert_binary_snapshot!(".png", rendered(SOURCE, Theme::light()).png());
}

#[test]
fn code_draws_in_the_dark_theme() {
    insta::assert_binary_snapshot!(".png", rendered(SOURCE, Theme::dark()).png());
}
