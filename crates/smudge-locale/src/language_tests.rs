use super::*;
use crate::languages::{AR, DE, EN, FR, JA, PL, RO, RU};

fn forms(language: &Language, numbers: &[&str]) -> Vec<&'static str> {
    numbers
        .iter()
        .map(|number| language.plural(number))
        .collect()
}

#[test]
fn a_language_with_one_form_uses_it_for_every_number() {
    assert_eq!(forms(&JA, &["0", "1", "2", "1.5"]), ["other"; 4]);
}

#[test]
fn a_language_with_two_forms_counts_what_shows_after_the_point() {
    assert_eq!(
        forms(&DE, &["0", "1", "1.0", "2"]),
        ["other", "one", "other", "other"]
    );
    assert_eq!(
        forms(&FR, &["0", "1.5", "2", "1000000"]),
        ["one", "one", "other", "many"]
    );
}

#[test]
fn a_language_with_three_forms_looks_at_the_last_digits() {
    assert_eq!(
        forms(&RO, &["1", "0", "19", "20", "101", "119", "120"]),
        ["one", "few", "few", "other", "few", "few", "other"]
    );
    assert_eq!(
        forms(&PL, &["1", "2", "5", "12", "22", "112", "1.5"]),
        ["one", "few", "many", "many", "few", "many", "other"]
    );
}

#[test]
fn a_language_with_six_forms_uses_all_of_them() {
    assert_eq!(
        forms(&AR, &["0", "1", "2", "3", "11", "100", "103", "102"]),
        ["zero", "one", "two", "few", "many", "other", "few", "other"]
    );
}

#[test]
fn a_number_longer_than_any_integer_has_the_form_of_its_last_digits() {
    let long = "9".repeat(40);
    assert_eq!(RU.plural(&format!("{long}21")), "one");
    assert_eq!(RU.plural(&format!("{long}11")), "many");
    assert_eq!(EN.plural(&format!("{}1", "0".repeat(40))), "one");
    assert_eq!(EN.plural(&format!("{long}000001")), "other");
}

#[test]
fn the_region_is_found_in_any_tag() {
    for (tag, expected) in [
        ("de-CH", Some("CH")),
        ("de_CH", Some("CH")),
        ("zh-Hant-HK", Some("HK")),
        ("es-419", Some("419")),
        ("en-u-hc-h12", None),
        ("en", None),
        ("", None),
        ("-", None),
        ("é-ü-漢字", None),
    ] {
        assert_eq!(region(tag), expected, "{tag}");
    }
}
