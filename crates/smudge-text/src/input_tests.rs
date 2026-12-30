use proptest::prelude::*;
use smudge_core::reactive::prelude::*;
use smudge_core::semantics::TextAffinity;

use super::{Editor, MASK, ParagraphTable, SNAPSHOTS, grapheme_index};

/// The start and length of every paragraph in the table.
fn cuts(table: &ParagraphTable) -> Vec<(usize, usize)> {
    table
        .paragraphs
        .iter()
        .map(|paragraph| (paragraph.start, paragraph.len))
        .collect()
}

/// Returns `byte` moved down to a character boundary of `text`.
fn boundary(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Text drawn from letters, a two-byte letter and line breaks, so that
/// splices land on, next to and across paragraph boundaries.
fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(prop_oneof!["a", "é", "\n", "\n\n"], 0..12)
        .prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn a_splice_cuts_the_text_as_a_full_rebuild_does(
        initial in text(),
        edits in proptest::collection::vec((any::<usize>(), any::<usize>(), text()), 1..8),
    ) {
        let mut buffer = initial;
        let mut table = ParagraphTable::default();
        table.rebuild(&buffer);
        for (a, b, replacement) in edits {
            let a = boundary(&buffer, a % (buffer.len() + 1));
            let b = boundary(&buffer, b % (buffer.len() + 1));
            let range = a.min(b)..a.max(b);
            buffer.replace_range(range.clone(), &replacement);
            table.splice(range, &replacement);

            let mut rebuilt = ParagraphTable::default();
            rebuilt.rebuild(&buffer);
            prop_assert_eq!(cuts(&table), cuts(&rebuilt), "after editing {:?}", buffer);
        }
    }
}

/// Replays a fuzz input whose last word step never returned: in wrapped,
/// mixed-direction text the visual step cycled, and the word walk looped
/// until a step stopped moving. Each call now ends after a bounded walk.
#[test]
fn a_word_step_in_wrapped_mixed_direction_text_returns() {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let value = smudge_core::reactive::RwSignal::new(String::new());
        let editor = super::Editor::new(value.clone());
        editor.set_style(&crate::TextStyle::default());
        editor.delete();
        editor.move_up();
        editor.compose("", None);
        editor.move_up();
        editor.delete();
        editor.insert("ٿ� ((");
        editor.insert("\u{7ba}Ȏ\u{61c}�");
        editor.extend_up();
        editor.delete();
        editor.delete();
        editor.insert("��������");
        editor.insert("��������");
        editor.insert("�T�");
        editor.move_to_point(308.0, 392.0);
        editor.extend_right();
        editor.extend_right();
        editor.extend_right();
        editor.move_to_end();
        editor.extend_right();
        editor.extend_right();
        {
            value.set(String::from("ũ?"));
            editor.set_text("ũ?");
        };
        editor.insert("�\"���");
        editor.insert("�\u{311}\u{61c}��");
        editor.extend_to_point(300.0, 468.0);
        editor.insert("\n");
        editor.insert("��*");
        editor.extend_to_point(350.0, 188.0);
        editor.move_down();
        editor.move_lines(-8);
        editor.insert("��𪪶\u{311}");
        editor.insert("\u{61c}��:��A");
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.compose("", None);
        editor.insert("\n");
        editor.insert("��*");
        editor.extend_to_point(56.0, -26.0);
        editor.extend_up();
        editor.move_up();
        editor.move_word_right();
        editor.extend_left();
        editor.insert("����ũ?");
        editor.move_word_left();
        editor.delete_word();
        editor.move_to_end();
        editor.delete_word();
        editor.select_word_at_point(188.0, 186.0);
        editor.move_lines(-8);
        editor.insert("��𪪶\u{311}");
        editor.insert("\u{61c}:��");
        editor.insert("������l");
        editor.move_word_right();
        editor.compose("", None);
        editor.redo();
        editor.insert("ffffff�");
        editor.extend_right();
        editor.backspace();
        editor.backspace();
        editor.backspace();
        editor.backspace();
        editor.backspace();
        editor.backspace();
        editor.backspace_word();
        editor.backspace();
        editor.extend_right();
        editor.extend_right();
        editor.set_wrap_width(Some(60.0));
        editor.set_wrap_width(Some(60.0));
        editor.move_word_right();
        editor.compose("", None);
        editor.redo();
        editor.insert("ffffff�");
        editor.extend_right();
        editor.extend_right();
        editor.move_word_right();
        editor.extend_lines(0);
        let _ = done.send(());
    });
    assert!(
        finished
            .recv_timeout(std::time::Duration::from_secs(30))
            .is_ok(),
        "the edits did not finish within 30 seconds"
    );
}

