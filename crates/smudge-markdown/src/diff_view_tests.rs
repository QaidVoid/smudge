#[cfg(feature = "syntax-highlighting")]
use smudge_core::theme::ColorToken;

use super::*;

#[cfg(feature = "syntax-highlighting")]
#[test]
fn each_side_of_a_hunk_has_separate_syntax_state() {
    let view = diff_view_from_unified(
        "--- a/lib.rs\n+++ b/lib.rs\n@@ -1,3 +1,3 @@\n-/* old\n+let n = 1;\n let shared = 2;\n-old tail\n+let n = 3;\n@@ -8 +8 @@\n-let n = 4;\n+let n = 5;\n",
    )
    .unwrap();
    let mut syntax = SyntaxRows::new(&view.lines, None);
    assert_color(&syntax.row(&view.lines, 3), "old", ColorToken::CODE_COMMENT);
    assert_color(&syntax.row(&view.lines, 4), "1", ColorToken::CODE_NUMBER);
    assert_color(&syntax.row(&view.lines, 5), "2", ColorToken::CODE_NUMBER);
    assert_color(
        &syntax.row(&view.lines, 6),
        "tail",
        ColorToken::CODE_COMMENT,
    );
    assert_color(&syntax.row(&view.lines, 9), "4", ColorToken::CODE_NUMBER);
    assert_color(&syntax.row(&view.lines, 10), "5", ColorToken::CODE_NUMBER);
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn explicit_language_overrides_file_headers() {
    let view =
        diff_view_from_unified("--- a/lib.rs\n+++ b/lib.rs\n@@ -1 +1 @@\n-// old\n+let n = 1;\n")
            .unwrap()
            .language("not-a-language");
    let mut syntax = SyntaxRows::new(&view.lines, view.language.as_deref());
    assert!(
        syntax
            .row(&view.lines, 4)
            .iter()
            .all(|span| span.style.color.is_none())
    );
}

/// The rows of `patch` with the language its file headers name.
fn inferred_rows(patch: &str) -> Vec<CodeLine> {
    let view = diff_view_from_unified(patch).unwrap();
    let mut syntax = SyntaxRows::new(&view.lines, None);
    (0..view.lines.len())
        .map(|index| syntax.row(&view.lines, index))
        .collect()
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn a_timestamp_on_the_null_destination_keeps_the_deleted_files_language() {
    for (old, new) in [
        ("a/code.rs", "/dev/null"),
        (
            "a/code.rs\t2026-01-02 03:04:05.000000000 +0000",
            "/dev/null\t1970-01-01 00:00:00.000000000 +0000",
        ),
        ("a/my old code.rs\t2026-01-02", "/dev/null\t"),
    ] {
        let rows = inferred_rows(&format!(
            "--- {old}\n+++ {new}\n@@ -1 +0,0 @@\n-let n = 1;\n"
        ));
        assert_color(&rows[3], "1", ColorToken::CODE_NUMBER);
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn the_destination_names_the_language_of_an_added_or_renamed_file() {
    for (old, new) in [
        ("/dev/null\t1970-01-01", "b/code.rs\t2026-01-02"),
        ("a/code\t2026-01-02", "b/my new code.rs\t2026-01-02"),
        ("a/notes.txt", "b/code.rs"),
    ] {
        let rows = inferred_rows(&format!(
            "--- {old}\n+++ {new}\n@@ -0,0 +1 @@\n+let n = 1;\n"
        ));
        assert_color(&rows[3], "1", ColorToken::CODE_NUMBER);
    }
}

#[test]
fn a_file_after_a_deletion_starts_without_its_language() {
    let deletion =
        "--- a/code.rs\t2026-01-02\n+++ /dev/null\t1970-01-01\n@@ -1 +0,0 @@\n-let n = 1;\n";
    for (old, new) in [
        ("a/LICENSE\t2026-01-02", "b/LICENSE\t2026-01-02"),
        ("a/LICENSE\t2026-01-02", "/dev/null\t1970-01-01"),
        ("/dev/null\t1970-01-01", "b/LICENSE\t2026-01-02"),
        ("a/code.rs\t2026-01-02", "b/LICENSE\t2026-01-02"),
    ] {
        let rows = inferred_rows(&format!(
            "{deletion}--- {old}\n+++ {new}\n@@ -1 +1 @@\n-let n = 1;\n+let n = 2;\n"
        ));
        for row in &rows[7..] {
            assert!(row.iter().all(|span| span.style.color.is_none()));
        }
    }
}

#[test]
fn calculated_hunks_keep_both_number_columns_and_mark_the_missing_newline() {
    let view = diff_view("a\nb", "a\nb\n");
    let lines = &view.lines;
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0].text, "@@ -1,2 +1,2 @@");
    assert_eq!((lines[1].old, lines[1].new), (Some(1), Some(1)));
    assert_eq!((lines[2].old, lines[2].new), (Some(2), None));
    assert_eq!((lines[3].old, lines[3].new), (None, Some(2)));
    let mut syntax = SyntaxRows::new(lines, None);
    let display = |row: CodeLine| {
        row.iter()
            .map(|span| span.text.as_str())
            .collect::<String>()
    };
    assert_eq!(display(syntax.row(lines, 2)), "− b  ⏎ missing");
    assert_eq!(display(syntax.row(lines, 3)), "+ b");
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn a_requested_hunk_colors_only_its_prefix_and_reuses_colored_rows() {
    use crate::highlight::HIGHLIGHTED_LINES;

    let view = diff_view_from_unified(
        "--- a/lib.rs\n+++ b/lib.rs\n@@ -0,0 +1,3 @@\n+let a = 1;\n+let b = 2;\n+let c = 3;\n@@ -0,0 +20,3 @@\n+/* comment\n+still comment\n+*/\n",
    ).unwrap();
    let lines = &view.lines;
    HIGHLIGHTED_LINES.with(|count| count.set(0));
    let mut syntax = SyntaxRows::new(lines, None);
    assert_eq!(HIGHLIGHTED_LINES.with(|count| count.get()), 0);
    let middle = syntax.row(lines, 8);
    assert_color(&middle, "still comment", ColorToken::CODE_COMMENT);
    assert_eq!(HIGHLIGHTED_LINES.with(|count| count.get()), 2);
    assert!(Rc::ptr_eq(&middle.spans, &syntax.row(lines, 8).spans));
    assert_eq!(HIGHLIGHTED_LINES.with(|count| count.get()), 2);
    syntax.row(lines, 9);
    assert_eq!(HIGHLIGHTED_LINES.with(|count| count.get()), 3);
}

#[cfg(feature = "syntax-highlighting")]
fn assert_color(spans: &[Span], part: &str, token: ColorToken) {
    assert!(
        spans
            .iter()
            .any(|span| span.text.contains(part) && span.style.color == Some(token.into())),
        "expected {part:?} in {spans:?} to use {token:?}"
    );
}
