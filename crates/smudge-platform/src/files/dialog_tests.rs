use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::{DialogError, DialogResult, FileDialog};

#[test]
fn a_dialog_without_an_app_is_answered_at_once() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let ear = Rc::clone(&heard);
    FileDialog::new().save_file(move |answer| ear.borrow_mut().push(answer));
    let unavailable = DialogResult::Failed(DialogError::Unavailable);
    assert_eq!(*heard.borrow(), [unavailable]);
}

#[test]
fn neither_a_dialog_nor_its_answer_shows_what_belongs_to_the_person() {
    let dialog = FileDialog::new()
        .title("secret")
        .start_in("/secret")
        .file_name("secret");
    assert_eq!(format!("{dialog:?}"), "FileDialog");
    let chosen = DialogResult::Chosen(PathBuf::from("/secret"));
    assert_eq!(format!("{chosen:?}"), "Chosen(..)");
}

#[cfg(not(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
)))]
#[test]
fn a_system_without_such_a_dialog_says_so_later() {
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    assert!(!super::dialogs_supported());
    let heard = Rc::new(RefCell::new(Vec::new()));
    let ear = Rc::clone(&heard);
    let mut app = Harness::new(10.0, 10.0, 1.0, move || {
        let own = Rc::clone(&ear);
        FileDialog::new().pick_folder(move |answer| own.borrow_mut().push(answer));
        assert!(ear.borrow().is_empty(), "the handler is over first");
        panel()
    });
    app.frame();
    let unsupported = DialogResult::Failed(DialogError::Unsupported);
    assert_eq!(*heard.borrow(), [unsupported]);
}
