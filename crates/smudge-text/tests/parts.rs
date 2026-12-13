//! Per-node styles for highlights, placeholders and spans rendered without child widgets.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::{Key, Modifiers};
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*, signal_local};
use smudge_core::style::{Length, em, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    RichTextExt, SelectableExt, Span, SpanStyle, TextAreaExt, TextInputExt, TextSystem, label,
    rich_text, selection_scope, text_area, text_input,
};

const RED: Color = Color::rgb(204, 0, 51);
const BLUE: Color = Color::rgb(0, 51, 204);

fn sheet(harness: &mut Harness, css: &str) {
    let stylesheet = Stylesheet::parse("parts.css", css);
    assert!(
        stylesheet.diagnostics().is_empty(),
        "{:?}",
        stylesheet.diagnostics()
    );
    harness.app().add_stylesheet(stylesheet);
}

fn glyphs(harness: &mut Harness) -> Vec<Arc<GlyphRun>> {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs(run)) => Some(Arc::clone(run)),
            _ => None,
        })
        .collect()
}

fn boxes(harness: &mut Harness, expected: Color) -> Vec<Rect> {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect { rect, color, .. }) if *color == expected => {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

fn select_all(harness: &mut Harness, y: f32) {
    harness.click(Point { x: 12.0, y });
    harness.press_key_with(
        Key::Character("a".into()),
        Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Default::default()
        },
    );
    harness.frame();
}

#[test]
fn each_editor_uses_its_own_selection_background_only_when_selected() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 140.0, 1.0, || {
        panel()
            .column()
            .child(
                text_input(RwSignal::new("one".to_owned()))
                    .class("probe")
                    .height(px(30.0)),
            )
            .child(
                text_area(RwSignal::new("two".to_owned()))
                    .class("other")
                    .height(px(30.0)),
            )
            .child(text_input(RwSignal::new("three".to_owned())).height(px(30.0)))
            .child(label("label").class("probe").height(px(30.0)))
    });
    sheet(
        &mut harness,
        ".probe::selection {background-color: #c03} .other::selection {background-color: #03c}",
    );
    harness.frame();
    let default = Color {
        a: 96,
        ..Theme::light().color(ColorToken::ACCENT)
    };
    assert!(boxes(&mut harness, RED).is_empty());
    for (y, expected) in [(12.0, RED), (42.0, BLUE), (72.0, default)] {
        select_all(&mut harness, y);
        for color in [RED, BLUE, default] {
            let found = boxes(&mut harness, color);
            if color == expected {
                assert_eq!(found.len(), 1);
                assert!(found[0].y0 <= y && found[0].y1 >= y);
            } else {
                assert!(found.is_empty());
            }
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn one_drag_styles_each_selectable_block_independently() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 120.0, 1.0, || {
        selection_scope(
            || Rc::from([0, 1, 2]),
            |i: &usize| ["first", "middle", "last"][*i].to_owned(),
            || {
                panel()
                    .column()
                    .child(
                        label("first")
                            .height(px(30.0))
                            .class("probe")
                            .selectable(0usize),
                    )
                    .child(
                        rich_text(Rc::from([Span::new("middle", SpanStyle::default())]))
                            .height(px(30.0))
                            .class("other")
                            .selectable(1usize),
                    )
                    .child(label("last").height(px(30.0)).selectable(2usize))
            },
        )
    });
    sheet(
        &mut harness,
        ".probe::selection {background-color: #c03} .other::selection {background-color: #03c}",
    );
    harness.frame();
    harness.button_down(Point { x: 0.1, y: 10.0 });
    let end = Point { x: 290.0, y: 70.0 };
    harness.move_to(end);
    harness.button_up(end);
    harness.frame();
    let default = Color {
        a: 96,
        ..Theme::light().color(ColorToken::ACCENT)
    };
    for (y, color) in [(10.0, RED), (40.0, BLUE), (70.0, default)] {
        let selected = boxes(&mut harness, color);
        assert_eq!(selected.len(), 1);
        assert!(selected[0].y0 <= y && selected[0].y1 >= y);
    }
    harness.assert_matches_full_repaint();
    sheet(&mut harness, ".other::selection {background-color: #c03}");
    assert!(!harness.frame().layout_ran);
    assert_eq!(boxes(&mut harness, RED).len(), 2);
    assert!(boxes(&mut harness, BLUE).is_empty());
    assert_eq!(boxes(&mut harness, default).len(), 1);
    harness.assert_matches_full_repaint();
}

