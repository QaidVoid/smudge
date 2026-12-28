//! Tests for what the environment asks of a run without a window.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use smudge_core::geometry::Size;

use super::{Request, snapshot_path, write_text};
use crate::PlatformError;

fn read(variables: &[(&str, &str)]) -> Result<Option<Request>, PlatformError> {
    Request::read(|name| {
        let known = variables.iter().find(|(known, _)| *known == name);
        known.map(|(_, value)| OsString::from(value))
    })
}

#[test]
fn no_variable_leaves_the_app_its_window() {
    assert_eq!(read(&[]).expect("nothing is wrong"), None);
    let empty = read(&[("SMUDGE_HEADLESS_SNAP", ""), ("SMUDGE_RENDERER", "cpu")]);
    assert_eq!(empty.expect("nothing is wrong"), None);
}

#[test]
fn each_variable_alone_asks_for_a_run() {
    for (name, value) in [
        ("SMUDGE_HEADLESS_SNAP", "a.png"),
        ("SMUDGE_HEADLESS_TREE", "a.json"),
        ("SMUDGE_HEADLESS_SCRIPT", "a.txt"),
        ("SMUDGE_HEADLESS_AUDIT", "a.json"),
        ("SMUDGE_HEADLESS_SIZE", "320x200"),
        ("SMUDGE_HEADLESS_SCALE", "1.5"),
    ] {
        let request = read(&[(name, value)]).expect("the value is fine");
        assert!(request.is_some(), "{name}");
    }
    let request = read(&[("SMUDGE_HEADLESS_SIZE", "320.5x200")]);
    let request = request.expect("the value is fine").expect("it asks");
    assert_eq!(request.size, Some(Size::new(320.5, 200.0)));
}

#[test]
fn a_malformed_size_or_scale_is_named() {
    for (name, values) in [
        (
            "SMUDGE_HEADLESS_SIZE",
            &["320", "x", "320x", "0x200", "-3x5", "NaNx5", "3 x 5"][..],
        ),
        (
            "SMUDGE_HEADLESS_SCALE",
            &["two", "0", "-1", "NaN", "inf", "17"][..],
        ),
    ] {
        for value in values {
            let error = read(&[(name, value)]).expect_err(value).to_string();
            assert!(error.contains(name), "{error}");
            assert!(error.contains(value), "{error}");
        }
    }
}

#[test]
fn the_other_windows_go_beside_the_first() {
    let path = Path::new("out/app.v2.png");
    assert_eq!(snapshot_path(path, 0), path);
    assert_eq!(snapshot_path(path, 2), PathBuf::from("out/app.v2.2.png"));
}

#[test]
fn text_is_written_so_that_json_reads_it_back() {
    let mut out = String::new();
    write_text(&mut out, "a \"b\" \\ c\nd\u{1}é");
    assert_eq!(out, r#""a \"b\" \\ c\nd\u0001é""#);
}
