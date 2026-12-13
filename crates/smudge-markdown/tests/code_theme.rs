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

fn upright_comments() -> CodeTheme {
    CodeTheme::new()
        .rule(
            "comment",
            CodeStyle {
                italic: Some(false),
                ..CodeStyle::default()
            },
        )
        .expect("valid selector")
}

fn check_inherited_slant(view: fn() -> AnyElement) {
    let inherited = RwSignal::new(true);
    let read = inherited.clone();
    let (mut harness, theme) = render(with_theme(
        || {
            custom()
                .rule(
                    "comment",
                    CodeStyle {
                        italic: Some(false),
                        ..CodeStyle::default()
                    },
                )
                .expect("valid selector")
                .rule(
                    "entity.name.function",
                    CodeStyle {
                        italic: Some(true),
                        ..CodeStyle::default()
                    },
                )
                .expect("valid selector")
        },
        move || {
            let read = read.clone();
            panel().italic(move || read.get()).child(view()).into_any()
        },
    ));
    for italic in [true, false, true] {
        inherited.set(italic);
        harness.frame();
        harness.settle();
        let glyphs = runs(&mut harness);
        for (color, slant) in [
            (theme.color(ColorToken::CODE_KEYWORD), italic),
            (theme.color(ColorToken::CODE_COMMENT), false),
            (FUNCTION, true),
        ] {
            let spans = colored_with(&glyphs, color);
            assert!(!spans.is_empty(), "missing syntax color {color:?}");
            for run in spans {
                assert_eq!(
                    run.skew != 0.0,
                    slant,
                    "color {color:?}, inherited {italic}, skew {}",
                    run.skew
                );
            }
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_fence_respects_an_explicit_upright_rule() {
    check_inherited_slant(fence);
}

#[test]
fn a_code_view_respects_an_explicit_upright_rule() {
    check_inherited_slant(standalone);
}

#[test]
fn a_diff_view_respects_an_explicit_upright_rule() {
    check_inherited_slant(diff);
}

#[test]
fn adjacent_runs_with_identical_ink_keep_distinct_upright_rules() {
    let source = MarkdownSource::new();
    source.push("```rust\na/*c");
    let show = |theme: fn() -> CodeTheme| {
        let source = source.clone();
        render(with_theme(theme, move || {
            panel()
                .italic(true)
                .child(markdown_blocks(&source, MarkdownOptions::default()))
                .into_any()
        }))
        .0
    };
    let slants = |harness: &mut Harness| {
        runs(harness)
            .iter()
            .flat_map(|run| std::iter::repeat_n(run.skew != 0.0, run.glyphs.len()))
            .collect::<Vec<_>>()
    };
    let mut harness = show(upright_comments);
    assert_eq!(slants(&mut harness), [true, false, false, false]);
    source.push("*/b\n```\n");
    harness.frame();
    harness.settle();
    let mixed = [true, false, false, false, false, false, true];
    assert_eq!(slants(&mut harness), mixed);
    drop(harness);
    assert_eq!(slants(&mut show(CodeTheme::new)), [true; 7]);
    assert_eq!(slants(&mut show(upright_comments)), mixed);
}

fn check_upright_extent(diff: bool) {
    use smudge_core::geometry::Point;
    use smudge_core::input::InputEvent;
    use smudge_text::{TextLayout, TextStyle};

    let long = format!("// {}", "Wm".repeat(60));
    let source = RwSignal::new(long.clone());
    let read = source.clone();
    let (mut harness, _) = render(with_theme(upright_comments, move || {
        let read = read.clone();
        let view = if diff {
            diff_view("old", &read.get()).language("rust").into_any()
        } else {
            code_view(move || read.get(), "rust").into_any()
        };
        panel().italic(true).child(view).into_any()
    }));
    harness.app().add_stylesheet(Stylesheet::parse(
        "code.css",
        "* { font-family: 'Noto Sans' !important; }",
    ));
    harness.frame();
    harness.settle();
    let row = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref().is_some_and(|s| s.contains("// ")))
            .expect("visible comment")
    };
    let line = row(&mut harness);
    let width = |text: &str, italic| {
        TextLayout::new(
            text,
            &TextStyle {
                italic,
                ..TextStyle::default()
            },
            None,
        )
        .size()
        .width
    };
    let mut expected = width(&long, false);
    if diff {
        expected += width("+ ", true) + width("  ⏎ missing", true);
    }
    let advance =
        line.text_runs.last().expect("shaped source").bounds.x1 - line.text_runs[0].bounds.x0;
    assert!(
        (advance - expected).abs() < 1.0,
        "upright {expected}, measured {advance}"
    );
    harness.move_to(Point { x: 40.0, y: 40.0 });
    harness.event(InputEvent::Wheel {
        delta: Point {
            x: 1_000_000.0,
            y: 0.0,
        },
    });
    harness.frame();
    harness.settle();
    let end = row(&mut harness)
        .text_runs
        .last()
        .expect("shaped source")
        .bounds
        .x1;
    assert!((end - 320.0).abs() <= 3.0, "terminal glyph at {end}");
    if !diff {
        source.set("// short".to_string());
        harness.frame();
        harness.settle();
        let line = row(&mut harness);
        assert!(
            line.bounds.x0 == 0.0 && line.bounds.width() < 320.0,
            "{:?}",
            line.bounds
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn upright_code_keeps_the_full_width_until_a_source_change() {
    check_upright_extent(false);
}

#[test]
fn upright_diff_keeps_its_width_inside_the_prefix_and_missing_newline_suffix() {
    check_upright_extent(true);
}

fn check_shaped_extent(diff: bool) {
    use smudge_core::geometry::Point;
    use smudge_core::input::InputEvent;
    use smudge_text::FontWeight;

    let source = format!("// {}", "i".repeat(200));
    let (mut harness, _) = render(with_theme(
        || {
            CodeTheme::new()
                .rule(
                    "comment",
                    CodeStyle {
                        color: Some(FUNCTION.into()),
                        weight: Some(FontWeight::BOLD),
                        italic: Some(true),
                    },
                )
                .expect("valid selector")
        },
        move || {
            if diff {
                diff_view(
                    &format!("stay\n{source}\nold\n"),
                    &format!("stay\n{source}\nnew\n"),
                )
                .language("rust")
                .into_any()
            } else {
                code_view(source.clone(), "rust").into_any()
            }
        },
    ));
    let sheet = Stylesheet::parse("view.css", "* { font-family: 'Noto Sans' !important; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.settle();
    let painted = runs(&mut harness);
    assert!(!colored_with(&painted, FUNCTION).is_empty());
    if diff {
        let nodes = harness.app().semantics_nodes();
        for side in ["Old line 2", "New line 2"] {
            let gutter = nodes
                .iter()
                .find(|node| node.label.as_deref() == Some(side))
                .expect("paired gutter");
            let advance = gutter.text_runs[0].bounds.width();
            let font = smudge_core::style::ComputedText {
                family: Some(std::rc::Rc::from([smudge_core::style::FontFamily::named(
                    "Noto Sans",
                )])),
                ..Default::default()
            };
            let exact =
                smudge_text::TextLayout::new("2", &smudge_text::TextStyle::from(&font), None)
                    .size()
                    .width;
            assert!(
                (advance - exact).abs() < 0.01,
                "{side}: {advance} vs {exact}"
            );
            assert!(
                (gutter.bounds.width() - 12.0 - advance).abs() <= 1.0,
                "{side}: advance {advance}, bounds {:?}",
                gutter.bounds
            );
        }
    }
    harness.move_to(Point { x: 40.0, y: 40.0 });
    harness.event(InputEvent::Wheel {
        delta: Point {
            x: 1_000_000.0,
            y: 0.0,
        },
    });
    harness.frame();
    harness.settle();
    let line = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|n| n.value.as_deref().is_some_and(|v| v.contains("// iii")))
        .expect("visible source");
    let right = line.text_runs.last().expect("shaped source").bounds.x1;
    assert!(
        (right - 320.0).abs() <= 3.0,
        "last glyph ends at {right}, line {:?}",
        line.bounds
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn styled_source_width_matches_the_highlighted_glyphs() {
    check_shaped_extent(false);
}

#[test]
fn styled_diff_width_matches_the_highlighted_glyphs_and_gutters() {
    check_shaped_extent(true);
}

#[test]
fn a_newly_mounted_highlight_corrects_the_estimate_until_the_source_changes() {
    use smudge_core::geometry::Point;
    use smudge_core::input::InputEvent;
    use smudge_text::FontWeight;

    let prefix = "i\n".repeat(100);
    let source = RwSignal::new(format!("{prefix}// {}", "i".repeat(200)));
    let read = source.clone();
    let (mut harness, _) = render(with_theme(
        || {
            CodeTheme::new()
                .rule(
                    "comment",
                    CodeStyle {
                        weight: Some(FontWeight::BOLD),
                        ..CodeStyle::default()
                    },
                )
                .expect("valid selector")
        },
        move || {
            let read = read.clone();
            code_view(move || read.get(), "rust").into_any()
        },
    ));
    let sheet = Stylesheet::parse("view.css", "* { font-family: 'Noto Sans' !important; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.settle();
    let first = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|n| n.value.as_deref() == Some("i"))
            .expect("active row")
            .bounds
    };
    let estimate = first(&mut harness).width();
    let scroll = |h: &mut Harness, x, y| {
        h.move_to(Point { x: 30.0, y: 40.0 });
        h.event(InputEvent::Wheel {
            delta: Point { x, y },
        });
        h.frame();
        h.settle();
    };
    scroll(&mut harness, 0.0, 1_000_000.0);
    let corrected = first(&mut harness).width();
    assert!(corrected > estimate + 40.0, "{corrected} vs {estimate}");
    scroll(&mut harness, 1_000_000.0, 0.0);
    let endpoint = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|n| n.value.as_deref().is_some_and(|v| v.starts_with("// ")))
            .expect("visible highlighted line")
            .text_runs
            .last()
            .expect("shaped line")
            .bounds
            .x1
    };
    assert!((endpoint(&mut harness) - 320.0).abs() <= 1.0);
    harness
        .app()
        .set_color_scheme(Some(smudge_core::theme::ColorScheme::Dark));
    assert!(!harness.frame().layout_ran);
    assert!((endpoint(&mut harness) - 320.0).abs() <= 1.0);
    scroll(&mut harness, 0.0, -1_000_000.0);
    assert_eq!(first(&mut harness).width(), corrected);
    source.set(format!("{prefix}short"));
    harness.frame();
    harness.settle();
    let short = first(&mut harness);
    assert!(short.width() < 320.0 && short.x0 == 0.0, "{short:?}");
    harness.assert_matches_full_repaint();
}
