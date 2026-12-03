use super::*;

#[test]
fn every_heading_paragraph_cell_and_item_is_a_leaf_in_reading_order() {
    let source = MarkdownSource::new();
    source.push("# Title\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\nend\n");
    let texts: Vec<String> = source
        .leaves()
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
        .leaves()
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
    let before = source.leaves();
    let built = source.shared.leaf_builds.get();
    assert_eq!(before.len(), 1_000);
    source.push("one\ntwo\nthree\n");
    assert_eq!(source.shared.leaf_builds.get() - built, 3);
    assert_eq!(before.len(), 1_000);
    let after = source.leaves().to_vec();
    assert_eq!(&after[..before.len()], before.to_vec());
    assert_eq!(after.len(), 1_003);
    let added: Vec<_> = after[1_000..]
        .iter()
        .map(|leaf| source.leaf_text(leaf))
        .collect();
    assert_eq!(added, ["one", "two", "three"]);
}