#[test]
fn changing_placeholder_ink_repaints_both_editors_without_tinting_text() {
    TextSystem::bundled_only().install();
    let text = RwSignal::new(String::new());
    let value = text.clone();
    let mut harness = Harness::new(240.0, 110.0, 1.0, move || {
        panel()
            .column()
            .text_color(Color::BLACK)
            .child(
                text_input(value.clone())
                    .class("probe")
                    .placeholder("input"),
            )
            .child(text_area(value).class("probe").placeholder("area"))
            .child(label("label").class("probe"))
    });
    harness.frame();
    let ink = |h: &mut Harness| glyphs(h).iter().map(|run| run.color).collect::<Vec<_>>();
    let muted = Theme::light().color(ColorToken::TEXT_MUTED);
    assert_eq!(ink(&mut harness), [muted, muted, Color::BLACK]);
    for color in [RED, BLUE] {
        let code = if color == RED { "#c03" } else { "#03c" };
        sheet(
            &mut harness,
            &format!(".probe::placeholder {{color: {code}}}"),
        );
        assert!(!harness.frame().layout_ran);
        assert_eq!(ink(&mut harness), [color, color, Color::BLACK]);
        harness.assert_matches_full_repaint();
    }
    text.set("entered".into());
    harness.frame();
    assert_eq!(ink(&mut harness), [Color::BLACK; 3]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_link_can_change_its_underline_alone_and_still_activate_with_enter() {
    TextSystem::bundled_only().install();
    let clicked = Rc::new(Cell::new(false));
    let pressed = clicked.clone();
    let mut harness = Harness::new(280.0, 60.0, 1.0, move || {
        rich_text(Rc::from([
            Span::link("open", move || pressed.set(true)),
            Span::new(
                "next",
                SpanStyle {
                    link: Some(Rc::new(|| {})),
                    color: Some(BLUE.into()),
                    ..Default::default()
                },
            ),
            Span::new("label", SpanStyle::default()),
        ]))
        .class("probe")
        .text_color(Color::BLACK)
    });
    sheet(&mut harness, ".probe::link {color: #c03 !important}");
    harness.frame();
    let before = glyphs(&mut harness);
    assert_eq!(
        before.iter().map(|run| run.color).collect::<Vec<_>>(),
        [RED, BLUE, Color::BLACK]
    );
    for (decoration, count) in [("none", 0), ("underline", 1), ("none", 0)] {
        assert_eq!(boxes(&mut harness, RED).len(), 1 - count);
        assert_eq!(boxes(&mut harness, BLUE).len(), 1 - count);
        sheet(
            &mut harness,
            &format!(".probe::link {{text-decoration: {decoration}}}"),
        );
        let report = TextSystem::with(|_| harness.frame());
        assert!(!report.layout_ran);
        assert!(!report.damage.is_empty());
        assert_eq!(boxes(&mut harness, RED).len(), count);
        assert_eq!(boxes(&mut harness, BLUE).len(), count);
        assert_eq!(glyphs(&mut harness), before);
        harness.assert_matches_full_repaint();
    }
    harness.press_key(Key::Tab);
    harness.press_key(Key::Enter);
    assert!(clicked.get());
}

fn code(text: &str) -> Span {
    Span::new(
        text,
        SpanStyle {
            monospace: true,
            ..Default::default()
        },
    )
}

#[test]
fn only_code_spans_take_the_part_background_and_explicit_values_win() {
    TextSystem::bundled_only().install();
    let mut custom = code("explicit");
    custom.style.background = Some(BLUE.into());
    let mut harness = Harness::new(300.0, 75.0, 1.0, move || {
        rich_text(Rc::from([
            code("chip"),
            Span::new("middle", SpanStyle::default()),
            custom,
        ]))
        .class("probe")
    });
    harness.frame();
    let before = glyphs(&mut harness);
    let original = boxes(&mut harness, BLUE);
    assert_eq!(original.len(), 1);
    for color in ["#c03", "initial", "#c03"] {
        sheet(
            &mut harness,
            &format!(".probe::code {{background-color: {color} !important}}"),
        );
        let report = TextSystem::with(|_| harness.frame());
        assert!(!report.layout_ran);
        assert!(!report.damage.is_empty());
        let chips = boxes(&mut harness, RED);
        if color == "initial" {
            assert!(chips.is_empty());
        } else {
            assert_eq!(chips.len(), 1);
            assert!(chips[0].x1 < original[0].x0);
        }
        assert_eq!(boxes(&mut harness, BLUE), original);
        assert_eq!(glyphs(&mut harness), before);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_code_family_or_size_change_reflows_the_retained_paragraph_before_paint() {
    TextSystem::bundled_only().install();
    let (family, set_family) = signal_local(false);
    let (large, set_large) = signal_local(false);
    let mut harness = Harness::new(220.0, 160.0, 1.0, move || {
        panel().column().child(
            rich_text(Rc::from([code("iiii iiii")]))
                .width(px(50.0))
                .font_size(14.0)
                .class_if("sans", move || family.get())
                .class_if("large", move || large.get()),
        )
    });
    sheet(
        &mut harness,
        ".sans::code {font-family: 'Noto Sans'} .large::code {font-size: 2em}",
    );
    let mut retained = None;
    for (sans, large, lines) in [
        (false, false, 2),
        (true, false, 1),
        (true, true, 2),
        (true, false, 1),
        (false, false, 2),
    ] {
        set_family.set(sans);
        set_large.set(large);
        assert!(harness.frame().layout_ran);
        let node = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some("iiii iiii"))
            .expect("the paragraph is present");
        assert_eq!(*retained.get_or_insert(node.id), node.id);
        assert_eq!(node.text_runs.len(), lines);
        let runs = glyphs(&mut harness);
        assert_eq!(runs.len(), lines);
        let expected: &[u8] = if sans {
            include_bytes!("../assets/fonts/NotoSans-Regular.ttf")
        } else {
            include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf")
        };
        for run in runs {
            assert_eq!(run.size, if large { 28.0 } else { 14.0 });
            assert!(run.font.data.as_ref().as_ref() == expected);
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn resetting_the_code_family_is_not_the_same_as_omitting_the_part_rule() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(220.0, 75.0, 1.0, || {
        rich_text(Rc::from([
            code("code"),
            Span::new("plain", SpanStyle::default()),
        ]))
        .class("probe")
    });
    sheet(
        &mut harness,
        ".probe {font-family: monospace; font-size: 20px}",
    );
    harness.frame();
    let before = glyphs(&mut harness);
    assert_eq!(before[0].font, before[1].font);
    for keyword in ["initial", "inherit", "initial"] {
        sheet(
            &mut harness,
            &format!(".probe::code {{font-family: {keyword}; font-size: {keyword}}}"),
        );
        assert!(harness.frame().layout_ran);
        let after = glyphs(&mut harness);
        let inherited = keyword == "inherit";
        assert_eq!(after[0].font == before[0].font, inherited);
        assert_eq!(after[0].size, if inherited { 20.0 } else { 14.0 });
        assert_eq!(after[1].font, before[1].font);
        assert_eq!(after[1].size, 20.0);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_code_spans_own_size_and_valid_inline_default_win_over_the_sheet() {
    TextSystem::bundled_only().install();
    for (inline, expected) in [
        (None, 24.0),
        (Some(px(18.0)), 18.0),
        (Some(em(0.75)), 12.0),
        (Some(px(-1.0)), 24.0),
        (Some(pct(80.0)), 24.0),
        (Some(Length::Px(f32::NAN)), 24.0),
    ] {
        let mut harness = Harness::new(240.0, 75.0, 1.0, move || {
            let mut custom = code("fixed");
            custom.style.size = Some(15.0);
            let row = rich_text(Rc::from([
                code("code"),
                custom,
                Span::new("rest", SpanStyle::default()),
            ]))
            .font_size(16.0)
            .class("probe");
            match inline {
                Some(inline) => row.code_size(inline),
                None => row,
            }
        });
        sheet(&mut harness, ".probe::code {font-size: 1.5em}");
        harness.frame();
        assert_eq!(
            glyphs(&mut harness)
                .iter()
                .map(|run| run.size)
                .collect::<Vec<_>>(),
            [expected, 15.0, 16.0]
        );
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_new_code_span_uses_the_latest_part_when_other_text_did_not_need_reflow() {
    TextSystem::bundled_only().install();
    let (show_code, set_code) = signal_local(false);
    let mut harness = Harness::new(300.0, 80.0, 1.0, move || {
        panel().column().child(
            rich_text(move || {
                Rc::from([if show_code.get() {
                    code("later")
                } else {
                    Span::new("later", SpanStyle::default())
                }])
            })
            .class("probe"),
        )
    });
    harness.frame();
    let before = glyphs(&mut harness);
    assert_eq!(before[0].size, 14.0);
    sheet(
        &mut harness,
        ".probe::code {font-size: 25px; font-family: 'Noto Sans', monospace; background-color: #03c}",
    );
    assert!(!TextSystem::with(|_| harness.frame()).layout_ran);
    assert_eq!(glyphs(&mut harness), before);
    assert!(boxes(&mut harness, BLUE).is_empty());
    set_code.set(true);
    assert!(harness.frame().layout_ran);
    let after = glyphs(&mut harness);
    assert_eq!(after[0].size, 25.0);
    assert_eq!(after[0].font, before[0].font);
    assert_eq!(boxes(&mut harness, BLUE).len(), 1);
    harness.assert_matches_full_repaint();
}
