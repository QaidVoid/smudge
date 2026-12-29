//! A change of the language, seen through a whole app.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Direction, WritingDirection, px};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::Locale;
use smudge_locale::{DateStyle, messages};
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::chart::{Axis, ChartExt, LiveSeries, Series, chart, live_line};
use smudge_widgets::{
    CalendarExt, Date, Time, column, command_palette, date_field, row, split, time_field,
};

messages! {
    mod texts {
        languages:
            EN = "\
title = Settings
brand = Smudge
files = { $count ->
    [one] One file
   *[other] { $count } files
}
smudge-resize = Resize
",
            DE = "\
title = Einstellungen
brand = Smudge
files = { $count ->
    [one] Eine Datei
   *[other] { $count } Dateien
}
smudge-resize = Größe ändern
smudge-search = Suchen
smudge-live-chart = Laufendes Diagramm
",
            AR = "\
title = الإعدادات
brand = Smudge
files = { $count ->
    [zero] لا ملفات
    [one] ملف واحد
    [two] ملفان
    [few] { $count } ملفات
    [many] { $count } ملفًا
   *[other] { $count } ملف
}
",
            DE_CH;

        title();
        brand();
        files(count);
    }
}

fn reads(languages: &[&str]) -> Locale {
    let mut locale = Locale::default();
    locale.languages = languages.iter().map(|&tag| tag.into()).collect();
    locale
}

fn values(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    let labels = nodes.into_iter().filter(|node| node.role == Role::Label);
    labels
        .filter_map(|node| node.value.or(node.label))
        .collect()
}

fn named(harness: &mut Harness, name: &str) -> Option<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    let mut nodes = nodes.into_iter();
    nodes.find(|node| node.label.as_deref() == Some(name))
}

/// An app of a person who reads `person`, whose own choice is in the signal.
fn app<E: smudge_core::element::IntoElement>(
    person: &[&str],
    view: impl FnMut() -> E + 'static,
) -> (Harness, RwSignal<Option<String>>) {
    TextSystem::bundled_only().install();
    let locale = reads(person);
    let mut harness = Harness::prepared(
        600.0,
        400.0,
        1.0,
        move |app| {
            app.set_languages(texts::LANGUAGES);
            app.set_system_locale(locale);
        },
        view,
    );
    let chosen = RwSignal::new(None::<String>);
    let choice = chosen.clone();
    harness.app().configure(|app| {
        app.set_widget_texts(texts::widget_text);
        app.bind_language(move || choice.get());
    });
    harness.settle();
    (harness, chosen)
}

/// Runs one frame and returns how many sizes it asked the labels for.
fn measured(harness: &mut Harness) -> u32 {
    harness.frame();
    let stats = harness.app().stats();
    stats.measure_queries - stats.layout_cache_hits
}

#[test]
fn a_switch_lays_out_only_the_labels_with_another_text() {
    let runs = Rc::new([Cell::new(0), Cell::new(0), Cell::new(0)]);
    let (counted, other) = (Rc::clone(&runs), RwSignal::new("Some text"));
    let written = other.clone();
    let (mut harness, chosen) = app(&["en"], move || {
        let label_of = |at: usize, text: fn() -> String| {
            let runs = Rc::clone(&counted);
            label(move || {
                runs[at].set(runs[at].get() + 1);
                text()
            })
        };
        column()
            .child(label_of(0, texts::title))
            .child(label_of(1, texts::brand))
            .child(label_of(2, || String::from("Always the same")))
            .child(label({
                let written = written.clone();
                move || written.get().to_owned()
            }))
            .children((0..40).map(|at| label(format!("Row {at}"))))
    });
    other.set("Another text");
    let one = measured(&mut harness);
    let before = runs.each_ref().map(Cell::get);

    chosen.set(Some("de".into()));
    let first = measured(&mut harness);
    assert_eq!(values(&mut harness)[..2], ["Einstellungen", "Smudge"]);
    assert_eq!(first, one, "as many as for any label with another text");
    let after = runs.each_ref().map(Cell::get);
    assert_eq!(after, [before[0] + 1, before[1] + 1, before[2]]);

    chosen.set(Some("de-CH".into()));
    assert_eq!(
        measured(&mut harness),
        0,
        "the texts are the same in Swiss German"
    );

    chosen.set(None);
    assert_eq!(measured(&mut harness), first);
    assert_eq!(values(&mut harness)[0], "Settings");
    assert!(!harness.app().needs_frame(), "one frame is enough");
}