#[test]
fn an_edit_that_changes_nothing_copies_no_text() {
    let editor = Editor::new(smudge_core::reactive::RwSignal::new(String::new()));
    editor.set_style(&crate::TextStyle::default());
    editor.set_text("hello");
    editor.move_to_start();
    let before = SNAPSHOTS.with(std::cell::Cell::get);

    editor.backspace();
    editor.backspace_word();
    editor.move_to_end();
    editor.delete();
    editor.delete_word();
    editor.delete_selection();
    editor.compose("\u{3042}", None);
    editor.compose("", None);
    assert_eq!(
        SNAPSHOTS.with(std::cell::Cell::get),
        before,
        "edits that change no text copy no text for undo"
    );

    editor.insert("x");
    assert_eq!(
        SNAPSHOTS.with(std::cell::Cell::get),
        before + 1,
        "an edit that opens an undo step copies the text once"
    );
}

#[test]
fn selection_rectangles_outside_the_visible_range_are_left_out() {
    let editor = Editor::new(smudge_core::reactive::RwSignal::new(String::new()));
    editor.set_style(&crate::TextStyle::default());
    editor.set_text(&"line\n".repeat(200));
    editor.select_all();
    assert!(editor.selection_geometry().len() >= 200);

    let mut rects = Vec::new();
    editor.selection_rects((40.0, 80.0), &mut rects);
    assert!(!rects.is_empty(), "the visible lines show their selection");
    assert!(
        rects.len() < 10,
        "only the lines near the range are kept: {}",
        rects.len()
    );
    assert!(
        rects.iter().all(|rect| rect.y1 >= 40.0 && rect.y0 <= 80.0),
        "every kept rectangle meets the range: {rects:?}"
    );
}

/// An editor laid out in the default style holding `text`.
fn editor_with(text: &str) -> Editor {
    crate::TextSystem::bundled_only().install();
    let editor = Editor::new(smudge_core::reactive::RwSignal::new(String::new()));
    editor.set_style(&crate::TextStyle::default());
    editor.set_text(text);
    editor
}

/// The text of each run of `editor`, with where it starts.
fn runs_of(editor: &Editor) -> Vec<(usize, String)> {
    let (runs, _) = editor.accessible_text(smudge_core::geometry::Point::default());
    runs.into_iter().map(|run| (run.start, run.text)).collect()
}

#[test]
fn a_paragraph_ends_its_last_run_in_its_line_feed() {
    let editor = editor_with("ab\ncd");
    assert_eq!(
        runs_of(&editor),
        vec![(0, String::from("ab\n")), (3, String::from("cd"))]
    );
}

#[test]
fn an_empty_line_is_a_run_of_its_own() {
    let editor = editor_with("ab\n\ncd");
    let (runs, _) = editor.accessible_text(smudge_core::geometry::Point::default());
    let texts: Vec<&str> = runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(texts, vec!["ab\n", "\n", "cd"]);
    assert!(!runs[1].continues_line, "the empty line starts a line");
    assert_eq!(runs[1].word_starts, vec![0]);
    assert!(
        runs[1].bounds.y0 >= runs[0].bounds.y1 - 0.01,
        "it sits below the first line"
    );
}

#[test]
fn an_empty_last_line_gives_the_caret_a_run() {
    let empty = editor_with("");
    assert_eq!(runs_of(&empty), vec![(0, String::new())]);
    let trailing = editor_with("ab\n");
    assert_eq!(
        runs_of(&trailing),
        vec![(0, String::from("ab\n")), (3, String::new())]
    );
}

#[test]
fn the_selection_keeps_which_end_moves() {
    let editor = editor_with("abc");
    editor.move_to_end();
    editor.extend_left();
    let (_, selection) = editor.accessible_text(smudge_core::geometry::Point::default());
    assert_eq!((selection.anchor.byte, selection.focus.byte), (3, 2));
}

