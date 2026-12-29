//! Mirrored text through the CPU harness and the in-process accessibility tree.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, IntoElement};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::paint::{DisplayItem, PaintOp, PositionedGlyph};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode, TextAffinity, TextRun};
use smudge_core::style::FontFamily;
use smudge_core::style::{WritingDirection, px};
use smudge_core::theme::ColorScheme;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_test::drawn::{DrawnRun, drawn_runs};
use smudge_text::{
    GenericFamily, LabelExt, Span, SpanStyle, TextAlign, TextAreaExt, TextInputExt, TextSystem,
    label, rich_text, text_area, text_input,
};

use WritingDirection::{LeftToRight as Ltr, RightToLeft as Rtl};

const PAD: f32 = 8.0;

/// How long the caret stays visible or hidden in one blink, the period the
/// fields use.
const BLINK: Duration = Duration::from_millis(530);

fn surface<W: smudge_core::widget::Widget + 'static>(
    width: f32,
    height: f32,
    build: impl FnOnce() -> Element<W>,
) -> Harness {
    let mut system = TextSystem::bundled_only();
    let names = system
        .register_font(
            include_bytes!("../../smudge-test/assets/fonts/SmudgeHebrewTest-Regular.ttf")
                .as_slice(),
        )
        .expect("the Hebrew fixture registers");
    system
        .prefer_family(GenericFamily::SansSerif, &names[0])
        .expect("the registered family can be selected");
    system.install();
    Harness::new(width, height, 1.0, move || {
        build().font_family(FontFamily::SansSerif)
    })
}

fn node(harness: &mut Harness, role: Role) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role)
        .expect("the widget appears in the semantics tree")
}

fn run<'a>(node: &'a SemanticsNode, prefix: &str) -> &'a TextRun {
    node.text_runs
        .iter()
        .find(|run| run.text.starts_with(prefix))
        .expect("a shaped text run starts with the requested text")
}

fn focus_byte(node: &SemanticsNode) -> usize {
    node.text_selection
        .expect("the focused field reports its caret")
        .focus
        .byte
}

fn glyphs(harness: &mut Harness) -> Vec<PositionedGlyph> {
    drawn_runs(harness.app().frame().list)
        .iter()
        .flat_map(DrawnRun::placed)
        .collect()
}

/// The font size of every glyph run the next frame paints.
fn glyph_sizes(harness: &mut Harness) -> Vec<f32> {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs { run, .. }) => Some(run.size),
            _ => None,
        })
        .collect()
}

fn near_caret_width(width: f32) -> bool {
    (width - 1.0).abs() < 0.01
}

fn caret(harness: &mut Harness) -> Rect {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect { rect, .. }) if near_caret_width(rect.width()) => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the focused field paints its caret")
}

fn near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 0.02,
        "got {actual}, expected {expected}"
    );
}

