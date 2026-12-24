use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::editor::{EditorKey, EditorSpan, EditorText};
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::RwSignal;
use smudge_text::text_input;

use super::{Batch, Record, is_among, reach};

fn known(text: &str, start: usize, cursor: usize, anchor: usize) -> EditorText {
    let text = EditorText::new(text.to_owned(), cursor, anchor);
    text.expect("offsets between characters").with_start(start)
}

fn key() -> EditorKey {
    let field = || text_input(RwSignal::new(String::new())).autofocus();
    let config = AppConfig {
        viewport: Size::new(100.0, 20.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, field);
    app.frame();
    app.editor_key(app.root_surface()).expect("a focused field")
}

#[test]
fn the_same_text_at_another_place_proves_nothing() {
    let key = key();
    let record = Record {
        serial: 1,
        key,
        text: Some(known("abcabc", 0, 3, 3).into()),
    };
    let same = known("abcabc", 0, 3, 3);
    assert_eq!(record.proof(key, Some(&same)), Some(&same));
    let elsewhere = known("abcabc", 6, 3, 3);
    assert_eq!(record.proof(key, Some(&elsewhere)), None);
    assert_eq!(record.proof(key, None), None);
}

#[test]
fn a_deletion_grows_to_whole_characters_and_stays_in_the_known_text() {
    let text = known("aéb日c", 10, 4, 4);
    assert_eq!(reach(&text, (1, 3)), Some((13..17, false)));
    assert_eq!(reach(&text, (2, 0)), Some((11..14, true)));
    assert_eq!(reach(&text, (0, 1)), Some((14..17, true)));
    assert_eq!(reach(&text, (4, 4)), Some((10..18, false)));
    assert_eq!(reach(&text, (5, 0)), None);
    assert_eq!(reach(&text, (0, 5)), None);
    assert_eq!(reach(&text, (u32::MAX, u32::MAX)), None);
    let selected = known("abcdef", 0, 2, 4);
    assert_eq!(reach(&selected, (1, 1)), Some((1..5, false)));
}

#[test]
fn a_deletion_alone_keeps_the_selection_and_a_new_composition_replaces_it() {
    let span = EditorSpan::new(6, (4, 2), None).expect("it fits");
    let deletes = Batch::default().edit(&span, Some(1..5));
    let deletes = deletes.expect("the text changes");
    let sides = [(1..2, String::new()), (4..5, String::new())];
    assert_eq!(deletes.replace, sides);
    assert_eq!(deletes.selection, (3, 1));

    let composes = Batch {
        preedit: String::from("x"),
        ..Batch::default()
    };
    let starts = composes.edit(&span, None).expect("the selection goes");
    assert_eq!(starts.replace, [(2..4, String::new())]);
    assert_eq!(starts.selection, (2, 2));
    assert_eq!(Batch::default().edit(&span, None), None);
}

#[test]
fn a_refused_deletion_puts_the_new_text_behind_the_selection() {
    let span = EditorSpan::new(6, (4, 2), None).expect("it fits");
    let batch = |commit: &str, preedit: &str| Batch {
        delete: (1, 0),
        commit: commit.to_owned(),
        preedit: preedit.to_owned(),
        cursor: None,
    };
    for (commit, preedit) in [("new", ""), ("new", "x"), ("", "x")] {
        let edit = batch(commit, preedit).edit(&span, None);
        let edit = edit.expect("the caret moves");
        assert_eq!(edit.replace, [(4..4, commit.to_owned())]);
        let caret = 4 + commit.len();
        assert_eq!(edit.selection, (caret, caret));
    }
    assert_eq!(batch("", "").edit(&span, None), None);
}

#[test]
fn the_numbers_of_commits_start_again_after_the_highest_one() {
    assert!(is_among(2, 2, 4) && is_among(4, 2, 4));
    assert!(!is_among(1, 2, 4) && !is_among(5, 2, 4));
    let first = u32::MAX - 1;
    assert!([first, u32::MAX, 0, 1].map(|at| is_among(at, first, 1)) == [true; 4]);
    assert!(!is_among(2, first, 1) && !is_among(first - 1, first, 1));
}
