//! Tests for what other apps get of a drag.

use smudge_core::drag::DragPayload;

use super::types_of;
use crate::clipboard::TEXT_MIMES;

/// Returns each type with its bytes as text.
fn read(payload: &DragPayload) -> Vec<(String, String)> {
    let types = types_of(payload).into_iter();
    types
        .map(|(name, bytes)| (name, String::from_utf8_lossy(&bytes).into_owned()))
        .collect()
}

#[test]
fn text_has_every_name_of_plain_text() {
    let types = read(&DragPayload::Text("one\ntwo".into()));
    let names: Vec<_> = types.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, TEXT_MIMES);
    assert!(types.iter().all(|(_, text)| text == "one\ntwo"));
}

#[test]
fn files_become_escaped_uris_that_a_drop_reads_back() {
    let paths = ["/home/a b%/\u{e9}#.txt", "/c", "relative"];
    let types = types_of(&DragPayload::Files(paths.map(Into::into).into()));
    let [(name, list)] = types.as_slice() else {
        panic!("one type for files");
    };
    assert_eq!(name, "text/uri-list");
    assert_eq!(
        **list,
        *b"file:///home/a%20b%25/%C3%A9%23.txt\r\nfile:///c\r\n"
    );
    let back = super::super::paths_from_uri_list(list);
    assert_eq!(back, [paths[0], paths[1]].map(std::path::PathBuf::from));
}

#[test]
fn links_are_a_list_and_text_without_the_broken_ones() {
    let uris = ["https://a.example/", "x:\r\nfile:///etc", ""];
    let types = read(&DragPayload::Uris(uris.map(String::from).into()));
    let list = (
        String::from("text/uri-list"),
        String::from("https://a.example/\r\n"),
    );
    assert_eq!(types[0], list);
    assert_eq!(types[1].1, "https://a.example/");
    assert_eq!(types.len(), 1 + TEXT_MIMES.len());
}

#[test]
fn a_payload_that_no_message_can_name_has_no_types() {
    for name in ["", "a\0b", &"x".repeat(5000)] {
        let payload = DragPayload::Custom(name.into(), vec![1]);
        assert!(read(&payload).is_empty(), "{name:?}");
    }
    let custom = DragPayload::Custom("application/x-notes".into(), vec![0, 255]);
    let types = types_of(&custom);
    assert_eq!(*types[0].1, [0, 255]);
    assert!(read(&DragPayload::Files(vec!["a".into()])).is_empty());
    assert!(read(&DragPayload::Uris(Vec::new())).is_empty());
}
