//! Headless layout, scrolling and rendering checks for unified diffs.

use std::fmt::Write as _;

use smudge_core::geometry::{Color, Point};
use smudge_core::input::InputEvent;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::px;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_markdown::{DiffView, diff_view, diff_view_from_unified};
use smudge_test::Harness;
use smudge_text::TextSystem;

const WIDTH: f32 = 320.0;
const HEIGHT: f32 = 180.0;
const PATCH: &str = "--- a/note.txt\n+++ b/note.txt\n@@ -41,3 +77,4 @@ update\n keep before\n-old text\n+new text\n+extra text\n keep after\n";
const HEADING: &str = "@@ -41,3 +77,4 @@ update";

fn mount(build: impl FnOnce() -> DiffView) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        build().width(px(WIDTH)).height(px(HEIGHT))
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 40.0, y: 40.0 });
    harness
}

fn scroll(harness: &mut Harness, x: f32, y: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x, y },
    });
    harness.frame();
    harness.settle();
}

fn labels(harness: &mut Harness) -> Vec<SemanticsNode> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| {
            node.role == Role::Label && node.value.as_ref().is_some_and(|s| !s.is_empty())
        })
        .collect()
}

fn label<'a>(labels: &'a [SemanticsNode], text: &str) -> &'a SemanticsNode {
    labels
        .iter()
        .find(|node| node.value.as_deref() == Some(text))
        .unwrap_or_else(|| panic!("missing accessible text {text:?}"))
}

fn visible_entries(harness: &mut Harness, position: &str) -> Vec<(usize, f32)> {
    let mut mounted = 0;
    harness.app().visit_tree(|_| mounted += 1);
    assert!(mounted <= 160, "{position}: {mounted} mounted widgets");

    let entries: Vec<_> = labels(harness)
        .into_iter()
        .filter_map(|node| {
            let number = node.value.as_deref()?.strip_prefix("+ entry ")?;
            Some((number.parse().expect("entry index"), node.bounds))
        })
        .collect();
    assert!(
        entries.len() <= 32,
        "{position}: {} mounted rows",
        entries.len()
    );
    let entries: Vec<_> = entries
        .into_iter()
        .filter(|(_, bounds)| bounds.y0 >= 0.0 && bounds.y1 <= HEIGHT)
        .map(|(index, bounds)| (index, bounds.y0))
        .collect();
    assert!(entries.len() >= 5, "{position}: {entries:?}");
    assert!(
        entries.windows(2).all(|pair| pair[0].0 + 1 == pair[1].0),
        "{position}: {entries:?}"
    );
    entries
}

#[test]
fn a_twenty_thousand_line_diff_mounts_only_rows_near_the_viewport() {
    const COUNT: usize = 20_000;
    let mut new = String::new();
    for index in 0..COUNT {
        writeln!(new, "entry {index:05}").expect("write to string");
    }
    let mut harness = mount(|| diff_view("", &new));
    let top = visible_entries(&mut harness, "top");
    assert_eq!(top[0].0, 0);
    let last_top = top.last().expect("visible top entries");
    let row_height = (last_top.1 - top[0].1) / last_top.0 as f32;

    scroll(&mut harness, 0.0, (COUNT / 2) as f32 * row_height);
    let middle = visible_entries(&mut harness, "middle");
    assert!(middle[0].0.abs_diff(COUNT / 2) < 200, "{middle:?}");

    scroll(&mut harness, 0.0, COUNT as f32 * row_height);
    let end = visible_entries(&mut harness, "end");
    assert_eq!(end.last().expect("visible end entries").0, COUNT - 1);
}

