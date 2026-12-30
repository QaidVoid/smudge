//! The width that a stylesheet gives the caret, and the text around it.

use smudge_core::geometry::{Color, Point};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{TextAlign, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, text_area, text_input};

const GREEN: Option<[u8; 4]> = Some([0, 255, 0, 255]);

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("caret.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

/// Opens a field of 100 by 40 pixels with `text` and a green caret at the
/// start of the text.
fn field(css: &str, text: &str, direction: WritingDirection, align: TextAlign) -> Harness {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(text.to_owned());
    let mut window = Harness::new(100.0, 40.0, 1.0, move || {
        panel()
            .background(Color::WHITE)
            .writing_direction(direction)
            .child(
                text_input(value)
                    .width(px(100.0))
                    .height(px(40.0))
                    .padding(px(0.0))
                    .border(0.0)
                    .text_align(align),
            )
    });
    window.app().add_stylesheet(sheet(&format!(
        "text-input {{ color: white; background: white; }}
        text-caret {{ background: #00ff00; }} {css}"
    )));
    window.frame();
    window.click(Point { x: 50.0, y: 20.0 });
    window.press_key(Key::Home);
    window.settle();
    window
}

/// Where the caret starts and ends across the field.
fn caret(window: &Harness) -> Option<[u32; 2]> {
    let mut columns = (0..100).filter(|&x| window.pixel(x, 20) == GREEN);
    let first = columns.next()?;
    Some([first, columns.next_back().unwrap_or(first) + 1])
}

#[test]
fn a_caret_is_as_wide_as_its_rule_and_stays_in_the_field() {
    use WritingDirection::{LeftToRight, RightToLeft};

    let long = "a line much longer than the field that shows it";
    let wide = "text-caret { width: 8px; }";
    let mut window = field("", long, LeftToRight, TextAlign::Start);
    assert_eq!(caret(&window), Some([0, 1]));
    window.app().add_stylesheet(sheet(wide));
    window.settle();
    assert_eq!(caret(&window), Some([0, 8]), "a sheet that comes later");
    window.press_key(Key::End);
    window.settle();
    assert_eq!(caret(&window), Some([92, 100]), "the text scrolls for it");
    window.assert_matches_full_repaint();

    let window = field(wide, "", RightToLeft, TextAlign::Start);
    assert_eq!(caret(&window), Some([92, 100]), "before the text");
    let window = field(wide, "", LeftToRight, TextAlign::End);
    assert_eq!(caret(&window), Some([92, 100]), "room after the text");
}

#[test]
fn a_desktop_theme_widens_the_caret_with_a_minimum() {
    let mut window = field("", "", WritingDirection::LeftToRight, TextAlign::Start);
    let theme = sheet("text-caret { min-width: 3px; }");
    window.app().set_desktop_stylesheets(vec![theme]);
    window.settle();
    assert_eq!(caret(&window), Some([0, 3]));
}

#[test]
fn a_width_that_is_no_length_leaves_the_caret_at_one_pixel() {
    for width in ["initial", "auto", "5%"] {
        let css = format!("text-caret {{ width: {width}; }}");
        let window = field(&css, "", WritingDirection::LeftToRight, TextAlign::Start);
        assert_eq!(caret(&window), Some([0, 1]), "{width}");
    }
}

#[test]
fn typing_goes_on_without_a_caret_and_under_a_huge_one() {
    for (rule, expected) in [
        ("width: 0;", None),
        ("width: 9000px;", Some([0, 50])),
        ("width: 9000px; max-width: 4px;", Some([0, 4])),
    ] {
        TextSystem::bundled_only().install();
        let value = RwSignal::new(String::new());
        let bound = value.clone();
        let mut window = Harness::new(100.0, 40.0, 1.0, move || {
            text_area(bound)
                .width(px(100.0))
                .height(px(40.0))
                .padding(px(0.0))
                .border(0.0)
        });
        window.app().add_stylesheet(sheet(&format!(
            "text-area {{ font-size: 24px; }}
            text-caret {{ background: #00ff00; {rule} }}"
        )));
        window.frame();
        window.click(Point { x: 50.0, y: 20.0 });
        window.settle();
        assert_eq!(caret(&window), expected, "{rule}");
        window.type_text("one two three");
        window.settle();
        assert_eq!(value.get(), "one two three");
        window.assert_matches_full_repaint();
    }
}
