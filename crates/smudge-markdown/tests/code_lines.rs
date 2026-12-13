//! Headless selection, announcements and streamed updates across code lines.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Key, Modifiers};
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown, markdown_blocks};
use smudge_test::Harness;
use smudge_text::TextSystem;

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 240.0;

fn view(source: &MarkdownSource, blocks: bool, announce: bool) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        let options = if announce {
            MarkdownOptions::default().announce_blocks()
        } else {
            MarkdownOptions::default()
        };
        if blocks {
            panel()
                .column()
                .child(markdown_blocks(&shown, options).width(pct(100.0)))
        } else {
            panel().column().child(
                markdown(&shown, options)
                    .width(pct(100.0))
                    .height(px(HEIGHT)),
            )
        }
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    (harness, clipboard)
}

fn lines(harness: &mut Harness) -> Vec<Rect> {
    let mut lines = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.rsplit("::").next() == Some("RichText") {
            lines.push(rect);
        }
    });
    lines
}

fn check_fence_family(language: &str) {
    use smudge_core::geometry::Color;
    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_core::style::{ComputedText, FontFamily};
    use smudge_core::stylesheet::Stylesheet;
    use smudge_text::{TextLayout, TextStyle};

    const SOURCE: &str = "iiiiiiii";
    let source = MarkdownSource::new();
    source.push(&format!("```{language}\n{SOURCE}\n```\n"));
    for blocks in [false, true] {
        let (mut harness, _) = view(&source, blocks, false);
        for family in [FontFamily::Monospace, FontFamily::named("Noto Sans")] {
            if family != FontFamily::Monospace {
                let sheet =
                    Stylesheet::parse("code.css", "* { font-family: 'Noto Sans' !important; }");
                assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
                harness.app().add_stylesheet(sheet);
                harness.frame();
                harness.settle();
            }
            let text = ComputedText {
                family: Some(std::rc::Rc::from([family])),
                ..ComputedText::default()
            };
            let expected = TextLayout::new(SOURCE, &TextStyle::from(&text), None);
            let face = expected.glyph_runs_at(Point::default(), Color::BLACK);
            let line = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.value.as_deref() == Some(SOURCE))
                .expect("fenced source line");
            let advance =
                line.text_runs.last().expect("shaped line").bounds.x1 - line.text_runs[0].bounds.x0;
            let run = harness
                .app()
                .display_list()
                .items()
                .iter()
                .find_map(|item| match item {
                    DisplayItem::Op(PaintOp::Glyphs(run)) => Some(run),
                    _ => None,
                })
                .expect("painted source line");
            assert_eq!(
                run.font,
                face[0].font,
                "advance {advance} vs {}",
                expected.size().width
            );
            assert!(
                (advance - expected.size().width).abs() < 0.01,
                "{advance} vs {}",
                expected.size().width
            );
            harness.assert_matches_full_repaint();
        }
    }
}

#[test]
fn a_plain_fence_follows_its_computed_family() {
    check_fence_family("");
}

#[test]
fn a_rust_fence_follows_its_computed_family() {
    check_fence_family("rust");
}

fn command() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

fn copy(harness: &mut Harness, clipboard: &mut MemoryClipboard) -> Option<String> {
    harness.press_key_with(Key::Character("c".to_owned()), command());
    harness.frame();
    clipboard.get()
}

#[test]
fn copying_three_code_lines_preserves_the_blank_line_between_them() {
    for blocks in [false, true] {
        for text in [
            "```\nfirst\n\nthird\n```",
            "> ```\n> first\n>\n> third\n> ```",
            "- ```\n  first\n\n  third\n  ```",
        ] {
            let source = MarkdownSource::new();
            source.push(text);
            let (mut harness, mut clipboard) = view(&source, blocks, false);
            let rects = lines(&mut harness);
            assert_eq!(rects.len(), 3);
            assert!(rects[1].height() > 0.0, "a blank code line has a line box");
            assert!(rects.windows(2).all(|pair| pair[0].y1 <= pair[1].y0));
            harness.button_down(Point {
                x: rects[0].x0,
                y: (rects[0].y0 + rects[0].y1) / 2.0,
            });
            harness.frame();
            let end = Point {
                x: WIDTH - 1.0,
                y: (rects[2].y0 + rects[2].y1) / 2.0,
            };
            harness.move_to(end);
            harness.button_up(end);
            harness.frame();
            assert_eq!(
                copy(&mut harness, &mut clipboard).as_deref(),
                Some("first\n\nthird")
            );
            harness.assert_matches_full_repaint();
        }
    }
}

