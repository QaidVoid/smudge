use proptest::prelude::*;

use super::*;
use crate::languages::{self as l, AR, AR_EG, DE, DE_CH, EN, EN_GB, ES, FI, HE, HI, JA, RU};

fn formats(language: &'static Language) -> Formats {
    Formats::from(language)
}

fn date(year: i32, month: u32, day: u32) -> Date {
    Date::new(year, month, day).expect("a date")
}

fn time(hour: u32, minute: u32) -> Time {
    Time::new(hour, minute).expect("a time")
}

#[test]
fn numbers_have_the_separators_of_the_language() {
    let shown = |language| formats(language).number(1234567.891);
    assert_eq!(shown(&EN), "1,234,567.891");
    assert_eq!(shown(&DE), "1.234.567,891");
    assert_eq!(shown(&DE_CH), "1'234'567.891");
    assert_eq!(shown(&HI), "12,34,567.891");
    assert_eq!(shown(&AR_EG), "١٬٢٣٤٬٥٦٧٫٨٩١");
    assert_eq!(formats(&ES).number(1234), "1234");
    assert_eq!(formats(&ES).number(12345), "12.345");
}

#[test]
fn a_half_is_rounded_away_from_zero() {
    let english = formats(&EN);
    assert_eq!(english.number(0.0005), "0.001");
    assert_eq!(english.number(Number::from(1.005).decimals(2)), "1.01");
    assert_eq!(english.number(Number::from(-2.5).decimals(0)), "-3");
    assert_eq!(
        english.number(Number::from(999.995).decimals(2)),
        "1,000.00"
    );
}

#[test]
fn a_number_that_rounds_to_zero_has_no_sign() {
    assert_eq!(formats(&EN).number(-0.0001), "0");
    assert_eq!(formats(&EN).currency(-0.001, "EUR"), "€0.00");
    assert_eq!(formats(&EN).number(-0.0), "0");
}

#[test]
fn numbers_that_are_not_finite_or_very_large_show() {
    let english = formats(&EN);
    assert_eq!(english.number(f64::NAN), "NaN");
    assert_eq!(english.number(f64::NEG_INFINITY), "-∞");
    assert_eq!(english.percent(f64::NAN), "NaN%");
    assert_eq!(formats(&FI).number(f64::NAN), "epäluku");
    assert_eq!(
        english.number(u128::MAX),
        "340,282,366,920,938,463,463,374,607,431,768,211,455"
    );
    assert_eq!(english.number(i128::MIN).matches(',').count(), 12);
    assert_eq!(english.number(f64::MAX).matches(',').count(), 102);
    let long = english.number(Number::from(1).decimals(usize::MAX));
    assert_eq!(long.len(), 102);
}

#[test]
fn percentages_move_the_point_without_losing_digits() {
    let english = formats(&EN);
    assert_eq!(english.percent(0.07), "7%");
    assert_eq!(english.percent(12), "1,200%");
    assert_eq!(english.percent(Number::from(0.12345).decimals(1)), "12.3%");
    assert_eq!(formats(&DE).percent(0.5), "50\u{a0}%");
    assert_eq!(formats(&l::TR).percent(-0.5), "-%50");
}

#[test]
fn amounts_have_the_digits_and_the_sign_of_the_currency() {
    let english = formats(&EN);
    assert_eq!(english.currency(-1234.5, "EUR"), "-€1,234.50");
    assert_eq!(english.currency(1234.5, "jpy"), "¥1,235");
    assert_eq!(english.currency(1, "KWD"), "KWD\u{a0}1.000");
    assert_eq!(english.currency(1, "GBP"), "£1.00");
    let german = formats(&DE);
    assert_eq!(german.currency(1234.5, "EUR"), "1.234,50\u{a0}€");
    let swiss = formats(&DE_CH);
    assert_eq!(swiss.currency(-5, "CHF"), "CHF-5.00");
    assert_eq!(swiss.currency(5, "CHF"), "CHF\u{a0}5.00");
}

