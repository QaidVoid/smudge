use proptest::prelude::*;

use super::*;
use crate::model::Inline;
use crate::split::split;

/// Pushes `text` into a new document in pieces that end at each of `cuts`.
fn streamed(text: &str, cuts: &[usize]) -> Document {
    let mut document = Document::default();
    let mut from = 0;
    for &cut in cuts {
        let cut = cut.min(text.len());
        if cut <= from || !text.is_char_boundary(cut) {
            continue;
        }
        document.push(&text[from..cut]);
        from = cut;
    }
    document.push(&text[from..]);
    document
}

/// Every node of every block of `document`, in order.
fn all_nodes(document: &Document) -> Vec<Node> {
    document
        .blocks()
        .iter()
        .flat_map(|block| block.nodes.iter().cloned())
        .collect()
}

/// Asserts that streaming `text` in the pieces `cuts` gives the blocks of
/// splitting it at once, and the structure of parsing it whole.
fn assert_streams_like_the_whole(text: &str, cuts: &[usize]) {
    let document = streamed(text, cuts);
    let whole = normalize_line_endings(text);
    assert_eq!(document.text(), whole, "the text of {text:?}");
    let starts: Vec<usize> = document.blocks().iter().map(|block| block.start).collect();
    assert_eq!(starts, split(&whole), "the blocks of {text:?}");
    assert_eq!(
        all_nodes(&document),
        model::document(&whole),
        "the structure of {text:?}"
    );
}

#[test]
fn a_streamed_transcript_renders_as_its_whole_parse() {
    let text = "# Title\n\nSome *text* with `code` and a [link][ref].\n\n\
                - one\n- two\n\n  continued\n\n```rust\nfn main() {}\n\n```\n\n\
                > quoted\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n[ref]: /there\n";
    let cuts: Vec<usize> = (1..text.len()).step_by(3).collect();
    assert_streams_like_the_whole(text, &cuts);
}

#[test]
fn a_reference_updates_when_its_definition_arrives_three_blocks_later() {
    let mut document = Document::default();
    document.push("see [x]\n\nb\n\nc\n\nd\n\n");
    assert_eq!(
        document.blocks()[0].nodes[0],
        Node::Paragraph {
            image: None,
            at: 0,
            text: vec![Inline {
                text: String::from("see [x]"),
                ..Inline::default()
            }],
        },
        "no definition yet, so the source text shows"
    );
    let changes = document.push("[x]: /url\n\ne\n");
    assert!(
        changes.changed.contains(&0),
        "the waiting block parsed again: {changes:?}"
    );
    assert!(
        !changes.changed.contains(&1) && !changes.changed.contains(&2),
        "blocks that cite nothing kept their nodes: {changes:?}"
    );
    let Node::Paragraph { text: runs, .. } = &document.blocks()[0].nodes[0] else {
        panic!("the block is a paragraph");
    };
    assert_eq!(runs[1].link.as_deref(), Some("/url"));
}

#[test]
fn an_append_inside_the_open_block_changes_only_that_block() {
    let mut document = Document::default();
    document.push("first\n\nsecond\n\nthird\n");
    let changes = document.push("grows");
    assert_eq!(
        changes,
        Changes {
            opened: 0,
            changed: vec![2],
            code_append: None,
        }
    );
}

/// One line a generated document can hold.
fn line() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "",
        "",
        "plain words here",
        "more *emphasis* and **strong**",
        "a `code span` and [a link](/x)",
        "see [ref] and [other][ref2]",
        "![chart](/img.png)",
        "see ![in](/y) prose",
        "![ri][ref]",
        "- ![item](/item.png)",
        "[ref]: /target",
        "[ref2]: /two \"title\"",
        "[REF]: /shadowed",
        "- item",
        "* star item",
        "1. first",
        "2) second",
        "  indented two",
        "    indented four",
        "\tindented tab",
        "```",
        "```rust",
        "~~~",
        "> quoted",
        ">",
        "# heading",
        "## heading two",
        "===",
        "---",
        "***",
        "| a | b |",
        "|---|---|",
        "<div>",
        "</div>",
        "<!-- comment",
        "-->",
        "<pre>",
        "</pre>",
        "line with trailing spaces  ",
        "back\\slash",
        "carriage\rreturn",
        "crlf\r\nline",
    ])
}