#[test]
fn the_choice_of_the_app_goes_before_the_languages_of_the_person() {
    let (mut harness, chosen) = app(&["de-AT", "en"], || label(texts::title));
    assert_eq!(values(&mut harness), ["Einstellungen"]);
    chosen.set(Some("ar".into()));
    harness.settle();
    assert_eq!(
        harness.app().writing_direction(),
        WritingDirection::RightToLeft
    );
    assert_eq!(values(&mut harness), ["الإعدادات"]);

    harness.app().set_system_locale(reads(&["en"]));
    harness.settle();
    assert_eq!(values(&mut harness), ["الإعدادات"], "the choice stays");

    chosen.set(Some("tlh-!!".into()));
    harness.settle();
    assert_eq!(values(&mut harness), ["Settings"], "nothing fits the tag");
    assert_eq!(
        harness.app().writing_direction(),
        WritingDirection::LeftToRight
    );
}

#[test]
fn a_direction_of_the_app_stays_when_it_chooses_a_language() {
    let (mut harness, chosen) = app(&["en"], || label(texts::title));
    harness
        .app()
        .set_writing_direction(WritingDirection::LeftToRight);
    chosen.set(Some("ar".into()));
    harness.settle();
    assert_eq!(values(&mut harness), ["الإعدادات"]);
    assert_eq!(
        harness.app().writing_direction(),
        WritingDirection::LeftToRight
    );
}

#[test]
fn plurals_and_numbers_change_with_the_language() {
    let count = RwSignal::new(1234);
    let shown = count.clone();
    let (mut harness, chosen) = app(&["en"], move || {
        let shown = shown.clone();
        label(move || texts::files(shown.get()))
    });
    let mut read = |language: &str, number: i32| {
        chosen.set(Some(language.into()));
        count.set(number);
        harness.settle();
        values(&mut harness).remove(0)
    };
    assert_eq!(read("en", 1234), "1,234 files");
    assert_eq!(read("de", 1234), "1.234 Dateien");
    assert_eq!(read("de-CH", 1234), "1'234 Dateien");
    let arabic = [
        (0, "لا ملفات"),
        (1, "ملف واحد"),
        (2, "ملفان"),
        (3, "3 ملفات"),
        (11, "11 ملفًا"),
        (100, "100 ملف"),
    ];
    for (number, expected) in arabic {
        assert_eq!(read("ar", number), expected);
    }
}

#[test]
fn the_formats_follow_the_region_of_the_person_within_the_language() {
    let day = Date::new(2026, 3, 9).expect("a date");
    let (mut harness, _chosen) = app(&["de"], move || {
        column()
            .child(label(|| texts::formats().number(1234.5)))
            .child(label(move || texts::formats().date(day, DateStyle::Long)))
    });
    assert_eq!(values(&mut harness), ["1.234,5", "9. März 2026"]);
    let mut locale = reads(&["de"]);
    locale.formats = Some("de_CH".into());
    harness.app().set_system_locale(locale);
    harness.settle();
    assert_eq!(values(&mut harness), ["1'234.5", "9. März 2026"]);
}