#[test]
fn a_caret_moved_to_the_end_of_a_wrapped_line_has_upstream_affinity() {
    let editor = editor_with("word word word");
    editor.set_wrap_width(Some(60.0));
    editor.move_to_start();
    editor.move_to_line_end();
    let (runs, selection) = editor.accessible_text(smudge_core::geometry::Point::default());
    assert!(runs.len() > 1, "the text wraps");
    assert_eq!(selection.focus.byte, runs[1].start);
    assert_eq!(selection.focus.affinity, TextAffinity::Upstream);
}

#[test]
fn a_full_run_leaves_its_line_feed_a_run_on_its_line() {
    let text = format!(
        "a\u{2028}{}\nb",
        "x".repeat(smudge_core::semantics::TEXT_RUN_CAP)
    );
    let editor = editor_with(&text);
    let (runs, _) = editor.accessible_text(smudge_core::geometry::Point::default());
    let feed = runs
        .iter()
        .position(|run| run.text == "\n")
        .expect("the line feed has a run of its own");
    assert!(
        runs[feed].continues_line,
        "it goes on with the full run's line"
    );
    assert_eq!(
        (runs[feed].bounds.y0, runs[feed].bounds.y1),
        (runs[feed - 1].bounds.y0, runs[feed - 1].bounds.y1)
    );
    assert_eq!(runs[feed].bounds.x0, runs[feed - 1].bounds.x1);
}

#[test]
fn a_caret_moved_past_a_line_separator_starts_the_next_line() {
    let editor = editor_with("ab\u{2028}cd");
    editor.move_to_start();
    editor.move_right();
    editor.move_right();
    editor.move_right();
    let (_, selection) = editor.accessible_text(smudge_core::geometry::Point::default());
    assert_eq!(selection.focus.byte, 5);
    let caret = editor.cursor_geometry(1.0).expect("the editor has a caret");
    let (runs, _) = editor.accessible_text(smudge_core::geometry::Point::default());
    let next = runs
        .iter()
        .find(|run| run.text == "cd")
        .expect("the next line has a run");
    assert_eq!(caret.x0, next.bounds.x0, "the caret starts the next line");
    assert!((next.bounds.y0..next.bounds.y1).contains(&((caret.y0 + caret.y1) / 2.0)));
}

/// One step of a masked editing session.
#[derive(Clone, Debug)]
enum MaskOp {
    Insert(String),
    Paste(String),
    Backspace,
    Delete,
    BackspaceWord,
    Left,
    Right,
    ExtendLeft,
    ExtendRight,
    LineStart,
    SelectAll,
    Undo,
    Redo,
    Toggle,
}

/// Masked editing steps, inserting the pieces `piece` draws.
fn mask_ops(piece: BoxedStrategy<String>) -> impl Strategy<Value = Vec<MaskOp>> {
    let op = prop_oneof![
        3 => piece.clone().prop_map(MaskOp::Insert),
        1 => piece.prop_map(MaskOp::Paste),
        1 => Just(MaskOp::Backspace),
        1 => Just(MaskOp::Delete),
        1 => Just(MaskOp::BackspaceWord),
        1 => Just(MaskOp::Left),
        1 => Just(MaskOp::Right),
        1 => Just(MaskOp::ExtendLeft),
        1 => Just(MaskOp::ExtendRight),
        1 => Just(MaskOp::LineStart),
        1 => Just(MaskOp::SelectAll),
        1 => Just(MaskOp::Undo),
        1 => Just(MaskOp::Redo),
        1 => Just(MaskOp::Toggle),
    ];
    proptest::collection::vec(op, 0..40)
}

/// Runs `op` on `editor`, which masks its text when `toggles` lets it.
fn apply(editor: &Editor, op: &MaskOp, toggles: bool) {
    match op {
        MaskOp::Insert(text) => editor.insert(text),
        MaskOp::Paste(text) => editor.paste(text),
        MaskOp::Backspace => editor.backspace(),
        MaskOp::Delete => editor.delete(),
        MaskOp::BackspaceWord => editor.backspace_word(),
        MaskOp::Left => editor.move_left(),
        MaskOp::Right => editor.move_right(),
        MaskOp::ExtendLeft => editor.extend_left(),
        MaskOp::ExtendRight => editor.extend_right(),
        MaskOp::LineStart => editor.move_to_line_start(),
        MaskOp::SelectAll => editor.select_all(),
        MaskOp::Undo => editor.undo(),
        MaskOp::Redo => editor.redo(),
        MaskOp::Toggle if toggles => editor.set_masked(!editor.is_masked()),
        MaskOp::Toggle => {}
    }
}

