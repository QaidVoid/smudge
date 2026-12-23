use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::reactive::Owner;
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{
    Content, Export, FileError, OpenResult, SaveResult, open, plain_name, save, share, share_text,
    supported,
};

#[test]
fn a_name_never_becomes_a_path_or_a_second_line() {
    for (name, plain) in [
        ("sleep.csv", "sleep.csv"),
        ("../../etc/x", "....etcx"),
        ("C:\\sleep\\1.csv", "C:sleep1.csv"),
        ("a\nb\0c\u{7f}\u{85}.txt", "abc.txt"),
        (
            "a\u{202e}vsc\u{2028}b\u{200f}\u{61c}\u{2069}.exe",
            "avscb.exe",
        ),
        ("  \u{e9}t\u{e9} 1.csv ", "\u{e9}t\u{e9} 1.csv"),
        ("", "file"),
        ("/", "file"),
        ("..", "file"),
        (" ./. ", "file"),
        (".profile", ".profile"),
    ] {
        assert_eq!(plain_name(name), plain, "{name:?}");
    }
}

#[test]
fn a_long_name_is_cut_before_its_extension() {
    let cut = plain_name(&format!("{}.csv", "\u{e9}".repeat(300)));
    assert!(cut.ends_with("\u{e9}.csv"), "{cut}");
    assert!((199..=200).contains(&cut.len()), "{}", cut.len());
    let without = plain_name(&format!("a.{}", "b".repeat(300)));
    assert_eq!(without.len(), 200);
    assert_eq!(plain_name(&"c".repeat(200)), "c".repeat(200));
}

#[test]
fn an_export_has_a_plain_name_and_shows_nothing_of_itself() {
    let export = Export::bytes("a/b.csv", "text/csv", "secret");
    assert_eq!(format!("{export:?}"), "Export");
    let (name, mime, content) = export.into_parts();
    assert_eq!((name.as_str(), mime.as_str()), ("ab.csv", "text/csv"));
    assert!(content == Content::Bytes(b"secret".to_vec()));
}

#[test]
fn elsewhere_every_request_fails_once_and_only_in_a_scope_that_is_still_there() {
    assert!(!supported());
    let heard = Heard::default();
    let ears = Rc::clone(&heard);
    let mut harness = Harness::new(10.0, 10.0, 1.0, move || {
        for stays in [true, false] {
            let page = Owner::new();
            page.with(|| ask(&ears));
            if stays {
                Owner::on_cleanup(move || drop(page));
            }
        }
        assert_eq!(ears.borrow().len(), 0, "a handler is over first");
        panel()
    });
    harness.advance(Duration::from_millis(16));
    harness.advance(Duration::from_millis(16));
    assert_eq!(*heard.borrow(), [FileError::Unsupported; 4]);
}

#[test]
fn a_request_without_an_app_is_answered_at_once() {
    let heard = Heard::default();
    ask(&heard);
    assert_eq!(*heard.borrow(), [FileError::Unsupported; 4]);
}

type Heard = Rc<RefCell<Vec<FileError>>>;

/// Makes one request of each kind.
fn ask(heard: &Heard) {
    let ear = || {
        let heard = Rc::clone(heard);
        move |error| heard.borrow_mut().push(error)
    };
    let (saved, opened) = (ear(), ear());
    save(Export::bytes("a", "text/plain", "a"), move |result| {
        if let SaveResult::Failed(error) = result {
            saved(error);
        }
    });
    open(&[], "/nowhere", 1, move |result| {
        if let OpenResult::Failed(error) = result {
            opened(error);
        }
    });
    share(Export::bytes("a", "text/plain", "a"), ear());
    share_text("a", ear());
}