#[test]
fn a_unified_diff_exposes_headers_text_and_both_line_number_columns() {
    let mut harness = mount(|| diff_view_from_unified(PATCH).expect("valid unified diff"));
    assert!(
        harness.app().semantics_nodes().iter().any(|node| {
            node.role == Role::Group && node.label.as_deref() == Some("Unified diff")
        })
    );
    assert!(
        !harness
            .app()
            .semantics_nodes()
            .iter()
            .any(|node| node.role == Role::Label && node.value.as_deref() == Some(""))
    );
    let nodes = labels(&mut harness);
    let expected = [
        (None, None, "--- a/note.txt"),
        (None, None, "+++ b/note.txt"),
        (None, None, HEADING),
        (Some("41"), Some("77"), "  keep before"),
        (Some("42"), None, "− old text"),
        (None, Some("78"), "+ new text"),
        (None, Some("79"), "+ extra text"),
        (Some("43"), Some("80"), "  keep after"),
    ];
    let actual: Vec<_> = nodes
        .iter()
        .filter_map(|node| node.value.as_deref())
        .collect();
    let reading_order: Vec<_> = expected
        .iter()
        .flat_map(|&(old, new, text)| [old, new, Some(text)].into_iter().flatten())
        .collect();
    assert_eq!(actual, reading_order);

    let old_x = label(&nodes, "41").bounds.x0;
    let new_x = label(&nodes, "77").bounds.x0;
    assert!(old_x < new_x);
    let mut previous_y = -1.0;
    for (old, new, text) in expected {
        let source = label(&nodes, text).bounds;
        assert!(source.y0 > previous_y && source.y1 <= HEIGHT, "{text:?}");
        assert!(new_x < source.x0, "{text:?}");
        for (number, gutter, side) in [(old, old_x, "Old"), (new, new_x, "New")] {
            if let Some(number) = number {
                let node = label(&nodes, number);
                assert_eq!(
                    node.label.as_deref(),
                    Some(format!("{side} line {number}").as_str())
                );
                assert_eq!(node.bounds.x0, gutter, "{number} in the wrong gutter");
                assert_eq!(node.bounds.y0, source.y0, "{number} on the wrong row");
            }
        }
        previous_y = source.y0;
    }
}

fn row_fill(harness: &mut Harness, y: f32) -> Color {
    let point = Point { x: 2.0, y };
    harness
        .app()
        .display_list()
        .items()
        .iter()
        .rev()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if rect.contains(point) => Some(*color),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no row fill at {point:?}"))
}

#[test]
fn a_theme_switch_recolors_each_kind_of_diff_row_without_layout() {
    let mut harness = mount(|| diff_view_from_unified(PATCH).expect("valid unified diff"));
    let nodes = labels(&mut harness);
    let rows = [
        ("--- a/note.txt", ColorToken::SURFACE_HOVER),
        (HEADING, ColorToken::SURFACE_HOVER),
        ("  keep before", ColorToken::SURFACE),
        ("− old text", ColorToken::DIFF_REMOVED),
        ("+ new text", ColorToken::DIFF_ADDED),
    ];
    let light = Theme::light();
    let dark = Theme::dark();
    for (_, token) in rows {
        assert_ne!(light.color(token), dark.color(token));
    }
    for (index, theme) in [&light, &dark].into_iter().enumerate() {
        assert_ne!(
            theme.color(ColorToken::DIFF_ADDED),
            theme.color(ColorToken::DIFF_REMOVED)
        );
        harness.app().set_color_scheme(Some(if index == 0 {
            smudge_core::theme::ColorScheme::Light
        } else {
            smudge_core::theme::ColorScheme::Dark
        }));
        let report = harness.frame();
        if index == 1 {
            assert!(!report.layout_ran);
            assert!(report.nodes_painted > 0);
        }
        for (text, token) in rows {
            let bounds = label(&nodes, text).bounds;
            let y = (bounds.y0 + bounds.y1) / 2.0;
            assert_eq!(row_fill(&mut harness, y), theme.color(token), "{text:?}");
        }
    }
}

fn long_patch() -> (String, String) {
    let token = "identifier".repeat(10);
    let patch = format!("@@ -0,0 +1,2 @@\n+{token}\n+tail\n");
    (patch, format!("+ {token}"))
}

fn visual_line_count(node: &SemanticsNode) -> usize {
    node.text_runs
        .iter()
        .filter(|run| !run.continues_line)
        .count()
}

#[test]
fn long_diff_rows_scroll_horizontally_by_default() {
    let (patch, text) = long_patch();
    let mut harness = mount(|| diff_view_from_unified(&patch).expect("valid unified diff"));
    let before = labels(&mut harness);
    let long = label(&before, &text);
    assert_eq!(visual_line_count(long), 1);
    assert!(long.bounds.x1 > WIDTH);

    scroll(&mut harness, 40.0, 0.0);
    let after = labels(&mut harness);
    for text in [&*text, "+ tail", "1", "2"] {
        let before = label(&before, text).bounds;
        let after = label(&after, text).bounds;
        assert_eq!(after.x0, before.x0 - 40.0, "{text:?}");
        assert_eq!(after.y0, before.y0, "{text:?}");
    }
}