/// The selection of `editor` as grapheme indices into its text.
fn grapheme_selection(editor: &Editor) -> (usize, usize) {
    let range = editor.selection();
    if editor.is_masked() {
        let bullet = MASK.len_utf8();
        (range.start / bullet, range.end / bullet)
    } else {
        let text = editor.text();
        (
            grapheme_index(&text, range.start),
            grapheme_index(&text, range.end),
        )
    }
}

/// A one-line editor with the default style, masked when `masked` is set.
fn line_editor(masked: bool) -> (Editor, smudge_core::reactive::RwSignal<String>) {
    let value = smudge_core::reactive::RwSignal::new(String::new());
    let editor = Editor::single_line(value.clone());
    editor.set_style(&crate::TextStyle::default());
    editor.set_masked(masked);
    (editor, value)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Word steps differ on purpose and are left out, as are graphemes that
    /// a backspace takes apart in plain text and right-to-left text, whose
    /// visual moves the mask does not show.
    #[test]
    fn masked_editing_edits_the_text_as_plain_editing_does(
        ops in mask_ops(prop_oneof!["a", "b", " ", "\u{e9}", "\u{1f44d}\u{1f3fd}"].boxed()),
    ) {
        crate::TextSystem::bundled_only().install();
        let (masked, value) = line_editor(true);
        let (plain, _) = line_editor(false);
        for op in &ops {
            if matches!(op, MaskOp::BackspaceWord) {
                continue;
            }
            apply(&masked, op, true);
            apply(&plain, op, false);
            if matches!(op, MaskOp::Toggle) {
                plain.history.borrow_mut().open = None;
            }
            prop_assert_eq!(masked.text(), plain.text(), "after {:?}", op);
            prop_assert_eq!(value.get(), plain.text());
            prop_assert_eq!(grapheme_selection(&masked), grapheme_selection(&plain), "after {:?}", op);
        }
    }

    #[test]
    fn a_mask_holds_one_bullet_per_grapheme_of_the_text(
        ops in mask_ops(prop_oneof!["a", "e", "\u{301}", "\u{200d}", "\u{1f469}", "\u{1f1f3}", "\u{1f1f5}"].boxed()),
    ) {
        crate::TextSystem::bundled_only().install();
        let (editor, value) = line_editor(true);
        for op in &ops {
            apply(&editor, op, true);
            let text = editor.text();
            prop_assert_eq!(value.get(), text.clone());
            if editor.is_masked() {
                let raw = editor.raw_text();
                prop_assert!(raw.chars().all(|c| c == MASK), "{:?}", raw);
                prop_assert_eq!(raw.chars().count(), grapheme_index(&text, text.len()), "for {:?}", text);
                let range = editor.selection();
                prop_assert!(range.end <= raw.len() && range.start % MASK.len_utf8() == 0);
            } else {
                prop_assert_eq!(editor.raw_text(), text);
            }
        }
    }
}

#[test]
fn a_masked_preedit_cursor_sits_on_the_bullet_of_its_grapheme() {
    crate::TextSystem::bundled_only().install();
    let (editor, _) = line_editor(true);
    editor.insert("a");
    let bullet = MASK.len_utf8();
    for (cursor, bullets) in [((1, 1), 1), ((3, 3), 1), ((4, 4), 2), ((0, 4), 0)] {
        editor.compose("e\u{301}x", Some(cursor));
        assert_eq!(
            editor.raw_text().chars().count(),
            3,
            "one bullet per grapheme"
        );
        let start = bullet + bullets * bullet;
        let end = bullet + if cursor.0 == cursor.1 { bullets } else { 2 } * bullet;
        assert_eq!(editor.selection(), start..end, "for the cursor {cursor:?}");
    }
}

