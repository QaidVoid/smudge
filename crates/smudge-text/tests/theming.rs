//! Text and editor styling through the default and application sheets.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{IntoElement, TOOLTIP_DELAY};
use smudge_core::geometry::{Color, Corners, Point};
use smudge_core::input::{Key, Modifiers};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Shadow, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    RichText, Span, SpanStyle, TextAreaExt, TextDocument, TextInputExt, TextSystem, TooltipExt,
    default_stylesheet, label, rich_text, text_area, text_area_document, text_input,
};

const PINK: Color = Color::rgb(255, 0, 255);
const BLUE: Color = Color::rgb(0, 0, 255);
const GREEN: Color = Color::rgb(0, 255, 0);

fn parse(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("editor.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

fn pixels(window: &Harness, color: Color) -> usize {
    (0..120)
        .flat_map(|y| (0..320).map(move |x| (x, y)))
        .filter(|&(x, y)| window.pixel(x, y) == Some([color.r, color.g, color.b, color.a]))
        .count()
}

#[test]
fn the_public_default_sheet_selects_each_widget_and_part_without_diagnostics() {
    let sheet = default_stylesheet();
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let selectors: Vec<_> = include_str!("../src/default.css")
        .split_terminator('}')
        .filter_map(|rule| rule.split_once('{'))
        .flat_map(|(selectors, _)| selectors.split(',').map(str::trim))
        .collect();
    for selector in [
        "label",
        "rich-text",
        "rich-text::code",
        "rich-text::link",
        "text-input:invalid",
        "text-area:invalid",
        "text-caret",
        "tooltip",
        "tooltip > label",
    ] {
        assert!(selectors.contains(&selector), "no default for {selector}");
    }

    let mut window = Harness::new(320.0, 120.0, 1.0, move || {
        panel()
            .default_stylesheet(sheet)
            .style_name("text-area")
            .border(2.0)
            .invalid(true)
    });
    window.frame();
    assert!(pixels(&window, Theme::light().color(ColorToken::ERROR)) > 0);
}

#[test]
fn names_target_ordinary_labels_and_both_paragraph_constructors() {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 120.0, 1.0, || {
        panel()
            .column()
            .font_size(24.0)
            .child(label("Label"))
            .child(rich_text(Rc::from([Span::link("Link", || {})])))
            .child(RichText::with_upright_spans(|| {
                (Rc::from([Span::new("Upright", SpanStyle::default())]), None)
            }))
    });
    window.app().add_stylesheet(parse(
        "label { color: #f0f } rich-text { color: #00f } rich-text::link { color: #0f0 }",
    ));
    window.frame();
    for color in [PINK, BLUE, GREEN] {
        assert!(pixels(&window, color) > 0, "missing ink {color:?}");
    }
    window.assert_matches_full_repaint();
}

#[test]
fn replacing_part_rules_repaints_warm_chips_and_link_focus_without_moving_them() {
    TextSystem::bundled_only().install();
    let presses = Rc::new(Cell::new(0));
    let count = presses.clone();
    let mut window = Harness::new(320.0, 120.0, 1.0, move || {
        panel().class("article").child(rich_text(Rc::from([
            Span::new(
                "plain",
                SpanStyle {
                    background: Some(GREEN.into()),
                    ..SpanStyle::default()
                },
            ),
            Span::new(
                "chip",
                SpanStyle {
                    monospace: true,
                    ..SpanStyle::default()
                },
            ),
            Span::link("Guide", move || count.set(count.get() + 1)),
        ])))
    });
    let round = RwSignal::new(false);
    let large = round.clone();
    window.app().bind_stylesheet(move || {
        let (chip, ring) = if large.get() { (8, 6) } else { (0, 0) };
        parse(&format!(
            ".article rich-text::code {{ background: #f0f; border-radius: {chip}px }}
             .article rich-text::link {{ border-color: #00f; border-width: 2px; border-radius: {ring}px }}"
        ))
    });
    window.settle();
    assert_eq!(pixels(&window, BLUE), 0);
    window.press_key(Key::Tab);
    window.settle();
    let focus = window.app().focused_stop().expect("link stop");
    let bounds = window.app().focus_stop_rect(focus.0, focus.1);
    let mut previous = None;
    for (changed, chip, ring) in [(false, 0.0, 0.0), (true, 8.0, 6.0)] {
        if changed {
            round.set(true);
            assert!(!window.frame().layout_ran);
        }
        assert_eq!(window.app().focused_stop(), Some(focus));
        assert_eq!(window.app().focus_stop_rect(focus.0, focus.1), bounds);
        let mut fills = Vec::new();
        let mut rings = Vec::new();
        for item in window.app().frame().list.items() {
            match item {
                DisplayItem::Op(PaintOp::FillRect {
                    brush: smudge_core::brush::Brush::Solid(color),
                    radius,
                    ..
                }) if *color == PINK || *color == GREEN => fills.push((*color, *radius)),
                DisplayItem::Op(PaintOp::StrokeRect {
                    brush: smudge_core::brush::Brush::Solid(color),
                    radius,
                    width,
                    ..
                }) => {
                    rings.push((*color, *radius, *width));
                }
                _ => {}
            }
        }
        assert!(fills.contains(&(GREEN, Corners::all(2.0))));
        assert!(fills.contains(&(PINK, Corners::all(chip))));
        assert_eq!(rings, [(BLUE, Corners::all(ring), 2.0)]);
        let counts = (pixels(&window, PINK), pixels(&window, BLUE));
        assert!(counts.0 > 0 && counts.1 > 0);
        if let Some((plain_chip, square_ring)) = previous {
            assert!(counts.0 < plain_chip && counts.1 < square_ring);
        }
        previous = Some(counts);
        window.assert_matches_full_repaint();
    }
    window.app().add_stylesheet(parse(
        ".article rich-text::link { border-width: 1px 2px 3px 4px }",
    ));
    assert!(!window.frame().layout_ran);
    assert!(window.app().frame().list.items().iter().any(|item| {
        matches!(item, DisplayItem::Op(PaintOp::StrokeSides { widths, brush: smudge_core::brush::Brush::Solid(color), .. })
             if *color == BLUE && [widths.top, widths.right, widths.bottom, widths.left] == [1.0, 2.0, 3.0, 4.0])
    }));
    window.assert_matches_full_repaint();
    window.press_key(Key::Enter);
    assert_eq!(presses.get(), 1);
}

#[test]
fn a_span_background_does_not_round_the_paragraph_clip_or_shadow() {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 120.0, 1.0, || {
        panel().child(
            rich_text(Rc::from([Span::new(
                "Marked",
                SpanStyle {
                    background: Some(GREEN.into()),
                    ..SpanStyle::default()
                },
            )]))
            .clip(true)
            .shadows(Rc::from([Shadow::new(Point::default(), 0.0, BLUE)])),
        )
    });
    window.app().add_stylesheet(parse(
        "rich-text { --radius-small: 7px } rich-text::code { border-radius: 12px }",
    ));
    window.frame();
    let mut shadow = None;
    let mut fill = None;
    for item in window.app().frame().list.items() {
        match item {
            DisplayItem::Op(PaintOp::Shadow { radius, color, .. }) if *color == BLUE => {
                shadow = Some(*radius)
            }
            DisplayItem::Op(PaintOp::FillRect {
                radius,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if *color == GREEN => fill = Some(*radius),
            DisplayItem::PushRoundedClip { .. } => panic!("rounded the paragraph clip"),
            _ => {}
        }
    }
    assert_eq!(shadow, Some(0.0));
    assert_eq!(fill, Some(Corners::all(7.0)));
    window.assert_matches_full_repaint();
}

fn check_editor<E: IntoElement + 'static>(name: &str, build: impl FnOnce() -> E + 'static) {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 120.0, 1.0, build);
    window.app().add_stylesheet(parse(&format!(
        "{name} {{ font-size: 24px; background-color: #f0f }}
         {name}::placeholder {{ color: #00f }}
         {name}::selection {{ background-color: #0f0 }}
         {name} > text-caret {{ background-color: #0f0 }}"
    )));
    window.settle();
    assert!(pixels(&window, PINK) > 100);
    assert!(pixels(&window, BLUE) > 0);
    assert_eq!(pixels(&window, GREEN), 0);
    window.click(Point { x: 1.0, y: 10.0 });
    window.type_text("Writing");
    window.press_key(Key::Home);
    window.settle();
    assert_eq!(pixels(&window, BLUE), 0);
    let caret = pixels(&window, GREEN);
    assert!((1..40).contains(&caret), "visible caret, got {caret}");
    window.advance(Duration::from_millis(540));
    assert_eq!(pixels(&window, GREEN), 0);
    window.press_key_with(
        Key::Character("a".to_owned()),
        Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Default::default()
        },
    );
    window.settle();
    assert!(pixels(&window, GREEN) > 100);
    window.assert_matches_full_repaint();
}

#[test]
fn editor_selectors_style_the_field_placeholder_blinking_caret_and_selection() {
    check_editor("text-input", || {
        text_input(RwSignal::new(String::new())).placeholder("Hint")
    });
    check_editor("text-area", || {
        text_area(RwSignal::new(String::new())).placeholder("Hint")
    });
    check_editor("text-area", || {
        text_area_document(RwSignal::new(TextDocument::from(""))).placeholder("Hint")
    });
}

#[test]
fn invalid_ink_needs_a_border_and_can_be_overridden_in_the_invalid_layer() {
    TextSystem::bundled_only().install();
    let error = Theme::light().color(ColorToken::ERROR);
    let mut window = Harness::new(320.0, 120.0, 1.0, || {
        panel()
            .column()
            .child(
                text_input(RwSignal::new(String::new()))
                    .invalid(true)
                    .height(px(40.0)),
            )
            .child(
                text_area(RwSignal::new(String::new()))
                    .invalid(true)
                    .height(px(40.0)),
            )
    });
    window.frame();
    assert_eq!(pixels(&window, error), 0);
    window
        .app()
        .add_stylesheet(parse("text-input, text-area { border-width: 2px }"));
    window.frame();
    for y in [16, 56] {
        assert_eq!(window.pixel(0, y), Some([error.r, error.g, error.b, 255]));
    }
    window.app().add_stylesheet(parse(
        "text-input:invalid { border-color: #f0f } text-area:invalid { border-color: #00f }",
    ));
    assert!(!window.frame().layout_ran);
    assert_eq!(window.pixel(0, 16), Some([255, 0, 255, 255]));
    assert_eq!(window.pixel(0, 56), Some([0, 0, 255, 255]));
    for role in [Role::TextInput, Role::MultilineTextInput] {
        assert!(
            window
                .app()
                .semantics_nodes()
                .iter()
                .any(|n| n.role == role && n.invalid)
        );
    }
    window.assert_matches_full_repaint();
}

#[test]
fn tooltip_rules_style_the_popup_and_its_label_without_changing_the_description() {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 120.0, 1.0, || {
        panel().child(
            panel()
                .role(Role::Button)
                .width(px(80.0))
                .height(px(24.0))
                .tooltip_text("Hint"),
        )
    });
    window.app().add_stylesheet(parse(
        "tooltip { background: #f0f } tooltip > label { color: #00f; font-size: 24px }",
    ));
    window.frame();
    assert_eq!(pixels(&window, PINK), 0);
    window.move_to(Point { x: 10.0, y: 10.0 });
    window.advance(TOOLTIP_DELAY + Duration::from_millis(10));
    window.settle();
    assert!(pixels(&window, PINK) > 0);
    assert!(pixels(&window, BLUE) > 0);
    let nodes = window.app().semantics_nodes();
    assert!(nodes.iter().any(|n| n.role == Role::Tooltip));
    assert!(
        nodes
            .iter()
            .any(|n| n.description.as_deref() == Some("Hint"))
    );
    window.assert_matches_full_repaint();
}