#[test]
fn wrapping_breaks_a_long_token_and_keeps_the_next_diff_row_below_it() {
    let (patch, text) = long_patch();
    let mut harness = mount(|| {
        diff_view_from_unified(&patch)
            .expect("valid unified diff")
            .wrap(true)
    });
    let before = labels(&mut harness);
    let long = label(&before, &text);
    let tail = label(&before, "+ tail");
    assert!(visual_line_count(long) >= 3);
    assert!(long.bounds.x1 <= WIDTH);
    assert!(long.bounds.height() > 2.0 * tail.bounds.height());
    assert!(tail.bounds.y0 >= long.bounds.y1 - 1.0);
    assert!(tail.bounds.y1 <= HEIGHT);
    assert_eq!(label(&before, "1").bounds.y0, long.bounds.y0);
    assert_eq!(label(&before, "2").bounds.y0, tail.bounds.y0);

    scroll(&mut harness, 40.0, 0.0);
    let after = labels(&mut harness);
    for text in [&*text, "+ tail", "1", "2"] {
        assert_eq!(label(&after, text).bounds, label(&before, text).bounds);
    }
}

/// The deletion of one line of Rust, with `stamp` after both file names.
fn deletion(stamp: &str) -> String {
    format!("--- a/code.rs{stamp}\n+++ /dev/null{stamp}\n@@ -7 +0,0 @@\n-let n = 1;\n")
}

#[test]
fn a_timestamped_deletion_keeps_its_text_and_line_numbers() {
    let patch = deletion("\t2026-01-02 03:04:05 +0000");
    let mut harness = mount(|| diff_view_from_unified(&patch).expect("valid unified diff"));
    let nodes = labels(&mut harness);
    let row = label(&nodes, "− let n = 1;");
    assert_eq!(label(&nodes, "7").bounds.y0, row.bounds.y0);
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn a_timestamped_deletion_paints_the_same_syntax_colors_as_a_plain_one() {
    let paint = |patch: &str, language: Option<&str>| -> Vec<(usize, Color)> {
        let mut harness = mount(|| {
            let view = diff_view_from_unified(patch).expect("valid unified diff");
            match language {
                Some(language) => view.language(language),
                None => view,
            }
        });
        let row = label(&labels(&mut harness), "− let n = 1;").bounds;
        harness
            .app()
            .display_list()
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs {
                    origin,
                    brush: smudge_core::brush::Brush::Solid(color),
                    run,
                }) if origin.y + run.glyphs[0].y >= row.y0 => Some((run.glyphs.len(), *color)),
                _ => None,
            })
            .collect()
    };
    let stamped = deletion("\t2026-01-02 03:04:05 +0000");
    let colors = paint(&stamped, None);
    let number = Theme::light().color(ColorToken::CODE_NUMBER);
    assert!(colors.contains(&(1, number)), "{colors:?}");
    assert_eq!(colors, paint(&deletion(""), None));

    let plain = paint(&stamped, Some("not-a-language"));
    assert!(plain.iter().all(|(_, color)| *color != number), "{plain:?}");
}

#[test]
fn loading_a_truncated_hunk_reports_where_parsing_failed() {
    let Err(error) = diff_view_from_unified("@@ -1 +1 @@\n-old\n") else {
        panic!("a hunk missing its declared addition was accepted");
    };
    assert!(error.to_string().contains("line 3"), "{error}");
}

#[test]
fn a_retained_diff_resizes_its_gutters_and_line_stride_with_the_font() {
    TextSystem::bundled_only().install();
    let size = RwSignal::new(16.0);
    let read = size.clone();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        panel()
            .font_size(move || read.get())
            .line_height(1.25)
            .child(diff_view_from_unified(PATCH).expect("the patch parses"))
    });
    harness.frame();
    harness.settle();
    let before = labels(&mut harness);
    let first = label(&before, HEADING);
    assert!((label(&before, "  keep before").bounds.y0 - first.bounds.y0 - 20.0).abs() < 0.1);
    size.set(24.0);
    assert!(harness.frame().layout_ran);
    harness.settle();
    let after = labels(&mut harness);
    let heading = label(&after, HEADING);
    assert_eq!(first.id, heading.id);
    assert!(heading.bounds.x0 > first.bounds.x0);
    assert!(heading.bounds.width() > first.bounds.width());
    assert!((label(&after, "  keep before").bounds.y0 - heading.bounds.y0 - 30.0).abs() < 0.1);
    harness.assert_matches_full_repaint();
}