/// A generated document: lines joined by newlines, with or without a
/// last one.
fn markdown() -> impl Strategy<Value = String> {
    let ordinary =
        (prop::collection::vec(line(), 0..24), any::<bool>()).prop_map(|(lines, end)| {
            let mut text = lines.join("\n");
            if end {
                text.push('\n');
            }
            text
        });
    let fences =
        (80usize..180, any::<bool>(), any::<bool>()).prop_map(|(lines, closed, before)| {
            let mut text = String::from("See [long label].\n\n");
            if before {
                text.push_str("[LONG\n LABEL]: /first\n\n");
            }
            text.push_str("```rust\n");
            text.push_str(&"let value = 123456;\n\n".repeat(lines));
            if closed {
                text.push_str("```\n\n[long label]: /late\n\nAgain [LONG LABEL]\n");
            }
            text
        });
    prop_oneof![3 => ordinary, 1 => fences]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn streaming_in_any_pieces_renders_as_the_whole_parse(
        text in markdown(),
        cuts in prop::collection::vec(0usize..8000, 0..80),
    ) {
        let mut cuts = cuts;
        cuts.sort_unstable();
        assert_streams_like_the_whole(&text, &cuts);
    }
}

#[test]
fn an_empty_list_item_does_not_take_the_paragraph_after_it() {
    let text = "-\n \u{fffd}-\r88\n `>.--";
    for cut in 1..text.len() {
        if text.is_char_boundary(cut) {
            assert_streams_like_the_whole(text, &[cut]);
        }
    }
}

#[test]
fn a_line_a_carriage_return_left_open_closes_with_the_next_text() {
    let text = "first\r\r=\r\r=!";
    for cut in 1..text.len() {
        assert_streams_like_the_whole(text, &[cut]);
    }
}

#[test]
fn a_fence_after_carriage_returns_parses_as_its_lines_do() {
    let text = "```````x\r/\r```\n code";
    for cut in 1..text.len() {
        assert_streams_like_the_whole(text, &[cut]);
    }
}

#[test]
fn a_line_feed_after_a_carriage_return_pairs_with_it_once() {
    let mut document = Document::default();
    for piece in ["a\r", "\n", "\n", "b\r", "\r\n", "c"] {
        document.push(piece);
    }
    assert_eq!(document.text(), "a\n\nb\n\nc");
}

#[test]
fn a_paragraph_that_becomes_a_definition_leaves_the_blocks_of_the_whole() {
    let text = "first\n\n[a\nlabel]: /x\n\nafter\n";
    for cut in 1..text.len() {
        assert_streams_like_the_whole(text, &[cut]);
    }
}

#[test]
fn a_bracketed_block_waits_while_every_block_after_it_could_vanish() {
    let text = "first\n\n[b\n\n[a\nlabel]: /x\n";
    for cut in 1..text.len() {
        assert_streams_like_the_whole(text, &[cut]);
    }
}

#[test]
fn a_label_closed_lines_later_turns_the_blocks_it_spans_into_one_definition() {
    let text = "[a|\n|-\n|\nb]:v";
    for cut in 1..text.len() {
        assert_streams_like_the_whole(text, &[cut]);
    }
}

#[test]
fn an_empty_push_between_a_carriage_return_and_its_line_feed_keeps_one_ending() {
    let mut document = Document::default();
    for piece in ["a\r", "", "\nb"] {
        document.push(piece);
    }
    assert_eq!(document.text(), "a\nb");
}

#[test]
fn a_streaming_definition_changes_only_the_blocks_that_cite_it() {
    let mut document = Document::default();
    document.push("See [1].\n\nPlain text.\n\nAlso plain.\n\n[1]: https://exa");
    let changes = document.push("mple.com/page");
    assert_eq!(changes.changed, [0], "only the citing block changed");
    assert_streams_like_the_whole(document.text(), &[]);
}

#[test]
fn a_line_of_unicode_whitespace_does_not_settle_an_open_label() {
    let text = "[a|\n|-\n|\n\u{a0}\nb]:v\n";
    for cut in 1..text.len() {
        if text.is_char_boundary(cut) {
            assert_streams_like_the_whole(text, &[cut]);
        }
    }
}