#[test]
fn setting_a_masked_caret_range_counts_bullet_bytes() {
    crate::TextSystem::bundled_only().install();
    let (editor, value) = line_editor(false);
    editor.set_text("aé中z");
    editor.set_masked(true);
    assert_eq!(editor.raw_text(), "••••");
    editor.set_caret_range(crate::CaretRange::new(8, 4));
    assert_eq!(editor.caret_range(), crate::CaretRange::new(6, 3));
    assert_eq!(editor.selection(), 3..6);
    assert_eq!(editor.selected_text(), None);
    editor.insert("Q");
    assert_eq!(value.get(), "aQ中z");
    assert_eq!(editor.raw_text(), "••••");
    assert_eq!(
        editor.caret_range(),
        crate::CaretRange::with_affinity(6, 6, smudge_core::semantics::TextAffinity::Upstream)
    );
    editor.set_caret_range(crate::CaretRange::at(10));
    assert_eq!(editor.caret_range(), crate::CaretRange::at(9));
    editor.insert("R");
    assert_eq!(value.get(), "aQ中Rz");
    editor.set_caret_range(crate::CaretRange::new(usize::MAX, 1));
    assert_eq!(editor.caret_range(), crate::CaretRange::new(15, 0));
    editor.insert("done");
    assert_eq!(value.get(), "done");
}

proptest! {
    #[test]
    fn rope_edits_and_history_match_string_and_fresh_paragraph_prefixes(
        initial in text(),
        operations in proptest::collection::vec((0u8..5, any::<usize>(), any::<usize>(), text()), 1..28),
    ) {
        crate::TextSystem::bundled_only().install();
        let value = smudge_core::reactive::RwSignal::new(String::new());
        let editor = Editor::new(value.clone());
        let style = crate::TextStyle::default();
        let width = Some(43.0);
        editor.set_style(&style);
        editor.set_wrap_width(width);
        editor.set_text(&initial);
        let mut expected = initial;
        let mut undo = Vec::new();
        let mut redo = Vec::new();
        for (kind, a, b, insertion) in operations {
            match kind {
                0 => {
                    if let Some(previous) = undo.pop() {
                        redo.push(std::mem::replace(&mut expected, previous));
                    }
                    editor.undo();
                }
                1 => {
                    if let Some(next) = redo.pop() {
                        undo.push(std::mem::replace(&mut expected, next));
                    }
                    editor.redo();
                }
                _ => {
                    let a = boundary(&expected, a % (expected.len() + 1));
                    let b = boundary(&expected, b % (expected.len() + 1));
                    let range = a.min(b)..a.max(b);
                    editor.set_caret_range(super::CaretRange::new(a, b));
                    if expected[range.clone()] != insertion {
                        undo.push(expected.clone());
                        redo.clear();
                        expected.replace_range(range, &insertion);
                    }
                    if insertion.is_empty() {
                        editor.delete_selection();
                    } else {
                        editor.paste(&insertion);
                    }
                }
            }
            prop_assert_eq!(editor.text(), expected.as_str());
            prop_assert_eq!(value.get(), expected.as_str());

            let direct = crate::TextSystem::with(|system| {
                let mut bytes = 0;
                let mut height = 0.0f64;
                let mut max_width = 0.0f32;
                let mut prefixes = Vec::new();
                for paragraph in expected.split('\n') {
                    let mut layout = crate::TextLayout::build(paragraph, &style, Default::default(), system);
                    layout.rebreak_editor(width, None);
                    let size = layout.size();
                    prefixes.push((bytes..bytes + paragraph.len(), height as f32, size));
                    bytes += paragraph.len() + 1;
                    height += f64::from(size.height);
                    max_width = max_width.max(size.width);
                }
                (prefixes, smudge_core::geometry::Size::new(max_width, height as f32))
            });
            let mut observed = Vec::new();
            editor.paragraphs(|paragraph| {
                observed.push((paragraph.byte_range(), paragraph.offset().y, paragraph.size()));
            });
            prop_assert_eq!(observed, direct.0);
            prop_assert_eq!(editor.layout_size(), direct.1);
        }
    }
}

#[test]
fn caret_range_reports_the_visual_affinity_an_external_move_stored() {
    use crate::CaretRange;
    use smudge_core::reactive::RwSignal;
    use smudge_core::semantics::TextAffinity;

    let editor = Editor::new(RwSignal::new(String::new()));
    editor.set_text("first second");
    let upstream = CaretRange::with_affinity(6, 6, TextAffinity::Upstream);
    editor.set_caret_range(upstream);
    assert_eq!(editor.caret_range(), upstream);
}

