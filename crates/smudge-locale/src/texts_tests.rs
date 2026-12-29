use super::*;
use crate::languages::{AR, DE, DE_AT, DE_CH, EN, RU};

static ENTRIES: [Entry; 6] = [
    Entry::new(
        &EN,
        "greeting = Hello, { $name }!\n\
         only-here = Only English\n\
         loop = a { loop } { loop } { loop }\n\
         twice = { $n } { missing }\n\
         kind = { $what ->\n [cat] Cat\n *[other] Animal\n }\n\
         exact = { $n ->\n [0] none\n [-1] owed\n [1.5] half\n [one] one\n *[other] many\n }",
    ),
    Entry::new(&DE_AT, "greeting = Servus, { $name }!\nmonth = Jänner"),
    Entry::new(&DE, "greeting = Hallo, { $name }!\nstreet = Straße"),
    Entry::new(&DE_CH, "street = Strasse"),
    Entry::new(&AR, "greeting = مرحبا { $name }"),
    Entry::new(&RU, ""),
];

fn at(tag: &str) -> usize {
    let mut entries = ENTRIES.iter();
    let at = entries.position(|entry| entry.language.tag() == tag);
    at.expect("a language of the test")
}

fn text(tag: &str, id: &str, values: &[(&str, Arg)]) -> String {
    let (found, pattern) = find(&ENTRIES, at(tag), id).expect("the message");
    write(&ENTRIES, at(tag), found, pattern, values)
}

#[test]
fn a_language_falls_back_to_its_kin_and_then_to_the_first() {
    let name = [("name", Arg::from("Ada"))];
    assert_eq!(text("de-CH", "street", &[]), "Strasse");
    assert_eq!(text("de-CH", "greeting", &name), "Hallo, Ada!");
    assert_eq!(text("de-CH", "month", &[]), "Jänner");
    assert_eq!(text("de-CH", "only-here", &[]), "Only English");
    assert_eq!(text("ru", "greeting", &name), "Hello, Ada!");
}

#[test]
fn a_missing_text_is_reported_once_for_each_language() {
    assert!(report(&DE, "gone"));
    assert!(!report(&DE, "gone"));
    assert!(report(&RU, "gone"));
}

#[test]
fn a_text_of_another_language_keeps_the_plurals_of_that_one() {
    assert_eq!(text("ru", "exact", &[("n", 21.into())]), "many");
}

#[test]
fn a_case_for_a_number_comes_before_its_form() {
    let exact = |number: Arg| text("en", "exact", &[("n", number)]);
    assert_eq!(exact(0.into()), "none");
    assert_eq!(exact((-1).into()), "owed");
    assert_eq!(exact(1.5.into()), "half");
    assert_eq!(exact(1.into()), "one");
    assert_eq!(exact(f64::NAN.into()), "many");
    assert_eq!(exact("one".into()), "one");
    assert_eq!(text("en", "kind", &[("what", "cat".into())]), "Cat");
    assert_eq!(text("en", "kind", &[]), "Animal");
}

#[test]
fn what_a_message_lacks_shows_by_its_name() {
    assert_eq!(text("en", "twice", &[]), "{$n} missing");
    assert_eq!(message(&ENTRIES, "nowhere", &[]), "nowhere");
}

#[test]
fn a_message_that_contains_itself_ends() {
    assert!(text("en", "loop", &[]).len() < 100);
}

#[test]
fn a_value_cannot_turn_the_text_around_it() {
    let greet = |tag, name: &str| text(tag, "greeting", &[("name", name.into())]);
    assert_eq!(greet("en", "Ada"), "Hello, Ada!");
    assert_eq!(greet("en", "עדה"), "Hello, \u{2068}עדה\u{2069}!");
    assert_eq!(greet("ar", "Ada"), "مرحبا \u{2068}Ada\u{2069}");
    assert_eq!(
        greet("en", "\u{202e}abc\u{2069}\u{2069}"),
        "Hello, \u{2068}\u{202e}abc\u{2069}!"
    );
    assert_eq!(
        greet("en", "\u{2067}abc"),
        "Hello, \u{2068}\u{2067}abc\u{2069}\u{2069}!"
    );
}

#[test]
fn numbers_in_a_message_have_the_format_of_the_language_that_shows() {
    assert_eq!(
        text("de-CH", "greeting", &[("name", 1234.5.into())]),
        "Hallo, 1'234.5!"
    );
    assert_eq!(
        text("ru", "greeting", &[("name", 1234.5.into())]),
        "Hello, 1,234.5!"
    );
}

#[test]
fn every_kind_of_mistake_in_a_file_is_found() {
    static ENTRIES: [Entry; 4] = [
        Entry::new(
            &EN,
            "files = { $count ->\n [one] One\n *[other] { $count }\n }\nname = { -brand }\n-brand = Smudge",
        ),
        Entry::new(
            &RU,
            "files = { $count ->\n [one] Один\n *[other] { $cuont }\n }\n\
             nmae = { -brand }\nsmudge-moved = { $place } { $total }",
        ),
        Entry::new(
            &DE,
            "files = { $count ->\n [few] x\n *[other] y\n }\nname = { -brnad } { name }",
        ),
        Entry::new(&DE_CH, "name = {"),
    ];
    let declared: [(&str, &[&str]); 2] = [("files", &["count"]), ("name", &[])];
    let found = problems(&ENTRIES, &declared);
    let expected = [
        "ru: `name` is missing",
        "ru, line 1: `files` lacks the form `few` of `ru`",
        "ru, line 1: `files` gets no value with the name `cuont`",
        "ru, line 5: `nmae` is used nowhere",
        "ru, line 6: `smudge-moved` gets no value with the name `total`",
        "de, line 1: `files` has the form `few`, which `de` does not use",
        "de, line 5: `name` contains `-brnad`, which there is not",
        "de, line 5: `name` contains `name` without end",
        "de-CH, line 1: a name starts with a letter from a to z",
    ];
    assert_eq!(found, expected);
}
