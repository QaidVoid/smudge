//! Headless layout, scrolling and selection in a standalone source viewer.

use std::sync::Arc;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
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
