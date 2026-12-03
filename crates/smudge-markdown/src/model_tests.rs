use super::*;

/// Parses `block` as one that starts the source.
fn parse(block: &str, before: &[Definition], after: &[Definition]) -> Parsed {
    super::parse(block, 0, before, after)
}

/// Parses `usage` as the block after `source`, a blank line apart, with
/// the definitions of `source` written back as `defined`.
fn rewritten(source: &str, usage: &str, defined: &[Definition]) -> Parsed {
    super::parse(usage, source.len() + 1, defined, &[])
}

/// The destination of the first link in `nodes`.
fn first_link(nodes: &[Node]) -> Option<String> {
    nodes.iter().find_map(|node| match node {
        Node::Paragraph { text, .. } => text.iter().find_map(|run| run.link.clone()),
        _ => None,
    })
}

/// The definitions `text` holds.
fn definitions(text: &str) -> Vec<Definition> {
    parse(text, &[], &[]).definitions
}

#[test]
fn a_reference_resolves_through_a_definition_after_the_block() {
    let before = parse("see [docs]\n", &[], &[]);
    assert_eq!(first_link(&before.nodes), None, "no definition yet");
    let after = parse(
        "see [docs]\n",
        &[],
        &definitions("[docs]: <https://example.com>\n"),
    );
    assert_eq!(
        first_link(&after.nodes).as_deref(),
        Some("https://example.com")
    );
    assert!(after.definitions.is_empty(), "the block defines nothing");
}

#[test]
fn the_first_definition_of_a_label_wins() {
    let parsed = parse(
        "[a]: /second\n\nsee [a]\n",
        &definitions("[a]: </first>\n"),
        &[],
    );
    assert_eq!(first_link(&parsed.nodes).as_deref(), Some("/first"));
    assert!(
        parsed.definitions.is_empty(),
        "a definition an earlier block holds is not the block's own"
    );
}

#[test]
fn a_definition_written_back_parses_to_the_same_link() {
    let source = "[Odd Label]: <a b&amp;\\<c> \"say \\\"hi\\\" & go\"\n";
    let defined = definitions(source);
    assert_eq!(defined.len(), 1);
    let original = parse(&format!("{source}\n[odd label]\n"), &[], &[]);
    let rewritten = rewritten(source, "[odd label]\n", &defined);
    assert_eq!(original.nodes, rewritten.nodes);
    assert!(rewritten.definitions.is_empty());
    assert!(first_link(&rewritten.nodes).is_some());
}

#[test]
fn a_tight_list_item_keeps_its_text_outside_a_paragraph() {
    assert_eq!(
        document("- a\n- b\n"),
        [Node::List {
            at: 0,
            start: None,
            items: vec![
                ListItem {
                    task: None,
                    blocks: vec![Node::Text {
                        image: None,
                        at: 0,
                        text: vec![Inline {
                            text: String::from("a"),
                            ..Inline::default()
                        }],
                    }],
                },
                ListItem {
                    task: None,
                    blocks: vec![Node::Text {
                        image: None,
                        at: 4,
                        text: vec![Inline {
                            text: String::from("b"),
                            ..Inline::default()
                        }],
                    }],
                },
            ],
        }]
    );
}

#[test]
fn a_later_definition_leaves_a_block_that_ends_open_as_it_was() {
    let later = definitions("[x]: /y\n");
    for block in ["- ```\n", "> ```\n", "    code\n", "<!-- open\n"] {
        assert_eq!(
            parse(block, &[], &later).nodes,
            document(block),
            "{block:?}"
        );
    }
}

#[test]
fn a_later_definition_does_not_override_the_block_s_own() {
    let parsed = parse("[a]: /own\n\nsee [a]\n", &[], &definitions("[a]: /later\n"));
    assert_eq!(first_link(&parsed.nodes).as_deref(), Some("/own"));
    assert_eq!(parsed.definitions.len(), 1);
}

#[test]
fn a_label_that_ends_in_a_backslash_is_written_back_whole() {
    let source = "[odd\\\n]: /x\n";
    let defined = definitions(source);
    assert_eq!(defined.len(), 1);
    let original = parse(&format!("{source}\n[odd\\\n]\n"), &[], &[]);
    let rewritten = rewritten(source, "[odd\\\n]\n", &defined);
    assert_eq!(original.nodes, rewritten.nodes);
    assert!(first_link(&rewritten.nodes).is_some());
}

#[test]
fn a_definition_with_decoded_line_breaks_is_written_back_whole() {
    let source = "[x]: <a&#10;b> \"t&#13;u\"\n";
    let defined = definitions(source);
    assert_eq!(defined.len(), 1);
    let original = parse(&format!("{source}\n[x]\n"), &[], &[]);
    let rewritten = rewritten(source, "[x]\n", &defined);
    assert_eq!(original.nodes, rewritten.nodes);
    assert_eq!(first_link(&rewritten.nodes).as_deref(), Some("a\nb"));
}