fn center(bounds: Rect) -> Point {
    Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

#[test]
fn latin_label_uses_its_actual_content_edge_after_direction_and_width_changes() {
    let width = RwSignal::new(170.0);
    let mut harness = surface(360.0, 80.0, {
        let width = width.clone();
        move || {
            panel().row().child(
                label("Latin")
                    .width(move || px(width.get()))
                    .padding(px(PAD)),
            )
        }
    });
    harness.settle();
    let before = node(&mut harness, Role::Label);
    near(run(&before, "Latin").bounds.x0, before.bounds.x0 + PAD);
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    for current_width in [170.0, 114.0] {
        width.set(current_width);
        harness.settle();
        let label = node(&mut harness, Role::Label);
        assert_eq!(label.id, before.id);
        near(label.bounds.width(), current_width);
        let latin = run(&label, "Latin");
        assert!(!latin.right_to_left);
        near(latin.bounds.x1, label.bounds.x1 - PAD);
        near(glyphs(&mut harness)[0].x, latin.bounds.x0);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn ltr_override_keeps_auto_base_for_hebrew_first_text() {
    let mut harness = surface(240.0, 56.0, || {
        label("שלום: ABC").writing_direction(Ltr).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let label = node(&mut harness, Role::Label);
    let latin = run(&label, "ABC");
    let hebrew = run(&label, "שלום");
    near(latin.bounds.x0, label.bounds.x0 + PAD);
    assert!(hebrew.right_to_left && hebrew.bounds.x0 > latin.bounds.x0);
}

#[test]
fn latin_rtl_label_places_the_ellipsis_to_the_left_of_the_kept_line() {
    let mut harness = surface(220.0, 84.0, || {
        label("ABC\nXYZ").max_lines(Some(1)).padding(px(PAD))
    });
    harness.settle();
    let ltr = glyphs(&mut harness);
    assert_eq!(ltr.len(), 4);
    let marker = ltr[3].id;
    harness.app().set_writing_direction(Rtl);
    for width in [220.0, 107.0] {
        harness.app().set_viewport(
            Size {
                width,
                height: 84.0,
            },
            1.0,
        );
        harness.settle();
        let painted = glyphs(&mut harness);
        assert_eq!(
            painted.len(),
            4,
            "only the first line and its ellipsis paint"
        );
        assert_eq!(painted[0].id, marker);
        let label = node(&mut harness, Role::Label);
        let abc = run(&label, "ABC");
        near(abc.bounds.x1, label.bounds.x1 - PAD);
        assert!(painted[0].x < abc.bounds.x0, "the ellipsis is on the left");
        near(run(&label, "XYZ").bounds.width(), 0.0);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_selectable_rtl_cut_highlights_only_visible_clusters_but_copies_all_text() {
    use smudge_core::clipboard::{Clipboard, MemoryClipboard};
    use smudge_core::input::ClipboardAction;
    use smudge_text::{SelectableExt, selection_scope};

    let text = "ABCDEFG\nשלום אחר";
    let mut harness = surface(64.0, 56.0, || {
        selection_scope(
            || Rc::from([0]),
            move |_: &i32| text.into(),
            move || {
                label(text)
                    .max_lines(Some(1))
                    .padding(px(PAD))
                    .selectable(0)
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.app().set_writing_direction(Rtl);
    harness.settle();

    let field = node(&mut harness, Role::Label);
    assert_eq!(field.value.as_deref(), Some(text));
    assert_eq!(
        field
            .text_runs
            .iter()
            .map(|run| run.text.as_str())
            .collect::<String>(),
        text
    );
    let latin = run(&field, "ABC");
    let kept = latin
        .character_widths
        .iter()
        .position(|width| *width > 0.0)
        .expect("letters still paint");
    assert!(kept > 0 && kept < 7, "the Latin run is partly cut");
    assert!(
        run(&field, "שלום")
            .character_widths
            .iter()
            .all(|&advance| advance == 0.0)
    );
    let edge = latin.bounds.x0 + latin.character_positions[kept];
    let marker = glyphs(&mut harness)[0];
    assert!(marker.x < edge);
    let y = center(latin.bounds).y;
    harness.button_down(Point {
        x: marker.x + 2.0,
        y,
    });
    let end = Point {
        x: latin.bounds.x1 - 0.25,
        y,
    };
    harness.move_to(end);
    harness.button_up(end);
    harness.settle();
    let selection = node(&mut harness, Role::Label)
        .text_selection
        .expect("drag selects the visible suffix");
    assert_eq!(
        selection.anchor.byte, kept,
        "the marker hits the visible boundary"
    );

    harness.press_key_with(
        Key::Character("a".into()),
        Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        },
    );
    harness.settle();
    harness.event(InputEvent::Clipboard(ClipboardAction::Copy));
    assert_eq!(clipboard.get().as_deref(), Some(text));
    harness.assert_matches_full_repaint();

    let frame = harness.app().frame();
    let highlights: Vec<_> = frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if color.a == 96 => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(highlights.len(), 1, "only the kept row highlights");
    near(highlights[0].x0, edge);
    assert!(highlights[0].x0 > marker.x);
}

#[test]
fn a_natural_rtl_cut_does_not_highlight_a_hidden_newline() {
    use smudge_text::{SelectableExt, selection_scope};
    let text = "שלום\nעוד";
    let mut harness = surface(132.0, 64.0, || {
        selection_scope(
            || Rc::from([0]),
            move |_: &i32| text.into(),
            move || {
                label(text)
                    .max_lines(Some(1))
                    .padding(px(PAD))
                    .selectable(0)
            },
        )
    });
    harness.settle();
    let field = node(&mut harness, Role::Label);
    let visible = run(&field, "שלום").bounds;
    harness.click(center(visible));
    harness.press_key_with(
        Key::Character("a".into()),
        Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        },
    );
    harness.settle();
    let frame = harness.app().frame();
    let highlights: Vec<_> = frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if color.a == 96 => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(highlights.len(), 1);
    near(highlights[0].x0, visible.x0);
    near(highlights[0].x1, visible.x1);
}

#[test]
fn rich_link_hit_testing_follows_the_mirrored_glyphs() {
    let clicks = Rc::new(Cell::new(0));
    let direction = RwSignal::new(Ltr);
    let mut harness = surface(260.0, 70.0, {
        let clicks = Rc::clone(&clicks);
        let direction = direction.clone();
        move || {
            panel().column().padding(px(12.0)).child(
                rich_text(Rc::from([
                    Span::new(
                        "Details",
                        SpanStyle {
                            link: Some(Rc::new(move || clicks.set(clicks.get() + 1))),
                            ..SpanStyle::default()
                        },
                    ),
                    Span::new(": שלום", SpanStyle::default()),
                ]))
                .writing_direction(move || direction.get())
                .padding(px(PAD)),
            )
        }
    });
    harness.settle();
    let before = node(&mut harness, Role::Label);
    let old_link = center(run(&before, "Details").bounds);
    direction.set(Rtl);
    harness.settle();
    let after = node(&mut harness, Role::Label);
    assert_eq!(before.id, after.id);
    let link = run(&after, "Details");
    near(link.bounds.x1, after.bounds.x1 - PAD);
    assert!(
        glyphs(&mut harness)
            .iter()
            .any(|glyph| (glyph.x - link.bounds.x0).abs() < 0.02)
    );
    harness.click(old_link);
    assert_eq!(clicks.get(), 0);
    harness.click(center(link.bounds));
    assert_eq!(clicks.get(), 1);
}

#[test]
fn placeholders_empty_carets_and_ime_match_the_field_end() {
    let mut harness = surface(240.0, 128.0, || {
        panel()
            .column()
            .padding(px(12.0))
            .child(
                text_input(RwSignal::new(String::new()))
                    .padding(px(PAD))
                    .placeholder("Name"),
            )
            .child(
                text_area(RwSignal::new(String::new()))
                    .padding(px(PAD))
                    .placeholder("Notes"),
            )
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    for role in [Role::TextInput, Role::MultilineTextInput] {
        let field = node(&mut harness, role);
        harness.click(center(field.bounds));
        harness.settle();
        let edge = field.bounds.x1 - PAD;
        near(caret(&mut harness).x1, edge);
        let empty = &field.text_runs[0];
        assert!(empty.right_to_left && empty.text.is_empty());
        near(empty.bounds.x0, edge);
        let ime = harness
            .app()
            .ime_area()
            .expect("the focused field anchors its IME");
        near(ime.x1, edge);
        assert!(ime.x0 < edge);
        assert!(glyphs(&mut harness).iter().any(|glyph| {
            glyph.y >= field.bounds.y0
                && glyph.y < field.bounds.y1
                && glyph.x > edge - 22.0
                && glyph.x < edge
        }));
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn mixed_text_runs_and_click_and_arrow_carets_share_the_paint_geometry() {
    let value = RwSignal::new(String::new());
    let mut harness = surface(240.0, 58.0, {
        let value = value.clone();
        move || text_input(value).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    harness.click(Point { x: 220.0, y: 16.0 });
    harness.type_text("ABC: שלום");
    harness.settle();
    assert_eq!(value.get(), "ABC: שלום");
    let input = node(&mut harness, Role::TextInput);
    let latin = run(&input, "ABC");
    let hebrew = run(&input, "שלום");
    assert!(!latin.right_to_left && hebrew.right_to_left);
    assert!(hebrew.bounds.x1 < latin.bounds.x0);
    near(latin.bounds.x1, input.bounds.x1 - PAD);
    let glyphs = glyphs(&mut harness);
    assert!(glyphs.iter().all(|glyph| glyph.id != 0));
    for run in [latin, hebrew] {
        assert!(
            glyphs
                .iter()
                .any(|glyph| (glyph.x - run.bounds.x0).abs() < 0.02)
        );
    }
    let x = latin.bounds.x0 + latin.character_widths[0] * 0.25;
    harness.click(Point {
        x,
        y: center(latin.bounds).y,
    });
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::TextInput)), 0);
    near(caret(&mut harness).x1, latin.bounds.x0);
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::TextInput)), 1);
    near(
        caret(&mut harness).x1,
        latin.bounds.x0 + latin.character_positions[1],
    );
    let punctuation = run(&input, ":");
    for (run, edge, affinity) in [
        (latin, latin.bounds.x1, TextAffinity::Upstream),
        (punctuation, punctuation.bounds.x1, TextAffinity::Downstream),
    ] {
        harness.click(Point {
            x: edge - 0.5,
            y: center(run.bounds).y,
        });
        harness.settle();
        let focus = node(&mut harness, Role::TextInput)
            .text_selection
            .expect("the caret is reported")
            .focus;
        assert_eq!(focus.byte, 3);
        assert_eq!(focus.affinity, affinity);
        near(caret(&mut harness).x1, edge);
    }
}

#[test]
fn long_rtl_single_line_can_reveal_both_physical_ends() {
    let text = "שלום".repeat(20);
    let mut harness = surface(136.0, 56.0, {
        let text = text.clone();
        move || text_input(RwSignal::new(text)).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    harness.click(Point { x: 50.0, y: 16.0 });
    for (key, byte, edge, right) in [
        (Key::Home, 0, 136.0 - PAD, true),
        (Key::End, text.len(), PAD, false),
    ] {
        harness.press_key(key);
        harness.settle();
        let input = node(&mut harness, Role::TextInput);
        assert_eq!(input.text_runs.len(), 1, "single-line inputs do not wrap");
        assert_eq!(focus_byte(&input), byte);
        let caret = caret(&mut harness);
        near(if right { caret.x1 } else { caret.x0 }, edge);
        let ime = harness
            .app()
            .ime_area()
            .expect("the focused field anchors its IME");
        near(if right { ime.x1 } else { ime.x0 }, edge);
        assert!(ime.x0 < ime.x1);
    }
}

#[test]
fn rtl_area_aligns_each_wrapped_line_and_an_empty_paragraph() {
    let value = "ABC ABC ABC ABC\n\nXYZ";
    let mut harness = surface(112.0, 112.0, move || {
        text_area(RwSignal::new(value.to_owned())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let area = node(&mut harness, Role::MultilineTextInput);
    let edge = area.bounds.x1 - PAD;
    let mut lines: Vec<Rect> = Vec::new();
    for run in &area.text_runs {
        if run.continues_line {
            let line = lines.last_mut().expect("a continuation follows a run");
            *line = line.union(run.bounds);
        } else {
            lines.push(run.bounds);
        }
    }
    assert!(lines.len() >= 4, "the first paragraph wraps: {lines:?}");
    for line in lines {
        near(line.x1, edge);
    }
    let empty = area
        .text_runs
        .iter()
        .find(|run| run.text == "\n" && !run.continues_line)
        .expect("the empty paragraph has a line feed run of its own");
    assert!(empty.right_to_left);
    harness.click(Point {
        x: edge - 4.0,
        y: center(empty.bounds).y,
    });
    harness.settle();
    assert_eq!(
        focus_byte(&node(&mut harness, Role::MultilineTextInput)),
        empty.start
    );
    near(caret(&mut harness).x1, edge);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_eq!(
        focus_byte(&node(&mut harness, Role::MultilineTextInput)),
        value.len()
    );
    near(caret(&mut harness).x1, edge);
}

#[test]
fn arrows_cross_paragraphs_at_the_visual_edges_in_rtl_fields() {
    let mut harness = surface(160.0, 96.0, || {
        text_area(RwSignal::new("ABC\nXYZ".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let before = node(&mut harness, Role::MultilineTextInput);
    let first = run(&before, "ABC");
    let next = run(&before, "XYZ");
    harness.click(Point {
        x: first.bounds.x1 - 0.5,
        y: center(first.bounds).y,
    });
    harness.settle();
    near(caret(&mut harness).x1, first.bounds.x1);
    for (key, offset, x) in [
        (Key::ArrowRight, 4, next.bounds.x0),
        (Key::ArrowLeft, 3, first.bounds.x1),
    ] {
        harness.press_key(key);
        harness.settle();
        assert_eq!(
            focus_byte(&node(&mut harness, Role::MultilineTextInput)),
            offset
        );
        near(caret(&mut harness).x1, x);
    }
}

#[test]
fn direction_flip_preserves_preedit_focus_and_undo() {
    let value = RwSignal::new(String::new());
    let mut harness = surface(240.0, 56.0, {
        let value = value.clone();
        move || text_input(value).padding(px(PAD))
    });
    harness.settle();
    harness.click(Point { x: 24.0, y: 16.0 });
    harness.type_text("ABC");
    harness.event(InputEvent::ImePreedit {
        text: "שלום".into(),
        cursor: Some((0, 0)),
    });
    harness.settle();
    let before = node(&mut harness, Role::TextInput);
    let before_x = caret(&mut harness).x0;
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let after = node(&mut harness, Role::TextInput);
    assert_eq!(before.id, after.id);
    assert!(after.focused);
    assert_eq!(before.text_selection, after.text_selection);
    assert_eq!(value.get(), "ABC");
    assert_eq!(
        after
            .text_runs
            .iter()
            .map(|run| run.text.as_str())
            .collect::<String>(),
        "ABCשלום"
    );
    assert!(caret(&mut harness).x0 > before_x + 80.0);
    harness.event(InputEvent::ImeCommit {
        text: "שלום".into(),
    });
    assert_eq!(value.get(), "ABCשלום");
    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    for expected in ["ABC", ""] {
        harness.press_key_with(Key::Character("z".into()), command);
        assert_eq!(value.get(), expected);
    }
}

#[test]
fn mirrored_text_and_editing_snapshot() {
    let mut harness = surface(484.0, 196.0, || {
        let column = |direction, title, placeholder| {
            panel()
                .column()
                .width(px(218.0))
                .padding(px(10.0))
                .gap(Size {
                    width: 0.0,
                    height: 8.0,
                })
                .background(Color::rgb(242, 246, 251))
                .writing_direction(direction)
                .child(
                    label(title)
                        .font_size(18.0)
                        .text_color(Color::rgb(18, 39, 68)),
                )
                .child(
                    rich_text(Rc::from([
                        Span::new("Studio: ", SpanStyle::default()),
                        Span::new(
                            "שלום עולם",
                            SpanStyle {
                                color: Some(Color::rgb(20, 81, 151).into()),
                                ..SpanStyle::default()
                            },
                        ),
                    ]))
                    .font_size(16.0),
                )
                .child(
                    text_input(RwSignal::new(String::new()))
                        .placeholder(placeholder)
                        .border(1.0)
                        .padding(px(PAD)),
                )
                .child(
                    text_area(RwSignal::new("Profile: שלום\nABC 123".to_owned()))
                        .border(1.0)
                        .padding(px(PAD)),
                )
        };
        panel()
            .row()
            .padding(px(16.0))
            .gap(Size {
                width: 16.0,
                height: 0.0,
            })
            .child(column(Rtl, "RTL paragraph", "Name / שלום"))
            .child(column(Ltr, "Auto paragraph", "Name / שלום"))
    });
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let rtl = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::TextInput && node.bounds.x0 > 240.0)
        .expect("the right column has an input");
    harness.click(center(rtl.bounds));
    harness.settle();
    near(caret(&mut harness).x1, rtl.bounds.x1 - PAD - 1.0);
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn rtl_area_restores_the_right_edge_when_the_caret_returns_to_a_fitting_line() {
    let mut harness = surface(24.0, 76.0, || {
        text_area(RwSignal::new("W\ni".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let area = node(&mut harness, Role::MultilineTextInput);
    let edge = area.bounds.x1 - PAD;
    let wide = run(&area, "W");
    let thin = run(&area, "i");
    assert!(wide.bounds.width() > edge - PAD);
    assert!(thin.bounds.width() < edge - PAD);
    harness.click(Point {
        x: edge - 0.25,
        y: center(wide.bounds).y,
    });
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::MultilineTextInput)), 1);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    let area = node(&mut harness, Role::MultilineTextInput);
    let thin = run(&area, "i");
    assert_eq!(focus_byte(&area), 3);
    near(thin.bounds.x1, edge);
    near(caret(&mut harness).x1, edge);

    harness.move_to(Point {
        x: PAD + 0.25,
        y: center(wide.bounds).y,
    });
    harness.event(InputEvent::Wheel {
        delta: Point { x: -100.0, y: 0.0 },
    });
    harness.settle();
    let scrolled = node(&mut harness, Role::MultilineTextInput);
    near(run(&scrolled, "W").bounds.x0, PAD);
    assert!(run(&scrolled, "i").bounds.x1 > edge);
    harness.click(Point {
        x: PAD + 0.25,
        y: center(wide.bounds).y,
    });
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::MultilineTextInput)), 0);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    let restored = node(&mut harness, Role::MultilineTextInput);
    assert_eq!(focus_byte(&restored), 2);
    let thin = run(&restored, "i");
    near(thin.bounds.x1, edge);
    near(caret(&mut harness).x1, thin.bounds.x0);
}

#[test]
fn hidden_preedit_stays_visible_when_a_narrow_field_flips_direction() {
    let text = "שלום".repeat(25);
    let value = RwSignal::new(text.clone());
    let mut harness = surface(110.0, 55.0, {
        let value = value.clone();
        move || text_input(value).padding(px(PAD))
    });
    harness.settle();
    harness.click(Point { x: 64.0, y: 16.0 });
    harness.press_key(Key::End);
    harness.event(InputEvent::ImePreedit {
        text: "ABC".into(),
        cursor: None,
    });
    harness.settle();
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    assert_eq!(value.get(), text);
    let ime = harness
        .app()
        .ime_area()
        .expect("preedit anchors the input method");
    assert!(ime.width() > 3.0, "the preedit is visible at {ime:?}");
    assert!(ime.x0 >= PAD && ime.x1 <= 110.0 - PAD);
    let field = node(&mut harness, Role::TextInput);
    let latin = run(&field, "ABC");
    assert!(glyphs(&mut harness).iter().any(|glyph| glyph.x >= PAD
        && glyph.x < 110.0 - PAD
        && glyph.x >= latin.bounds.x0 - 0.02
        && glyph.x < latin.bounds.x1));
    assert!(!harness.app().frame().list.items().iter().any(|item| {
        matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. }) if near_caret_width(rect.width()))
    }), "the input method still hides the caret");
    harness.assert_matches_full_repaint();
}

#[test]
fn rtl_password_word_moves_follow_the_visible_edges() {
    let mut harness = surface(140.0, 55.0, || {
        text_input(RwSignal::new("secret".into()))
            .password(true)
            .padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::PasswordInput);
    let masked = &field.text_runs[0];
    assert!(masked.right_to_left);
    harness.click(center(masked.bounds));
    let word = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::ArrowLeft, word);
    harness.settle();
    let field = node(&mut harness, Role::PasswordInput);
    assert_eq!(
        focus_byte(&field),
        field.value.expect("the field reports its mask").len()
    );
    near(caret(&mut harness).x1, masked.bounds.x0);
    let shift_word = Modifiers {
        shift: true,
        ..word
    };
    harness.press_key_with(Key::ArrowRight, shift_word);
    harness.settle();
    let field = node(&mut harness, Role::PasswordInput);
    let selection = field
        .text_selection
        .expect("the password reports a selection");
    assert_eq!(selection.anchor.byte, masked.text.len());
    assert_eq!(selection.focus.byte, 0);
    near(caret(&mut harness).x1, masked.bounds.x1);
}

#[test]
fn selecting_only_an_rtl_paragraph_break_does_not_cover_latin_text() {
    let mut harness = surface(180.0, 96.0, || {
        text_area(RwSignal::new("ABC\nXYZ".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let first = run(&field, "ABC");
    harness.click(Point {
        x: first.bounds.x1 - 0.5,
        y: center(first.bounds).y,
    });
    harness.settle();
    harness.press_key_with(
        Key::ArrowRight,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let selected = node(&mut harness, Role::MultilineTextInput);
    let selection = selected
        .text_selection
        .expect("the area reports the selected break");
    assert_eq!((selection.anchor.byte, selection.focus.byte), (3, 4));
    assert_eq!(selection.anchor.affinity, TextAffinity::Upstream);
    let separator = selected
        .text_runs
        .iter()
        .find(|run| run.text == "\n")
        .expect("the separator has its own accessible run");
    assert!(separator.right_to_left && separator.continues_line);
    assert_eq!(separator.start, 3);
    near(separator.bounds.width(), 0.0);
    let paint = harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if color.a == 96 => Some(*rect),
            _ => None,
        })
        .expect("the selected line break is highlighted");
    near(paint.x1, first.bounds.x0);
    near(separator.bounds.x0, paint.x1);
}

#[test]
fn affinity_places_the_caret_on_either_side_of_a_mixed_wrap() {
    let mut harness = surface(70.0, 106.0, || {
        text_area(RwSignal::new("ABC שלום XYZ".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let latin = run(&field, "XYZ");
    let hebrew = run(&field, "שלום");
    assert!(hebrew.bounds.y0 < latin.bounds.y0);
    let previous = field
        .text_runs
        .iter()
        .find(|run| run.start + run.text.len() == latin.start)
        .expect("a run ends at the wrap");
    assert!(previous.right_to_left);
    for (run, x, affinity) in [
        (latin, latin.bounds.x0, TextAffinity::Downstream),
        (previous, previous.bounds.x0, TextAffinity::Upstream),
    ] {
        harness.click(Point {
            x: x + 0.5,
            y: center(run.bounds).y,
        });
        harness.settle();
        let after = node(&mut harness, Role::MultilineTextInput);
        let focus = after
            .text_selection
            .expect("the area reports a caret")
            .focus;
        assert_eq!(focus.byte, latin.start);
        assert_eq!(focus.affinity, affinity);
        let paint = caret(&mut harness);
        near(paint.x1, x);
        assert!((run.bounds.y0..run.bounds.y1).contains(&center(paint).y));
    }
    let check = |harness: &mut Harness, byte, x, bounds: Rect| {
        harness.settle();
        assert_eq!(focus_byte(&node(harness, Role::MultilineTextInput)), byte);
        let painted = caret(harness);
        near(painted.x1, x);
        assert!((bounds.y0..bounds.y1).contains(&center(painted).y));
    };
    harness.click(Point {
        x: latin.bounds.x0 + 0.25,
        y: center(latin.bounds).y,
    });
    harness.settle();
    harness.press_key(Key::Home);
    check(&mut harness, latin.start, latin.bounds.x0, latin.bounds);
    harness.press_key(Key::End);
    check(
        &mut harness,
        latin.start + latin.text.len(),
        latin.bounds.x1,
        latin.bounds,
    );
    harness.press_key(Key::Home);
    harness.press_key_with(
        Key::End,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    check(
        &mut harness,
        latin.start + latin.text.len(),
        latin.bounds.x1,
        latin.bounds,
    );
    let selection = node(&mut harness, Role::MultilineTextInput)
        .text_selection
        .expect("the editor reports selection");
    assert_eq!(selection.anchor.byte, latin.start);
    harness.click(Point {
        x: hebrew.bounds.x1 - 0.25,
        y: center(hebrew.bounds).y,
    });
    harness.settle();
    harness.press_key(Key::ArrowRight);
    check(&mut harness, latin.start, latin.bounds.x0, latin.bounds);
    harness.press_key(Key::ArrowLeft);
    check(&mut harness, hebrew.start, hebrew.bounds.x1, hebrew.bounds);
}

#[test]
fn a_selected_break_on_an_overflowing_rtl_line_can_scroll_into_view() {
    let mut harness = surface(8.0, 70.0, || {
        text_area(RwSignal::new("W\ni".into())).background(Color::WHITE)
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let first = run(&field, "W");
    let y = center(first.bounds).y;
    assert!(first.bounds.width() > field.bounds.width());
    harness.click(Point { x: 7.5, y });
    harness.press_key_with(
        Key::ArrowRight,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let selection = node(&mut harness, Role::MultilineTextInput)
        .text_selection
        .expect("the area reports the selected break");
    assert_eq!((selection.anchor.byte, selection.focus.byte), (1, 2));
    harness.event(InputEvent::Wheel {
        delta: Point { x: -100.0, y: 0.0 },
    });
    harness.settle();
    let pixel = harness
        .pixel(0, y as u32)
        .expect("the cue is inside the surface");
    assert!(
        pixel[2] > pixel[0],
        "the accent selection cue paints at the left clip: {pixel:?}"
    );
}

#[test]
fn rtl_caret_and_selection_use_the_same_line_at_a_bidi_boundary_after_a_wrap() {
    let text = "שלום שלום XYZ";
    let mut harness = surface(80.0, 99.0, || {
        text_area(RwSignal::new(text.into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let latin = run(&field, "XYZ");
    let hebrew = field
        .text_runs
        .iter()
        .filter(|run| run.text.starts_with("שלום"))
        .nth(1)
        .expect("two Hebrew runs wrap");
    near(hebrew.bounds.y0, latin.bounds.y0);
    let row = center(latin.bounds).y;
    harness.click(Point {
        x: latin.bounds.x0 + 0.25,
        y: row,
    });
    harness.settle();
    let focus = node(&mut harness, Role::MultilineTextInput)
        .text_selection
        .expect("the field reports a caret")
        .focus;
    assert_eq!(focus.affinity, TextAffinity::Downstream);
    assert_eq!(focus.byte, latin.start);
    let ime = harness
        .app()
        .ime_area()
        .expect("the input method has an anchor");
    assert!((latin.bounds.y0..latin.bounds.y1).contains(&center(ime).y));
    let paint = caret(&mut harness);
    near(paint.x1, latin.bounds.x0);
    assert!((latin.bounds.y0..latin.bounds.y1).contains(&center(paint).y));
    harness.press_key_with(
        Key::Home,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let selection = node(&mut harness, Role::MultilineTextInput)
        .text_selection
        .expect("the field reports the selection");
    assert_eq!(
        (selection.anchor.byte, selection.focus.byte),
        (latin.start, hebrew.start)
    );
    assert!(harness.app().frame().list.items().iter().any(|item| {
        matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, brush: smudge_core::brush::Brush::Solid(color), .. }) if color.a == 96 && rect.y0 < row && rect.y1 > row && rect.width() >= hebrew.bounds.width() - 0.02)
    }), "selection covers the Hebrew run on the current row");
}

#[test]
fn direction_flip_updates_the_caret_on_the_first_frame_of_a_fixed_field() {
    let direction = RwSignal::new(Ltr);
    let mut harness = surface(180.0, 50.0, {
        let direction = direction.clone();
        move || {
            text_input(RwSignal::new(String::new()))
                .padding(px(PAD))
                .background(Color::WHITE)
                .writing_direction(move || direction.get())
        }
    });
    harness.settle();
    harness.click(Point { x: 40.0, y: 16.0 });
    harness.settle();
    let before = caret(&mut harness);
    let y = center(before).y as u32;
    let ink = harness
        .pixel(PAD as u32, y)
        .expect("the original caret lies in the surface");
    assert_ne!(ink, [255; 4]);
    direction.set(Rtl);
    harness.frame();
    assert_eq!(harness.pixel(180 - PAD as u32 - 1, y), Some(ink));
    assert_eq!(harness.pixel(PAD as u32, y), Some([255; 4]));
}

#[test]
fn a_width_change_moves_the_rtl_input_caret_on_the_resize_frame() {
    let width = RwSignal::new(180.0);
    let mut harness = surface(300.0, 70.0, {
        let width = width.clone();
        move || {
            panel()
                .column()
                .align_items(smudge_core::style::Align::Center)
                .child(
                    text_input(RwSignal::new(String::new()))
                        .width(move || px(width.get()))
                        .padding(px(PAD))
                        .background(Color::WHITE),
                )
        }
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    harness.click(Point { x: 150.0, y: 16.0 });
    harness.settle();
    let before = caret(&mut harness);
    let y = center(before).y as u32;
    let old_x = before.x0 as u32;
    let ink = harness
        .pixel(old_x, y)
        .expect("the original caret is visible");
    assert_ne!(ink, [255; 4]);

    width.set(220.0);
    harness.frame();
    let ime = harness
        .app()
        .ime_area()
        .expect("the field still anchors its IME");
    near(ime.x1, before.x1 + 20.0);
    assert_eq!(
        harness.pixel(old_x + 20, y),
        Some(ink),
        "caret at the resized edge"
    );
    assert_eq!(harness.pixel(old_x, y), Some([255; 4]), "no stale caret");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_width_change_that_keeps_the_right_edge_moves_the_caret_in_the_same_frame() {
    let width = RwSignal::new(180.0);
    let mut harness = surface(300.0, 70.0, {
        let width = width.clone();
        move || {
            panel()
                .column()
                .align_items(smudge_core::style::Align::End)
                .child(
                    text_input(RwSignal::new(String::new()))
                        .width(move || px(width.get()))
                        .padding(px(PAD))
                        .background(Color::WHITE),
                )
        }
    });
    harness.settle();
    harness.click(Point { x: 290.0, y: 16.0 });
    harness.settle();
    let before = caret(&mut harness);
    let y = center(before).y as u32;
    let old_x = before.x0 as u32;
    let ink = harness
        .pixel(old_x, y)
        .expect("the original caret is visible");
    assert_ne!(ink, [255; 4]);

    width.set(220.0);
    harness.frame();
    assert_eq!(
        harness.pixel(old_x - 40, y),
        Some(ink),
        "the caret follows the left edge the resize moved"
    );
    assert_eq!(harness.pixel(old_x, y), Some([255; 4]), "no stale caret");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_blink_on_a_width_change_keeps_the_new_caret() {
    let width = RwSignal::new(180.0);
    let mut harness = surface(300.0, 70.0, {
        let width = width.clone();
        move || {
            panel()
                .column()
                .align_items(smudge_core::style::Align::Center)
                .child(
                    text_input(RwSignal::new(String::new()))
                        .width(move || px(width.get()))
                        .padding(px(PAD))
                        .background(Color::WHITE),
                )
        }
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    harness.click(Point { x: 150.0, y: 16.0 });
    harness.settle();
    // One blink hides the caret. The next one shows it on the frame that
    // also widens the field, so the caret repaint and the resize land
    // together.
    harness.advance(BLINK);
    assert_eq!(
        harness.pixel(231, 16),
        Some([255; 4]),
        "the blink before the resize hid the caret"
    );
    width.set(220.0);
    harness.advance(BLINK);

    assert_ne!(
        harness.pixel(251, 16),
        Some([255; 4]),
        "the caret shows at the widened field's edge"
    );
    assert_eq!(
        harness.pixel(231, 16),
        Some([255; 4]),
        "no caret at the former edge"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn rtl_arrows_cross_explicit_and_paragraph_breaks_in_visual_order() {
    for following in ["גד", "XYZ"] {
        let text = format!("אב\u{2028}{following}\nהו");
        let mut harness = surface(160.0, 96.0, {
            let text = text.clone();
            move || text_area(RwSignal::new(text)).padding(px(PAD))
        });
        harness.app().set_writing_direction(Rtl);
        harness.settle();
        let field = node(&mut harness, Role::MultilineTextInput);
        let first = run(&field, "אב");
        let next = run(&field, following);
        let last = run(&field, "הו");
        let check = |harness: &mut Harness, bounds: Rect, x, byte| {
            harness.settle();
            assert_eq!(focus_byte(&node(harness, Role::MultilineTextInput)), byte);
            let paint = caret(harness);
            near(paint.x1, x);
            assert!((bounds.y0..bounds.y1).contains(&center(paint).y));
        };
        harness.click(Point {
            x: first.bounds.x1 - 0.25,
            y: center(first.bounds).y,
        });
        harness.settle();
        let entry = next.start
            + if next.right_to_left {
                following.len()
            } else {
                0
            };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        harness.press_key_with(Key::ArrowRight, shift);
        check(&mut harness, next.bounds, next.bounds.x0, entry);
        let selected = node(&mut harness, Role::MultilineTextInput)
            .text_selection
            .expect("the area reports the selection");
        assert_eq!((selected.anchor.byte, selected.focus.byte), (0, entry));
        harness.press_key_with(Key::ArrowLeft, shift);
        check(&mut harness, first.bounds, first.bounds.x1, 0);
        harness.press_key(Key::ArrowRight);
        for _ in following.chars() {
            harness.press_key(Key::ArrowRight);
        }
        harness.press_key(Key::ArrowRight);
        check(&mut harness, last.bounds, last.bounds.x0, text.len());
        for _ in "הו".chars() {
            harness.press_key(Key::ArrowRight);
        }
        harness.press_key(Key::ArrowRight);
        check(&mut harness, last.bounds, last.bounds.x1, last.start);
    }
}

#[test]
fn trailing_rtl_separator_leaves_a_painted_caret_and_run_on_the_empty_row() {
    let text = "אב\u{2028}";
    let mut harness = surface(160.0, 90.0, || {
        text_area(RwSignal::new(text.into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let first = run(&field, "אב");
    let empty = field.text_runs.last().expect("the field has runs");
    assert_eq!(empty.start, text.len());
    assert!(empty.text.is_empty() && empty.right_to_left);
    assert!(empty.bounds.y0 >= first.bounds.y1 - 0.02);
    near(empty.bounds.x0, field.bounds.x1 - PAD);
    for y in [center(first.bounds).y, center(empty.bounds).y] {
        harness.click(Point {
            x: empty.bounds.x0 - 0.25,
            y,
        });
        if y == center(first.bounds).y {
            harness.press_key_with(
                Key::End,
                Modifiers {
                    control: true,
                    ..Modifiers::default()
                },
            );
        }
        harness.settle();
        assert_eq!(
            focus_byte(&node(&mut harness, Role::MultilineTextInput)),
            text.len()
        );
        let painted = caret(&mut harness);
        near(painted.x1, empty.bounds.x0);
        assert!((empty.bounds.y0..empty.bounds.y1).contains(&center(painted).y));
    }
}

#[test]
fn selectable_rtl_blocks_highlight_the_selected_run_after_a_wrap() {
    use smudge_text::{SelectableExt, selection_scope};
    let text = "שלום שלום XYZ";
    for rich in [false, true] {
        let mut harness = surface(80.0, 99.0, move || {
            selection_scope(
                || Rc::from([0]),
                move |_: &i32| text.into(),
                move || {
                    let child = if rich {
                        rich_text(Rc::from([Span::new(text, SpanStyle::default())]))
                            .padding(px(PAD))
                            .selectable(0)
                            .into_any()
                    } else {
                        label(text).padding(px(PAD)).selectable(0).into_any()
                    };
                    panel().column().child(child)
                },
            )
        });
        harness.app().set_writing_direction(Rtl);
        harness.settle();
        let field = node(&mut harness, Role::Label);
        let latin = run(&field, "XYZ");
        let hebrew = field
            .text_runs
            .iter()
            .find(|run| run.text == "שלום" && run.bounds.y0 == latin.bounds.y0)
            .expect("the second row begins with Hebrew");
        let y = center(latin.bounds).y;
        let end = Point {
            x: latin.bounds.x0 + 0.25,
            y,
        };
        harness.button_down(Point {
            x: hebrew.bounds.x1 - 0.25,
            y,
        });
        harness.move_to(end);
        harness.button_up(end);
        harness.settle();
        let selection = node(&mut harness, Role::Label)
            .text_selection
            .expect("the block reports the range");
        assert_eq!(
            (selection.anchor.byte, selection.focus.byte),
            (hebrew.start, latin.start)
        );
        assert!(harness.app().frame().list.items().iter().any(|item| {
            matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, brush: smudge_core::brush::Brush::Solid(color), .. }) if color.a == 96 && rect.y0 < y && rect.y1 > y && rect.width() >= hebrew.bounds.width() - 0.02)
        }), "the selected run paints on the second row (rich: {rich})");
    }
}

#[test]
fn rtl_ime_anchors_to_the_whole_cluster_of_a_combining_preedit() {
    let mut harness = surface(174.0, 55.0, || {
        text_input(RwSignal::new("a longer line of input".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::TextInput);
    let run = &field.text_runs[0];
    let index = 10;
    let x = run.bounds.x0 + run.character_positions[index];
    let width = run.character_widths[index];
    harness.click(Point {
        x: x + 0.9 * width,
        y: center(run.bounds).y,
    });
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::TextInput)), index + 1);
    harness.event(InputEvent::ImePreedit {
        text: "\u{301}".into(),
        cursor: None,
    });
    harness.settle();
    let field = node(&mut harness, Role::TextInput);
    let run = &field.text_runs[0];
    assert_eq!(
        run.character_lengths[index], 3,
        "the preedit joins the committed cluster"
    );
    let ime = harness
        .app()
        .ime_area()
        .expect("the preedit reports an anchor");
    near(
        center(ime).x,
        run.bounds.x0 + run.character_positions[index] + run.character_widths[index] * 0.5,
    );
}

#[test]
fn a_selected_explicit_separator_can_scroll_into_view() {
    let mut harness = surface(8.0, 70.0, || {
        text_area(RwSignal::new("W\u{2028}i".into())).background(Color::WHITE)
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let first = run(&field, "W");
    let y = center(first.bounds).y;
    assert!(first.bounds.width() > field.bounds.width());
    harness.click(Point { x: 7.5, y });
    harness.press_key(Key::End);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::ArrowDown, shift);
    harness.press_key_with(Key::Home, shift);
    harness.settle();
    let selection = node(&mut harness, Role::MultilineTextInput)
        .text_selection
        .expect("the selected separator has a range");
    assert_eq!((selection.anchor.byte, selection.focus.byte), (1, 4));
    harness.event(InputEvent::Wheel {
        delta: Point { x: -100.0, y: 0.0 },
    });
    harness.settle();
    let pixel = harness
        .pixel(0, y as u32)
        .expect("the cue is inside the surface");
    assert!(
        pixel[2] > pixel[0],
        "the separator cue paints at the left clip: {pixel:?}"
    );
}

#[test]
fn rtl_hits_on_an_explicit_separator_stay_on_the_row_they_hit() {
    let mut harness = surface(160.0, 110.0, || {
        text_area(RwSignal::new("אב\u{2028}גד\u{2028}הו".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let first = run(&field, "אב");
    let next = run(&field, "גד");
    let check = |harness: &mut Harness, run: &TextRun, byte| {
        harness.settle();
        assert_eq!(focus_byte(&node(harness, Role::MultilineTextInput)), byte);
        let paint = caret(harness);
        near(paint.x1, run.bounds.x0);
        assert!((run.bounds.y0..run.bounds.y1).contains(&center(paint).y));
    };
    harness.click(Point {
        x: PAD + 1.0,
        y: center(first.bounds).y,
    });
    check(&mut harness, first, "אב".len());
    harness.press_key(Key::ArrowDown);
    check(&mut harness, next, next.start + "גד".len());
}

#[test]
fn selected_rtl_gutter_stays_before_the_separator_in_static_text() {
    use smudge_text::{SelectableExt, selection_scope};
    let text = "אב\u{2028}גדהוז";
    for rich in [false, true] {
        let mut harness = surface(160.0, 90.0, move || {
            selection_scope(
                || Rc::from([0]),
                move |_: &i32| text.into(),
                move || {
                    if rich {
                        rich_text(Rc::from([Span::new(text, SpanStyle::default())]))
                            .padding(px(PAD))
                            .selectable(0)
                            .into_any()
                    } else {
                        label(text).padding(px(PAD)).selectable(0).into_any()
                    }
                },
            )
        });
        harness.app().set_writing_direction(Rtl);
        harness.settle();
        let field = node(&mut harness, Role::Label);
        let first = run(&field, "אב");
        let y = center(first.bounds).y;
        let end = Point { x: PAD + 1.0, y };
        harness.button_down(Point {
            x: first.bounds.x1 - 0.25,
            y,
        });
        harness.move_to(end);
        harness.button_up(end);
        harness.settle();
        let selection = node(&mut harness, Role::Label)
            .text_selection
            .expect("the block reports its selection");
        assert_eq!(
            (selection.anchor.byte, selection.focus.byte),
            (0, "אב".len()),
            "rich: {rich}"
        );
        let next = run(&field, "גדהוז");
        harness.click(Point {
            x: PAD + 1.0,
            y: center(next.bounds).y,
        });
        harness.settle();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        harness.press_key_with(Key::ArrowUp, shift);
        harness.settle();
        let selected = node(&mut harness, Role::Label)
            .text_selection
            .expect("Shift+Up selects through the first row's gutter");
        assert_eq!(
            (selected.anchor.byte, selected.focus.byte),
            (text.len(), "אב".len()),
            "rich: {rich}"
        );
        harness.press_key_with(Key::ArrowDown, shift);
        harness.settle();
        assert!(
            node(&mut harness, Role::Label).text_selection.is_none(),
            "sticky x returns to the end of the wider row (rich: {rich})"
        );
    }
}

#[test]
fn selectable_rtl_widgets_keep_the_pointers_affinity_at_a_wrap() {
    use smudge_text::{SelectableExt, selection_scope};
    let text = "ABC שלום XYZ";
    for rich in [false, true] {
        let mut harness = surface(70.0, 106.0, move || {
            selection_scope(
                || Rc::from([0]),
                move |_: &i32| text.into(),
                move || {
                    if rich {
                        rich_text(Rc::from([Span::new(text, SpanStyle::default())]))
                            .padding(px(PAD))
                            .selectable(0)
                            .into_any()
                    } else {
                        label(text).padding(px(PAD)).selectable(0).into_any()
                    }
                },
            )
        });
        harness.app().set_writing_direction(Rtl);
        harness.settle();
        let field = node(&mut harness, Role::Label);
        let following = run(&field, "XYZ");
        let previous = field
            .text_runs
            .iter()
            .find(|run| run.start + run.text.len() == following.start)
            .expect("a run ends at the wrap");
        let upstream = Point {
            x: previous.bounds.x0 + 0.25,
            y: center(previous.bounds).y,
        };
        let downstream = Point {
            x: following.bounds.x0 + 0.25,
            y: center(following.bounds).y,
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        harness.click(upstream);
        harness.press_key_with(Key::End, shift);
        harness.settle();
        assert!(
            node(&mut harness, Role::Label).text_selection.is_none(),
            "upstream is already at the end of the row (rich: {rich})"
        );
        harness.button_down(downstream);
        harness.move_to(upstream);
        harness.button_up(upstream);
        harness.press_key_with(Key::End, shift);
        harness.settle();
        assert!(
            node(&mut harness, Role::Label).text_selection.is_none(),
            "dragging to the previous row changed the affinity without changing the byte (rich: {rich})"
        );
        let first = field
            .text_runs
            .iter()
            .find(|run| run.text.starts_with("שלום"))
            .expect("a Hebrew word sits on the row before the wrap");
        harness.click(Point {
            x: first.bounds.x1 - 0.25,
            y: center(first.bounds).y,
        });
        harness.press_key_with(Key::End, shift);
        harness.settle();
        let selected = node(&mut harness, Role::Label)
            .text_selection
            .expect("the first row is selected");
        assert_eq!(selected.focus.byte, following.start);
        assert_eq!(
            selected.focus.affinity,
            TextAffinity::Upstream,
            "the projected focus belongs to the preceding run (rich: {rich})"
        );
    }
}

#[test]
fn rtl_word_arrows_stop_at_words_across_soft_wraps() {
    let mut harness = surface(53.0, 92.0, || {
        text_area(RwSignal::new("one two".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let one = run(&field, "one");
    let two = run(&field, "two");
    assert!(one.bounds.y0 < two.bounds.y0);
    harness.click(Point {
        x: two.bounds.x0 + 0.25,
        y: center(two.bounds).y,
    });
    harness.settle();
    let word = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    for (key, run, byte) in [(Key::ArrowLeft, one, 0), (Key::ArrowRight, two, 4)] {
        harness.press_key_with(key, word);
        harness.settle();
        assert_eq!(
            focus_byte(&node(&mut harness, Role::MultilineTextInput)),
            byte
        );
        let paint = caret(&mut harness);
        near(paint.x1, run.bounds.x0);
        assert!((run.bounds.y0..run.bounds.y1).contains(&center(paint).y));
    }
}

#[test]
fn rtl_left_from_a_glyph_edge_does_not_stop_again_on_the_separator() {
    let mut harness = surface(160.0, 100.0, || {
        text_area(RwSignal::new("דה\u{2028}אב\u{2028}גד".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let first = run(&field, "דה");
    let second = run(&field, "אב");
    harness.click(Point {
        x: second.bounds.x0 + 0.25,
        y: center(second.bounds).y,
    });
    harness.settle();
    let focus = node(&mut harness, Role::MultilineTextInput)
        .text_selection
        .expect("the field has a caret")
        .focus;
    assert_eq!(
        (focus.byte, focus.affinity),
        (second.start + "אב".len(), TextAffinity::Upstream)
    );
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::MultilineTextInput)), 0);
    let paint = caret(&mut harness);
    near(paint.x1, first.bounds.x1);
    assert!((first.bounds.y0..first.bounds.y1).contains(&center(paint).y));
}

#[test]
fn an_rtl_drag_between_affinities_at_one_byte_leaves_the_caret_ready_to_edit() {
    let initial = "ABC שלום XYZ";
    for key in [Key::Backspace, Key::Delete, Key::ArrowRight] {
        let value = RwSignal::new(initial.to_owned());
        let mut harness = surface(70.0, 106.0, {
            let value = value.clone();
            move || text_area(value).padding(px(PAD))
        });
        harness.app().set_writing_direction(Rtl);
        harness.settle();
        let field = node(&mut harness, Role::MultilineTextInput);
        let following = run(&field, "XYZ");
        let previous = field
            .text_runs
            .iter()
            .find(|run| run.start + run.text.len() == following.start)
            .expect("a run ends at the wrap");
        let from = Point {
            x: previous.bounds.x0 + 0.25,
            y: center(previous.bounds).y,
        };
        let to = Point {
            x: following.bounds.x0 + 0.25,
            y: center(following.bounds).y,
        };
        harness.button_down(from);
        harness.move_to(to);
        harness.button_up(to);
        harness.settle();
        let selection = node(&mut harness, Role::MultilineTextInput)
            .text_selection
            .expect("the field reports both ends");
        assert_eq!(
            (selection.anchor.byte, selection.focus.byte),
            (following.start, following.start)
        );
        assert_eq!(selection.anchor.affinity, TextAffinity::Upstream);
        assert_eq!(selection.focus.affinity, TextAffinity::Downstream);
        harness.press_key(key.clone());
        harness.settle();
        match key {
            Key::Backspace => assert_eq!(value.get(), "ABC שלוםXYZ"),
            Key::Delete => assert_eq!(value.get(), "ABC שלום YZ"),
            Key::ArrowRight => {
                assert_eq!(value.get(), initial);
                assert_eq!(
                    focus_byte(&node(&mut harness, Role::MultilineTextInput)),
                    following.start + 1
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn rtl_preedit_caret_is_reported_before_the_paragraph_break() {
    let mut harness = surface(180.0, 96.0, || {
        text_area(RwSignal::new("\nXYZ".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let empty = run(&field, "\n");
    harness.click(Point {
        x: empty.bounds.x0 - 0.5,
        y: center(empty.bounds).y,
    });
    harness.event(InputEvent::ImePreedit {
        text: "ABC".into(),
        cursor: Some((3, 3)),
    });
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let latin = run(&field, "ABC");
    let separator = run(&field, "\n");
    near(caret(&mut harness).x1, latin.bounds.x1);
    assert!(separator.bounds.x0 < latin.bounds.x1);
    let focus = field
        .text_selection
        .expect("the preedit reports its caret")
        .focus;
    assert_eq!(focus.byte, separator.start);
    assert_eq!(
        focus.affinity,
        TextAffinity::Upstream,
        "the caret belongs to ABC rather than to the separate LF run"
    );
}

#[test]
fn rtl_word_right_stops_at_the_first_word_of_the_next_paragraph() {
    let mut harness = surface(160.0, 92.0, || {
        text_area(RwSignal::new("one\ntwo".into())).padding(px(PAD))
    });
    harness.app().set_writing_direction(Rtl);
    harness.settle();
    let field = node(&mut harness, Role::MultilineTextInput);
    let one = run(&field, "one");
    let two = run(&field, "two");
    harness.click(Point {
        x: one.bounds.x1 - 0.25,
        y: center(one.bounds).y,
    });
    harness.settle();
    assert_eq!(focus_byte(&node(&mut harness, Role::MultilineTextInput)), 3);
    harness.press_key_with(
        Key::ArrowRight,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    assert_eq!(
        focus_byte(&node(&mut harness, Role::MultilineTextInput)),
        two.start
    );
    near(caret(&mut harness).x1, two.bounds.x0);
}

#[test]
fn a_placeholder_scrolls_with_the_content_of_a_short_ltr_area() {
    let mut harness = surface(150.0, 60.0, || {
        panel().column().child(
            text_area(RwSignal::new(String::new()))
                .height(px(12.0))
                .min_height(px(0.0))
                .placeholder("Name"),
        )
    });
    harness.settle();
    let before = glyphs(&mut harness)[0].y;
    let baseline = node(&mut harness, Role::MultilineTextInput).text_runs[0]
        .bounds
        .y0;
    harness.move_to(Point { x: 18.0, y: 5.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 3.0 },
    });
    harness.settle();
    near(
        node(&mut harness, Role::MultilineTextInput).text_runs[0]
            .bounds
            .y0,
        baseline - 3.0,
    );
    near(glyphs(&mut harness)[0].y, before - 3.0);
}

/// Mounts an unpadded input of the given width that shows the hint `Name`.
fn aligned_input(
    value: &str,
    direction: WritingDirection,
    align: TextAlign,
    width: RwSignal<f32>,
) -> Harness {
    let mut harness = surface(300.0, 40.0, move || {
        panel().row().child(
            text_input(RwSignal::new(String::from(value)))
                .width(move || px(width.get()))
                .height(px(32.0))
                .text_align(align)
                .placeholder("Name"),
        )
    });
    harness.app().set_writing_direction(direction);
    harness.settle();
    harness
}

fn assert_caret_inside(harness: &mut Harness) -> Rect {
    let bar = caret(harness);
    let field = node(harness, Role::TextInput).bounds;
    assert!(
        bar.x0 >= field.x0 - 0.01 && bar.x1 <= field.x1 + 0.01,
        "the caret {bar:?} leaves the field {field:?}"
    );
    bar
}

#[test]
fn hints_and_empty_carets_sit_where_the_aligned_text_goes_in_both_directions() {
    for (direction, align, expected) in [
        (Ltr, TextAlign::Start, 0.0),
        (Ltr, TextAlign::Center, 120.0),
        (Ltr, TextAlign::End, 239.0),
        (Rtl, TextAlign::Start, 239.0),
        (Rtl, TextAlign::Center, 119.0),
        (Rtl, TextAlign::End, 0.0),
    ] {
        let mut empty = aligned_input("", direction, align, RwSignal::new(240.0));
        let field = node(&mut empty, Role::TextInput);
        empty.click(center(field.bounds));
        empty.settle();
        let bar = assert_caret_inside(&mut empty);
        near(bar.x0 - field.bounds.x0, expected);
        let ime = empty.app().ime_area().expect("the field anchors its IME");
        assert!(ime.x0 <= bar.x0 && ime.x1 >= bar.x1);
        assert_eq!(field.value.as_deref(), Some(""));

        let mut filled = aligned_input("Name", direction, align, RwSignal::new(240.0));
        let hint = glyphs(&mut empty);
        assert!(!hint.is_empty());
        for (hint, text) in hint.iter().zip(glyphs(&mut filled)) {
            near(hint.x, text.x);
            near(hint.y, text.y);
        }
        let text = node(&mut filled, Role::TextInput);
        let text = run(&text, "Name").bounds;
        let (before, after) = (text.x0 - field.bounds.x0, field.bounds.x1 - text.x1);
        match (direction, align) {
            (_, TextAlign::Center) => near(before, after),
            (Ltr, TextAlign::Start) => near(before, 0.0),
            (Rtl, TextAlign::Start) => near(after, 0.0),
            (Ltr, TextAlign::End) => near(after, 1.0),
            (Rtl, TextAlign::End) => near(before, 1.0),
        }
        filled.click(center(field.bounds));
        for key in [Key::Home, Key::End] {
            filled.press_key(key);
            filled.settle();
            assert_caret_inside(&mut filled);
        }
        filled.assert_matches_full_repaint();
    }
}

#[test]
fn an_aligned_field_keeps_hits_and_the_caret_on_its_text_after_a_resize() {
    for (direction, text) in [(Ltr, "Name"), (Rtl, "\u{5e9}\u{5dc}\u{5d5}\u{5dd}")] {
        for align in [TextAlign::Start, TextAlign::Center, TextAlign::End] {
            let width = RwSignal::new(240.0);
            let mut harness = aligned_input("", direction, align, width.clone());
            let field = node(&mut harness, Role::TextInput);
            harness.click(center(field.bounds));
            harness.settle();
            width.set(140.0);
            harness.frame();
            assert_caret_inside(&mut harness);

            harness.type_text(text);
            harness.settle();
            let field = node(&mut harness, Role::TextInput);
            let shown = &field.text_runs[0];
            let left = shown.bounds.x0;
            let mut byte = 0;
            for (index, length) in shown.character_lengths.iter().enumerate() {
                let start = shown.character_positions[index];
                let inside = start + shown.character_widths[index] * 0.25;
                let from_left = |x: f32| {
                    left + if shown.right_to_left {
                        shown.bounds.width() - x
                    } else {
                        x
                    }
                };
                harness.click(Point {
                    x: from_left(inside),
                    y: center(field.bounds).y,
                });
                harness.settle();
                assert_eq!(focus_byte(&node(&mut harness, Role::TextInput)), byte);
                let bar = assert_caret_inside(&mut harness);
                assert!((bar.x0 - from_left(start)).abs() <= 1.02);
                harness.advance(Duration::from_secs(1));
                byte += usize::from(*length);
            }
            harness.assert_matches_full_repaint();
        }
    }
}

#[test]
fn trailing_spaces_keep_the_caret_inside_an_input() {
    for direction in [Ltr, Rtl] {
        for align in [TextAlign::Start, TextAlign::Center, TextAlign::End] {
            for text in ["ab    ", "a long line that overflows the field    "] {
                let mut harness = aligned_input("", direction, align, RwSignal::new(120.0));
                let field = node(&mut harness, Role::TextInput);
                harness.click(center(field.bounds));
                harness.type_text(text);
                harness.settle();
                assert_caret_inside(&mut harness);
            }
        }
    }
}

#[test]
fn a_hint_follows_font_and_width_changes_like_the_text_it_stands_for() {
    for direction in [Ltr, Rtl] {
        for align in [TextAlign::Start, TextAlign::Center, TextAlign::End] {
            let width = RwSignal::new(240.0);
            let size = RwSignal::new(14.0);
            let mount = |value: &str| {
                let (width, size) = (width.clone(), size.clone());
                let value = RwSignal::new(String::from(value));
                let mut harness = surface(300.0, 60.0, move || {
                    panel().row().child(
                        text_input(value)
                            .width(move || px(width.get()))
                            .height(px(48.0))
                            .padding(px(PAD))
                            .font_size(move || px(size.get()))
                            .text_align(align)
                            .placeholder("Name"),
                    )
                });
                harness.app().set_writing_direction(direction);
                harness.settle();
                harness
            };
            let mut hint = mount("");
            let mut text = mount("Name");
            assert_eq!(glyph_sizes(&mut hint), [14.0]);
            assert_eq!(glyph_sizes(&mut text), [14.0]);
            width.set(160.0);
            size.set(24.0);
            hint.settle();
            text.settle();
            assert_eq!(glyph_sizes(&mut hint), [24.0]);
            assert_eq!(glyph_sizes(&mut text), [24.0]);
            let (hint, text) = (glyphs(&mut hint), glyphs(&mut text));
            assert!(!hint.is_empty());
            for (hint, text) in hint.iter().zip(&text) {
                near(hint.x, text.x);
                near(hint.y, text.y);
            }
        }
    }
}

#[test]
fn the_ime_anchor_of_an_overflowing_selection_stays_inside_the_field() {
    for direction in [Ltr, Rtl] {
        let mut harness = aligned_input("", direction, TextAlign::Start, RwSignal::new(120.0));
        let field = node(&mut harness, Role::TextInput).bounds;
        harness.click(center(field));
        harness.type_text("a long line that overflows the field");
        harness.press_key_with(
            Key::Character("a".into()),
            Modifiers {
                control: !cfg!(target_os = "macos"),
                meta: cfg!(target_os = "macos"),
                ..Modifiers::default()
            },
        );
        harness.settle();
        let selection = node(&mut harness, Role::TextInput)
            .text_selection
            .expect("the focused field reports its selection");
        assert_ne!(selection.anchor.byte, selection.focus.byte);
        let ime = harness
            .app()
            .ime_area()
            .expect("the focused field anchors its IME");
        near(ime.x0, field.x0);
        near(ime.x1, field.x1);
    }
}

const ALIGNMENTS: [(WritingDirection, TextAlign); 6] = [
    (Ltr, TextAlign::Start),
    (Ltr, TextAlign::Center),
    (Ltr, TextAlign::End),
    (Rtl, TextAlign::Start),
    (Rtl, TextAlign::Center),
    (Rtl, TextAlign::End),
];

/// Checks that what a line shows from `left` to `right` sits where the
/// alignment puts it in a box from `x0` to `x1`.
fn assert_aligned(
    (direction, align): (WritingDirection, TextAlign),
    (left, right): (f32, f32),
    (x0, x1): (f32, f32),
) {
    match (direction, align) {
        (_, TextAlign::Center) => near(left - x0, x1 - right),
        (Ltr, TextAlign::Start) | (Rtl, TextAlign::End) => near(left, x0),
        (Ltr, TextAlign::End) | (Rtl, TextAlign::Start) => near(right, x1),
    }
}

/// Checks that both paint the same glyphs at the same places.
fn assert_same_glyphs(harness: &mut Harness, expected: &mut Harness) {
    let (painted, expected) = (glyphs(harness), glyphs(expected));
    assert_eq!(painted.len(), expected.len());
    for (painted, expected) in painted.iter().zip(&expected) {
        near(painted.x, expected.x);
        near(painted.y, expected.y);
    }
}

/// The left and right edge of the text each line of the node shows, without
/// the space it ends with.
fn shown_lines(node: &SemanticsNode) -> Vec<(f32, f32)> {
    let mut lines: Vec<(f32, f32, f32)> = Vec::new();
    for run in &node.text_runs {
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut byte = 0;
        for (index, length) in run.character_lengths.iter().enumerate() {
            let end = byte + usize::from(*length);
            if !run.text[byte..end].trim().is_empty() {
                let from = run.character_positions[index];
                let to = from + run.character_widths[index];
                let (x0, x1) = if run.right_to_left {
                    (run.bounds.x1 - to, run.bounds.x1 - from)
                } else {
                    (run.bounds.x0 + from, run.bounds.x0 + to)
                };
                left = left.min(x0);
                right = right.max(x1);
            }
            byte = end;
        }
        if left > right {
            continue;
        }
        match lines.last_mut() {
            Some(line) if line.0 == run.bounds.y0 => {
                line.1 = line.1.min(left);
                line.2 = line.2.max(right);
            }
            _ => lines.push((run.bounds.y0, left, right)),
        }
    }
    lines
        .into_iter()
        .map(|(_, left, right)| (left, right))
        .collect()
}

const LATIN: &str = "one two three four five";
const HEBREW: &str = "שלום עולם עוד שלום עולם";

#[test]
fn every_wrapped_line_sits_where_the_element_aligns_it_whatever_its_script() {
    for place in ALIGNMENTS {
        for text in [
            LATIN,
            HEBREW,
            "one שלום two עולם three",
            "one שלום עולם עוד",
            "one שלום עולם עוד שלום עולם עוד שלום",
        ] {
            for rich in [false, true] {
                let build = move |align: Option<TextAlign>| {
                    let mut harness = surface(100.0, 120.0, move || {
                        let host = panel().column().width(px(100.0));
                        let host = match align {
                            Some(align) => host.text_align(align),
                            None => host,
                        };
                        if rich {
                            host.child(rich_text(Rc::from([
                                Span::new(&text[..4], SpanStyle::default()),
                                Span::new(&text[4..], SpanStyle::default()),
                            ])))
                        } else {
                            host.child(label(text))
                        }
                    });
                    harness.app().set_writing_direction(place.0);
                    harness.settle();
                    harness
                };
                let mut aligned = build(Some(place.1));
                let text = node(&mut aligned, Role::Label);
                let lines = shown_lines(&text);
                assert!(lines.len() > 1, "the text wraps");
                for line in lines {
                    let gap = match place {
                        (Ltr, TextAlign::Start) if text.value.as_deref() != Some(LATIN) => line.0,
                        (Rtl, TextAlign::Start) if text.value.as_deref() != Some(HEBREW) => {
                            100.0 - line.1
                        }
                        _ => {
                            assert_aligned(place, line, (0.0, 100.0));
                            continue;
                        }
                    };
                    assert!(
                        (-0.02..3.7).contains(&gap),
                        "a line that ends in the other direction can have its last space first, \
                         and {gap} is more than a space"
                    );
                }
                let plain = node(&mut build(None), Role::Label);
                assert_eq!(text.bounds, plain.bounds);
                let words = |node: &SemanticsNode| {
                    node.text_runs
                        .iter()
                        .map(|run| run.text.clone())
                        .collect::<Vec<_>>()
                };
                assert_eq!(words(&text), words(&plain));
                aligned.assert_matches_full_repaint();
            }
        }
    }
}

#[test]
fn a_cut_line_is_aligned_with_its_ellipsis() {
    for place in ALIGNMENTS {
        for text in [
            "one\ntwo",
            "שלום\nעוד",
            LATIN,
            HEBREW,
            "one\nunbreakableword\n",
        ] {
            for lines in [1, 2] {
                let mut harness = surface(60.0, 80.0, move || {
                    panel().column().width(px(60.0)).child(
                        label(text)
                            .underline(true)
                            .text_align(place.1)
                            .max_lines(Some(lines)),
                    )
                });
                harness.app().set_writing_direction(place.0);
                harness.settle();
                let last = harness
                    .app()
                    .frame()
                    .list
                    .items()
                    .iter()
                    .filter_map(|item| match item {
                        DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) => {
                            run.glyphs.last().map(|g| origin.y + g.y)
                        }
                        _ => None,
                    })
                    .fold(0.0, f32::max);
                let ink = ink_of_line(&mut harness, last);
                let underline = underline_of_line(&mut harness, last);
                assert!(
                    underline.0 > ink.0 - 2.0 && underline.1 < ink.1 + 5.0,
                    "{place:?} {text}: {underline:?} under {ink:?}"
                );
                assert!(
                    underline.0 < ink.0 + 2.0 || underline.1 > ink.1 - 2.0,
                    "{place:?} {text}: {underline:?} begins with {ink:?}"
                );
                let slack = 60.0 - (ink.1 - ink.0);
                assert!(slack > 0.0, "the line fits");
                let side = if place == (Rtl, TextAlign::Start) {
                    5.0
                } else {
                    3.0
                };
                match place {
                    (_, TextAlign::Center) => {
                        assert!(
                            (ink.0 - (60.0 - ink.1)).abs() < side,
                            "{place:?} {text}: {ink:?}"
                        );
                    }
                    (Ltr, TextAlign::Start) | (Rtl, TextAlign::End) => {
                        assert!(ink.0 < side, "{place:?} {text}: {ink:?}");
                    }
                    (Ltr, TextAlign::End) | (Rtl, TextAlign::Start) => {
                        assert!(60.0 - ink.1 < side, "{place:?} {text}: {ink:?}");
                    }
                }
            }
        }
    }
}

/// The left and right edge of the rectangles just below the baseline `y`.
fn underline_of_line(harness: &mut Harness, y: f32) -> (f32, f32) {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect { rect, .. }) => Some(rect),
            _ => None,
        })
        .filter(|rect| (y..y + 6.0).contains(&rect.y0))
        .map(|rect| (rect.x0, rect.x1))
        .reduce(|one, other| (one.0.min(other.0), one.1.max(other.1)))
        .expect("the line is underlined")
}

/// The left and right edge of the dark pixels just above the baseline `y`.
fn ink_of_line(harness: &mut Harness, y: f32) -> (f32, f32) {
    let rows = (y - 9.0).max(0.0) as u32..y as u32 + 1;
    let inked: Vec<u32> = (0..60)
        .filter(|&x| {
            rows.clone()
                .any(|y| harness.pixel(x, y).is_some_and(|pixel| pixel[0] < 160))
        })
        .collect();
    (
        *inked.first().expect("the line shows ink") as f32,
        *inked.last().expect("the line shows ink") as f32 + 1.0,
    )
}

#[test]
fn a_line_wider_than_its_box_keeps_its_start_in_sight() {
    for (direction, align) in ALIGNMENTS {
        let mut harness = surface(40.0, 60.0, move || {
            panel()
                .column()
                .width(px(40.0))
                .text_align(align)
                .child(label("unbreakableword"))
        });
        harness.app().set_writing_direction(direction);
        harness.settle();
        let (left, right) = shown_lines(&node(&mut harness, Role::Label))[0];
        assert!(right - left > 40.0, "the word does not fit");
        match direction {
            Ltr => near(left, 0.0),
            Rtl => near(right, 40.0),
        }
    }
}

#[test]
fn a_new_alignment_moves_the_lines_without_a_layout() {
    for direction in [Ltr, Rtl] {
        let pressed = Rc::new(std::cell::Cell::new(0));
        let build = |align: RwSignal<TextAlign>| {
            let pressed = Rc::clone(&pressed);
            let mut harness = surface(200.0, 160.0, move || {
                panel().column().text_align(move || align.get()).children([
                    label(LATIN).width(px(90.0)).into_any(),
                    label("one\ntwo").max_lines(Some(1)).into_any(),
                    rich_text(Rc::from([
                        Span::new("one ", SpanStyle::default()),
                        Span::link("two", move || pressed.set(pressed.get() + 1)),
                    ]))
                    .into_any(),
                ])
            });
            harness.app().set_writing_direction(direction);
            harness.settle();
            harness
        };
        let align = RwSignal::new(TextAlign::Start);
        let mut harness = build(align.clone());
        for wanted in [TextAlign::Center, TextAlign::End] {
            align.set(wanted);
            assert!(!harness.frame().layout_ran);
            let nodes = harness.app().semantics_nodes();
            let labels = nodes.iter().filter(|node| node.role == Role::Label);
            for label in labels.filter(|node| node.value.as_deref() != Some("one\ntwo")) {
                for line in shown_lines(label) {
                    let edges = (label.bounds.x0, label.bounds.x1);
                    assert_aligned((direction, wanted), line, edges);
                }
            }
            harness.assert_matches_full_repaint();
            assert_same_glyphs(&mut harness, &mut build(RwSignal::new(wanted)));
            let text = nodes
                .iter()
                .find(|node| node.value.as_deref() == Some("one two"))
                .expect("the link is shown");
            let before = pressed.get();
            harness.click(center(run(text, "two").bounds));
            assert_eq!(pressed.get(), before + 1, "{direction:?} {wanted:?}");
        }
        align.set(TextAlign::Start);
        assert!(!harness.frame().layout_ran);
        assert_same_glyphs(&mut harness, &mut build(RwSignal::new(TextAlign::Start)));
    }
}

#[test]
fn a_press_on_aligned_text_finds_the_link_and_the_character_under_it() {
    use smudge_text::{SelectableExt, selection_scope};
    use std::cell::Cell;

    for place in ALIGNMENTS {
        let pressed = Rc::new(Cell::new(false));
        let press = Rc::clone(&pressed);
        let mut harness = surface(200.0, 60.0, move || {
            panel()
                .column()
                .text_align(place.1)
                .child(rich_text(Rc::from([
                    Span::new("one ", SpanStyle::default()),
                    Span::link("two", move || press.set(true)),
                ])))
        });
        harness.app().set_writing_direction(place.0);
        harness.settle();
        let text = node(&mut harness, Role::Label);
        harness.click(center(run(&text, "two").bounds));
        assert!(pressed.get(), "{place:?}");

        let mut harness = surface(200.0, 60.0, move || {
            panel().column().child(selection_scope(
                || Rc::from([0u8]),
                |_: &u8| String::from("abcd"),
                move || label("abcd").text_align(place.1).selectable(0u8),
            ))
        });
        harness.app().set_writing_direction(place.0);
        harness.settle();
        let text = node(&mut harness, Role::Label);
        let shown = &text.text_runs[0];
        let at = |index: usize| Point {
            x: shown.bounds.x0 + shown.character_positions[index] + 1.0,
            y: center(shown.bounds).y,
        };
        harness.button_down(at(1));
        harness.move_to(at(3));
        harness.button_up(at(3));
        harness.settle();
        let selection = node(&mut harness, Role::Label)
            .text_selection
            .expect("the drag selects");
        let (from, to) = (selection.anchor.byte, selection.focus.byte);
        assert_eq!((from.min(to), from.max(to)), (1, 3), "{place:?}");
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn the_ring_of_a_focused_link_follows_a_new_alignment() {
    for direction in [Ltr, Rtl] {
        let build = |align: RwSignal<TextAlign>| {
            let mut harness = surface(200.0, 60.0, move || {
                panel()
                    .column()
                    .text_align(move || align.get())
                    .child(rich_text(Rc::from([
                        Span::new("one ", SpanStyle::default()),
                        Span::link("two", || {}),
                    ])))
            });
            harness.app().set_writing_direction(direction);
            harness.settle();
            harness.press_key(Key::Tab);
            harness.settle();
            harness
        };
        let ring = |harness: &mut Harness| {
            let app = harness.app();
            let (id, stop) = app.focused_stop().expect("the link has the focus");
            app.focus_stop_rect(id, stop).expect("the link is shown")
        };
        let align = RwSignal::new(TextAlign::Start);
        let mut harness = build(align.clone());
        let mut before = ring(&mut harness);
        for wanted in [TextAlign::Center, TextAlign::End, TextAlign::Start] {
            align.set(wanted);
            harness.frame();
            let after = ring(&mut harness);
            assert_ne!(after, before, "{direction:?} {wanted:?}");
            let expected = ring(&mut build(RwSignal::new(wanted)));
            near(after.x0, expected.x0);
            near(after.x1, expected.x1);
            before = after;
        }
    }
}

#[test]
fn a_reveal_in_the_frame_of_a_new_alignment_finds_the_new_place() {
    use smudge_core::element::RevealOrder;
    use smudge_text::RichText;
    use std::cell::Cell;

    let build = |direction, align: RwSignal<TextAlign>, text: &'static str| {
        let found = Rc::new(Cell::new(None));
        let seen = Rc::clone(&found);
        let asked = align.clone();
        let mut harness = surface(200.0, 60.0, move || {
            panel().column().text_align(move || align.get()).child(
                rich_text(Rc::from([Span::new(text, SpanStyle::default())]))
                    .width(px(60.0))
                    .reveal_measured(move || {
                        asked.get();
                        let query = RichText::text_run_bounds(|| Some(0));
                        let seen = Rc::clone(&seen);
                        Some((RevealOrder::now(), move |text: &RichText, height| {
                            seen.set(query(text, height));
                            seen.get()
                        }))
                    }),
            )
        });
        harness.app().set_writing_direction(direction);
        harness.settle();
        (harness, found)
    };
    let ends = [TextAlign::Start, TextAlign::Center, TextAlign::End];
    let ways = ALIGNMENTS
        .into_iter()
        .flat_map(|(direction, from)| ends.map(move |to| (direction, from, to)));
    for (direction, from, to) in ways {
        for text in ["one two", "אב גד הו זח"] {
            let align = RwSignal::new(from);
            let (mut harness, found) = build(direction, align.clone(), text);
            align.set(to);
            harness.frame();
            let bounds: Rect = found.get().expect("the reveal asks");
            let painted = glyphs(&mut harness);
            let row = painted.iter().filter(|glyph| glyph.y == painted[0].y);
            let left = row.map(|glyph| glyph.x).fold(f32::INFINITY, f32::min)
                - node(&mut harness, Role::Label).bounds.x0;
            assert!(
                (bounds.x0 - left).abs() < 1.0,
                "{direction:?} {from:?} {to:?} {text}: {bounds:?} and not {left}"
            );
        }
    }
}

#[test]
fn a_drag_beside_an_aligned_line_leaves_its_separator_out() {
    use smudge_text::{SelectableExt, selection_scope};

    const TEXT: &str = "אב\u{2028}גד";
    for (direction, align) in ALIGNMENTS {
        if (direction, align) == (Ltr, TextAlign::Start) {
            continue;
        }
        for rich in [false, true] {
            let mut harness = surface(200.0, 60.0, move || {
                panel().column().child(selection_scope(
                    || Rc::from([0u8]),
                    |_: &u8| String::from(TEXT),
                    move || {
                        if rich {
                            rich_text(Rc::from([Span::new(TEXT, SpanStyle::default())]))
                                .text_align(align)
                                .padding(px(PAD))
                                .selectable(0u8)
                                .into_any()
                        } else {
                            label(TEXT)
                                .text_align(align)
                                .padding(px(PAD))
                                .selectable(0u8)
                                .into_any()
                        }
                    },
                ))
            });
            harness.app().set_writing_direction(direction);
            harness.settle();
            let text = node(&mut harness, Role::Label);
            let first = text.text_runs[0].bounds;
            let y = center(first).y;
            let from = Point {
                x: first.x1 - 1.0,
                y,
            };
            let beside = Point {
                x: first.x0 - 3.0,
                y,
            };
            harness.button_down(from);
            harness.move_to(beside);
            harness.button_up(beside);
            harness.settle();
            let selection = node(&mut harness, Role::Label)
                .text_selection
                .expect("the drag selects");
            let bytes = (selection.anchor.byte, selection.focus.byte);
            assert_eq!(
                (bytes.0.min(bytes.1), bytes.0.max(bytes.1)),
                (0, "אב".len()),
                "{direction:?} {align:?} {rich}"
            );
        }
    }
}

#[test]
fn a_selection_in_a_cut_line_ends_at_the_ellipsis() {
    use smudge_text::{SelectableExt, selection_scope};

    const TEXT: &str = "one two three\nfour five six seven eight\nnine";
    for align in [TextAlign::Start, TextAlign::Center, TextAlign::End] {
        let mut harness = surface(110.0, 80.0, move || {
            panel().column().child(selection_scope(
                || Rc::from([0u8]),
                |_: &u8| String::from(TEXT),
                move || {
                    label(TEXT)
                        .max_lines(Some(2))
                        .text_align(align)
                        .padding(px(PAD))
                        .selectable(0u8)
                },
            ))
        });
        harness.settle();
        let row = run(&node(&mut harness, Role::Label), "four").clone();
        let kept = row.character_widths.iter().filter(|&&w| w > 0.0).count();
        assert!(
            (1..row.text.len()).contains(&kept),
            "{align:?}: {kept} kept"
        );
        let edge = row.bounds.x1;
        let y = center(row.bounds).y;
        let from = Point {
            x: row.bounds.x0 + 1.0,
            y,
        };
        let below = row.bounds.y1 + 6.0;
        let second = row.bounds.x0 + row.character_widths[0] + row.character_widths[1];
        for (x, y, letters) in [
            (edge + 5.0, y, kept),
            (edge + 5.0, below, kept),
            (second, below, 2),
        ] {
            let to = Point { x, y };
            harness.button_down(from);
            harness.move_to(to);
            harness.button_up(to);
            harness.settle();
            let selection = node(&mut harness, Role::Label)
                .text_selection
                .expect("the drag selects");
            let start = TEXT.find("four").expect("the second line");
            assert_eq!(selection.anchor.byte, start, "{align:?}");
            assert_eq!(selection.focus.byte, start + letters, "{align:?}: {to:?}");
        }
        harness.press_key_with(
            Key::Character("a".into()),
            Modifiers {
                control: !cfg!(target_os = "macos"),
                meta: cfg!(target_os = "macos"),
                ..Modifiers::default()
            },
        );
        harness.settle();
        let list = &harness.app().frame().list;
        let last = list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::FillRect {
                    rect,
                    brush: smudge_core::brush::Brush::Solid(color),
                    ..
                }) if color.a == 96 => Some(*rect),
                _ => None,
            })
            .filter(|rect| rect.y1 > y)
            .collect::<Vec<_>>();
        assert_eq!(last.len(), 1, "{align:?}: only the kept row is highlighted");
        near(last[0].x0, row.bounds.x0);
        near(last[0].x1, edge);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_field_takes_its_alignment_from_its_own_rule_and_not_from_the_container() {
    let mut harness = surface(200.0, 120.0, || {
        panel()
            .column()
            .class("card")
            .child(label("Name"))
            .child(text_input(RwSignal::new(String::from("plain"))))
            .child(text_input(RwSignal::new(String::from("sum"))).class("sum"))
    });
    harness
        .app()
        .add_stylesheet(smudge_core::stylesheet::Stylesheet::parse(
            "app.css",
            ".card { text-align: center; } .sum { text-align: end; }",
        ));
    harness.settle();
    let nodes = harness.app().semantics_nodes();
    let edges = |prefix: &str| {
        let node = nodes
            .iter()
            .find(|node| node.text_runs.iter().any(|run| run.text == prefix))
            .expect("the text is shown");
        shown_lines(node)[0]
    };
    assert_aligned((Ltr, TextAlign::Center), edges("Name"), (0.0, 200.0));
    assert_aligned((Ltr, TextAlign::Start), edges("plain"), (0.0, 200.0));
    assert_aligned((Ltr, TextAlign::End), edges("sum"), (0.0, 199.0));
}

#[test]
fn the_caret_follows_a_field_whose_alignment_changes() {
    for direction in [Ltr, Rtl] {
        let build = |align: RwSignal<TextAlign>| {
            let mut harness = surface(200.0, 60.0, move || {
                panel().column().child(
                    text_input(RwSignal::new(String::from("sum"))).text_align(move || align.get()),
                )
            });
            harness.app().set_writing_direction(direction);
            harness.settle();
            let field = node(&mut harness, Role::TextInput).bounds;
            harness.click(center(field));
            harness.press_key(Key::End);
            harness.settle();
            harness
        };
        let align = RwSignal::new(TextAlign::Start);
        let mut harness = build(align.clone());
        for wanted in [TextAlign::Center, TextAlign::End, TextAlign::Start] {
            align.set(wanted);
            assert!(!harness.frame().layout_ran);
            let bar = assert_caret_inside(&mut harness);
            let text = node(&mut harness, Role::TextInput);
            let shown = run(&text, "sum").bounds;
            assert!((bar.x0 - shown.x1).abs() <= 1.02);
            let mut expected = build(RwSignal::new(wanted));
            near(bar.x0, caret(&mut expected).x0);
            assert_same_glyphs(&mut harness, &mut expected);
            harness.assert_matches_full_repaint();
        }
    }
}

#[test]
fn aligned_text_snapshots() {
    for (place, name) in ALIGNMENTS.into_iter().zip([
        "aligned_ltr_start.png",
        "aligned_ltr_center.png",
        "aligned_ltr_end.png",
        "aligned_rtl_start.png",
        "aligned_rtl_center.png",
        "aligned_rtl_end.png",
    ]) {
        let mut harness = surface(200.0, 168.0, move || {
            let (first, second) = match place.0 {
                Ltr => ("Seven minutes left ", "and שלום in between"),
                Rtl => ("שלום עולם ", "and seven עוד minutes left"),
            };
            panel()
                .column()
                .padding(px(8.0))
                .gap(6.0)
                .background(Color::rgb(242, 246, 251))
                .text_align(place.1)
                .child(label(format!("{first}{second}")).font_size(18.0))
                .child(label(format!("{first}\n{second}")).max_lines(Some(1)))
                .child(
                    label(format!("{first}{second} {first}{second}"))
                        .underline(true)
                        .max_lines(Some(2)),
                )
                .child(rich_text(Rc::from([
                    Span::new(first, SpanStyle::default()),
                    Span::new(
                        second,
                        SpanStyle {
                            background: Some(Color::rgb(255, 224, 130).into()),
                            strikethrough: true,
                            ..SpanStyle::default()
                        },
                    ),
                    Span::new(" one two", SpanStyle::default()),
                ])))
        });
        harness.app().set_writing_direction(place.0);
        harness.settle();
        harness.assert_matches_full_repaint();
        insta::assert_binary_snapshot!(name, harness.png());
    }
}
