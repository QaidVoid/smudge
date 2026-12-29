use super::*;

fn locale(decimal: &str, group: &str) -> NumberLocale {
    NumberLocale {
        decimal: decimal.into(),
        group: group.into(),
        ..NumberLocale::default()
    }
}

#[test]
fn a_point_is_read_as_the_language_says_where_it_can_part_groups() {
    let german = locale(",", ".");
    for (text, number) in [
        ("1.234", 1234.0),
        ("1.234.567,5", 1_234_567.5),
        ("1.5", 1.5),
        ("0.125", 0.125),
        ("1234.567", 1234.567),
        ("1 234.5", 1234.5),
        ("1,234", 1.234),
        (",5", 0.5),
        ("5,", 5.0),
        ("+7", 7.0),
        ("\u{2212}7", -7.0),
        (" - 7 ", -7.0),
    ] {
        assert_eq!(german.read(text), Some(number), "{text}");
    }
    for text in [
        "", "-", ",", ".", "1.234.5", "1,234.5", "1,2,3", "1..2", "1e5", "inf", "x",
    ] {
        assert_eq!(german.read(text), None, "{text}");
    }
}

#[test]
fn groups_are_read_only_with_their_size() {
    let english = locale(".", ",");
    assert_eq!(english.read("1,234,567.5"), Some(1_234_567.5));
    for text in [
        "1,5",
        "1,23",
        "1234,567",
        "0,123",
        "12,34,567",
        ",123",
        "1,,234",
    ] {
        assert_eq!(english.read(text), None, "{text}");
    }
    let indian = NumberLocale {
        group_size: 2,
        ..english
    };
    assert_eq!(indian.write(1_234_567.0), "12,34,567");
    assert_eq!(indian.read("12,34,567"), Some(1_234_567.0));
    assert_eq!(indian.read("1,234,567"), Some(1_234_567.0));
}

#[test]
fn any_space_or_apostrophe_parts_groups_that_have_one() {
    let french = locale(",", "\u{202f}");
    for text in ["12 345,5", "12\u{a0}345,5", "12\u{202f}345,5", "12345.5"] {
        assert_eq!(french.read(text), Some(12_345.5), "{text}");
    }
    let swiss = locale(".", "'");
    assert_eq!(swiss.read("12\u{2019}345.5"), Some(12_345.5));
}

#[test]
fn numbers_of_any_size_are_written() {
    let mut german = locale(",", ".");
    german.minus = "\u{2212}".into();
    assert_eq!(german.localized("-1.5e-21", true), "\u{2212}1,5e\u{2212}21");
    assert_eq!(german.write(f64::NAN), "NaN");
    assert_eq!(german.write(f64::NEG_INFINITY), "-inf");
    assert_eq!(german.read(&german.write(f64::MAX)), Some(f64::MAX));
    german.group_from = 5;
    assert_eq!(german.write(1234.0), "1234");
    german.group_size = 0;
    assert_eq!(german.read(&german.write(1_234_567.0)), Some(1_234_567.0));
}
