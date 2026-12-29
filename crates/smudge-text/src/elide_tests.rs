//! Texts without their start or their middle against the longest cut that fits,
//! found by trying every one.

use smudge_core::style::WritingDirection::{self, LeftToRight as Ltr, RightToLeft as Rtl};
use smudge_core::widget::{AvailableSpace, MeasureInput, Widget};

use super::{Truncate, elided};
use crate::label::Label;
use crate::layout::TextLayout;
use crate::style::TextStyle;
use crate::system::TextSystem;

fn hebrew() -> TextStyle {
    let mut system = TextSystem::bundled_only();
    let font = include_bytes!("../../smudge-test/assets/fonts/SmudgeHebrewTest-Regular.ttf");
    let names = system
        .register_font(font.as_slice())
        .expect("the Hebrew fixture registers");
    system
        .prefer_family(crate::GenericFamily::SansSerif, &names[0])
        .expect("the registered family can be selected");
    system.install();
    TextStyle {
        family: crate::GenericFamily::SansSerif.into(),
        ..TextStyle::default()
    }
}

fn plain() -> TextStyle {
    TextSystem::bundled_only().install();
    TextStyle::default()
}

fn lay_out(text: &str, style: &TextStyle, direction: WritingDirection) -> TextLayout {
    TextLayout::new_directed(text, style, None, direction)
}

fn glyphs(layout: &TextLayout) -> Vec<(u32, f32)> {
    let runs = layout.paint_runs();
    let glyphs = runs.iter().flat_map(|run| &run.glyphs);
    glyphs.map(|glyph| (glyph.id, glyph.x)).collect()
}

/// Checks the text that `parts` make, which no cut may divide any further.
fn check(parts: &[&str], style: &TextStyle, direction: WritingDirection) {
    let text = parts.concat();
    let whole = lay_out(&text, style, direction).size().width;
    for truncate in [Truncate::Start, Truncate::Middle] {
        for step in 1..24 {
            let width = whole * step as f32 / 24.0;
            let cuts = (0..parts.len()).rev().map(|kept| {
                let (head, tail) = match truncate {
                    Truncate::Start => (0, kept),
                    _ => (kept.div_ceil(2), kept / 2),
                };
                let (start, end) = (parts[..head].concat(), parts[parts.len() - tail..].concat());
                let text = format!("{}\u{2026}{}", start.trim_end(), end.trim_start());
                let layout = lay_out(&text, style, direction);
                (kept, text, layout)
            });
            let mut fitting =
                cuts.filter(|(kept, _, layout)| *kept == 0 || layout.size().width <= width);
            let (_, text, expected) = fitting.next().expect("the ellipsis alone stands");
            let shown = elided(&parts.concat(), style, direction, Some(width), truncate);
            assert_eq!(
                glyphs(&shown),
                glyphs(&expected),
                "{truncate:?} at {width} of {whole} shows {text}"
            );
        }
    }
}

fn each(text: &str) -> Vec<&str> {
    text.split("").filter(|part| !part.is_empty()).collect()
}

#[test]
fn the_longest_cut_that_fits_shows_from_left_to_right() {
    check(&each("/home/ada/old projects/notes.md"), &plain(), Ltr);
}

#[test]
fn the_longest_cut_that_fits_shows_from_right_to_left() {
    let style = hebrew();
    check(&each("שלום אבג עוד אחר"), &style, Rtl);
    check(&each("שלום אבג עוד אחר"), &style, Ltr);
    check(&each("ABC DEF GHI"), &style, Rtl);
}

#[test]
fn a_cut_keeps_a_letter_and_its_marks_together() {
    let parts = [
        "a",
        "e\u{301}",
        "o\u{308}\u{304}",
        "n\u{303}",
        "u",
        "e\u{301}",
        "i\u{308}",
        "a\u{30a}",
    ];
    check(&parts, &plain(), Ltr);
}

#[test]
fn a_text_that_begins_left_to_right_goes_on_so_after_its_start_is_gone() {
    let style = hebrew();
    let shown = elided("ABCDEF שלום", &style, Ltr, Some(60.0), Truncate::Start);
    assert!(!shown.layout.is_rtl());
    let first = glyphs(&shown)[0];
    assert_eq!(first, glyphs(&lay_out("\u{2026}", &style, Ltr))[0]);
}

#[test]
fn a_line_break_shows_as_a_space() {
    let style = plain();
    for text in ["one\ntwo", "one\r\ntwo", "one\u{2028}two"] {
        let shown = elided(text, &style, Ltr, Some(500.0), Truncate::Middle);
        assert_eq!(glyphs(&shown), glyphs(&lay_out("one two", &style, Ltr)));
    }
}

fn measured(label: &mut Label, width: f32) -> (f32, f32) {
    let input = MeasureInput {
        known_width: None,
        known_height: None,
        available_width: AvailableSpace::Definite(width),
        available_height: AvailableSpace::MaxContent,
        scale: 1.0,
    };
    let size = label.measure(input).expect("a label has a size");
    (size.width, size.height)
}

#[test]
fn a_truncated_label_takes_one_line_within_its_width_and_keeps_its_value() {
    plain();
    let text = "7f3c91d2 e8a04b56 11c0aa7e";
    let mut whole = Label::new(text.to_owned());
    let (all, line) = measured(&mut whole, 1000.0);
    for truncate in [Truncate::Start, Truncate::Middle, Truncate::End] {
        let mut label = Label::new(text.to_owned());
        crate::label::set_truncate(&mut label, truncate);
        assert_eq!(measured(&mut label, 1000.0), (all, line));
        let (width, height) = measured(&mut label, 100.0);
        assert!(width > 60.0 && width <= 100.0, "{truncate:?}: {width}");
        assert_eq!(height, line);
        let said = label.semantics().expect("a label is read");
        assert_eq!(said.value.as_deref(), Some(text));
        assert_eq!(measured(&mut label, 1000.0), (all, line));
        assert_eq!(label.semantics(), whole.semantics());
    }
}