#[test]
fn a_label_of_the_longest_length_ending_in_escaped_backslashes_is_written_back_whole() {
    let label = format!("{} \\\\", "\\!".repeat(498));
    let source = format!("[{label}]: /ok\n");
    let usage = format!("[{label}]\n");
    let defined = definitions(&source);
    assert_eq!(defined.len(), 1);
    let original = parse(&format!("{source}\n{usage}"), &[], &[]);
    let rewritten = rewritten(&source, &usage, &defined);
    assert_eq!(first_link(&original.nodes).as_deref(), Some("/ok"));
    assert_eq!(original.nodes, rewritten.nodes);
}

#[test]
fn task_lists_keep_mixed_nested_and_loose_item_state_without_marker_text() {
    fn collect(nodes: &[Node], depth: usize, out: &mut Vec<(usize, Option<bool>, String)>) {
        for node in nodes {
            if let Node::List { items, .. } = node {
                for item in items {
                    let text = item
                        .blocks
                        .iter()
                        .filter_map(|node| match node {
                            Node::Text { text, .. } | Node::Paragraph { text, .. } => Some(text),
                            _ => None,
                        })
                        .flat_map(|text| text.iter().map(|run| run.text.as_str()))
                        .collect();
                    out.push((depth, item.task, text));
                    collect(&item.blocks, depth + 1, out);
                }
            }
        }
    }

    let fixtures = [
        (
            "- [ ] pending\n- ordinary\n  - [x] nested\n  - nested ordinary\n- [X] done\n",
            vec![
                (0, Some(false), "pending"),
                (0, None, "ordinary"),
                (1, Some(true), "nested"),
                (1, None, "nested ordinary"),
                (0, Some(true), "done"),
            ],
        ),
        (
            "1. [x] outer\n\n   continuation\n\n   - [ ] inner\n\n   - ordinary child\n\n2. ordinary sibling\n\n3. [ ] pending sibling\n",
            vec![
                (0, Some(true), "outercontinuation"),
                (1, Some(false), "inner"),
                (1, None, "ordinary child"),
                (0, None, "ordinary sibling"),
                (0, Some(false), "pending sibling"),
            ],
        ),
    ];
    for (source, expected) in fixtures {
        let mut actual = Vec::new();
        collect(&document(source), 0, &mut actual);
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(depth, task, text)| (depth, task, String::from(text)))
            .collect();
        assert_eq!(actual, expected, "{source:?}");
    }

    let mut source = String::new();
    for depth in 0..MAX_DEPTH + 8 {
        let checked = if depth == MAX_DEPTH + 7 { 'x' } else { ' ' };
        source.push_str(&format!("{}- [{checked}] item\n", "  ".repeat(depth)));
    }
    let mut flattened = Vec::new();
    collect(&document(&source), 0, &mut flattened);
    assert_eq!(flattened.len(), MAX_DEPTH);
    assert!(flattened.iter().all(|(_, task, _)| *task == Some(false)));
    let text: String = flattened.into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(text, "item".repeat(MAX_DEPTH + 8));
}

#[test]
fn strikethrough_runs_stop_at_style_boundaries_and_keep_nested_styles() {
    let nodes = document("plain ~~gone **bold** *soft* [link](/target)~~ tail ~~end~~.\n");
    let [Node::Paragraph { text, .. }] = nodes.as_slice() else {
        panic!("expected one paragraph");
    };
    let runs: Vec<_> = text
        .iter()
        .map(|run| {
            (
                run.text.as_str(),
                run.strikethrough,
                run.strong,
                run.emphasis,
                run.link.as_deref(),
                run.link_number,
            )
        })
        .collect();
    assert_eq!(
        runs,
        [
            ("plain ", false, false, false, None, 0),
            ("gone ", true, false, false, None, 0),
            ("bold", true, true, false, None, 0),
            (" ", true, false, false, None, 0),
            ("soft", true, false, true, None, 0),
            (" ", true, false, false, None, 0),
            ("link", true, false, false, Some("/target"), 1),
            (" tail ", false, false, false, None, 0),
            ("end", true, false, false, None, 0),
            (".", false, false, false, None, 0),
        ]
    );
}

#[test]
fn inline_code_preserves_literal_text_and_surrounding_styles() {
    let nodes =
        document("plain `~~literal~~` **`strong`** *`soft`* ~~`gone`~~ [`linked`](/code) end\n");
    let [Node::Paragraph { text, .. }] = nodes.as_slice() else {
        panic!("expected one paragraph");
    };
    let runs: Vec<_> = text
        .iter()
        .filter(|run| !run.text.trim().is_empty())
        .map(|run| {
            (
                run.text.as_str(),
                run.code,
                run.strong,
                run.emphasis,
                run.strikethrough,
                run.link.as_deref(),
                run.link_number,
            )
        })
        .collect();
    assert_eq!(
        runs,
        [
            ("plain ", false, false, false, false, None, 0),
            ("~~literal~~", true, false, false, false, None, 0),
            ("strong", true, true, false, false, None, 0),
            ("soft", true, false, true, false, None, 0),
            ("gone", true, false, false, true, None, 0),
            ("linked", true, false, false, false, Some("/code"), 1),
            (" end", false, false, false, false, None, 0),
        ]
    );
}

