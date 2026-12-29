//! Fields and charts that write and read numbers in the language of the app.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::IntoElement;
use smudge_core::input::{ImePurpose, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::px;
use smudge_locale::messages;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::chart::{ChartExt, ChartKind, LiveSeries, Series, chart, live_line};
use smudge_widgets::{NumberExt, checkbox, column, number_field};

messages! {
    mod texts {
        languages: EN, DE, DE_CH, FR, HI, AR_EG;
    }
}

fn command() -> Modifiers {
    Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

struct Page {
    harness: Harness,
    value: RwSignal<f64>,
    language: RwSignal<Option<String>>,
}

fn page<E: IntoElement>(
    tag: &str,
    view: impl FnMut() -> E + 'static,
) -> (Harness, RwSignal<Option<String>>) {
    TextSystem::bundled_only().install();
    let language = RwSignal::new(Some(tag.to_owned()));
    let shown = language.clone();
    let mut harness = Harness::prepared(
        400.0,
        400.0,
        1.0,
        |app| app.set_languages(texts::LANGUAGES),
        view,
    );
    harness
        .app()
        .configure(|app| app.bind_language(move || shown.get()));
    harness.settle();
    (harness, language)
}

/// Shows a field for `number` in steps of `step`, with another control below.
fn field(tag: &str, number: f64, step: f64) -> Page {
    let value = RwSignal::new(number);
    let bound = value.clone();
    let (harness, language) = page(tag, move || {
        column()
            .width(px(200.0))
            .child(
                number_field("Price", bound.clone(), -1e9..=1e9, step)
                    .locale(|| texts::formats().numbers()),
            )
            .child(checkbox("Other", RwSignal::new(false)))
    });
    Page {
        harness,
        value,
        language,
    }
}

impl Page {
    fn node(&mut self) -> SemanticsNode {
        let nodes = self.harness.app().semantics_nodes();
        let mut nodes = nodes.into_iter();
        nodes
            .find(|node| node.role == Role::SpinButton)
            .expect("the field")
    }

    fn text(&mut self) -> String {
        self.node().value.expect("the text")
    }

    fn enter(&mut self) {
        while self.harness.app().ime_purpose() != ImePurpose::Number {
            self.harness.press_key(Key::Tab);
        }
        self.harness.settle();
    }

    fn leave(&mut self) {
        self.harness.press_key(Key::Tab);
        self.harness.settle();
    }

    fn select_all(&mut self) {
        self.harness
            .press_key_with(Key::Character("a".into()), command());
    }

    fn retype(&mut self, text: &str) {
        self.select_all();
        self.harness.type_text(text);
        self.harness.settle();
    }
}

#[test]
fn a_field_reads_what_is_typed_and_shows_it_in_the_language() {
    for (tag, start, typed, number, shown) in [
        ("en", "1,234.50", "2,345.5", 2345.5, "2,345.50"),
        ("en", "1,234.50", "2,5", 1234.5, "1,234.50"),
        ("de", "1.234,50", "1.234", 1234.0, "1.234,00"),
        ("de", "1.234,50", "1.5", 1.5, "1,50"),
        ("de", "1.234,50", "-12345,678", -12345.68, "-12.345,68"),
        ("de-CH", "1'234.50", "12\u{2019}345.5", 12345.5, "12'345.50"),
        (
            "fr",
            "1\u{202f}234,50",
            "12 345,5",
            12345.5,
            "12\u{202f}345,50",
        ),
        ("fr", "1\u{202f}234,50", "1.25", 1.25, "1,25"),
        ("hi", "1,234.50", "1234567.5", 1_234_567.5, "12,34,567.50"),
        ("ar-EG", "١٬٢٣٤٫٥٠", "٢٥٫٥", 25.5, "٢٥٫٥٠"),
        ("ar-EG", "١٬٢٣٤٫٥٠", "-2500.5", -2500.5, "\u{61c}-٢٬٥٠٠٫٥٠"),
    ] {
        let mut page = field(tag, 1234.5, 0.01);
        assert_eq!(page.text(), start, "{tag}");
        page.enter();
        page.retype(typed);
        assert_eq!(page.value.get(), 1234.5, "typing alone commits nothing");
        page.leave();
        assert_eq!(
            (page.value.get(), &*page.text()),
            (number, shown),
            "{tag}: {typed}"
        );
    }
}

#[test]
fn a_paste_is_read_by_the_same_rule() {
    for (tag, pasted, number) in [
        ("en", "1,234.5", 1234.5),
        ("de", "1.234", 1234.0),
        ("de", "1.234,5", 1234.5),
        ("de-CH", "1'234.5", 1234.5),
        ("fr", "1\u{a0}234,5", 1234.5),
        ("hi", "1,23,456", 123_456.0),
        ("ar-EG", "١٬٢٣٤٫٥", 1234.5),
    ] {
        let mut page = field(tag, 7.0, 0.5);
        page.enter();
        page.select_all();
        let mut clipboard = MemoryClipboard::default();
        clipboard.set(pasted.into());
        page.harness.app().set_clipboard(Box::new(clipboard));
        page.harness
            .press_key_with(Key::Character("v".into()), command());
        page.leave();
        assert_eq!(page.value.get(), number, "{tag}: {pasted}");
    }
}

#[test]
fn the_groups_part_only_while_the_field_has_no_focus() {
    let mut page = field("de", 1234.0, 1.0);
    assert_eq!(page.text(), "1.234");
    page.enter();
    assert_eq!(page.text(), "1234");
    page.harness.type_text("5");
    page.leave();
    assert_eq!((page.value.get(), &*page.text()), (12345.0, "12.345"));

    page.enter();
    page.harness.press_key(Key::Backspace);
    page.harness.press_key(Key::Enter);
    page.harness.settle();
    assert_eq!((page.value.get(), &*page.text()), (1234.0, "1234"));
}

#[test]
fn a_press_puts_the_caret_beside_the_digit_it_hit() {
    let mut page = field("de", 1_234_567.0, 1.0);
    let node = page.node().bounds;
    page.harness.click(smudge_core::geometry::Point {
        x: node.x0 + 1.0,
        y: (node.y0 + node.y1) / 2.0,
    });
    page.harness.settle();
    page.harness.type_text("9");
    page.leave();
    assert_eq!(page.text(), "91.234.567");
}

#[test]
fn steps_and_limits_are_the_same_in_every_language() {
    for (tag, up, away) in [
        ("en", "1000.0", "1,000.0"),
        ("de", "1000,0", "1.000,0"),
        ("de-CH", "1000.0", "1'000.0"),
        ("fr", "1000,0", "1\u{202f}000,0"),
        ("hi", "1000.0", "1,000.0"),
        ("ar-EG", "١٠٠٠٫٠", "١٬٠٠٠٫٠"),
    ] {
        let mut page = field(tag, 999.5, 0.5);
        page.enter();
        page.harness.press_key(Key::ArrowUp);
        page.harness.settle();
        assert_eq!((page.value.get(), &*page.text()), (1000.0, up), "{tag}");
        page.leave();
        assert_eq!(page.text(), away, "{tag}");
        page.enter();
        page.retype("9999999999999");
        page.leave();
        assert_eq!(page.value.get(), 1e9, "{tag}");
    }
}

#[test]
fn a_switch_of_the_language_keeps_what_is_being_typed() {
    let mut page = field("de", 1234.5, 0.5);
    page.language.set(Some("en".into()));
    page.harness.settle();
    assert_eq!(page.text(), "1,234.5");

    page.enter();
    page.retype("2.5");
    page.language.set(Some("de".into()));
    page.harness.settle();
    assert_eq!(page.text(), "2,5");
    assert_eq!(page.value.get(), 1234.5, "a switch commits nothing");
    page.language.set(Some("ar-EG".into()));
    page.harness.settle();
    assert_eq!(page.text(), "٢٫٥");
    page.leave();
    assert_eq!((page.value.get(), &*page.text()), (2.5, "٢٫٥"));

    page.enter();
    page.retype("x");
    page.language.set(Some("fr".into()));
    page.harness.settle();
    assert_eq!(page.text(), "x");
    page.leave();
    assert_eq!((page.value.get(), &*page.text()), (2.5, "2,5"));
}

#[test]
fn a_number_from_outside_shows_in_the_language_also_with_the_focus() {
    let mut page = field("de", 1.5, 0.5);
    page.enter();
    page.value.set(4321.5);
    page.harness.settle();
    assert_eq!(page.text(), "4321,5");
    page.leave();
    assert_eq!(page.text(), "4.321,5");
}

fn told(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    let texts = nodes.into_iter().flat_map(|node| [node.label, node.value]);
    texts.flatten().collect()
}

#[test]
fn a_chart_writes_shares_and_plain_numbers_in_the_language() {
    let pie = || {
        chart(|| vec![Series::new("A", [2500.5]), Series::new("B", [7501.5])])
            .kind(ChartKind::Pie)
            .locale(|| texts::formats().numbers())
    };
    let (mut harness, language) = page("en", pie);
    for (tag, share, value) in [
        ("en", "25%", "2,500.5"),
        ("de", "25\u{a0}%", "2.500,5"),
        ("hi", "25%", "2,500.5"),
        ("ar-EG", "٢٥٪\u{61c}", "٢٬٥٠٠٫٥"),
    ] {
        language.set(Some(tag.into()));
        harness.settle();
        let told = told(&mut harness);
        for text in [share, value] {
            assert!(
                told.iter().any(|told| told == text),
                "{tag}: {text} in {told:?}"
            );
        }
    }
}

#[test]
fn the_axes_of_a_chart_follow_the_language_and_years_have_no_marks() {
    let line = || {
        let points = [(2024.0, 1000.5), (2025.0, 9000.5)];
        chart(move || vec![Series::points("Sales", points)]).locale(|| texts::formats().numbers())
    };
    let (mut harness, language) = page("en", line);
    let english = harness.png();
    language.set(Some("de".into()));
    harness.settle();
    let (german, _) = page("de", line);
    assert!(harness.png() == german.png());
    assert!(harness.png() != english);
    let told = told(&mut harness);
    for text in ["2024", "1.000,5"] {
        assert!(told.iter().any(|told| told == text), "{text} in {told:?}");
    }
}

#[test]
fn the_value_of_a_live_chart_follows_the_language() {
    let series = LiveSeries::new(4);
    series.extend(&[1234.5]);
    let (mut harness, language) = page("en", move || {
        live_line(&series)
            .locale(|| texts::formats().numbers())
            .height(px(40.0))
    });
    assert!(told(&mut harness).contains(&"1,234.5".to_owned()));
    harness.app().take_a11y_changes();
    language.set(Some("de".into()));
    harness.settle();
    assert!(!harness.app().take_a11y_changes().changed.is_empty());
    assert!(told(&mut harness).contains(&"1.234,5".to_owned()));
}
