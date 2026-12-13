//! Inherited type, layout and paint through retained widget frames.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*, signal_local};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{FontFamilies, FontFamily, em, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, Theme};
use smudge_core::timer::VirtualClock;
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_test::Harness;
use smudge_text::{
    RichTextExt, Span, SpanStyle, TextAreaExt, TextInputExt, TextLayout, TextStyle, TextSystem,
    label, rich_text, text_area, text_input,
};

const RED: Color = Color::rgb(190, 30, 60);
const BLUE: Color = Color::rgb(20, 50, 210);

fn runs(harness: &mut Harness) -> Vec<Arc<GlyphRun>> {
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

fn caret(harness: &mut Harness) -> (Rect, Color) {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect { rect, color, .. }) if rect.width() <= 1.0 => {
                Some((*rect, *color))
            }
            _ => None,
        })
        .expect("the active editor displays a caret")
}

fn node(harness: &mut Harness, role: Role) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role)
        .expect("the text is projected")
}

fn glyph_styles(harness: &mut Harness) -> Vec<(f32, Color)> {
    runs(harness)
        .iter()
        .map(|run| (run.size, run.color))
        .collect()
}

#[test]
fn inherited_size_rewraps_retained_labels_and_color_only_repaints() {
    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(20.0);
    let (color, set_color) = signal_local(RED);
    let text = "wide word";
    let width = TextLayout::new(
        text,
        &TextStyle {
            size: 33.0,
            ..TextStyle::default()
        },
        None,
    )
    .size()
    .width;
    let mut harness = Harness::new(400.0, 280.0, 1.0, move || {
        panel()
            .column()
            .font_size(move || size.get())
            .text_color(move || color.get().into())
            .child(
                panel()
                    .column()
                    .child(label(text).font_size(em(1.5)).width(px(width)))
                    .child(label("units").font_size(em(1.5)).width(em(6.0)))
                    .child(label("inherited"))
                    .child(label("fixed").font_size(12.0).text_color(Color::BLACK)),
            )
    });
    harness.frame();
    let labels = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .filter(|node| node.role == Role::Label)
            .collect::<Vec<_>>()
    };
    let before = labels(&mut harness);
    assert_eq!(before[0].text_runs.len(), 1);
    assert_eq!(before[1].bounds.width(), 180.0);
    assert_eq!(
        glyph_styles(&mut harness),
        [(30.0, RED), (30.0, RED), (20.0, RED), (12.0, Color::BLACK)]
    );

    set_size.set(24.0);
    assert!(harness.frame().layout_ran);
    let grown = labels(&mut harness);
    assert!(grown.iter().zip(&before).all(|(new, old)| new.id == old.id));
    assert_eq!(grown[0].text_runs.len(), 2);
    assert!(grown[0].bounds.height() >= 2.0 * before[0].bounds.height());
    assert_eq!(grown[1].bounds.width(), 216.0);
    assert_eq!(
        glyph_styles(&mut harness),
        [
            (36.0, RED),
            (36.0, RED),
            (36.0, RED),
            (24.0, RED),
            (12.0, Color::BLACK)
        ]
    );
    harness.assert_matches_full_repaint();

    set_color.set(BLUE);
    let report = TextSystem::with(|_| harness.frame());
    assert!(!report.layout_ran);
    assert!(!report.damage.is_empty());
    assert_eq!(labels(&mut harness), grown);
    assert_eq!(
        glyph_styles(&mut harness),
        [
            (36.0, BLUE),
            (36.0, BLUE),
            (36.0, BLUE),
            (24.0, BLUE),
            (12.0, Color::BLACK)
        ]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn an_unstyled_grandchild_recolors_with_the_root_scheme() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(180.0, 60.0, 1.0, || {
        panel().child(panel().child(label("scheme")))
    });
    harness.frame();
    assert_eq!(
        glyph_styles(&mut harness),
        [(14.0, Theme::light().color(ColorToken::TEXT))]
    );
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    assert!(!harness.frame().layout_ran);
    assert_eq!(
        glyph_styles(&mut harness),
        [(14.0, Theme::dark().color(ColorToken::TEXT))]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn hovering_an_ancestor_temporarily_recolors_nested_labels() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 100.0, 1.0, || {
        panel().child(
            panel()
                .width(px(130.0))
                .text_color(RED)
                .hover(|patch| patch.text_color(BLUE))
                .child(panel().column().child(label("one")).child(label("two"))),
        )
    });
    harness.frame();
    for (x, expected) in [(30.0, BLUE), (180.0, RED)] {
        harness.move_to(Point { x, y: 10.0 });
        assert!(!harness.frame().layout_ran);
        assert_eq!(glyph_styles(&mut harness), [(14.0, expected); 2]);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_button_label_uses_the_buttons_color_on_every_spring_frame() {
    struct Button(Rc<Cell<Color>>);
    impl Widget for Button {
        fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
            self.0.set(cx.text().color);
        }
    }

    TextSystem::bundled_only().install();
    let button = Rc::new(Cell::new(Color::BLACK));
    let painted = Rc::clone(&button);
    let clock = VirtualClock::new(web_time::Instant::now());
    let mut app = App::with_clock(
        AppConfig {
            viewport: Size::new(180.0, 60.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        clock.clone().into(),
        move || {
            Element::new(Button(painted))
                .role(Role::Button)
                .on_press(|| {})
                .text_color(RED)
                .hover(|patch| patch.text_color(BLUE))
                .transition(Spring::SMOOTH)
                .child(label("read"))
        },
    );
    let shown = |app: &mut App| {
        app.frame()
            .list
            .items()
            .iter()
            .find_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs(run)) => Some(run.color),
                _ => None,
            })
            .expect("the button painted its label")
    };
    assert_eq!(shown(&mut app), RED);
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 8.0, y: 8.0 },
    });
    assert_eq!(shown(&mut app), button.get());
    let mut moving = 0;
    for _ in 0..90 {
        clock.advance(Duration::from_millis(16));
        let color = shown(&mut app);
        assert!(!app.stats().layout_ran);
        assert_eq!(color, button.get());
        if color != RED && color != BLUE {
            moving += 1;
        }
    }
    assert!(moving > 5);
    assert_eq!(button.get(), BLUE);
}