#[test]
fn an_active_word_selection_does_not_reuse_mask_bytes_after_unmasking() {
    use smudge_core::reactive::RwSignal;

    crate::TextSystem::bundled_only().install();
    let editor = Editor::single_line(RwSignal::new(String::new()));
    editor.set_text("aéz");
    editor.set_masked(true);
    editor.select_word_at_point(0.0, 0.0);
    assert_eq!(editor.selection(), 0..9, "the mask exposes three bullets");
    editor.set_masked(false);
    assert_eq!(editor.selection(), 0..4);
    editor.extend_to_point(4.0, 0.0);
    let selection = editor.selection();
    assert!(
        editor.raw_text().get(selection.clone()).is_some(),
        "unmasked range uses old bullet bytes: {selection:?}"
    );
}

fn restored_vertical_target(redo: bool, resize: bool) {
    let text = if resize {
        "0123456789\n0123456789\n0123456789"
    } else {
        "0123456789\n0\n0123456789"
    };
    let editor = editor_with(text);
    let mut style = crate::TextStyle {
        family: crate::GenericFamily::Monospace.into(),
        size: 12.0,
        ..crate::TextStyle::default()
    };
    editor.set_style(&style);
    if redo {
        editor.insert("!");
    }
    editor.set_caret_range(super::CaretRange::at(6));
    editor.move_down();
    let saved = editor.caret_range();
    let saved_text = editor.text();
    assert_eq!(saved.caret, if resize { 17 } else { 12 });

    if redo {
        editor.undo();
    } else {
        editor.insert("!");
    }
    if resize {
        style.size = 24.0;
    } else {
        style.color = smudge_core::geometry::Color::BLACK.into();
    }
    editor.set_style(&style);
    if redo {
        editor.redo();
    } else {
        editor.undo();
    }
    assert_eq!(editor.text(), saved_text);
    assert_eq!(editor.caret_range(), saved);
    editor.move_down();
    assert_eq!(editor.caret_range().caret, if resize { 28 } else { 19 });
}

#[test]
fn undo_restores_a_vertical_target_only_when_its_metrics_still_match() {
    restored_vertical_target(false, false);
    restored_vertical_target(false, true);
}

#[test]
fn redo_restores_a_vertical_target_only_when_its_metrics_still_match() {
    restored_vertical_target(true, false);
    restored_vertical_target(true, true);
}

#[test]
fn recoloring_an_editor_preserves_its_target_across_a_short_line() {
    let editor = editor_with("0123456789\n0\n0123456789");
    editor.set_caret_range(super::CaretRange::at(6));
    editor.move_down();
    assert_eq!(editor.caret_range().caret, 12);
    editor.set_style(&crate::TextStyle {
        color: smudge_core::geometry::Color::BLACK.into(),
        ..crate::TextStyle::default()
    });
    editor.move_down();
    assert_eq!(editor.caret_range().caret, 19);
}

#[test]
fn the_caret_after_a_tab_stands_where_the_text_goes_on() {
    let caret = |text: &str, at: usize| {
        let editor = editor_with(text);
        editor.set_caret_range(crate::CaretRange::at(at));
        editor
            .cursor_geometry(1.0)
            .expect("the editor has a caret")
            .x0
    };

    let tabbed = caret("a\tb", 2);

    assert!((tabbed - caret("a    b", 5)).abs() < 0.01);
    assert!(tabbed > caret("a\tb", 1), "the tab has a width");
}

/// Pieces of text and of edits, so that ranges land inside characters and
/// line breaks go in and out.
fn wide_text() -> impl Strategy<Value = String> {
    proptest::collection::vec(prop_oneof!["a", "\u{e9}", "\u{1f600}", "\n"], 0..10)
        .prop_map(|pieces| pieces.concat())
}

/// Edits whose offsets can lie anywhere, also outside the text.
fn loose_edits() -> impl Strategy<Value = Vec<(std::ops::Range<usize>, String)>> {
    let edit = (0usize..30, 0usize..30, wide_text()).prop_map(|(a, b, new)| (a..b, new));
    proptest::collection::vec(edit, 0..5)
}

