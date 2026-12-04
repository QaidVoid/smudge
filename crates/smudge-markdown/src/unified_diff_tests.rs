use super::{DiffKind::*, DiffLine, DiffParseError, parse};
use proptest::prelude::*;
use std::fmt::Write;

fn row(
    kind: super::DiffKind,
    text: &str,
    old: Option<u64>,
    new: Option<u64>,
    no_newline: bool,
) -> DiffLine<'_> {
    DiffLine {
        kind,
        text,
        old,
        new,
        no_newline,
    }
}

#[test]
fn reads_file_headers_hunk_headings_and_numbered_text_across_files() {
    let patch = concat!(
        "preamble\r\nIndex: first\r\nindex metadata\r\n",
        "--- first\tdate\r\n+++ first\tdate\r\n",
        "@@ -7,2 +9,2 @@ heading\r\n same\r\n--- deleted\r\n+++ added\r\n",
        "@@ -20 +22 @@\r\n also same\r\n",
        "diff second\r\nnew file mode 100644\r\n--- /dev/null\r\n+++ second\r\n",
        "@@ -0,0 +1 @@\r\n+λ"
    );
    assert_eq!(
        parse(patch).unwrap(),
        [
            row(File, "--- first\tdate", None, None, false),
            row(File, "+++ first\tdate", None, None, false),
            row(Hunk, "@@ -7,2 +9,2 @@ heading", None, None, false),
            row(Context, "same", Some(7), Some(9), false),
            row(Removed, "-- deleted", Some(8), None, false),
            row(Added, "++ added", None, Some(10), false),
            row(Hunk, "@@ -20 +22 @@", None, None, false),
            row(Context, "also same", Some(20), Some(22), false),
            row(File, "--- /dev/null", None, None, false),
            row(File, "+++ second", None, None, false),
            row(Hunk, "@@ -0,0 +1 @@", None, None, false),
            row(Added, "λ", None, Some(1), false),
        ]
    );
}

#[test]
fn handles_zero_count_and_last_representable_line_number() {
    let patch = "@@ -0,0 +18446744073709551615,0 @@\n@@ -18446744073709551614,2 +8,0 @@\n-\n-end\n";
    assert_eq!(
        parse(patch).unwrap(),
        [
            row(
                Hunk,
                "@@ -0,0 +18446744073709551615,0 @@",
                None,
                None,
                false
            ),
            row(
                Hunk,
                "@@ -18446744073709551614,2 +8,0 @@",
                None,
                None,
                false
            ),
            row(Removed, "", Some(u64::MAX - 1), None, false),
            row(Removed, "end", Some(u64::MAX), None, false),
        ]
    );
}

#[test]
fn rejects_bad_hunk_syntax_numbers_and_range_ends() {
    for header in [
        "@@@ -1 +1 @@@",
        "@@ -1 +1 @@suffix",
        "@@ -1 +1 @",
        "@@ -+1 +1 @@",
        "@@ -1 +1,+1 @@",
        "@@ -1, +1 @@",
        "@@ -0 +1 @@",
        "@@ -1 +0,1 @@",
        "@@ -18446744073709551616,0 +0,0 @@",
        "@@ -1,18446744073709551616 +0,0 @@",
        "@@ -0,0 +18446744073709551615,2 @@",
    ] {
        let error = parse(&format!("metadata\n{header}\n")).unwrap_err();
        let error: &dyn std::error::Error = &error;
        assert_eq!(
            error.to_string(),
            "unified diff line 2: invalid hunk header",
            "{header}"
        );
    }
}

#[test]
fn rejects_truncated_hunks_and_excess_rows() {
    for (body, problem) in [
        ("-old\n", "unexpected end of patch in hunk"),
        (" same\n+extra\n", "hunk line exceeds declared count"),
        (
            " same\n--- extra\n+++ extra\n",
            "expected hunk after file header",
        ),
        (
            "-old\n-old again\n+new\n",
            "hunk line exceeds declared count",
        ),
        ("+new\n same\n", "hunk line exceeds declared count"),
    ] {
        let error: DiffParseError = parse(&format!("@@ -1 +1 @@\n{body}")).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("unified diff line 3: {problem}"),
            "{body:?}"
        );
    }
}

#[test]
fn rejects_non_body_prefixes_before_counts_are_filled() {
    for body in [
        "",
        "bare text",
        "\ttab",
        "\\ other marker",
        "@@ -4 +4 @@",
        "diff another",
    ] {
        let error = parse(&format!("@@ -1 +1 @@\n{body}\n")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "unified diff line 2: invalid hunk line prefix",
            "{body:?}"
        );
    }
}

