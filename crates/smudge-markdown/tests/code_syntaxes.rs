//! Headless checks that code views highlight with the grammars an app provides.

#![cfg(feature = "syntax-highlighting")]

use smudge_core::element::{AnyElement, IntoElement, show};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_markdown::syntect::parsing::SyntaxSet;
use smudge_markdown::{
    MarkdownOptions, MarkdownSource, code_view, diff_view, markdown_blocks, provide_code_syntaxes,
};
use smudge_test::Harness;
use smudge_text::TextSystem;

const CODE: &str = "let count: u32 = 42;\n";

fn colored(provided: bool, build: impl Fn() -> AnyElement + 'static) -> bool {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(320.0, 160.0, 1.0, move || {
        if provided {
            provide_code_syntaxes(SyntaxSet::load_defaults_newlines());
        }
        build()
    });
    let theme = Theme::light();
    harness
        .app()
        .set_color_scheme(Some(smudge_core::theme::ColorScheme::Light));
    harness.frame();
    harness.settle();
    code_colored(&mut harness, &theme)
}

fn code_colored(harness: &mut Harness, theme: &Theme) -> bool {
    let tokens = [
        ColorToken::CODE_KEYWORD,
        ColorToken::CODE_STRING,
        ColorToken::CODE_COMMENT,
        ColorToken::CODE_FUNCTION,
        ColorToken::CODE_TYPE,
        ColorToken::CODE_NUMBER,
    ]
    .map(|token| theme.color(token));
    harness.app().display_list().items().iter().any(
        |item| matches!(item, DisplayItem::Op(PaintOp::Glyphs { brush: smudge_core::brush::Brush::Solid(color), .. }) if tokens.contains(color)),
    )
}

fn fence(language: &'static str) -> impl Fn() -> AnyElement {
    move || {
        let source = MarkdownSource::new();
        source.push(&format!("```{language}\n{CODE}```\n"));
        markdown_blocks(&source, MarkdownOptions::default())
            .width(pct(100.0))
            .into_any()
    }
}

fn standalone(language: &'static str) -> impl Fn() -> AnyElement {
    move || {
        code_view(CODE, language)
            .width(px(320.0))
            .height(px(160.0))
            .into_any()
    }
}

fn diff(language: &'static str) -> impl Fn() -> AnyElement {
    move || {
        diff_view(CODE, "let count: u32 = 43;\n")
            .language(language)
            .width(px(320.0))
            .height(px(160.0))
            .into_any()
    }
}

#[test]
fn a_provided_set_replaces_the_bundled_grammars_in_fences() {
    assert!(colored(true, fence("rust")));
    assert!(!colored(true, fence("typescript")));
    assert!(colored(false, fence("typescript")));
}

#[test]
fn a_provided_set_replaces_the_bundled_grammars_in_code_views() {
    assert!(colored(true, standalone("rust")));
    assert!(!colored(true, standalone("typescript")));
    assert!(colored(false, standalone("typescript")));
}

#[test]
fn a_provided_set_replaces_the_bundled_grammars_in_diff_views() {
    assert!(colored(true, diff("rust")));
    assert!(!colored(true, diff("typescript")));
    assert!(colored(false, diff("typescript")));
}

fn beside_provider(view: impl Fn() -> AnyElement + 'static) -> impl Fn() -> AnyElement {
    move || {
        panel()
            .child(show(
                || true,
                || {
                    provide_code_syntaxes(SyntaxSet::load_defaults_newlines());
                    panel()
                },
            ))
            .child(view())
            .into_any()
    }
}

#[test]
fn a_view_outside_the_providing_owner_keeps_the_bundled_grammars() {
    assert!(colored(false, beside_provider(fence("typescript"))));
    assert!(colored(false, beside_provider(standalone("typescript"))));
    assert!(colored(false, beside_provider(diff("typescript"))));
}

#[test]
fn a_provided_set_is_not_mixed_with_bundled_spans_of_the_same_source() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(&format!("```typescript\n{CODE}```\n"));
    let provided = RwSignal::new(false);
    let toggle = provided.clone();
    let mut harness = Harness::new(320.0, 160.0, 1.0, move || {
        let bundled = source.clone();
        let own = source.clone();
        let shown = toggle.clone();
        let hidden = toggle.clone();
        panel()
            .child(show(
                move || !hidden.get(),
                move || markdown_blocks(&bundled, MarkdownOptions::default()).width(pct(100.0)),
            ))
            .child(show(
                move || shown.get(),
                move || {
                    provide_code_syntaxes(SyntaxSet::load_defaults_newlines());
                    markdown_blocks(&own, MarkdownOptions::default()).width(pct(100.0))
                },
            ))
    });
    let theme = Theme::light();
    harness
        .app()
        .set_color_scheme(Some(smudge_core::theme::ColorScheme::Light));
    harness.frame();
    harness.settle();
    assert!(code_colored(&mut harness, &theme));
    provided.set(true);
    harness.frame();
    harness.settle();
    assert!(!code_colored(&mut harness, &theme));
}
