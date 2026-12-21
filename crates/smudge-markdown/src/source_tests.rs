use super::*;

#[test]
fn every_heading_paragraph_cell_and_item_is_a_leaf_in_reading_order() {
    let source = MarkdownSource::new();
    source.push("# Title\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\nend\n");
    let texts: Vec<String> = source
        .leaves(false)
        .to_vec()
        .iter()
        .map(|leaf| source.leaf_text(leaf))
        .collect();
    assert_eq!(texts, ["Title", "one", "two", "a", "b", "1", "2", "end"]);
}

#[test]
fn an_html_block_shows_no_empty_line_after_its_last() {
    let source = MarkdownSource::new();
    source.push("<div>\nhi\n</div>\n");
    let texts: Vec<String> = source
        .leaves(false)
        .to_vec()
        .iter()
        .map(|leaf| source.leaf_text(leaf))
        .collect();
    assert_eq!(texts, ["<div>\nhi\n</div>"]);
}

#[test]
fn appending_to_a_thousand_line_code_block_builds_only_new_leaves() {
    let source = MarkdownSource::new();
    source.push(&format!("```\n{}", "line\n".repeat(1_000)));
    let before = source.leaves(false);
    let built = source.shared.leaf_builds.get();
    assert_eq!(before.len(), 1_000);
    source.push("one\ntwo\nthree\n");
    assert_eq!(source.shared.leaf_builds.get() - built, 3);
    assert_eq!(before.len(), 1_000);
    let after = source.leaves(false).to_vec();
    assert_eq!(&after[..before.len()], before.to_vec());
    assert_eq!(after.len(), 1_003);
    let added: Vec<_> = after[1_000..]
        .iter()
        .map(|leaf| source.leaf_text(leaf))
        .collect();
    assert_eq!(added, ["one", "two", "three"]);
}

#[test]
fn appending_code_before_notes_builds_only_new_leaves_in_each_order() {
    for text in ["$x[^b]$ A[^n].", "A[^n]."] {
        let source = MarkdownSource::new();
        source.parse_math();
        source.push(&format!(
            "{text}\n\n[^n]: Note.\n\n[^b]: Other.\n\n~~~\n{}",
            "line\n".repeat(1_000)
        ));
        let built = source.shared.leaf_builds.get();
        source.push("one\n");
        source.push("two\n");
        assert_eq!(source.shared.leaf_builds.get() - built, 2);
        for math in [false, true] {
            let leaves = source.leaves(math).to_vec();
            let shown: Vec<_> = leaves[1_000..]
                .iter()
                .map(|leaf| source.leaf_text_in(leaf, math))
                .collect();
            let notes = source.footnotes(math).with(|notes| notes.notes.len());
            assert_eq!(shown[..3], ["line", "one", "two"]);
            assert_eq!(shown.len(), 3 + notes);
        }
    }
}

#[test]
fn block_text_uses_the_numbers_first_shown_in_each_interpretation() {
    let source = MarkdownSource::new();
    source.parse_math();
    source.push("$x[^n]$ then [^late] and [^early].\n\n[^n]: Plain.\n\n[^early]: First.\n");
    source.push("\n[^late]: Second.\n");
    assert_eq!(source.block_text(0, true), "$x[^n]$ then ² and ¹.");
    assert_eq!(source.block_text(0, false), "$x¹$ then ³ and ².");
}

#[test]
fn math_preserves_selectable_positions_and_definition_paths() {
    let text = "# Heading $h$\n\n> - $x[^a]$ and [^a]\n\n| $$u$$ | $v$ |\n|---|---|\n| [^a] | $w$ |\n\n[^a]: Note $z[^b]$.\n\n    Second paragraph.\n";
    let plain = crate::model::document(text);
    let math = crate::model::document_with_math(text);
    let positions = |nodes: &[Node]| {
        let mut out = Vec::new();
        collect_leaves(0, nodes, &mut Vec::new(), true, &mut |leaf, path| {
            out.push((leaf, path.to_vec()));
        });
        out
    };
    let plain_notes = crate::model::Notes::of(&plain);
    let math_notes = crate::model::Notes::of(&math);
    assert_ne!(plain_notes.references, math_notes.references);
    assert_eq!(plain_notes.definitions, math_notes.definitions);
    assert_eq!(positions(&plain), positions(&math));
}

