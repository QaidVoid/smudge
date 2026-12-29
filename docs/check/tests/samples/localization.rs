//! Mirrors docs/guide/localization.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_imports)]

use smudge::locale::{DateStyle, messages};
use smudge::prelude::*;
use smudge::widgets::Date;

messages! {
    /// The texts of the app.
    mod texts {
        languages:
            EN = include_str!("locales/en.ftl"),
            DE = include_str!("locales/de.ftl"),
            DE_CH;

        /// Greets the person.
        greeting(name);
        /// Counts the photos of an album.
        photos(count);
        /// Says when a photo was taken.
        taken(date);
        /// Says what a print costs.
        price(amount);
        /// Marks an ad.
        ad();
    }
}

fn album(count: RwSignal<u32>, day: Date) -> Element<Panel> {
    column()
        .child(label(|| texts::greeting("Ada")))
        .child(label(move || texts::photos(count.get())))
        .child(label(move || texts::taken(texts::formats().date(day, DateStyle::Long))))
        .child(label(|| texts::price(texts::formats().currency(0.29, "EUR"))))
}

fn main() -> Result<(), PlatformError> {
    let day = Date::new(2026, 3, 9).expect("a date");
    run_with(
        WindowOptions::new("Album", Size::new(420.0, 240.0)).languages(texts::LANGUAGES),
        move || album(RwSignal::new(3), day),
        |app| app.set_widget_texts(texts::widget_text),
    )
}

#[test]
fn a_label_has_the_text_of_the_first_language() {
    assert_eq!(texts::photos(1200), "1,200 photos");
}

#[test]
fn numbers_dates_and_times() {
    use smudge::locale::{DateStyle, Formats, Number, Unit, languages};
    use smudge::widgets::{Date, Time};

    let formats = Formats::from(&languages::FR);
    let date = Date::new(2026, 3, 9).expect("a date");
    let time = Time::new(15, 5).expect("a time");

    assert_eq!(formats.number(1234.5), "1\u{202f}234,5");
    assert_eq!(formats.number(Number::from(2).decimals(2)), "2,00");
    assert_eq!(formats.percent(0.07), "7\u{a0}%");
    assert_eq!(formats.currency(9.5, "EUR"), "9,50\u{a0}€");
    assert_eq!(formats.date(date, DateStyle::Full), "lundi 9 mars 2026");
    assert_eq!(formats.time(time), "15:05");
    assert_eq!(formats.date_time(date, time, DateStyle::Long), "9 mars 2026 à 15:05");
    assert_eq!(formats.relative(-3, Unit::Day), "il y a 3 jours");
    assert_eq!(formats.relative_seconds(7200), "dans 2 heures");
}

fn calendars_and_fields() {
    use smudge::prelude::*;
    use smudge::widgets::{CalendarExt, date_field};

    let day = RwSignal::new(None);
    let field = date_field(day).locale(|| texts::formats().calendar());
}

fn number_fields_and_charts() {
    use smudge::prelude::*;

    use smudge::widgets::chart::{ChartExt, ChartKind, Series, chart};
    use smudge::widgets::{NumberExt, number_field};

    let price = RwSignal::new(1249.5);
    let field = number_field("Price", price, 0.0..=1e6, 0.01).locale(|| texts::formats().numbers());
    let shares = chart(|| vec![Series::new("Print", [120.5]), Series::new("Post", [40.0])])
        .kind(ChartKind::Pie)
        .locale(|| texts::formats().numbers());
}

fn a_menu_for_the_language() -> Result<(), smudge::prelude::PlatformError> {
    use smudge::prelude::*;

    let chosen = RwSignal::new(None::<String>);
    let (menu, shown) = (chosen.clone(), chosen);

    run_with(
        WindowOptions::new("Album", Size::new(420.0, 240.0)).languages(texts::LANGUAGES),
        move || {
            let (german, system) = (menu.clone(), menu.clone());
            row()
                .child(button("Deutsch").on_press(move || german.set(Some("de".into()))))
                .child(button("System").on_press(move || system.set(None)))
        },
        move |app| app.bind_language(move || shown.get()),
    )
}

fn the_word_on_an_ad() {
    use smudge_ads::{NativeAdLayout, native_ad, native_ad_view};

    let unit = "ca-app-pub-3940256099942544/2247696110";
    let ad = native_ad(unit, NativeAdLayout::Card).label(texts::ad());
    let view = native_ad_view(&ad);
}