#[test]
fn a_definition_whose_destination_decodes_to_a_line_break_resolves_later_blocks() {
    let text = "see [x]\n\nplain\n\n[x]: <a&#10;b> \"t&#13;u\"\n";
    for cut in 1..text.len() {
        assert_streams_like_the_whole(text, &[cut]);
    }
}

#[test]
fn quotes_and_lists_nested_past_the_depth_limit_parse_and_drop() {
    for marker in ["> ", "- ", "1. "] {
        let mut document = Document::default();
        document.push(&format!("{}deep\n", marker.repeat(100_000)));
        assert_streams_like_the_whole(&format!("{}deep\n", marker.repeat(200)), &[]);
        drop(document);
    }
}

#[test]
fn an_empty_item_past_the_depth_limit_gives_its_start_to_no_later_leaf() {
    let text = format!("{}-\n\n---\n\nlater\n", "> ".repeat(32));
    assert_streams_like_the_whole(&text, &[]);
}

#[test]
fn a_thousand_code_lines_append_without_reparsing_the_open_block() {
    let mut document = Document::default();
    document.push("```rust\n");
    let nodes = document.blocks()[0].nodes.clone();
    for line in 0..1000 {
        let changes = document.push("let value = 123456;\n");
        assert_eq!(changes.changed, [0]);
        assert_eq!(
            changes.code_append,
            Some(CodeAppend {
                block: 0,
                old_lines: line,
                new_lines: line + 1,
            })
        );
    }
    assert!(document.parses <= 2, "{} document parses", document.parses);
    assert!(Rc::ptr_eq(&nodes, &document.blocks()[0].nodes));
    assert_eq!(all_nodes(&document), model::document(document.text()));
}

#[test]
fn closing_candidates_respect_fence_character_run_and_indent_edges() {
    for fence in *b"`~" {
        let marker = char::from(fence);
        for indent in 0..=5 {
            for count in 0..=5 {
                let line = format!(
                    "{}{}suffix",
                    " ".repeat(indent),
                    marker.to_string().repeat(count)
                );
                assert_eq!(
                    closing_candidate(&line, fence),
                    indent < 4 && count >= 3,
                    "{line:?}"
                );
            }
        }
        assert!(!closing_candidate(
            &format!("\t{marker}{marker}{marker}"),
            fence
        ));
        assert!(closing_candidate(
            &format!("ordinary\n   {marker}{marker}{marker}\nnext"),
            fence
        ));
        let other = if fence == b'`' { b'~' } else { b'`' };
        assert!(!closing_candidate(&marker.to_string().repeat(4), other));
    }
}

#[test]
fn a_closing_run_completed_from_a_previous_partial_line_uses_the_parser() {
    for (opening, pieces) in [
        (
            "```\n",
            vec![
                ("one\n`", true),
                ("`", true),
                ("`", false),
                ("\n\nafter\n", false),
            ],
        ),
        (
            "~~~\n",
            vec![
                ("one\n  ~", true),
                ("~", true),
                ("~", false),
                ("\n\nafter\n", false),
            ],
        ),
        (
            "````\n",
            vec![("one\n```", false), ("`", false), ("\n\nafter\n", false)],
        ),
    ] {
        let mut document = Document::default();
        document.push(opening);
        for (piece, fast) in pieces {
            let changes = document.push(piece);
            assert_eq!(changes.code_append.is_some(), fast, "{opening:?} {piece:?}");
            assert_eq!(
                all_nodes(&document),
                model::document(document.text()),
                "{opening:?} {piece:?}"
            );
        }
    }
}

#[test]
fn code_append_preserves_partial_unicode_and_blank_lines_through_crlf_chunks() {
    let mut document = Document::default();
    document.push("```\n");
    let published = document.blocks()[0].nodes.clone();
    for piece in ["α", "β\r", "\n\r", "\n", "\n", "last", " line", "\r", "\n"] {
        let changes = document.push(piece);
        assert_eq!(
            all_nodes(&document),
            model::document(document.text()),
            "{piece:?}"
        );
        if !changes.changed.is_empty() {
            assert!(changes.code_append.is_some(), "{piece:?}");
        }
    }
    let [Node::Code { text, .. }] = published.as_ref() else {
        panic!("expected a code node");
    };
    assert_eq!(text.text(), "αβ\n\n\nlast line\n");
    assert_eq!(
        (0..text.lines_len())
            .map(|line| text.line(line).unwrap())
            .collect::<Vec<_>>(),
        ["αβ", "", "", "last line"]
    );
}

