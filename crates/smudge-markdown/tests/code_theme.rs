//! Headless checks that code views are styled with the theme an app provides.

#![cfg(feature = "syntax-highlighting")]

use smudge_core::element::{AnyElement, IntoElement, show};
use smudge_core::geometry::Color;
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_markdown::{
    CodeStyle, CodeTheme, MarkdownOptions, MarkdownSource, code_view, diff_view, markdown_blocks,
    provide_code_theme,
};
use smudge_test::Harness;
use smudge_text::TextSystem;

const CODE: &str = "fn greet() {}\n/* note */\nlet n = 42;\n";
const FUNCTION: Color = Color::rgb(200, 30, 40);
const APP_KEYWORD: ColorToken = ColorToken("app_keyword");

fn custom() -> CodeTheme {
    CodeTheme::bundled()
        .rule(
            "entity.name.function",
            CodeStyle {
                color: Some(FUNCTION.into()),
                ..CodeStyle::default()
            },
        )
        .and_then(|theme| {
            theme.rule(
                "comment",
                CodeStyle {
                    italic: Some(true),
                    ..CodeStyle::default()
                },
            )
        })
        .expect("the test selectors parse")
}

fn install_app_palette(harness: &mut Harness) -> Theme {
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(APP_KEYWORD, Color::rgb(0, 120, 0));
    }));
    harness.app().root_theme().clone()
}

fn render(build: impl Fn() -> AnyElement + 'static) -> (Harness, Theme) {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(320.0, 160.0, 1.0, build);
    let theme = install_app_palette(&mut harness);
    harness.frame();
    harness.settle();
    (harness, theme)
}

fn runs(harness: &mut Harness) -> Vec<GlyphRun> {
    harness
        .app()
        .display_list()
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs(run)) => Some(GlyphRun::clone(run)),
            _ => None,
        })
        .collect()
}

fn with_theme(
    theme: impl Fn() -> CodeTheme + 'static,
    view: impl Fn() -> AnyElement + 'static,
) -> impl Fn() -> AnyElement + 'static {
    move || {
        provide_code_theme(theme());
        view()
    }
}

fn fence() -> AnyElement {
    let source = MarkdownSource::new();
    source.push(&format!("```rust\n{CODE}```\n"));
    markdown_blocks(&source, MarkdownOptions::default())
        .width(pct(100.0))
        .into_any()
}

fn standalone() -> AnyElement {
    code_view(CODE, "rust")
        .width(px(320.0))
        .height(px(160.0))
        .into_any()
}

fn diff() -> AnyElement {
    diff_view(CODE, "fn greet() {}\n/* note */\nlet n = 43;\n")
        .language("rust")
        .width(px(320.0))
        .height(px(160.0))
        .into_any()
}

fn colored_with(runs: &[GlyphRun], color: Color) -> Vec<&GlyphRun> {
    runs.iter().filter(|run| run.color == color).collect()
}

fn code_colored(runs: &[GlyphRun], theme: &Theme) -> bool {
    [
        ColorToken::CODE_KEYWORD,
        ColorToken::CODE_STRING,
        ColorToken::CODE_COMMENT,
        ColorToken::CODE_FUNCTION,
        ColorToken::CODE_TYPE,
        ColorToken::CODE_NUMBER,
    ]
    .into_iter()
    .any(|token| !colored_with(runs, theme.color(token)).is_empty())
}

fn assert_custom_style(view: fn() -> AnyElement) {
    let (mut harness, theme) = render(with_theme(custom, view));
    let runs = runs(&mut harness);
    assert!(!colored_with(&runs, FUNCTION).is_empty());
    assert!(colored_with(&runs, theme.color(ColorToken::CODE_FUNCTION)).is_empty());
    assert!(!colored_with(&runs, theme.color(ColorToken::CODE_NUMBER)).is_empty());
    let upright = colored_with(&runs, theme.color(ColorToken::CODE_KEYWORD))[0];
    let comments = colored_with(&runs, theme.color(ColorToken::CODE_COMMENT));
    assert!(!comments.is_empty());
    for comment in comments {
        assert!(comment.skew != upright.skew || comment.font != upright.font);
    }
}