#[test]
fn a_code_that_is_no_currency_stands_as_it_is() {
    let english = formats(&EN);
    assert_eq!(english.currency(1, "XYZ"), "XYZ\u{a0}1.00");
    assert_eq!(english.currency(1, ""), "1.00");
    assert_eq!(english.currency(1, "é€"), "é€1.00");
}

#[test]
fn dates_have_the_order_and_the_names_of_the_language() {
    let day = date(2026, 3, 9);
    let shown = |language, style| formats(language).date(day, style);
    assert_eq!(shown(&EN, DateStyle::Full), "Monday, March 9, 2026");
    assert_eq!(shown(&EN, DateStyle::Short), "3/9/26");
    assert_eq!(shown(&EN_GB, DateStyle::Short), "09/03/2026");
    assert_eq!(shown(&DE, DateStyle::Long), "9. März 2026");
    assert_eq!(shown(&JA, DateStyle::Full), "2026年3月9日月曜日");
    assert_eq!(shown(&FI, DateStyle::Full), "maanantai 9. maaliskuuta 2026");
    assert_eq!(shown(&AR_EG, DateStyle::Long), "٩ مارس ٢٠٢٦");
}

#[test]
fn a_month_that_stands_alone_has_its_own_name() {
    assert_eq!(
        formats(&RU).date(date(2026, 3, 9), DateStyle::Long),
        "9 марта 2026\u{202f}г."
    );
    assert_eq!(formats(&RU).month(date(2026, 3, 9)), "март 2026\u{202f}г.");
}

#[test]
fn times_follow_the_clock_of_the_person() {
    let mut locale = Locale::default();
    let shown = |language, locale: &Locale| Formats::new(language, locale).time(time(15, 5));
    assert_eq!(shown(&EN, &locale), "3:05\u{202f}PM");
    assert_eq!(shown(&DE, &locale), "15:05");
    locale.hours_24 = Some(true);
    assert_eq!(shown(&EN, &locale), "15:05");
    locale.hours_24 = Some(false);
    assert_eq!(shown(&DE, &locale), "3:05\u{202f}PM");
    assert_eq!(
        Formats::new(&EN, &locale).time(time(0, 0)),
        "12:00\u{202f}AM"
    );
}

#[test]
fn a_date_and_a_time_are_joined_as_the_language_does() {
    let shown = |language, style| formats(language).date_time(date(2026, 3, 9), time(15, 5), style);
    assert_eq!(shown(&DE, DateStyle::Long), "9. März 2026 um 15:05");
    assert_eq!(shown(&DE, DateStyle::Medium), "09.03.2026, 15:05");
}

#[test]
fn the_region_of_the_person_decides_the_first_day_of_the_week() {
    let first = |language, tags: &[&str], formats: Option<&str>| {
        let mut locale = Locale::default();
        locale.languages = tags.iter().map(|tag| (*tag).into()).collect();
        locale.formats = formats.map(Into::into);
        Formats::new(language, &locale).first_weekday()
    };
    assert_eq!(first(&EN, &[], None), Weekday::Sunday);
    assert_eq!(first(&EN, &["en-GB"], None), Weekday::Monday);
    assert_eq!(first(&EN, &["en-US"], Some("de_DE")), Weekday::Monday);
    assert_eq!(first(&DE, &["ar-EG"], None), Weekday::Saturday);
    assert_eq!(first(&EN, &["en"], Some("nonsense-")), Weekday::Sunday);
}

#[test]
fn relative_times_use_the_words_and_the_plurals_of_the_language() {
    let english = formats(&EN);
    assert_eq!(english.relative(-3, Unit::Day), "3 days ago");
    assert_eq!(english.relative(1, Unit::Hour), "in 1 hour");
    assert_eq!(english.relative(-1, Unit::Day), "yesterday");
    assert_eq!(english.relative(0, Unit::Second), "now");
    assert_eq!(english.relative(0, Unit::Minute), "in 0 minutes");
    let russian = formats(&RU);
    assert_eq!(russian.relative(-2, Unit::Day), "2 дня назад");
    assert_eq!(russian.relative(-5, Unit::Day), "5 дней назад");
    assert_eq!(formats(&JA).relative(4, Unit::Year), "4 年後");
    assert_eq!(formats(&AR).relative(-2, Unit::Day), "قبل يومين");
}