/// Returns `text` with `edits` in it, one string cut and pasted from left to
/// right, and the ranges they really have.
fn replaced(text: &str, edits: &[(std::ops::Range<usize>, String)]) -> String {
    let mut ordered: Vec<_> = edits
        .iter()
        .map(|(range, new)| (boundary(text, range.start), boundary(text, range.end), new))
        .collect();
    ordered.sort_by_key(|(start, ..)| *start);
    let (mut out, mut read) = (String::new(), 0);
    for (start, end, new) in ordered {
        let start = start.max(read);
        out.push_str(&text[read..start]);
        out.push_str(new);
        read = end.max(start);
    }
    out + &text[read..]
}

fn borrowed(edits: &[(std::ops::Range<usize>, String)]) -> Vec<(std::ops::Range<usize>, &str)> {
    let edits = edits.iter();
    edits
        .map(|(range, new)| (range.clone(), new.as_str()))
        .collect()
}

proptest! {
    #[test]
    fn replacing_several_ranges_is_one_step_that_undo_and_redo_carry_whole(
        initial in wide_text(),
        selected in (0usize..30, 0usize..30),
        edits in loose_edits(),
        (anchor, caret) in (0usize..60, 0usize..60),
        composing in any::<bool>(),
    ) {
        crate::TextSystem::bundled_only().install();
        let value = smudge_core::reactive::RwSignal::new(String::new());
        let editor = Editor::new(value.clone());
        editor.set_style(&crate::TextStyle::default());
        editor.set_text(&initial);
        editor.set_caret_range(super::CaretRange::new(selected.0, selected.1));
        let before = editor.caret_range();
        if composing && before.anchor == before.caret {
            editor.compose("xy", Some((1, 1)));
        }

        let after = super::CaretRange::new(anchor, caret);
        editor.replace_ranges(&borrowed(&edits), after);

        let expected = replaced(&initial, &edits);
        let ends = (boundary(&expected, anchor), boundary(&expected, caret));
        prop_assert!(!editor.is_composing());
        prop_assert_eq!(editor.text(), expected.as_str());
        prop_assert_eq!(value.get(), expected.as_str());
        let range = editor.caret_range();
        prop_assert_eq!((range.anchor, range.caret), ends);

        if expected != initial {
            editor.undo();
            prop_assert_eq!(editor.text(), initial.as_str());
            prop_assert_eq!(value.get(), initial.as_str());
            let range = editor.caret_range();
            prop_assert_eq!((range.anchor, range.caret), (before.anchor, before.caret));
            editor.redo();
            prop_assert_eq!(editor.text(), expected.as_str());
            let range = editor.caret_range();
            prop_assert_eq!((range.anchor, range.caret), ends);
        }
    }

    #[test]
    fn replacing_ranges_of_bullets_replaces_the_text_they_hide(
        initial in "[a\u{e9}\u{1f600}]{0,8}",
        edits in proptest::collection::vec((0usize..10, 0usize..10, "[a\u{e9}\u{1f600}]{0,3}"), 0..4),
        (anchor, caret) in (0usize..16, 0usize..16),
    ) {
        crate::TextSystem::bundled_only().install();
        let bullet = MASK.len_utf8();
        let place = |text: &str, index: usize| {
            text.char_indices().nth(index).map_or(text.len(), |(at, _)| at)
        };
        let (masked, value) = line_editor(true);
        masked.set_text(&initial);
        let hidden: Vec<_> = edits
            .iter()
            .map(|(a, b, new)| (a * bullet..b * bullet, new.clone()))
            .collect();
        let shown: Vec<_> = edits
            .iter()
            .map(|(a, b, new)| (place(&initial, *a)..place(&initial, *b), new.clone()))
            .collect();

        masked.replace_ranges(
            &borrowed(&hidden),
            super::CaretRange::new(anchor * bullet, caret * bullet),
        );

        let expected = replaced(&initial, &shown);
        prop_assert_eq!(value.get(), expected.as_str());
        prop_assert_eq!(masked.raw_text().chars().count(), expected.chars().count());
        prop_assert!(masked.raw_text().chars().all(|c| c == MASK));
        let most = expected.chars().count();
        let range = masked.caret_range();
        prop_assert_eq!(
            (range.anchor, range.caret),
            (anchor.min(most) * bullet, caret.min(most) * bullet)
        );
    }

    #[test]
    fn a_copy_that_follows_the_paragraph_changes_stays_equal_to_the_text(
        initial in text(),
        batches in proptest::collection::vec(
            proptest::collection::vec((0u8..6, 0usize..30, 0usize..30, text()), 0..4),
            1..8,
        ),
    ) {
        crate::TextSystem::bundled_only().install();
        let editor = editor_with(&initial);
        editor.take_paragraph_change();
        let paragraphs = |editor: &Editor| {
            let text = editor.raw_text();
            text.split('\n').map(String::from).collect::<Vec<_>>()
        };
        let mut copy = paragraphs(&editor);
        for batch in batches {
            for (kind, a, b, new) in batch {
                editor.set_caret_range(super::CaretRange::new(a, b));
                match kind {
                    0 => editor.undo(),
                    1 => editor.redo(),
                    2 => editor.compose(&new, None),
                    3 => editor.set_text(&new),
                    4 => editor.replace_ranges(
                        &[(a..b, new.as_str()), (b..a, "\n"), (0..1, "z")],
                        super::CaretRange::at(a),
                    ),
                    _ => editor.paste(&new),
                }
            }
            if let Some(change) = editor.take_paragraph_change() {
                let gone = change.first..change.first + change.removed;
                let new = change.first..change.first + change.inserted;
                copy.splice(gone, new.map(|at| editor.text_in(editor.paragraph_range(at))));
            }
            prop_assert_eq!(&copy, &paragraphs(&editor));
            prop_assert_eq!(copy.len(), editor.paragraph_count());
        }
    }
}