#[test]
fn a_provided_theme_styles_fences_by_its_rules() {
    assert_custom_style(fence);
}

#[test]
fn a_provided_theme_styles_code_views_by_its_rules() {
    assert_custom_style(standalone);
}

#[test]
fn a_provided_theme_styles_diff_views_by_its_rules() {
    assert_custom_style(diff);
}

#[test]
fn an_empty_theme_shows_plain_code() {
    for view in [fence, standalone, diff] {
        let (mut harness, theme) = render(with_theme(CodeTheme::new, view));
        let runs = runs(&mut harness);
        assert!(!runs.is_empty());
        assert!(!code_colored(&runs, &theme));
        assert!(runs.iter().all(|run| run.skew == runs[0].skew));
    }
}

#[test]
fn a_view_outside_the_providing_owner_keeps_the_bundled_theme() {
    for view in [fence, standalone, diff] {
        let (mut harness, theme) = render(move || {
            panel()
                .child(show(
                    || true,
                    || {
                        provide_code_theme(CodeTheme::new());
                        panel()
                    },
                ))
                .child(view())
                .into_any()
        });
        assert!(code_colored(&runs(&mut harness), &theme));
    }
}

#[test]
fn an_app_token_in_a_rule_recolors_without_layout() {
    let keywords = || {
        CodeTheme::bundled()
            .rule(
                "keyword, storage.type.function",
                CodeStyle {
                    color: Some(APP_KEYWORD.into()),
                    ..CodeStyle::default()
                },
            )
            .expect("the test selector parses")
    };
    let (mut harness, theme) = render(with_theme(keywords, fence));
    let green = theme.color(APP_KEYWORD);
    assert!(!colored_with(&runs(&mut harness), green).is_empty());
    let blue = Color::rgb(0, 0, 255);
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(APP_KEYWORD, blue);
    }));
    let report = harness.frame();
    assert!(!report.layout_ran);
    let runs = runs(&mut harness);
    assert!(!colored_with(&runs, blue).is_empty());
    assert!(colored_with(&runs, green).is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_provided_theme_is_not_mixed_with_bundled_spans_of_the_same_source() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(&format!("```rust\n{CODE}```\n"));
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
                    provide_code_theme(CodeTheme::new());
                    markdown_blocks(&own, MarkdownOptions::default()).width(pct(100.0))
                },
            ))
    });
    let theme = install_app_palette(&mut harness);
    harness.frame();
    harness.settle();
    assert!(code_colored(&runs(&mut harness), &theme));
    provided.set(true);
    harness.frame();
    harness.settle();
    assert!(!code_colored(&runs(&mut harness), &theme));
}

#[test]
fn two_provided_themes_do_not_share_spans_of_the_same_source() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(&format!("```rust\n{CODE}```\n"));
    let second = RwSignal::new(false);
    let toggle = second.clone();
    let mut harness = Harness::new(320.0, 160.0, 1.0, move || {
        let first_source = source.clone();
        let second_source = source.clone();
        let shown = toggle.clone();
        let hidden = toggle.clone();
        panel()
            .child(show(
                move || !hidden.get(),
                move || {
                    provide_code_theme(custom());
                    markdown_blocks(&first_source, MarkdownOptions::default()).width(pct(100.0))
                },
            ))
            .child(show(
                move || shown.get(),
                move || {
                    provide_code_theme(CodeTheme::new());
                    markdown_blocks(&second_source, MarkdownOptions::default()).width(pct(100.0))
                },
            ))
    });
    let theme = install_app_palette(&mut harness);
    harness.frame();
    harness.settle();
    assert!(!colored_with(&runs(&mut harness), FUNCTION).is_empty());
    second.set(true);
    harness.frame();
    harness.settle();
    let after = runs(&mut harness);
    assert!(colored_with(&after, FUNCTION).is_empty());
    assert!(!code_colored(&after, &theme));
}