#[test]
fn completing_a_code_block_announces_its_leading_middle_and_trailing_blank_lines() {
    for blocks in [false, true] {
        for text in [
            "```\n\nfirst\n\nthird\n\n",
            "> ```\n>\n> first\n>\n> third\n>\n",
            "- ```\n\n  first\n\n  third\n\n",
        ] {
            let source = MarkdownSource::new();
            let (mut harness, _) = view(&source, blocks, true);
            harness.app().take_a11y_changes();
            source.push(text);
            harness.frame();
            assert!(harness.app().take_a11y_changes().announcements.is_empty());
            source.finish();
            harness.frame();
            let messages: Vec<_> = harness
                .app()
                .take_a11y_changes()
                .announcements
                .into_iter()
                .map(|announcement| announcement.message)
                .collect();
            assert_eq!(messages, ["\nfirst\n\nthird\n"]);
        }
    }
}

#[test]
fn a_streamed_code_line_updates_in_place_and_new_lines_extend_selection_order() {
    for blocks in [false, true] {
        let source = MarkdownSource::new();
        source.push("```\nfirst\npar");
        let (mut harness, mut clipboard) = view(&source, blocks, false);
        let before = lines(&mut harness);
        assert_eq!(before.len(), 2);
        harness.button_down(Point {
            x: before[0].x0,
            y: (before[0].y0 + before[0].y1) / 2.0,
        });
        harness.frame();
        let end = Point {
            x: before[1].x1 - 1.0,
            y: (before[1].y0 + before[1].y1) / 2.0,
        };
        harness.move_to(end);
        harness.button_up(end);
        harness.frame();
        assert_eq!(
            copy(&mut harness, &mut clipboard).as_deref(),
            Some("first\npar"),
            "blocks={blocks} rects={before:?} {}",
            harness.layout_dump()
        );
        source.push("tial");
        harness.frame();
        harness.settle();
        let partial = lines(&mut harness);
        assert_eq!(partial.len(), 2);
        assert_eq!(partial[0], before[0]);
        assert_eq!(partial[1].y0, before[1].y0);
        assert!(partial[1].width() > before[1].width());
        assert_eq!(
            copy(&mut harness, &mut clipboard).as_deref(),
            Some("first\npar")
        );
        source.push("\n\nthird\n");
        harness.frame();
        harness.settle();
        let grown = lines(&mut harness);
        assert_eq!(grown.len(), 4);
        assert_eq!(&grown[..2], partial);
        harness.press_key_with(Key::Character("a".to_owned()), command());
        harness.frame();
        assert_eq!(
            copy(&mut harness, &mut clipboard).as_deref(),
            Some("first\npartial\n\nthird")
        );
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn task_names_include_their_code_lines_and_update_as_they_stream() {
    use smudge_core::semantics::Role;

    for blocks in [false, true] {
        {
            let prefix = "- [ ] Run:\n\n  ```\n";
            let expected = "Run:\necho hi";
            let source = MarkdownSource::new();
            source.push(prefix);
            source.push("  echo h");
            let (mut harness, _) = view(&source, blocks, false);
            source.push("i\n");
            harness.frame();
            harness.settle();
            let label = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.role == Role::CheckBox)
                .and_then(|node| node.label);
            assert_eq!(label.as_deref(), Some(expected));
        }
    }
}

#[test]
fn a_pushed_code_line_asks_each_line_a_fixed_number_of_sizing_questions() {
    const LINES: u32 = 1_000;
    for blocks in [false, true] {
        let source = MarkdownSource::new();
        source.push("```\n");
        for line in 0..LINES {
            source.push(&format!("let value_{line} = {line};\n"));
        }
        let (mut harness, _) = view(&source, blocks, false);
        source.push("let last = 0;\n");
        harness.frame();
        let queries = harness.app().stats().measure_queries;
        assert!(
            queries <= 2 * (LINES + 1) + 50,
            "blocks={blocks}: {queries} sizing questions for {} lines",
            LINES + 1
        );
    }
}