#[test]
fn selection_visits_shared_definitions_in_each_views_number_order() {
    let source = MarkdownSource::new();
    source.push("$x[^a]$ [^b] and [^a].\n\n[^a]: A $x$.\n\n[^b]: B.\n");
    source.parse_math();
    for (math, expected) in [
        (false, ["$x¹$ ² and ¹.", "A $x$.", "B."]),
        (true, ["$x[^a]$ ¹ and ².", "B.", "A $x$."]),
    ] {
        let text: Vec<_> = source
            .leaves(math)
            .to_vec()
            .iter()
            .map(|leaf| source.leaf_text_in(leaf, math))
            .collect();
        assert_eq!(text, expected);
    }
}

#[test]
fn only_reachable_definition_children_enter_selection() {
    let source = MarkdownSource::new();
    source.parse_math();
    source.push(concat!(
        "$x[^a]$\n\n",
        "[^a]:\n    > - See [^b].\n\n",
        "[^b]:\n    | Header |\n    | --- |\n    | Cell [^c]. |\n\n    [^hidden]: Hidden body.\n\n",
        "[^c]: End.\n",
    ));
    for (math, expected) in [
        (false, vec!["$x¹$", "See ².", "Header", "Cell ³.", "End."]),
        (true, vec!["$x[^a]$"]),
    ] {
        let text: Vec<_> = source
            .leaves(math)
            .to_vec()
            .iter()
            .map(|leaf| source.leaf_text_in(leaf, math))
            .collect();
        assert_eq!(text, expected);
    }
}

#[test]
fn selection_tracks_growing_note_bodies_as_the_views_separate_and_rejoin() {
    let source = MarkdownSource::new();
    source.push("$x[^a]$\n\nRoot[^a].\n\n[^b]: B.\n\n[^a]: A.\n");
    source.parse_math();
    let bodies = |math| {
        source.leaves(math).to_vec()[2..]
            .iter()
            .map(|leaf| source.leaf_text_in(leaf, math))
            .collect::<Vec<_>>()
    };
    for math in [false, true] {
        assert_eq!(bodies(math), ["A."]);
    }
    source.push("\n    $y[^b]$\n");
    source.push("\n    Second.\n");
    assert_eq!(bodies(false), ["A.", "$y²$", "Second.", "B."]);
    assert_eq!(bodies(true), ["A.", "$y[^b]$", "Second."]);

    source.push("\n    See [^b].\n");
    source.push("\n    Third.\n");
    for (math, formula) in [(false, "$y²$"), (true, "$y[^b]$")] {
        assert_eq!(
            bodies(math),
            ["A.", formula, "Second.", "See ².", "Third.", "B."]
        );
    }
}

#[test]
fn selection_follows_new_list_items_and_code_lines_in_a_visible_note() {
    let source = MarkdownSource::new();
    source.push("$x[^a]$ and [^b].\n\n[^b]: B.\n\n[^a]:\n    > - First\n");
    source.parse_math();
    let selected = |math| {
        source
            .leaves(math)
            .to_vec()
            .iter()
            .map(|leaf| source.leaf_text_in(leaf, math))
            .collect::<Vec<_>>()
    };
    assert_eq!(selected(false), ["$x¹$ and ².", "First", "B."]);
    source.push("    > - Second\n");
    assert_eq!(selected(false), ["$x¹$ and ².", "First", "Second", "B."]);
    source.push("\n    ```\n    one\n");
    assert_eq!(
        selected(false),
        ["$x¹$ and ².", "First", "Second", "one", "B."]
    );
    source.push("    two\n");
    assert_eq!(
        selected(false),
        ["$x¹$ and ².", "First", "Second", "one", "two", "B."]
    );
    assert_eq!(selected(true), ["$x[^a]$ and ¹.", "B."]);
}