#[test]
fn tables_preserve_left_center_right_and_unspecified_column_alignment() {
    let nodes = document(
        "| left | center | right | plain |\n| :--- | :---: | ---: | --- |\n| a | b | c | d |\n",
    );
    let [
        Node::Table {
            alignments,
            head,
            rows,
            ..
        },
    ] = nodes.as_slice()
    else {
        panic!("expected one table");
    };
    assert_eq!(
        alignments,
        &[
            Alignment::Left,
            Alignment::Center,
            Alignment::Right,
            Alignment::None,
        ]
    );
    let texts = |cells: &[Vec<Inline>]| -> Vec<String> {
        cells
            .iter()
            .map(|cell| cell.iter().map(|run| run.text.as_str()).collect())
            .collect()
    };
    assert_eq!(texts(head), ["left", "center", "right", "plain"]);
    assert_eq!(rows.len(), 1);
    assert_eq!(texts(&rows[0]), ["a", "b", "c", "d"]);
}

#[test]
fn shared_code_text_appends_without_losing_blank_or_partial_lines() {
    let text = CodeText::from("first\n\npart");
    let published = text.clone();
    text.append("ial\n\n");
    assert_eq!(published.text(), "first\n\npartial\n\n");
    assert_eq!(published.lines_len(), 4);
    assert_eq!(
        (0..4)
            .map(|line| published.line(line).unwrap())
            .collect::<Vec<_>>(),
        ["first", "", "partial", ""]
    );
    assert!(published.line(4).is_none());
    let equal = CodeText::from("first\n\npartial\n\n");
    assert_eq!(published, equal);
    equal.append("different");
    assert_ne!(published, equal);
    let empty = CodeText::default();
    assert_eq!(empty.lines_len(), 0);
    empty.append("\n");
    assert_eq!(empty.lines_len(), 1);
    assert_eq!(empty.line(0).as_deref(), Some(""));
    empty.append("tail");
    assert_eq!(empty.line(1).as_deref(), Some("tail"));
}

#[test]
fn a_retained_prefix_preserves_definition_order_and_block_offsets() {
    let earlier = definitions("[FIRST]: /earlier\n[old]: /old\n");
    let later = definitions("[first]: /later\n[own]: /later-own\n[new]: /new\n");
    let mut prefix = String::new();
    for definition in earlier {
        definition.extend_prefix(&mut prefix);
    }
    let block = "[own]: /own\n\n[first] [own] [new] [old]\n";
    let parsed = parse_prefixed(block, 123, &prefix, &later);
    let [Node::Paragraph { at, text, .. }] = parsed.nodes.as_slice() else {
        panic!("expected one paragraph");
    };
    assert_eq!(*at, 136);
    assert_eq!(
        text.iter()
            .filter_map(|run| run.link.as_deref())
            .collect::<Vec<_>>(),
        ["/earlier", "/own", "/new", "/old"]
    );
    assert_eq!(parsed.definitions.len(), 1);
}

#[test]
fn resolved_and_missing_reference_labels_share_parser_whitespace_normalization() {
    for (usage, definition, normalized) in [
        ("[ \tMiXeD \n Label\t ]", "MIXED LABEL", "MiXeD Label"),
        ("[visible][ MiXeD\tLabel ]", "mixed label", "MiXeD Label"),
        ("[ MiXeD\tLabel ][]", "mixed label", "MiXeD Label"),
        ("![alt][ MiXeD\tLabel ]", "mixed label", "MiXeD Label"),
        ("| [MiXeD\\|Label] |\n| --- |", "mixed|label", "MiXeD|Label"),
        ("> [MiXeD\n> Label]", "mixed label", "MiXeD Label"),
        ("[MiXeD\u{a0}Label]", "mixed\u{a0}label", "MiXeD\u{a0}Label"),
    ] {
        let missing = parse(usage, &[], &[]);
        assert_eq!(missing.labels, [normalized], "missing {usage:?}");
        let defined = definitions(&format!("[{definition}]: /target\n"));
        let resolved = parse(usage, &defined, &[]);
        assert_eq!(resolved.labels, [normalized], "resolved {usage:?}");
        assert_ne!(resolved.nodes, missing.nodes, "{usage:?}");
    }
}

#[test]
fn a_code_block_keeps_the_first_word_of_its_info_string_as_its_language() {
    let language = |source: &str| match document(source).as_slice() {
        [Node::Code { language, .. }] => language.clone(),
        _ => panic!("expected one code block"),
    };
    assert_eq!(
        language("```rust\nfn main() {}\n```\n").as_deref(),
        Some("rust")
    );
    assert_eq!(
        language("~~~ python title=\"run.py\" {.numbered}\nprint()\n~~~\n").as_deref(),
        Some("python")
    );
    assert_eq!(language("```\nplain\n```\n"), None);
    assert_eq!(language("    indented\n"), None);
}
