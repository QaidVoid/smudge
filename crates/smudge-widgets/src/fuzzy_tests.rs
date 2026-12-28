use proptest::prelude::*;

use super::{matches, score};

/// Returns `texts` that match `query`, the best first.
fn ranked<'a>(query: &str, texts: &[&'a str]) -> Vec<&'a str> {
    let mut found: Vec<_> = texts
        .iter()
        .filter_map(|text| Some((score(query, text)?, *text)))
        .collect();
    found.sort_by_key(|(score, text)| (std::cmp::Reverse(*score), text.len()));
    found.into_iter().map(|(_, text)| text).collect()
}

/// Returns `text` with the matched parts in brackets.
fn marked(query: &str, text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for range in matches(query, text).expect("it matches") {
        out.push_str(&text[at..range.start]);
        out.push('[');
        out.push_str(&text[range.clone()]);
        out.push(']');
        at = range.end;
    }
    out + &text[at..]
}

#[test]
fn words_that_start_with_the_letters_rank_before_letters_spread_over_the_text() {
    assert_eq!(
        ranked(
            "fi",
            &["Profile", "Affinity", "Files", "Firefox", "Format indent"]
        ),
        ["Files", "Firefox", "Format indent", "Profile", "Affinity"],
    );
    assert_eq!(
        ranked("gc", &["Magic", "Google Chrome", "Magnetic"]),
        ["Google Chrome", "Magic", "Magnetic"],
    );
}

#[test]
fn the_best_place_is_marked_and_not_the_first_one() {
    assert_eq!(marked("port", "Import report"), "Im[port] report");
    assert_eq!(marked("rep", "Reopen a report"), "Reopen a [rep]ort");
    assert_eq!(marked("sP", "stylesheetParser"), "[s]tylesheet[P]arser");
}

#[test]
fn every_word_of_the_query_has_to_match_in_any_order() {
    assert_eq!(
        marked("set dark", "Dark mode settings"),
        "[Dark] mode [set]tings"
    );
    assert_eq!(score("dark blue", "Dark mode"), None);
}

#[test]
fn case_and_scripts_other_than_latin_match() {
    assert_eq!(marked("ÜBER", "Alles über uns"), "Alles [über] uns");
    assert_eq!(marked("файл", "Открыть Файл"), "Открыть [Файл]");
    assert_eq!(marked("端末", "新しい端末"), "新しい[端末]");
}

#[test]
fn an_empty_query_matches_and_marks_nothing() {
    assert_eq!(score("  ", "Open"), Some(0));
    assert_eq!(matches("", "Open"), Some(Vec::new()));
    assert_eq!(score("a", ""), None);
}

proptest! {
    #[test]
    fn marks_spell_the_word_and_exist_when_a_score_does(
        word in "[a-cA-C é]{1,6}",
        text in "[a-cA-C éß-]{0,24}",
    ) {
        let word = word.replace(' ', "");
        prop_assume!(!word.is_empty());
        let ranges = matches(&word, &text);
        prop_assert_eq!(ranges.is_some(), score(&word, &text).is_some());
        if let Some(ranges) = ranges {
            let spelled: String = ranges.iter().map(|range| &text[range.clone()]).collect();
            prop_assert_eq!(spelled.to_lowercase(), word.to_lowercase());
            prop_assert!(ranges.windows(2).all(|pair| pair[0].end < pair[1].start));
        }
    }

    #[test]
    fn a_text_matches_exactly_when_it_has_the_letters_in_order(
        word in "[a-c]{1,5}",
        text in "[a-c ]{0,16}",
    ) {
        let mut rest = text.chars();
        let has = word.chars().all(|letter| rest.any(|char| char == letter));
        prop_assert_eq!(score(&word, &text).is_some(), has);
    }
}
