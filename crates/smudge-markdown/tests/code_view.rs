//! Headless layout, scrolling and selection in a standalone source viewer.

use std::sync::Arc;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_markdown::code_view;
use smudge_test::Harness;
use smudge_text::TextSystem;

const WIDTH: f32 = 200.0;
const HEIGHT: f32 = 120.0;

fn view(source: RwSignal<String>, wrap: bool, language: &'static str) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        let source = source.clone();
        code_view(move || source.get(), language)
            .wrap(wrap)
            .width(px(WIDTH))
            .height(px(HEIGHT))
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 40.0, y: 40.0 });
    harness
}

fn rows(harness: &mut Harness) -> Vec<Rect> {
    let mut rows = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.rsplit("::").next() == Some("RichText") {
            rows.push(rect);
        }
    });
    rows
}

fn glyphs(harness: &mut Harness) -> Vec<Arc<GlyphRun>> {
    harness
        .app()
        .display_list()
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs(run)) => Some(Arc::clone(run)),
            _ => None,
        })
        .collect()
}

fn wheel(harness: &mut Harness, x: f32, y: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x, y },
    });
}

#[test]
fn a_large_code_view_mounts_only_rows_near_each_vertical_position() {
    let source = RwSignal::new((0..10_000).map(|i| format!("line {i}\n")).collect());
    let mut harness = view(source, false, "");
    let top = rows(&mut harness);
    assert!((7..=16).contains(&top.len()), "{} top rows", top.len());
    assert_eq!(top[0].y0, 0.0);
    let row_height = top[1].y0;
    let top_glyphs = glyphs(&mut harness);

    wheel(&mut harness, 0.0, 5_000.0 * row_height);
    harness.frame();
    harness.settle();
    let middle = rows(&mut harness);
    assert!(
        (7..=16).contains(&middle.len()),
        "{} middle rows",
        middle.len()
    );
    assert!(middle[0].y0 < -3.0 * row_height);
    let middle_glyphs = glyphs(&mut harness);
    assert!(!middle_glyphs.is_empty());
    assert!(
        middle_glyphs
            .iter()
            .all(|run| !top_glyphs.iter().any(|old| Arc::ptr_eq(run, old)))
    );
    harness.assert_matches_full_repaint();

    wheel(&mut harness, 0.0, 1_000_000.0);
    harness.frame();
    harness.settle();
    let end = rows(&mut harness);
    assert!((7..=16).contains(&end.len()), "{} end rows", end.len());
    assert!((end.last().unwrap().y1 - HEIGHT).abs() < 0.05, "{end:?}");
    harness.assert_matches_full_repaint();
}