#[test]
fn a_replacement_of_ranges_joins_no_typing_around_it() {
    let editor = editor_with("");
    editor.insert("a");
    editor.insert("b");
    editor.replace_ranges(&[(0..0, "- ")], super::CaretRange::at(4));
    editor.insert("c");
    assert_eq!(editor.text(), "- abc");
    editor.undo();
    assert_eq!(editor.text(), "- ab");
    editor.undo();
    assert_eq!(editor.text(), "ab");
    editor.undo();
    assert_eq!(editor.text(), "");
}

#[test]
fn a_replacement_of_ranges_stops_at_the_longest_text() {
    let editor = editor_with("one\ntwo");
    editor.set_max_length(10);
    editor.replace_ranges(&[(0..0, "--"), (4..4, "--")], super::CaretRange::at(11));
    assert_eq!(editor.text(), "--one\n-two");
    assert_eq!(editor.caret_range().caret, 10);

    editor.set_max_length(3);
    editor.replace_ranges(&[(0..2, ""), (6..7, "+")], super::CaretRange::at(0));
    assert_eq!(
        editor.text(),
        "one\ntwo",
        "a text that is too long only gets shorter"
    );
}

#[test]
fn a_selection_alone_makes_no_step_to_undo() {
    let editor = editor_with("");
    editor.insert("word");
    editor.replace_ranges(&[], super::CaretRange::new(0, 2));
    assert_eq!(editor.selection(), 0..2);
    editor.undo();
    assert_eq!(editor.text(), "");
}

#[test]
fn a_one_line_editor_flattens_the_replaced_ranges() {
    crate::TextSystem::bundled_only().install();
    let (editor, value) = line_editor(false);
    editor.set_text("ab");
    editor.replace_ranges(&[(1..1, "\r\n")], super::CaretRange::at(9));
    assert_eq!(value.get(), "a b");
    assert_eq!(editor.caret_range().caret, 3);
}

#[test]
fn paragraphs_are_found_by_offset_and_by_index() {
    let editor = editor_with("ab\n\u{e9}d\n");
    assert_eq!(editor.paragraph_count(), 3);
    let indices: Vec<_> = [0, 2, 3, 6, 7, 99]
        .iter()
        .map(|at| editor.paragraph_at(*at))
        .collect();
    assert_eq!(indices, [0, 0, 1, 1, 2, 2]);
    assert_eq!(editor.paragraph_range(1), 3..6);
    assert_eq!(editor.text_in(3..6), "\u{e9}d");
    assert_eq!(editor.text_in(4..99), "\u{e9}d\n", "inside a character");
    assert_eq!(editor.paragraph_range(9), 7..7);
}
