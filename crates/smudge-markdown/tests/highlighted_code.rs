//! Headless highlighting checks for streamed fenced code.

#![cfg(feature = "syntax-highlighting")]

use smudge_core::geometry::Color;
use smudge_core::style::pct;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown_blocks};
use smudge_test::Harness;
use smudge_text::TextSystem;

const SOURCE: &str = "```rust\nfn main() {\n    let n: u32 = 42;\n    println!(\"hello\");\n    // comment\n}\n```\n";

fn rendered(source: &str, scheme: ColorScheme) -> Harness {
    TextSystem::bundled_only().install();
    let text = MarkdownSource::new();
    text.push(source);
    let mut harness = Harness::new(280.0, 132.0, 1.0, move || {
        markdown_blocks(&text, MarkdownOptions::default()).width(pct(100.0))
    });
    harness.app().set_color_scheme(Some(scheme));
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn changing_the_theme_recolors_code_without_layout() {
    let mut harness = rendered(SOURCE, ColorScheme::Light);
    let before = harness.png();
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(ColorToken::CODE_KEYWORD, Color::rgb(0, 0, 255));
    }));
    let report = harness.frame();
    assert!(!report.layout_ran);
    assert_ne!(before, harness.png());
    harness.assert_matches_full_repaint();
}

#[test]
fn code_draws_in_the_light_theme() {
    insta::assert_binary_snapshot!(".png", rendered(SOURCE, ColorScheme::Light).png());
}

#[test]
fn code_draws_in_the_dark_theme() {
    insta::assert_binary_snapshot!(".png", rendered(SOURCE, ColorScheme::Dark).png());
}