#[test]
fn a_class_rule_selects_the_ordered_family_weight_and_slant_for_both_layouts() {
    TextSystem::bundled_only().install();
    let (italic, set_italic) = signal_local(false);
    let mut harness = Harness::new(300.0, 120.0, 1.0, move || {
        panel()
            .class("article")
            .class_if("emphasis", move || italic.get())
            .child(
                panel()
                    .column()
                    .child(label("plain"))
                    .child(rich_text(Rc::from([Span::new(
                        "rich",
                        SpanStyle::default(),
                    )]))),
            )
    });
    let sheet = Stylesheet::parse(
        "type.css",
        "
        .article { font-family: 'Noto Sans', monospace; font-weight: bold;
                   color: #be1e3c; font-size: 21px; line-height: 2; }
        .emphasis { font-style: italic; }
    ",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let first = runs(&mut harness);
    assert_eq!(first.len(), 2);
    assert!(first.iter().all(|run| run.size == 21.0
        && run.color == RED
        && run.font.data.as_ref().as_ref() == include_bytes!("../assets/fonts/NotoSans-Bold.ttf")));
    assert_eq!(node(&mut harness, Role::Label).bounds.height(), 42.0);

    set_italic.set(true);
    assert!(harness.frame().layout_ran);
    let second = runs(&mut harness);
    assert_eq!(second.len(), 2);
    assert!(second.iter().all(|run| run.font.data.as_ref().as_ref()
        == include_bytes!("../assets/fonts/NotoSans-BoldItalic.ttf")));
    harness.assert_matches_full_repaint();
}

#[test]
fn code_scales_with_the_paragraph_without_overriding_a_spans_pixel_size() {
    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(20.0);
    let mut harness = Harness::new(320.0, 90.0, 1.0, move || {
        panel().font_size(move || size.get()).child(
            rich_text(Rc::from([
                Span::new("a", SpanStyle::default()),
                Span::new(
                    "b",
                    SpanStyle {
                        monospace: true,
                        ..SpanStyle::default()
                    },
                ),
                Span::new(
                    "c",
                    SpanStyle {
                        monospace: true,
                        size: Some(13.0),
                        ..SpanStyle::default()
                    },
                ),
            ]))
            .font_size(em(1.5))
            .code_size(em(0.75)),
        )
    });
    harness.frame();
    assert_eq!(
        runs(&mut harness)
            .iter()
            .map(|r| r.size)
            .collect::<Vec<_>>(),
        [30.0, 22.5, 13.0]
    );
    set_size.set(24.0);
    assert!(harness.frame().layout_ran);
    assert_eq!(
        runs(&mut harness)
            .iter()
            .map(|r| r.size)
            .collect::<Vec<_>>(),
        [36.0, 27.0, 13.0]
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn inherited_metrics_remeasure_placeholders_struts_and_line_floors() {
    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(16.0);
    let (leading, set_leading) = signal_local(1.5);
    let (lines, set_lines) = signal_local(3u32);
    let mut harness = Harness::new(300.0, 300.0, 1.0, move || {
        panel()
            .column()
            .font_size(move || size.get())
            .line_height(move || leading.get())
            .child(text_input(RwSignal::new(String::new())).placeholder("Name"))
            .child(
                text_area(RwSignal::new(String::new()))
                    .placeholder("Message")
                    .min_lines(move || lines.get()),
            )
    });
    let check = |harness: &mut Harness, size, line, count| {
        assert!(harness.frame().layout_ran);
        assert_eq!(node(harness, Role::TextInput).bounds.height(), line);
        assert_eq!(
            node(harness, Role::MultilineTextInput).bounds.height(),
            line * count
        );
        assert_eq!(
            glyph_styles(harness),
            [(size, Theme::light().color(ColorToken::TEXT_MUTED)); 2]
        );
        harness.assert_matches_full_repaint();
    };
    check(&mut harness, 16.0, 24.0, 3.0);
    set_size.set(20.0);
    check(&mut harness, 20.0, 30.0, 3.0);
    set_leading.set(2.0);
    check(&mut harness, 20.0, 40.0, 3.0);
    set_lines.set(4);
    check(&mut harness, 20.0, 40.0, 4.0);
}

#[test]
fn editor_and_rich_text_color_changes_keep_shapes_selection_and_caret_geometry() {
    TextSystem::bundled_only().install();
    let (color, set_color) = signal_local(RED);
    let (size, set_size) = signal_local(16.0);
    let mut harness = Harness::new(360.0, 260.0, 1.0, move || {
        panel()
            .column()
            .text_color(move || color.get().into())
            .font_size(move || size.get())
            .font_family(FontFamilies::from([
                FontFamily::Monospace,
                FontFamily::SansSerif,
            ]))
            .child(text_input(RwSignal::new("inline".to_owned())))
            .child(text_area(RwSignal::new("first\nsecond".to_owned())).min_lines(3))
            .child(rich_text(Rc::from([Span::new(
                "rich",
                SpanStyle::default(),
            )])))
    });
    harness.frame();
    let area = node(&mut harness, Role::MultilineTextInput);
    harness.click(Point {
        x: 2.0,
        y: area.bounds.y0 + 8.0,
    });
    harness.press_key_with(
        Key::End,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let selected = node(&mut harness, Role::MultilineTextInput);
    let selection = selected
        .text_selection
        .expect("the active area has a selection");
    assert_ne!(selection.anchor, selection.focus);
    let (small_caret, color) = caret(&mut harness);
    assert_eq!(color, RED);
    let before = runs(&mut harness);
    assert_eq!(before.len(), 4);
    assert!(before.iter().all(|run| run.color == RED
        && run.size == 16.0
        && run.font.data.as_ref().as_ref()
            == include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf")));

    set_color.set(BLUE);
    let report = TextSystem::with(|_| harness.frame());
    assert!(!report.layout_ran);
    assert!(!report.damage.is_empty());
    assert_eq!(node(&mut harness, Role::MultilineTextInput), selected);
    assert_eq!(caret(&mut harness), (small_caret, BLUE));
    let after = runs(&mut harness);
    assert_eq!(after.len(), before.len());
    for (old, new) in before.iter().zip(after) {
        assert_eq!(old.glyphs, new.glyphs);
        assert_eq!(new.color, BLUE);
    }
    harness.assert_matches_full_repaint();

    set_size.set(24.0);
    assert!(harness.frame().layout_ran);
    let larger = node(&mut harness, Role::MultilineTextInput);
    assert_eq!(larger.text_selection, selected.text_selection);
    assert!(larger.text_runs[0].bounds.width() > selected.text_runs[0].bounds.width());
    let (large_caret, color) = caret(&mut harness);
    assert_eq!(color, BLUE);
    assert!(large_caret.x0 > small_caret.x0);
    assert!(large_caret.height() > small_caret.height());
    let grown = runs(&mut harness);
    assert_eq!(grown.len(), 4);
    assert!(
        grown
            .iter()
            .all(|run| run.size == 24.0 && run.color == BLUE)
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_focused_caret_uses_the_inputs_ink_without_reading_its_own_missing_token() {
    TextSystem::bundled_only().install();
    let (color, set_color) = signal_local(RED);
    let mut harness = Harness::new(160.0, 40.0, 1.0, move || {
        text_input(RwSignal::new("body".to_owned()))
            .text_color(move || color.get().into())
            .style_children(|_, patch| patch.text_color(ColorToken("unused")))
    });
    harness.frame();
    harness.click(Point { x: 0.5, y: 8.0 });
    harness.settle();
    let (rect, ink) = caret(&mut harness);
    assert_eq!(ink, RED);
    let x = rect.x0 as u32;
    let y = ((rect.y0 + rect.y1) * 0.5) as u32;
    assert_eq!(harness.pixel(x, y), Some([RED.r, RED.g, RED.b, 255]));

    set_color.set(BLUE);
    let report = TextSystem::with(|_| harness.frame());
    assert!(!report.layout_ran);
    assert_eq!(caret(&mut harness), (rect, BLUE));
    assert_eq!(harness.pixel(x, y), Some([BLUE.r, BLUE.g, BLUE.b, 255]));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_child_font_rule_cannot_resize_an_inputs_measurement_strut() {
    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(20.0);
    let mut harness = Harness::new(300.0, 120.0, 1.0, move || {
        panel().column().child(
            text_input(RwSignal::new("body".to_owned()))
                .style_name("field")
                .font_size(move || size.get())
                .line_height(2.0),
        )
    });
    harness.app().add_stylesheet(Stylesheet::parse(
        "children.css",
        "field > * { font-size: 10px; line-height: 1; }",
    ));
    harness.frame();
    assert_eq!(node(&mut harness, Role::TextInput).bounds.height(), 40.0);
    set_size.set(24.0);
    harness.frame();
    assert_eq!(node(&mut harness, Role::TextInput).bounds.height(), 48.0);
    harness.assert_matches_full_repaint();
}

#[test]
fn vertical_motion_uses_the_carets_new_column_after_text_metrics_change() {
    use smudge_text::{CaretRange, GenericFamily};

    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(12.0);
    let selection = RwSignal::new(CaretRange::at(6));
    let value = RwSignal::new("iiiiiiiiii\niiiiiiiiii\niiiiiiiiii".to_owned());
    let mut harness = Harness::new(320.0, 200.0, 1.0, || {
        panel()
            .font_family(FontFamily::Monospace)
            .font_size(move || size.get())
            .child(
                text_area(value.clone())
                    .selection(selection.clone())
                    .autofocus(),
            )
    });
    harness.frame();
    harness.press_key(Key::ArrowDown);
    harness.frame();
    assert_eq!(selection.get().caret, 17);

    set_size.set(24.0);
    assert!(harness.frame().layout_ran);
    assert_eq!(selection.get().caret, 17);
    harness.press_key_with(
        Key::ArrowDown,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.frame();
    assert_eq!(selection.get().anchor, 17);
    assert_eq!(selection.get().caret, 28);

    let line_width = |h: &mut Harness| {
        node(h, Role::MultilineTextInput).text_runs[0]
            .bounds
            .width()
    };
    let before = line_width(&mut harness);
    TextSystem::with(|system| {
        system
            .prefer_family(GenericFamily::Monospace, "Noto Sans")
            .expect("bundled sans is registered")
    });
    assert!(harness.frame().layout_ran);
    assert_eq!(selection.get().caret, 28);
    assert!(line_width(&mut harness) < before);
    harness.press_key(Key::ArrowUp);
    harness.frame();
    assert_eq!(selection.get().caret, 17);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_rich_paragraph_reports_initial_and_changed_metrics_but_not_color() {
    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(14.0);
    let (color, set_color) = signal_local(RED);
    let (width, set_width) = signal_local(0.0);
    let calls = Rc::new(Cell::new(0));
    let observed = Rc::clone(&calls);
    let mut harness = Harness::new(320.0, 130.0, 1.0, move || {
        panel()
            .column()
            .font_size(move || size.get())
            .text_color(move || color.get().into())
            .child(
                rich_text(Rc::from([Span::new("source", SpanStyle::default())])).on_text_metrics(
                    move |text| {
                        observed.set(observed.get() + 1);
                        set_width.set(text.size * 5.0);
                    },
                ),
            )
            .child(text_input(RwSignal::new(String::new())).width(move || px(width.get())))
    });
    harness.frame();
    assert_eq!(calls.get(), 1);
    assert_eq!(node(&mut harness, Role::TextInput).bounds.width(), 70.0);
    set_size.set(22.0);
    harness.frame();
    assert_eq!(calls.get(), 2);
    assert_eq!(node(&mut harness, Role::TextInput).bounds.width(), 110.0);
    set_color.set(BLUE);
    assert!(!harness.frame().layout_ran);
    assert_eq!(calls.get(), 2);
    harness.assert_matches_full_repaint();
}