#[test]
fn uncertain_or_container_fences_fall_back_without_changing_the_parse() {
    for opening in [
        " ```\n",
        "   ~~~\n",
        "> ```\n",
        "- ```\n",
        "    code\n",
        "```\n```\n",
    ] {
        let mut document = Document::default();
        document.push(opening);
        let changes = document.push("more\n");
        assert!(changes.code_append.is_none(), "{opening:?}");
        assert_eq!(
            all_nodes(&document),
            model::document(document.text()),
            "{opening:?}"
        );
    }
    for suffix in ["```trailing\n", "   ``` \n", "````\n", "\0\n"] {
        let mut document = Document::default();
        document.push("```\nline\n");
        let changes = document.push(suffix);
        assert!(changes.code_append.is_none(), "{suffix:?}");
        assert_eq!(
            all_nodes(&document),
            model::document(document.text()),
            "{suffix:?}"
        );
    }
}

#[test]
fn streamed_definitions_update_only_indexed_readers_among_many_labels() {
    let mut document = Document::default();
    let mut source = String::from("See [MiXeD Label].\n\n");
    for index in 0..300 {
        source.push_str(&format!("unrelated [other{index}]\n\n"));
    }
    source.push_str("[mixed\n label]: /first");
    document.push(&source);
    let before = document.parses;
    let changes = document.push("-extended");
    assert_eq!(changes.changed, [0]);
    assert!(
        document.parses - before <= 3,
        "{} parses",
        document.parses - before
    );
    assert_eq!(all_nodes(&document), model::document(document.text()));
    document.push("\n\n[mixed label]: /shadowed\n\nLater [MIXED LABEL]\n");
    assert_eq!(all_nodes(&document), model::document(document.text()));
}

#[test]
fn indexed_labels_keep_unicode_case_folding_and_first_definition_precedence() {
    for (reader, definition) in [
        ("STRASSE", "Straße"),
        ("Straße", "STRASSE"),
        ("SS", "ẞ"),
        ("σ", "ς"),
    ] {
        let text = format!(
            "[{reader}]\n\nplain\n\n[{definition}]: /first\n\n[{reader}]: /shadowed\n\n[{reader}]\n"
        );
        for cut in 1..text.len() {
            if text.is_char_boundary(cut) {
                assert_streams_like_the_whole(&text, &[cut]);
            }
        }
    }
}

#[test]
fn unfinished_code_indentation_is_recovered_when_content_arrives() {
    for source in [
        "```rust\n  indented two",
        "```\nline\n   \n  last\n",
        "~~~\n \t  text\n",
    ] {
        let mut document = Document::default();
        for ch in source.chars() {
            document.push(ch.encode_utf8(&mut [0; 4]));
            assert_eq!(
                all_nodes(&document),
                model::document(document.text()),
                "{:?}",
                document.text()
            );
        }
    }
}

#[test]
fn late_definitions_match_parser_normalized_labels_in_every_reference_form() {
    for (reader, label) in [
        ("[ \tStraße \n Label\t ]", "STRASSE LABEL"),
        ("[visible][ \tSTRASSE\t Label ]", "Straße Label"),
        ("[ Straße\tLabel ][]", "STRASSE LABEL"),
        ("![alt][ Straße\tLabel ]", "STRASSE LABEL"),
        ("| [Straße\\|Label] |\n| --- |", "STRASSE|LABEL"),
        ("> [Straße\n> Label]", "STRASSE LABEL"),
        ("[Straße\u{a0}Label]", "STRASSE\u{a0}LABEL"),
        ("[Straße\\!Label]", "STRASSE\\!LABEL"),
        ("[Straße&amp;Label]", "STRASSE&amp;LABEL"),
    ] {
        let mut document = Document::default();
        document.push(&format!("{reader}\n\nplain\n\n"));
        let unresolved = document.blocks()[0].nodes.clone();
        let changes = document.push(&format!("[{label}]: /first"));
        assert!(changes.changed.contains(&0), "{reader:?} {label:?}");
        assert_ne!(document.blocks()[0].nodes, unresolved, "{reader:?}");
        assert_eq!(all_nodes(&document), model::document(document.text()));
        let changes = document.push("-extended");
        assert_eq!(changes.changed, [0], "{reader:?}");
        assert_eq!(all_nodes(&document), model::document(document.text()));
        document.push(&format!("\n\n[{label}]: /shadowed\n\n{reader}\n"));
        assert_eq!(all_nodes(&document), model::document(document.text()));
        let source = document.text();
        let cuts: Vec<_> = source.char_indices().skip(1).map(|(at, _)| at).collect();
        assert_streams_like_the_whole(source, &cuts);
    }
}