#[test]
fn scrolling_reuses_surviving_row_paint_and_paints_new_rows() {
    let source = RwSignal::new("let answer = 42;\n".repeat(100));
    let mut harness = view(source, false, "");
    wheel(&mut harness, 0.0, 2.0);
    harness.frame();
    harness.settle();
    let before = glyphs(&mut harness);
    let top = rows(&mut harness)[0].y0;

    wheel(&mut harness, 0.0, 2.0);
    let scrolled = harness.frame();
    assert_eq!(rows(&mut harness)[0].y0, top - 2.0);
    assert!(!scrolled.layout_ran);
    let after = glyphs(&mut harness);
    assert!(!after.is_empty());
    assert!(
        after
            .iter()
            .all(|run| before.iter().any(|old| Arc::ptr_eq(run, old)))
    );

    wheel(&mut harness, 0.0, 34.0);
    harness.frame();
    harness.settle();
    let advanced = glyphs(&mut harness);
    assert!(
        advanced
            .iter()
            .any(|run| after.iter().any(|old| Arc::ptr_eq(run, old)))
    );
    assert!(
        advanced
            .iter()
            .any(|run| !after.iter().any(|old| Arc::ptr_eq(run, old)))
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn sideways_scroll_moves_all_rows_and_uses_the_width_of_unmounted_rows() {
    let source = RwSignal::new(format!("{}{}", "short\n".repeat(99), "wide ".repeat(100)));
    let mut harness = view(source, false, "");
    let initial = rows(&mut harness);
    let cached = glyphs(&mut harness);
    assert!(initial[0].width() > WIDTH * 2.0);

    wheel(&mut harness, 30.0, 0.0);
    let frame = harness.frame();
    let moved = rows(&mut harness);
    assert_eq!(moved.len(), initial.len());
    for (moved, initial) in moved.iter().zip(initial) {
        assert_eq!(moved.x0, initial.x0 - 30.0);
        assert_eq!(moved.y0, initial.y0);
    }
    assert!(!frame.layout_ran);
    let after = glyphs(&mut harness);
    assert!(!after.is_empty());
    assert!(
        after
            .iter()
            .all(|run| cached.iter().any(|old| Arc::ptr_eq(run, old)))
    );

    wheel(&mut harness, 0.0, 100_000.0);
    harness.frame();
    harness.settle();
    assert_eq!(rows(&mut harness).last().unwrap().x0, moved[0].x0);
    harness.assert_matches_full_repaint();
}

#[test]
fn wrapping_changes_row_heights_and_copy_preserves_the_source() {
    let first = "let café = \"this is long enough to wrap into more than one visual line\";\t  ";
    let text = format!("{first}\r\n\r\nlast\r\n");
    let source = RwSignal::new(text.clone());
    let mut harness = view(source, true, "rust");
    let wrapped = rows(&mut harness);
    assert_eq!(wrapped.len(), 4);
    assert!(
        wrapped[0].height() > 2.0 * wrapped[1].height(),
        "{wrapped:?}"
    );
    assert!(wrapped[1].height() > 0.0);
    assert!(
        wrapped
            .windows(2)
            .all(|pair| pair[0].y1 <= pair[1].y0 + 0.001)
    );
    wheel(&mut harness, 70.0, 0.0);
    harness.frame();
    assert_eq!(rows(&mut harness), wrapped);

    assert_eq!(
        select_and_copy(&mut harness).as_deref(),
        Some(text.as_str())
    );
    harness.assert_matches_full_repaint();
}

fn select_and_copy(harness: &mut Harness) -> Option<String> {
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.click(Point { x: 15.0, y: 10.0 });
    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character("a".to_owned()), command);
    harness.frame();
    harness.press_key_with(Key::Character("c".to_owned()), command);
    harness.frame();
    clipboard.get()
}

#[test]
fn a_bare_carriage_return_is_preserved_when_copying_the_source() {
    let text = "first\r in line\nlast\r";
    let mut harness = view(RwSignal::new(text.to_owned()), false, "");
    assert_eq!(select_and_copy(&mut harness).as_deref(), Some(text));
}

#[test]
fn an_embedded_carriage_return_does_not_add_a_visual_line() {
    let text = "first\r in line\nlast";
    let mut harness = view(RwSignal::new(text.to_owned()), false, "");
    let fixed = rows(&mut harness);
    assert_eq!(fixed.len(), 2);
    assert!((fixed[0].y1 - fixed[1].y0).abs() <= 1.0, "{fixed:?}");
}

#[test]
fn blank_and_unicode_lines_keep_the_fixed_row_spacing() {
    let source = RwSignal::new("plain\n\n雪🙂 café עברית é\nlast".to_owned());
    let mut harness = view(source, false, "");
    let fixed = rows(&mut harness);
    assert_eq!(fixed.len(), 4);
    let height = fixed[0].height();
    assert!(height > 0.0);
    for (index, row) in fixed.iter().enumerate() {
        assert!((row.height() - height).abs() <= 1.0, "{fixed:?}");
        assert!((row.y0 - index as f32 * 18.2).abs() < 0.51, "{fixed:?}");
    }
    assert!(glyphs(&mut harness).len() > 3);
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn switching_theme_recolors_highlighted_code_without_layout() {
    use smudge_core::theme::{ColorToken, Theme};

    let mut harness = view(RwSignal::new("let answer = 42;".to_owned()), false, "rust");
    let light = Theme::light();
    let dark = Theme::dark();
    harness
        .app()
        .set_color_scheme(Some(smudge_core::theme::ColorScheme::Light));
    harness.frame();
    assert!(
        glyphs(&mut harness)
            .iter()
            .any(|run| run.color == light.color(ColorToken::CODE_KEYWORD))
    );
    harness
        .app()
        .set_color_scheme(Some(smudge_core::theme::ColorScheme::Dark));
    let changed = harness.frame();
    assert!(!changed.layout_ran);
    assert!(changed.nodes_painted > 0);
    assert!(
        glyphs(&mut harness)
            .iter()
            .any(|run| run.color == dark.color(ColorToken::CODE_KEYWORD))
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn wrapping_breaks_an_unbroken_token_without_changing_its_copy() {
    let token = "identifier".repeat(8);
    let text = format!("{token}\ny");
    let mut harness = view(RwSignal::new(text.clone()), true, "");
    let rects = rows(&mut harness);
    assert!(rects[0].height() > 2.0 * rects[1].height(), "{rects:?}");
    assert_eq!(
        select_and_copy(&mut harness).as_deref(),
        Some(text.as_str())
    );
}

#[test]
fn inherited_metrics_move_retained_lines_and_remeasure_the_unmounted_prefix() {
    TextSystem::bundled_only().install();
    for wrap in [false, true] {
        let source = format!(
            "{}\n{}",
            "wide ".repeat(60),
            (1..160).map(|i| format!("l{i}\n")).collect::<String>()
        );
        let size = RwSignal::new(16.0);
        let color = RwSignal::new(Color::BLACK);
        let (read, ink) = (size.clone(), color.clone());
        let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
            panel()
                .font_size(move || read.get())
                .line_height(1.25)
                .text_color(move || ink.get().into())
                .child(code_view(source, "").wrap(wrap))
        });
        harness.frame();
        harness.settle();
        harness.move_to(Point { x: 20.0, y: 25.0 });
        wheel(&mut harness, 0.0, 1800.0);
        harness.frame();
        harness.settle();
        harness.click(Point { x: 8.0, y: 12.0 });
        harness.frame();
        harness.settle();
        let focus = harness
            .app()
            .focused()
            .expect("click focuses the selectable source");
        let top = |h: &mut Harness| {
            h.app()
                .semantics_nodes()
                .into_iter()
                .find(|node| {
                    node.value
                        .as_deref()
                        .is_some_and(|value| value.starts_with('l'))
                        && node.bounds.y0 <= 0.5
                        && node.bounds.y1 > 0.5
                })
                .expect("a source row crosses the viewport's top")
        };
        let before = top(&mut harness);
        let old_rows = rows(&mut harness);
        assert!(
            (old_rows[1].y0 - old_rows[0].y0 - 20.0).abs() < 0.1,
            "{old_rows:?}"
        );
        color.set(Color::rgb(164, 31, 77));
        assert!(!harness.frame().layout_ran);
        assert_eq!(rows(&mut harness), old_rows);
        assert!(
            glyphs(&mut harness)
                .iter()
                .any(|run| run.color == color.get())
        );
        size.set(24.0);
        assert!(harness.frame().layout_ran);
        harness.settle();
        let after = top(&mut harness);
        assert_eq!(before.value, after.value);
        assert_eq!(before.id, after.id);
        assert_eq!(harness.app().focused(), Some(focus));
        let new_rows = rows(&mut harness);
        assert!(
            (new_rows[1].y0 - new_rows[0].y0 - 30.0).abs() < 0.1,
            "{new_rows:?}"
        );
        if !wrap {
            assert!((new_rows[0].width() / old_rows[0].width() - 1.5).abs() < 0.01);
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn changing_the_preferred_font_remeasures_an_unchanged_offscreen_line() {
    let source = RwSignal::new(format!("{}{}", "short\n".repeat(50), "i".repeat(200)));
    let mut harness = view(source.clone(), false, "");
    let mono = rows(&mut harness)[0].width();
    source.update(|source| source.push_str("\nend"));
    harness.frame();
    harness.settle();
    TextSystem::with(|system| {
        system
            .prefer_family(smudge_text::GenericFamily::Monospace, "Noto Sans")
            .expect("the bundled sans is present");
    });
    harness.frame();
    harness.settle();
    let narrow = rows(&mut harness)[0].width();
    assert!(narrow < 0.7 * mono && narrow > WIDTH, "{narrow} vs {mono}");
    harness.assert_matches_full_repaint();
}

#[derive(Clone, Copy, PartialEq)]
enum Resize {
    Short,
    Wrapped,
    SameStride,
    Family,
}

fn resized_anchor(wrap: bool, resize: Resize) {
    let tall = resize != Resize::Short;
    TextSystem::bundled_only().install();
    let source = (0..160)
        .map(|i| {
            if tall && i == 90 {
                format!("l90 {}", "W".repeat(300))
            } else {
                format!("l{i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || code_view(source, "").wrap(wrap));
    let normal = smudge_core::stylesheet::Stylesheet::parse(
        "normal.css",
        match resize {
            Resize::Family => {
                "* {font-family:'Noto Sans' !important; font-size:16px; line-height:1.25;}"
            }
            _ => "* {font-size:16px; line-height:1.25;}",
        },
    );
    let small = smudge_core::stylesheet::Stylesheet::parse(
        "small.css",
        match resize {
            Resize::Family => "* {font-size:16px; line-height:1.25;}",
            Resize::SameStride => "* {font-size:8px; line-height:2.5;}",
            _ => "* {font-size:8px; line-height:1.25;}",
        },
    );
    assert!(normal.diagnostics().is_empty() && small.diagnostics().is_empty());
    let sheet = RwSignal::new(normal.clone());
    let read = sheet.clone();
    harness.app().bind_stylesheet(move || read.get());
    harness.frame();
    harness.settle();
    let line = |h: &mut Harness, index| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| {
                node.value.as_deref().is_some_and(|value| {
                    value.split_whitespace().next() == Some(format!("l{index}").as_str())
                })
            })
            .expect("mounted source line")
    };
    sheet.set(small.clone());
    harness.frame();
    harness.settle();
    assert_eq!(line(&mut harness, 0).bounds.y0, 0.0);
    sheet.set(normal.clone());
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 20.0, y: 25.0 });
    wheel(&mut harness, 0.0, 1800.0);
    harness.frame();
    harness.settle();
    let middle = line(&mut harness, 90);
    assert_eq!(middle.bounds.y0, 0.0);
    assert_eq!(middle.bounds.height() > HEIGHT, tall);
    wheel(&mut harness, 0.0, 0.75 * middle.bounds.height());
    harness.frame();
    harness.settle();
    harness.button_down(Point { x: 1.0, y: 2.0 });
    harness.move_to(Point { x: 22.0, y: 2.0 });
    harness.button_up(Point { x: 22.0, y: 2.0 });
    harness.frame();
    harness.settle();
    let before = line(&mut harness, 90);
    let selection = before.text_selection.expect("drag selected text");
    assert_ne!(selection.focus.byte, selection.anchor.byte);
    let focus = harness.app().focused().expect("focused viewer");
    sheet.set(small.clone());
    harness.frame();
    harness.settle();
    let after = line(&mut harness, 90);
    assert!(
        (after.bounds.y0 + after.bounds.height() * 0.75).abs() <= 1.0,
        "{:?} to {:?}",
        before.bounds,
        after.bounds
    );
    assert!(after.bounds.height() < before.bounds.height());
    assert_eq!(after.id, before.id);
    assert_eq!(harness.app().focused(), Some(focus));
    assert_eq!(after.text_selection, Some(selection));
    harness.assert_matches_full_repaint();
    sheet.set(normal.clone());
    harness.frame();
    harness.settle();
    let restored = line(&mut harness, 90);
    assert_eq!(restored.id, before.id);
    assert_eq!(harness.app().focused(), Some(focus));
    assert_eq!(restored.text_selection, Some(selection));
    assert!(
        (restored.bounds.y0 - before.bounds.y0).abs() <= 1.0,
        "{:?} vs {:?}",
        restored.bounds,
        before.bounds
    );
    harness.move_to(Point { x: 20.0, y: 25.0 });
    wheel(&mut harness, 0.0, 1_000_000.0);
    harness.frame();
    harness.settle();
    assert_eq!(line(&mut harness, 159).bounds.y1, HEIGHT);
    sheet.set(small.clone());
    harness.frame();
    harness.settle();
    assert_eq!(line(&mut harness, 159).bounds.y1, HEIGHT);
    sheet.set(normal.clone());
    harness.frame();
    harness.settle();
    let first = if matches!(resize, Resize::SameStride | Resize::Family) {
        154
    } else {
        148
    };
    assert_eq!(line(&mut harness, first).bounds.y0, 0.0);
    harness.assert_matches_full_repaint();
}

#[test]
fn shrinking_lines_preserves_the_partial_line_and_selection() {
    resized_anchor(false, Resize::Short);
    resized_anchor(true, Resize::Short);
}

#[test]
fn shrinking_a_wrapped_line_preserves_its_fraction_and_selection() {
    resized_anchor(true, Resize::Wrapped);
}

#[test]
fn rewrapping_with_unchanged_line_height_keeps_the_fraction_and_selection() {
    resized_anchor(true, Resize::SameStride);
}

#[test]
fn rewrapping_with_a_different_font_family_keeps_the_fraction_and_selection() {
    resized_anchor(true, Resize::Family);
}

fn compound_metrics(diff: bool) {
    TextSystem::bundled_only().install();
    let source = if diff {
        "x\n".repeat(100)
    } else {
        vec!["x"; 100].join("\n")
    };
    let mut harness = if diff {
        Harness::new(WIDTH, HEIGHT, 1.0, move || {
            smudge_markdown::diff_view("", &source)
        })
    } else {
        Harness::new(WIDTH, HEIGHT, 1.0, move || code_view(source, ""))
    };
    let sheet = smudge_core::stylesheet::Stylesheet::parse("view.css", "* { font-size: 1.1em; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.settle();
    let entries = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .filter(|n| matches!(n.value.as_deref(), Some("x" | "+ x")))
            .map(|n| n.bounds)
            .collect::<Vec<_>>()
    };
    let first = entries(&mut harness);
    harness.move_to(Point { x: 40.0, y: 40.0 });
    wheel(&mut harness, 0.0, 1_000_000.0);
    harness.frame();
    harness.settle();
    let end = entries(&mut harness);
    assert!(
        first.len() > 1
            && first[0].height() > 25.0
            && first.windows(2).all(|p| (p[0].y1 - p[1].y0).abs() <= 1.0),
        "top={first:?}, end={end:?}"
    );
    assert!(
        (end.last().expect("last row").y1 - HEIGHT).abs() <= 1.0,
        "{end:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn code_rows_follow_compounded_descendant_font_metrics() {
    compound_metrics(false);
}

#[test]
fn diff_rows_follow_compounded_descendant_font_metrics() {
    compound_metrics(true);
}

#[test]
fn proportional_override_keeps_the_last_source_glyph_reachable() {
    let mut harness = view(RwSignal::new("i".repeat(200)), false, "");
    let mono = rows(&mut harness)[0].width();
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "view.css",
        "* { font-family: 'Noto Sans' !important; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.settle();
    let narrow = rows(&mut harness)[0].width();
    assert!(narrow < mono * 0.7 && narrow > WIDTH, "{narrow} / {mono}");
    wheel(&mut harness, 1_000_000.0, 0.0);
    harness.frame();
    harness.settle();
    let line = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|n| n.value.as_deref() == Some("i".repeat(200).as_str()))
        .expect("visible source");
    let right = line.text_runs.last().expect("shaped source").bounds.x1;
    assert!(
        (right - WIDTH).abs() <= 1.0,
        "last glyph ends at {right}, line {:?}, measured width {narrow}",
        line.bounds
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_hovered_line_reflows_around_the_partial_anchor_and_keeps_its_terminal_glyph() {
    let source = RwSignal::new(
        (0..160)
            .map(|i| format!("l{i} {}", "i".repeat(100)))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        panel()
            .font_size(16.0)
            .line_height(1.25)
            .child(code_view(source.get(), ""))
    });
    harness.frame();
    harness.settle();
    harness.move_to(Point { x: 20.0, y: 25.0 });
    wheel(&mut harness, 0.0, 1815.0);
    harness.frame();
    harness.settle();
    let line = |h: &mut Harness, index| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|n| {
                n.value
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&format!("l{index} ")))
            })
            .expect("active row")
    };
    let before = line(&mut harness, 90);
    assert_eq!(before.bounds.y0, -15.0);
    harness.move_to(Point { x: 20.0, y: 2.0 });
    let sheet =
        smudge_core::stylesheet::Stylesheet::parse("hover.css", "*:hover { font-size: 1.1em; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.settle();
    let after = line(&mut harness, 90);
    assert_eq!(after.id, before.id);
    assert!(
        (after.bounds.y0 + 0.75 * after.bounds.height()).abs() < 1.0,
        "{:?}",
        after.bounds
    );
    assert_eq!(after.bounds.y1, line(&mut harness, 91).bounds.y0);
    assert!(
        line(&mut harness, 91).bounds.height() + 1.0 < after.bounds.height(),
        "{:?}, {:?}",
        after.bounds,
        line(&mut harness, 91).bounds
    );
    wheel(&mut harness, 1_000_000.0, 0.0);
    harness.frame();
    harness.settle();
    let last = line(&mut harness, 90);
    let right = last.text_runs.last().expect("shaped text").bounds.x1;
    assert!((right - WIDTH).abs() <= 1.0, "{right}, {:?}", last.bounds);
    harness.assert_matches_full_repaint();
}

fn hidden_rows(harness: &mut Harness) -> usize {
    let mut count = 0;
    harness.app().visit_tree(|node| {
        if node.hidden && node.type_name.ends_with("::RichText") {
            count += 1;
        }
    });
    count
}

#[test]
fn a_temporary_zero_height_does_not_disconnect_the_view_from_the_sheet() {
    for wrap in [false, true] {
        for diff in [false, true] {
            TextSystem::bundled_only().install();
            let source = "source\n".repeat(1_000);
            let mut harness = if diff {
                Harness::new(WIDTH, HEIGHT, 1.0, move || {
                    smudge_markdown::diff_view("", &source).wrap(wrap)
                })
            } else {
                Harness::new(WIDTH, HEIGHT, 1.0, move || code_view(source, "").wrap(wrap))
            };
            let sheet = RwSignal::new(smudge_core::stylesheet::Stylesheet::parse(
                "view.css",
                "* { line-height: 0; }",
            ));
            let read = sheet.clone();
            harness.app().bind_stylesheet(move || read.get());
            harness.frame();
            harness.settle();
            let hidden = hidden_rows(&mut harness);
            let exposed = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .filter(|node| {
                    node.value.is_some() || node.role == smudge_core::semantics::Role::ListItem
                })
                .count();
            let runs = glyphs(&mut harness).len();
            assert!(
                hidden == 1 && rows(&mut harness).is_empty() && exposed == 0 && runs == 0,
                "rows={hidden:?}, exposed={exposed}, painted={runs}"
            );
            sheet.set(smudge_core::stylesheet::Stylesheet::parse(
                "view.css",
                "* { line-height: 1.5; }",
            ));
            harness.frame();
            harness.settle();
            let restored = rows(&mut harness);
            assert!((3..32).contains(&restored.len()), "{restored:?}");
            assert_eq!(restored[1].height(), 21.0);
            assert_eq!(restored[0].y1, restored[1].y0);
            harness.assert_matches_full_repaint();
        }
    }
}

#[test]
fn an_empty_diff_has_no_probe_row() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, || smudge_markdown::diff_view("", ""));
    harness
        .app()
        .add_stylesheet(smudge_core::stylesheet::Stylesheet::parse(
            "view.css",
            "* {line-height:0;}",
        ));
    harness.frame();
    harness.settle();
    assert_eq!(hidden_rows(&mut harness), 0);
    assert!(rows(&mut harness).is_empty());
    assert!(glyphs(&mut harness).is_empty());
    assert!(
        !harness
            .app()
            .semantics_nodes()
            .iter()
            .any(|node| node.role == smudge_core::semantics::Role::ListItem)
    );
}

#[test]
fn subpixel_lines_bound_the_window_without_changing_the_stride_or_losing_the_end() {
    use smudge_core::stylesheet::Stylesheet;

    TextSystem::bundled_only().install();
    let source = (0..=10_000)
        .map(|index| format!("l{index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let normal = Stylesheet::parse("normal.css", "* { font-size: 16px; line-height: 1.25; }");
    let tiny = Stylesheet::parse("tiny.css", "* { line-height: 0.0001; }");
    let narrow = Stylesheet::parse("narrow.css", "* { line-height: 0.001003; }");
    for sheet in [&normal, &tiny, &narrow] {
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    }
    let sheet = RwSignal::new(tiny);
    let read = sheet.clone();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || code_view(source, ""));
    harness.app().bind_stylesheet(move || read.get());
    let settle = |h: &mut Harness| {
        h.frame();
        h.settle();
        let n = rows(h).len();
        assert!((1..=264).contains(&n), "{n} mounted source rows");
    };
    let line = |h: &mut Harness, value: &str| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|n| n.value.as_deref() == Some(value))
            .unwrap_or_else(|| panic!("expected mounted {value}"))
    };
    settle(&mut harness);
    assert_eq!(line(&mut harness, "l0").bounds.y0, 0.0);
    assert_eq!(line(&mut harness, "l10000").bounds.y1, 14.0);
    sheet.set(normal.clone());
    settle(&mut harness);
    harness.move_to(Point { x: 12.0, y: 20.0 });
    wheel(&mut harness, 0.0, 1815.0);
    settle(&mut harness);
    let anchor = line(&mut harness, "l90");
    assert_eq!(anchor.bounds.y0, -15.0);
    sheet.set(narrow.clone());
    settle(&mut harness);
    assert_eq!(line(&mut harness, "l90").id, anchor.id);
    sheet.set(normal.clone());
    settle(&mut harness);
    let restored = line(&mut harness, "l90");
    assert_eq!(restored.id, anchor.id);
    assert!(
        (restored.bounds.y0 + 15.0).abs() < 0.01,
        "{:?}",
        restored.bounds
    );
    sheet.set(narrow);
    settle(&mut harness);
    wheel(&mut harness, 0.0, 1_000_000.0);
    settle(&mut harness);
    let end = line(&mut harness, "l10000");
    assert_eq!(end.bounds.y1, HEIGHT);
    wheel(&mut harness, 0.0, 1_000_000.0);
    settle(&mut harness);
    assert_eq!(line(&mut harness, "l10000").bounds, end.bounds);
    sheet.set(normal);
    settle(&mut harness);
    wheel(&mut harness, 0.0, 1_000_000.0);
    settle(&mut harness);
    assert_eq!(line(&mut harness, "l10000").bounds.y1, HEIGHT);
    harness.assert_matches_full_repaint();
}