#[test]
fn attaches_no_newline_markers_to_their_rows_without_changing_counts() {
    let patch = concat!(
        "@@ -1,2 +1,2 @@\r\n same\r\n-old\r\n\\ No newline at end of file\r\n",
        "+new\r\n\\ No newline at end of file\r\n",
        "@@ -5 +5 @@\n tail\n\\ No newline at end of file"
    );
    assert_eq!(
        parse(patch).unwrap(),
        [
            row(Hunk, "@@ -1,2 +1,2 @@", None, None, false),
            row(Context, "same", Some(1), Some(1), false),
            row(Removed, "old", Some(2), None, true),
            row(Added, "new", None, Some(2), true),
            row(Hunk, "@@ -5 +5 @@", None, None, false),
            row(Context, "tail", Some(5), Some(5), true),
        ]
    );
}

#[test]
fn preserves_body_carriage_returns_that_do_not_belong_to_the_line_ending() {
    for patch in [
        "@@ -1 +1 @@\n-old\r\n+new\n",
        "@@ -1 +1 @@\r\n-old\r\r\n+new\r\n",
    ] {
        let rows = parse(patch).unwrap();
        assert_eq!(
            rows[1..],
            [
                row(Removed, "old\r", Some(1), None, false),
                row(Added, "new", None, Some(1), false),
            ]
        );
    }
}

#[test]
fn rejects_marker_with_trailing_text() {
    for suffix in [" suffix", "\r"] {
        let patch = format!("@@ -0,0 +1 @@\n+new\n\\ No newline at end of file{suffix}\n");
        let error = parse(&patch).unwrap_err();
        assert_eq!(
            error.to_string(),
            "unified diff line 3: invalid hunk line prefix"
        );
    }
}

#[test]
fn rejects_unattached_and_duplicate_no_newline_markers() {
    for (patch, line) in [
        ("\\ No newline at end of file\n", 1),
        ("@@ -0,0 +0,0 @@\n\\ No newline at end of file\n", 2),
        (
            "@@ -0,0 +1 @@\n+new\n\\ No newline at end of file\n\\ No newline at end of file\n",
            4,
        ),
        (
            "@@ -0,0 +1 @@\n+new\ndiff another\n\\ No newline at end of file\n",
            4,
        ),
    ] {
        assert_eq!(
            parse(patch).unwrap_err().to_string(),
            format!("unified diff line {line}: misplaced no-newline marker"),
        );
    }
}

fn format_rows(rows: &[DiffLine<'_>]) -> String {
    let mut result = String::new();
    for row in rows {
        let prefix = match row.kind {
            File | Hunk => "",
            Context => " ",
            Added => "+",
            Removed => "-",
        };
        write!(result, "{prefix}{}\r\n", row.text).unwrap();
        if row.no_newline {
            result.push_str("\\ No newline at end of file\r\n");
        }
    }
    result
}

proptest! {
    #[test]
    fn formatting_parsed_rows_round_trips(
        files in prop::collection::vec(prop::collection::vec(
            (1u64..100, 1u64..100, prop::collection::vec((0u8..3, "[^\r\n]{0,20}"), 0..8), any::<bool>()),
            1..4,
        ), 1..4),
        crlf in any::<bool>(),
    ) {
        let mut patch = String::new();
        let mut expected = Vec::new();
        for (index, hunks) in files.iter().enumerate() {
            writeln!(patch, "diff file-{index}\nmetadata\n--- old/{index}\n+++ new/{index}").unwrap();
            for (start_old, start_new, lines, marker) in hunks {
                let old_count = lines.iter().filter(|(kind, _)| *kind != 1).count();
                let new_count = lines.iter().filter(|(kind, _)| *kind != 2).count();
                writeln!(patch, "@@ -{start_old},{old_count} +{start_new},{new_count} @@").unwrap();
                let (mut old_number, mut new_number) = (*start_old, *start_new);
                for (index, (kind, text)) in lines.iter().enumerate() {
                    let (kind, prefix) = [(Context, ' '), (Added, '+'), (Removed, '-')][usize::from(*kind)];
                    let old = (kind != Added).then(|| { let number = old_number; old_number += 1; number });
                    let new = (kind != Removed).then(|| { let number = new_number; new_number += 1; number });
                    let no_newline = *marker && index + 1 == lines.len();
                    writeln!(patch, "{prefix}{text}").unwrap();
                    if no_newline {
                        patch.push_str("\\ No newline at end of file\n");
                    }
                    expected.push(row(kind, text, old, new, no_newline));
                }
            }
        }
        if crlf {
            patch = patch.replace('\n', "\r\n");
        }
        let rows = parse(&patch).unwrap();
        let body: Vec<_> = rows.iter().copied().filter(|row| row.old.is_some() || row.new.is_some()).collect();
        prop_assert_eq!(body, expected);
        let formatted = format_rows(&rows);
        prop_assert_eq!(rows, parse(&formatted).unwrap());
    }
}