#[test]
fn reader_index_does_not_merge_distinct_whitespace_escapes_or_entities() {
    for (reader, unrelated) in [("a\u{a0}b", "a b"), ("a\\!b", "a!b"), ("a&amp;b", "a&b")] {
        let mut document = Document::default();
        document.push(&format!("[{reader}]\n\nplain\n\n"));
        let unresolved = document.blocks()[0].nodes.clone();
        let before = document.parses;
        document.push(&format!("[{unrelated}]: /unrelated\n\n"));
        assert_eq!(document.parses - before, 1, "{reader:?}");
        assert_eq!(document.blocks()[0].nodes, unresolved, "{reader:?}");
        let before = document.parses;
        let changes = document.push(&format!("[{reader}]: /matching"));
        assert!(changes.changed.contains(&0), "{reader:?}");
        assert_ne!(document.blocks()[0].nodes, unresolved, "{reader:?}");
        assert!(document.parses - before <= 3, "{reader:?}");
        assert_eq!(all_nodes(&document), model::document(document.text()));
    }
}

/// Lines of footnotes, math and the blocks around them.
fn notes_and_math() -> impl Strategy<Value = String> {
    let line = prop::sample::select(vec![
        "",
        "Text[^a] and $x$ more.",
        "Cost $5 and $10.",
        "[^a]: The note $y$.",
        "[^b]:",
        "    indented $$z$$",
        "> quote[^b] $$w$$",
        "- item [^a]",
        "$$",
        "x^2",
        "| a | $b|c$ |",
        "|---|---|",
        "```",
        "    code [^a]",
        "[^a] [^A] [^ b]",
    ]);
    (prop::collection::vec(line, 0..24), any::<bool>()).prop_map(|(lines, end)| {
        let mut text = lines.join("\n");
        if end {
            text.push('\n');
        }
        text
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn streamed_footnotes_and_math_render_as_the_whole_parse(
        text in notes_and_math(),
        cuts in prop::collection::vec(0usize..400, 0..40),
    ) {
        let mut cuts = cuts;
        cuts.sort_unstable();
        assert_streams_like_the_whole(&text, &cuts);
        let mut document = Document::default();
        document.parse_math();
        let mut from = 0;
        for &cut in &cuts {
            let cut = cut.min(text.len());
            if cut > from {
                document.push(&text[from..cut]);
                from = cut;
            }
        }
        document.push(&text[from..]);
        let math: Vec<Node> = document
            .blocks()
            .iter()
            .flat_map(|block| block.math_nodes.iter().cloned())
            .collect();
        prop_assert_eq!(math, crate::model::document_with_math(&text));
    }
}

#[test]
fn a_later_definition_links_a_closed_reference_without_parsing_it_again() {
    let mut document = Document::default();
    document.push("One[^a].\n\nTwo.\n\n");
    let referring = Rc::clone(&document.blocks()[0].nodes);
    assert_eq!(document.footnotes(false).number("a"), None);
    document.push("[^a]: The note.\n");
    assert_eq!(document.footnotes(false).number("A"), Some(1));
    assert!(
        Rc::ptr_eq(&document.blocks()[0].nodes, &referring),
        "the referring block keeps its parse"
    );
}

#[test]
fn a_footnote_keeps_its_number_when_an_earlier_reference_is_defined_later() {
    let mut document = Document::default();
    document.push("[^late] then [^early].\n\n[^early]: First defined.\n\n");
    assert_eq!(document.footnotes(false).number("early"), Some(1));
    document.push("[^late]: Defined after.\n");
    assert_eq!(document.footnotes(false).number("early"), Some(1));
    assert_eq!(document.footnotes(false).number("late"), Some(2));
}

#[test]
fn a_link_label_that_starts_with_a_caret_resolves_from_a_later_block() {
    assert_streams_like_the_whole("See [^a\nb] here.\n\n[^a\nb]: /x\n", &[]);
    assert_streams_like_the_whole("See [^a\nb] here.\n\n[^a\nb]: /x\n", &[10, 19]);
}

#[test]
fn a_footnote_with_a_long_label_defined_in_another_block_links() {
    let label = "n".repeat(2000);
    let mut document = Document::default();
    document.push(&format!(
        "See [^{label}].\n\nBetween.\n\n[^{label}]: The note.\n"
    ));
    assert_eq!(
        document.blocks().len(),
        3,
        "the reference and the definition sit apart"
    );
    assert_eq!(document.footnotes(false).number(&label), Some(1));
}

#[test]
fn enabling_math_tracks_links_exposed_after_a_formula() {
    let mut document = Document::default();
    document.push("$x`$ [late] `end\n\nTail.\n\n");
    let plain = Rc::clone(&document.blocks()[0].nodes);
    document.parse_math();
    document.push("[late]: /arrived\n");
    assert!(Rc::ptr_eq(&plain, &document.blocks()[0].nodes));
    let Node::Paragraph { text, .. } = &document.blocks()[0].math_nodes[0] else {
        panic!("the first block is a paragraph");
    };
    assert!(
        text.iter()
            .any(|run| run.link.as_deref() == Some("/arrived"))
    );
}

#[test]
fn a_hidden_chain_gets_its_first_backlink_from_a_visible_mention() {
    let mut document = Document::default();
    document.parse_math();
    let chain = "$x[^a]$\n\n[^a]: See [^b].\n\n[^b]: See [^c].\n\n[^c]: End.\n\n";
    document.push(chain);
    assert_eq!(document.footnotes(false).number("c"), Some(3));
    assert!(document.footnotes(true).notes.is_empty());
    document.push("Now [^B].\n");
    let notes = document.footnotes(true);
    assert_eq!(notes.number("a"), None);
    assert_eq!(notes.number("c"), Some(1));
    assert_eq!(notes.number("b"), Some(2));
    assert_eq!(notes.notes[1].reference.1, (chain.len(), None));
}

#[test]
fn cycles_need_a_visible_root_and_duplicate_definitions_supply_no_edges() {
    let mut document = Document::default();
    document.push("[^a]: See [^b].\n[^b]: See [^A].\n[^A]: See [^extra].\n[^extra]: Unused.\n\n");
    assert!(document.footnotes(false).notes.is_empty());
    document.push("Root[^a].");
    let notes = document.footnotes(false);
    assert_eq!(notes.number("B"), Some(1));
    assert_eq!(notes.number("a"), Some(2));
    assert_eq!(notes.number("extra"), None);
}

#[test]
fn a_late_link_definition_reuses_unchanged_math_note_metadata() {
    let walks = |text: &str, math| {
        let mut document = Document::default();
        if math {
            document.parse_math();
        }
        document.push(text);
        let before = model::NOTE_WALKS.get();
        document.push("[id]: /link\n");
        model::NOTE_WALKS.get() - before
    };
    for text in [
        "$[link][id]$ and [^b].\n\nTail.\n\n",
        "$[link][id] [^a]$ and [^b].\n\nTail.\n\n",
    ] {
        assert_eq!(walks(text, true), walks(text, false));
    }
}

#[test]
fn changing_a_link_definition_inside_tex_updates_only_plain_references() {
    let mut document = Document::default();
    document.parse_math();
    document.push("$[link][id]([^b])$ and [^c].\n\n[^b]: B.\n[^c]: C.\n\n");
    for (chunk, number) in [("", None), ("[id]: /dest", Some(2)), (" junk", None)] {
        document.push(chunk);
        assert_eq!(document.footnotes(false).number("b"), number, "{chunk:?}");
        assert_eq!(document.footnotes(true).number("b"), None);
        for math in [false, true] {
            assert_eq!(document.footnotes(math).number("c"), Some(1));
        }
    }
}
