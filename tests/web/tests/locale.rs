//! Compares the formats with those that the browser has built in.

#![cfg(target_arch = "wasm32")]

use smudge::locale::languages::{
    AR_EG, DE, DE_CH, EN, EN_GB, ES, FR, HE, HI, JA, NB, PL, PT, RU, TR, ZH,
};
use smudge::locale::{DateStyle, Formats, Language, Unit};
use smudge::widgets::{Date, Time};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

static LANGUAGES: [&Language; 16] = [
    &AR_EG, &DE, &DE_CH, &EN, &EN_GB, &ES, &FR, &HE, &HI, &JA, &NB, &PL, &PT, &RU, &TR, &ZH,
];

#[wasm_bindgen(inline_js = r#"
export function number(tag, value, style, currency) {
    return new Intl.NumberFormat(tag, { style, currency }).format(value);
}
export function moment(tag, days, minutes, dateStyle, timeStyle) {
    const options = { dateStyle, timeStyle, timeZone: "UTC", calendar: "gregory" };
    return new Intl.DateTimeFormat(tag, options).format(days * 864e5 + minutes * 6e4);
}
export function relative(tag, amount, unit) {
    return new Intl.RelativeTimeFormat(tag).format(amount, unit);
}
"#)]
extern "C" {
    fn number(tag: &str, value: f64, style: &str, currency: Option<&str>) -> String;
    fn moment(tag: &str, days: f64, minutes: f64, date: Option<&str>, time: Option<&str>)
    -> String;
    fn relative(tag: &str, amount: f64, unit: &str) -> String;
}

/// The browser writes an ordinary space for a narrow one that does not break.
fn plain(text: &str) -> String {
    text.replace('\u{202f}', " ")
}

fn check(tag: &str, what: &str, ours: String, browser: String) {
    assert_eq!(plain(&ours), plain(&browser), "{tag}: {what}");
}

#[wasm_bindgen_test]
fn numbers_and_amounts_are_those_of_the_browser() {
    for language in LANGUAGES {
        let (tag, formats) = (language.tag(), Formats::from(language));
        for value in [0.0, 7.5, -1234.5, 12345.678, 1234567.891, 1.005, 1e21] {
            let browser = |style, currency| number(tag, value, style, currency);
            check(
                tag,
                "number",
                formats.number(value),
                browser("decimal", None),
            );
            check(
                tag,
                "percent",
                formats.percent(value),
                browser("percent", None),
            );
            for code in ["EUR", "USD", "JPY", "CHF", "KWD"] {
                let browser = browser("currency", Some(code));
                check(tag, code, formats.currency(value, code), browser);
            }
        }
    }
}

#[wasm_bindgen_test]
fn dates_and_times_are_those_of_the_browser() {
    const STYLES: [(DateStyle, &str); 4] = [
        (DateStyle::Full, "full"),
        (DateStyle::Long, "long"),
        (DateStyle::Medium, "medium"),
        (DateStyle::Short, "short"),
    ];
    for language in LANGUAGES {
        let (tag, formats) = (language.tag(), Formats::from(language));
        for (month, day, hour, minute) in [
            (3, 9, 0, 0),
            (5, 17, 9, 5),
            (8, 22, 12, 30),
            (12, 31, 23, 59),
        ] {
            let date = Date::new(2026, month, day).expect("a date");
            let time = Time::new(hour, minute).expect("a time");
            let (days, minutes) = (date.unix_days() as f64, f64::from(hour * 60 + minute));
            let short = Some("short");
            check(
                tag,
                "time",
                formats.time(time),
                moment(tag, days, minutes, None, short),
            );
            for (style, name) in STYLES {
                let browser = |time| moment(tag, days, minutes, Some(name), time);
                check(tag, name, formats.date(date, style), browser(None));
                check(
                    tag,
                    name,
                    formats.date_time(date, time, style),
                    browser(short),
                );
            }
        }
    }
}

#[wasm_bindgen_test]
fn relative_times_are_those_of_the_browser() {
    const UNITS: [(Unit, &str); 7] = [
        (Unit::Second, "second"),
        (Unit::Minute, "minute"),
        (Unit::Hour, "hour"),
        (Unit::Day, "day"),
        (Unit::Week, "week"),
        (Unit::Month, "month"),
        (Unit::Year, "year"),
    ];
    for language in LANGUAGES {
        let (tag, formats) = (language.tag(), Formats::from(language));
        for (unit, name) in UNITS {
            for amount in [-1_000_000, -21, -11, -3, -2, 2, 5, 22, 100] {
                let browser = relative(tag, amount as f64, name);
                check(tag, name, formats.relative(amount, unit), browser);
            }
        }
    }
}
