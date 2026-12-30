use std::os::unix::ffi::OsStrExt as _;

use smudge_core::drag::DragPayload;

use super::*;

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
    let back = paths_from_uri_list(list);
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

#[test]
fn a_plain_list_yields_the_paths_of_its_file_uris() {
    let list = b"file:///tmp/a.txt\r\nfile:///home/user/b c.txt\r\n";

    assert_eq!(
        paths_from_uri_list(list),
        ["/tmp/a.txt", "/home/user/b c.txt"].map(PathBuf::from)
    );
}

#[test]
fn percent_escapes_decode_into_the_paths_they_name() {
    let list = b"file:///home/user/My%20File.txt\r\nfile:///home/user/%C3%A9.txt\r\n";

    assert_eq!(
        paths_from_uri_list(list),
        ["/home/user/My File.txt", "/home/user/é.txt"].map(PathBuf::from)
    );
}

#[test]
fn percent_escapes_preserve_non_utf8_path_bytes() {
    let paths = paths_from_uri_list(b"file:///tmp/%FF\r\n");

    let [path] = paths.as_slice() else {
        panic!("expected one path, got {paths:?}");
    };
    assert_eq!(path.as_os_str().as_bytes(), b"/tmp/\xFF");
}

#[test]
fn raw_non_utf8_path_bytes_are_preserved() {
    let paths = paths_from_uri_list(b"file:///tmp/\xFF\r\n");

    let [path] = paths.as_slice() else {
        panic!("expected one path, got {paths:?}");
    };
    assert_eq!(path.as_os_str().as_bytes(), b"/tmp/\xFF");
}

#[test]
fn paths_with_nul_are_skipped_without_discarding_other_paths() {
    let list = b"file:///tmp/%00.txt\r\nfile:///tmp/a\0b\r\nfile:///tmp/ok\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/ok")]);
}

#[test]
fn a_localhost_host_names_a_file_of_this_machine() {
    let list = b"file://localhost/tmp/a.txt\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/a.txt")]);
}

#[test]
fn lines_that_are_no_local_file_yield_nothing() {
    let list = concat!(
        "# a comment\r\n",
        "\r\n",
        "https://smudge.rs/index.html\r\n",
        "file://otherhost/tmp/a.txt\r\n",
        "not a uri at all\r\n",
    );

    assert_eq!(paths_from_uri_list(list.as_bytes()), Vec::<PathBuf>::new());
}

#[test]
fn an_authority_that_only_starts_like_localhost_yields_nothing() {
    for uri in [
        "file://localhost:8080/tmp/a.txt",
        "file://localhostfoo/tmp/a.txt",
        "file://localhost",
    ] {
        assert!(paths_from_uri_list(uri.as_bytes()).is_empty(), "{uri}");
    }
}

#[test]
fn an_escape_that_is_not_one_stays_as_it_is() {
    let list = b"file:///tmp/100%.txt\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/100%.txt")]);
}