#[test]
fn seconds_are_told_in_the_largest_unit_that_fits() {
    let english = formats(&EN);
    let cases = [
        (0, "now"),
        (-59, "59 seconds ago"),
        (-340, "5 minutes ago"),
        (7200, "in 2 hours"),
        (-86_400, "1 day ago"),
        (-20 * 86_400, "2 weeks ago"),
        (70 * 86_400, "in 2 months"),
        (-800 * 86_400, "2 years ago"),
    ];
    for (seconds, expected) in cases {
        assert_eq!(english.relative_seconds(seconds), expected);
    }
}

#[test]
fn a_calendar_takes_names_order_and_first_day() {
    let russian = formats(&RU).calendar();
    assert_eq!(russian.title, "{month} {year}\u{202f}г.");
    assert_eq!(russian.months[2], "март");
    let in_date = russian.months_in_date.expect("names of their own");
    assert_eq!(in_date[2], "марта");
    assert_eq!(russian.short_date, "{dd}.{mm}.{yyyy}");

    let english = formats(&EN).calendar();
    assert_eq!(english.first_weekday, Weekday::Sunday);
    assert_eq!(english.short_date, "{mm}/{dd}/{yyyy}");
    assert_eq!(english.months_in_date, None);

    let arabic = formats(&AR_EG).calendar();
    assert_eq!(
        (arabic.zero, arabic.first_weekday),
        ('٠', Weekday::Saturday)
    );
    assert_eq!(arabic.short_date, "{dd}/{mm}/{yyyy}");
    assert_eq!(formats(&HE).calendar().weekdays[6], "יום ראשון");
}

#[test]
fn a_date_that_is_typed_has_all_its_parts_in_every_language() {
    for language in l::ALL {
        let pattern = formats(language).calendar().short_date;
        for part in ["{yyyy}", "{mm}", "{dd}"] {
            assert_eq!(pattern.matches(part).count(), 1, "{language:?} {pattern}");
        }
    }
}

fn any_language() -> impl Strategy<Value = &'static Language> {
    prop::sample::select(l::ALL.to_vec())
}

proptest! {
    #[test]
    fn any_number_is_written(
        language in any_language(),
        float in prop::num::f64::ANY,
        integer in any::<i128>(),
        places in any::<usize>(),
        code in "\\PC{0,4}",
    ) {
        let formats = formats(language);
        for number in [
            Number::from(float),
            Number::from(integer),
            Number::from(float).decimals(places % 40),
        ] {
            formats.number(number.clone());
            formats.percent(number.clone());
            formats.currency(number, &code);
        }
    }

    #[test]
    fn every_integer_keeps_its_digits(integer in any::<i128>()) {
        let shown = formats(&EN).number(integer).replace(',', "");
        prop_assert_eq!(shown, integer.to_string());
    }

    #[test]
    fn any_distance_in_time_is_told(language in any_language(), amount in any::<i64>()) {
        let formats = formats(language);
        let told = [formats.relative_seconds(amount), formats.relative(amount, Unit::Year)];
        prop_assert!(told.iter().all(|text| !text.contains(['{', '|'])), "{told:?}");
    }
}

proptest! {
    #[test]
    fn a_number_that_was_written_is_read_as_the_same_one(
        language in any_language(),
        float in prop::num::f64::ANY.prop_filter("a number", |float| float.is_finite()),
        thousandths in -99_999_999_999_i64..99_999_999_999,
        integer in -9_999_999_i32..9_999_999,
    ) {
        let formats = formats(language);
        let numbers = formats.numbers();
        for number in [float, thousandths as f64 / 1000.0, f64::from(integer)] {
            let written = numbers.write(number);
            prop_assert_eq!(numbers.read(&written), Some(number), "{:?} {}", language, written);
        }
        prop_assert_eq!(numbers.write(f64::from(integer)), formats.number(integer));
        let float = thousandths as f64 / 1000.0;
        prop_assert_eq!(numbers.write(float), formats.number(float));
    }
}