#[test]
fn the_texts_of_the_widgets_follow_the_language_and_stay_english_without_one() {
    let query = RwSignal::new(String::new());
    let (mut harness, chosen) = app(&["en"], move || {
        column()
            .child(
                split(Direction::Row, row(), row())
                    .width(px(300.0))
                    .height(px(100.0)),
            )
            .child(command_palette(query.clone(), || Rc::from([])))
            .child(live_line(&LiveSeries::new(4)).height(px(40.0)))
    });
    for name in ["Resize", "Live chart", "Search"] {
        assert!(named(&mut harness, name).is_some(), "{name}");
    }
    chosen.set(Some("de".into()));
    harness.settle();
    for name in ["Größe ändern", "Laufendes Diagramm", "Suchen"] {
        assert!(named(&mut harness, name).is_some(), "{name}");
    }
    chosen.set(Some("ar".into()));
    harness.settle();
    assert!(named(&mut harness, WidgetText::RESIZE.english()).is_some());
}

#[test]
fn date_and_time_fields_are_written_and_read_in_the_language() {
    let date = RwSignal::new(Date::new(2026, 3, 9));
    let time = RwSignal::new(Time::new(15, 5));
    let (day, hour) = (date.clone(), time.clone());
    let (mut harness, chosen) = app(&["en"], move || {
        column()
            .child(
                date_field(day.clone())
                    .locale(|| texts::formats().calendar())
                    .class("day"),
            )
            .child(
                time_field(hour.clone())
                    .locale(|| texts::formats().calendar())
                    .class("hour"),
            )
    });
    let fields = |harness: &mut Harness| -> Vec<String> {
        let nodes = harness.app().semantics_nodes();
        let fields = nodes.into_iter().filter(|node| node.role == Role::ComboBox);
        fields.filter_map(|node| node.value).collect()
    };
    assert_eq!(fields(&mut harness), ["03/09/2026", "3:05\u{202f}PM"]);
    chosen.set(Some("de".into()));
    harness.settle();
    assert_eq!(fields(&mut harness), ["09.03.2026", "15:05"]);
    assert_eq!(
        date.get(),
        Date::new(2026, 3, 9),
        "a switch writes no value"
    );
    assert_eq!(time.get(), Time::new(15, 5));
}

#[test]
fn the_marks_around_a_value_do_not_show() {
    let picture = |text: &'static str| {
        let (harness, _) = app(&["en"], move || label(text));
        harness.png()
    };
    let marked = picture("Hello, \u{2068}Ada\u{2069}, 12 files!");
    assert!(marked == picture("Hello, Ada, 12 files!"));
    assert!(marked != picture("Hello, Ada, 13 files!"));
}

#[test]
fn a_number_keeps_its_order_and_its_place_in_a_text_from_the_right() {
    let (mut harness, _) = app(&["ar"], || label(|| texts::files(1234)));
    assert_eq!(
        harness.app().writing_direction(),
        WritingDirection::RightToLeft
    );
    assert_eq!(values(&mut harness), ["1,234 ملفًا"]);
}

mod german_first {
    smudge_locale::messages! {
        pub mod texts {
            languages: DE = "smudge-resize = Größe ändern", AR = "";
        }
    }
}

#[test]
fn a_widget_takes_no_text_of_an_unrelated_language() {
    use german_first::texts;
    let (mut harness, chosen) = app(&["de"], || split(Direction::Row, row(), row()));
    harness.app().configure(|app| {
        app.set_languages(texts::LANGUAGES);
        app.set_widget_texts(texts::widget_text);
    });
    harness.settle();
    assert!(named(&mut harness, "Größe ändern").is_some());
    chosen.set(Some("ar".into()));
    harness.settle();
    assert!(named(&mut harness, "Resize").is_some());
}

#[test]
fn the_numbers_at_the_axis_of_a_chart_follow_the_language() {
    let view = || {
        chart(|| vec![Series::new("Sales", [1200.0, 4800.0])])
            .y_axis(Axis::new().format(|value| texts::formats().number(value)))
    };
    let (mut harness, chosen) = app(&["en"], view);
    let english = harness.png();
    chosen.set(Some("de".into()));
    harness.settle();
    let (german, _) = app(&["de"], view);
    assert!(harness.png() == german.png());
    assert!(harness.png() != english);
}
