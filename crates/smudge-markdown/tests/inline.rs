//! Inline code at its smaller size and link hints, driven through the
//! headless harness with the bundled fonts.

use std::time::Duration;

use smudge_core::element::TOOLTIP_DELAY;
use smudge_core::geometry::Point;
use smudge_core::semantics::Role;
use smudge_core::style::pct;
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge_test::Harness;
use smudge_text::TextSystem;

/// A harness that shows `text` with `options`.
fn view_of(text: &str, options: MarkdownOptions) -> Harness {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(text);
    let mut harness = Harness::new(400.0, 80.0, 1.0, move || {
        markdown(&source, options.clone())
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn a_line_with_inline_code_draws_the_code_smaller() {
    let mut harness = view_of(
        "Run `cargo test` before you push.\n",
        MarkdownOptions::default(),
    );
    harness.frame();
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_link_shows_its_destination_on_hover_with_link_hints() {
    let mut harness = view_of(
        "[guide](https://example.com/guide) and more words\n",
        MarkdownOptions::default().on_link(|_| {}).link_hints(true),
    );
    let mut paragraph = None;
    harness.app().visit_nodes(|_, name, rect| {
        if name.rsplit("::").next() == Some("RichText") {
            paragraph = Some(rect);
        }
    });
    let paragraph = paragraph.expect("the paragraph shows");
    harness.move_to(Point {
        x: paragraph.x0 + 6.0,
        y: (paragraph.y0 + paragraph.y1) / 2.0,
    });
    harness.advance(TOOLTIP_DELAY + Duration::from_millis(10));
    harness.frame();
    let nodes = harness.app().semantics_nodes();
    assert!(nodes.iter().any(|node| node.role == Role::Tooltip));
    assert!(
        nodes.iter().any(
            |node| node.value.as_deref() == Some("https://example.com/guide")
                || node.label.as_deref() == Some("https://example.com/guide")
        ),
        "the tooltip reads the destination"
    );
}
