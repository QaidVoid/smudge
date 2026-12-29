use proptest::prelude::*;

use super::*;

fn text(text: &'static str) -> Part {
    Part::Text(text.into())
}

/// The text of a message without values.
fn read(source: &'static str) -> String {
    let catalog = Catalog::parse(source);
    assert_eq!(catalog.problems, []);
    let parts = catalog.get("a").expect("the message");
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => text.to_string(),
            part => format!("{part:?}"),
        })
        .collect()
}

fn problem(source: &'static str) -> (usize, String) {
    let catalog = Catalog::parse(source);
    let [problem] = &catalog.problems[..] else {
        panic!("one problem in {source:?}, not {:?}", catalog.problems);
    };
    (problem.line, problem.message.clone())
}

#[test]
fn a_text_goes_on_in_indented_lines_and_loses_their_common_indent() {
    assert_eq!(
        read("a = One\n    two\n      three\n\n    four  \n\nb = x"),
        "One\ntwo\n  three\n\nfour"
    );
    assert_eq!(read("a =\n    One\n    two\n"), "One\ntwo");
    assert_eq!(read("a = One\r\n    two\r\nb = x\r\n"), "One\ntwo");
}

#[test]
fn quotes_hold_what_has_a_meaning_elsewhere() {
    assert_eq!(
        read(r#"a = {"  "}{"{"} \n {"\u00e9\U01F600\"\\"}{"}"}"#),
        "  { \\n é😀\"\\}"
    );
}

#[test]
fn a_choice_has_cases_with_texts_of_their_own() {
    let catalog = Catalog::parse(
        "\u{feff}# Files\na = { $n ->\n    [0] None\n    [one] One\n   *[other] { $n } of { -all }\n} left\n",
    );
    assert_eq!(catalog.problems, []);
    let expected = vec![
        Part::Choice {
            value: "n",
            cases: vec![
                ("0", vec![text("None")]),
                ("one", vec![text("One")]),
                (
                    "other",
                    vec![Part::Value("n"), text(" of "), Part::Message("-all")],
                ),
            ],
            usual: 2,
        },
        text(" left"),
    ];
    assert_eq!(catalog.get("a"), Some(&expected));
}

#[test]
fn a_message_that_cannot_be_read_is_told_with_its_line_and_the_others_stay() {
    let catalog = Catalog::parse("a = fine\nb = { $n\nc = fine\n= x\n");
    let lines: Vec<usize> = catalog
        .problems
        .iter()
        .map(|problem| problem.line)
        .collect();
    assert_eq!(lines, [3, 4]);
    assert!(catalog.get("a").is_some() && catalog.get("c").is_some());
}

#[test]
fn problems_say_what_to_change() {
    for (source, line, expected) in [
        ("a = x\na = y", 2, "there twice"),
        ("a", 1, "an equals sign"),
        ("a =\n", 1, "no text"),
        ("a = x }", 1, "closes nothing"),
        ("a = { NUMBER($n) }", 1, "functions"),
        ("a = { b.c }", 1, "attributes"),
        ("a = x\n    .b = y", 2, "attributes"),
        ("a = { 5 }", 1, "no braces"),
        ("a = { \"x\n }", 1, "does not end"),
        ("a = { \"\\u12\" }", 1, "four hexadecimal digits"),
        ("a = { \"\\uD800\" }", 1, "four hexadecimal digits"),
        ("a = { $n ->\n [one] x\n }", 3, "a `*`"),
        ("a = { $n ->\n *[one] x\n *[two] y\n }", 3, "only one"),
        ("a = { $n ->\n [one] x\n *[one] y\n }", 3, "of its own"),
        ("a = { $n -> [one] x *[other] y }", 1, "a line of its own"),
        ("a = { $n ->\n [one x\n *[b] y\n }", 2, "`]` is missing"),
    ] {
        let (at, message) = problem(source);
        assert!(message.contains(expected), "{source:?}: {message}");
        assert_eq!(at, line, "{source:?}");
    }
}

#[test]
fn choices_that_lie_very_deep_are_refused() {
    let source = format!("a = {}", "{ $n ->\n *[x] ".repeat(100_000));
    let catalog = Catalog::parse(source.leak());
    assert!(catalog.problems[0].message.contains("too deep"));
}

proptest! {
    #[test]
    fn any_file_is_read(
        source in "([a-c\\-] ?= ?|\\{ ?|\\}|\\$n|->|\n|\r\n| {1,3}|\\*|\\[|\\]|\"|\\\\|#|\\.|one|é|\\PC){0,60}",
    ) {
        Catalog::parse(source.leak());
    }
}
