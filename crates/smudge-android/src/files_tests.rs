use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::reactive::Owner;
use smudge_core::window;
use smudge_platform::files::{Export, FileError, OpenResult, SaveResult};

use super::{
    BUSY, CANCELLED, DONE, FIRST, LONGEST_TEXT, PART_LEFT, TOO_LARGE, UNREADABLE, UNWRITTEN, open,
    save, share, share_text, supported,
};
use crate::bridge::Reply;
use crate::bridge::tests::{Phone, numbers};

const JAVA: &str = include_str!("../java/dev/smudge/FileRequests.java");
const RUST: &str = include_str!("files.rs");

/// How Java answers a call that the test names.
type Answers = Vec<(&'static str, Reply)>;

type Heard<T> = Rc<RefCell<Vec<T>>>;

/// A phone whose activity has a folder for copies, and leaves the system's
/// screens to the test.
struct Android {
    phone: Phone,
    folder: PathBuf,
    handler: i32,
    /// Whether another request waits for the person.
    busy: bool,
    answers: Answers,
    /// Every call but those that begin a request, with its number and message.
    calls: Vec<(String, i32, Vec<u8>)>,
}

impl Drop for Android {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Android {
    fn new(name: &str) -> Android {
        let folder = std::env::temp_dir().join(format!("smudge-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder for the test");
        Android {
            phone: Phone::new(),
            folder,
            handler: 0,
            busy: false,
            answers: Vec::new(),
            calls: Vec::new(),
        }
    }

    /// Runs code of the app, and then everything that it asks Java for.
    fn app<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let result = self.phone.app(run);
        self.serve();
        result
    }

    fn serve(&mut self) {
        loop {
            let wishes = self.phone.wishes();
            if wishes.is_empty() {
                return;
            }
            for wish in wishes {
                self.handler = wish.handler;
                if wish.call == 0 {
                    continue;
                }
                let (number, message) = wish.message.split_at(4);
                let number = i32::from_be_bytes(number.try_into().expect("four bytes"));
                let known = self.answers.iter().find(|(name, _)| *name == wish.text);
                let reply = match known {
                    Some((_, reply)) => reply.clone(),
                    None if wish.text == "begin" && !self.busy => {
                        Reply::Ok(self.folder.as_os_str().as_encoded_bytes().to_vec())
                    }
                    None => Reply::Ok(Vec::new()),
                };
                if wish.text != "begin" {
                    self.calls.push((wish.text, number, message.to_vec()));
                }
                self.phone.host.replied(wish.call, reply);
            }
        }
    }

    /// Waits until Java was called `count` times in all, because a copy is made
    /// on another thread.
    fn wait(&mut self, count: usize) {
        let end = Instant::now() + Duration::from_secs(5);
        while self.calls.len() < count {
            assert!(Instant::now() < end, "only {:?}", self.calls);
            thread::sleep(Duration::from_millis(1));
            self.phone.host.woke();
            self.serve();
        }
    }

    fn tell(&mut self, number: i32, kind: u8, name: &str) {
        let mut event = number.to_be_bytes().to_vec();
        event.push(kind);
        event.extend(name.as_bytes());
        self.phone.host.event(self.handler, &event);
        self.serve();
    }

    fn saves(&mut self, export: Export) -> Heard<SaveResult> {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        self.app(|| save(export, move |result| ear.borrow_mut().push(result)));
        heard
    }

    fn shares(&mut self, export: Export) -> Heard<FileError> {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        self.app(|| share(export, move |error| ear.borrow_mut().push(error)));
        heard
    }

    fn opens(&mut self, most: u64) -> Heard<OpenResult> {
        self.opens_to("/app/in", most)
    }

    fn opens_to(&mut self, into: impl Into<PathBuf>, most: u64) -> Heard<OpenResult> {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        self.app(|| {
            open(&["text/csv", "image/*\n"], into, most, move |result| {
                ear.borrow_mut().push(result);
            });
        });
        heard
    }

    fn names(&self) -> Vec<&str> {
        self.calls.iter().map(|(name, ..)| name.as_str()).collect()
    }

    fn copies(&self) -> usize {
        fs::read_dir(&self.folder).expect("the folder").count()
    }
}

fn table() -> Export {
    Export::bytes("a.csv", "text/\ncsv", "1,2")
}

#[test]
fn a_save_makes_a_private_copy_before_the_system_asks_the_person() {
    let mut android = Android::new("copy");
    let source = android.folder.join("own");
    fs::write(&source, "from a file").expect("the app's own file");
    for (export, content) in [
        (table(), "1,2"),
        (Export::file("a.csv", "text/csv", &source), "from a file"),
    ] {
        android.calls.clear();
        let heard = android.saves(export);
        android.wait(1);
        let (method, number, message) = android.calls[0].clone();
        assert_eq!(
            (method.as_str(), message.as_slice()),
            ("save", b"text/csv\na.csv".as_slice())
        );
        assert!(number >= FIRST);
        let copy = android.folder.join(format!("out-{number}"));
        assert_eq!(fs::read_to_string(&copy).expect("a copy"), content);
        let mode = fs::metadata(&copy).expect("a copy").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(*heard.borrow(), []);
        android.tell(number, DONE, "");
        android.tell(number, CANCELLED, "");
        assert_eq!(*heard.borrow(), [SaveResult::Saved]);
    }
}

#[test]
fn each_answer_of_java_reaches_the_app_once() {
    let part = |part_left| FileError::Unwritten { part_left };
    for (kind, saved) in [
        (CANCELLED, SaveResult::Cancelled),
        (BUSY, SaveResult::Failed(FileError::Busy)),
        (UNWRITTEN, SaveResult::Failed(part(false))),
        (PART_LEFT, SaveResult::Failed(part(true))),
    ] {
        let mut android = Android::new("answers");
        let heard = android.saves(table());
        android.wait(1);
        let number = android.calls[0].1;
        android.tell(number + 1, DONE, "");
        android.tell(number, kind, "");
        android.tell(number, DONE, "");
        assert_eq!(*heard.borrow(), [saved]);
    }
    for (kind, opened) in [
        (CANCELLED, OpenResult::Cancelled),
        (TOO_LARGE, OpenResult::Failed(FileError::TooLarge)),
        (UNREADABLE, OpenResult::Failed(FileError::Unreadable)),
        (UNWRITTEN, OpenResult::Failed(part(false))),
    ] {
        let mut android = Android::new("answers");
        let heard = android.opens(1);
        let number = android.calls[0].1;
        android.tell(number, kind, "");
        android.tell(number, kind, "");
        assert_eq!(*heard.borrow(), [opened]);
    }
}

#[test]
fn an_opened_file_has_a_name_that_is_no_path() {
    let mut android = Android::new("open");
    let heard = android.opens(u64::MAX);
    let (method, number, message) = android.calls[0].clone();
    assert_eq!(method, "open");
    let (most, rest) = message.split_at(8);
    assert_eq!(most, i64::MAX.to_be_bytes());
    assert_eq!(rest, b"text/csv\timage/*\n/app/in");
    android.tell(number, DONE, "../../x\n");
    let name = String::from("....x");
    assert_eq!(*heard.borrow(), [OpenResult::Opened { name }]);
}

#[test]
fn a_path_that_java_would_read_differently_opens_no_screen() {
    let mut android = Android::new("path");
    for path in [
        OsString::from("/app/\0in"),
        OsString::from_vec(b"/app/\xffin".to_vec()),
    ] {
        android.calls.clear();
        let heard = android.opens_to(path, 1);
        assert_eq!(android.names(), ["drop"]);
        let failed = OpenResult::Failed(FileError::Unwritten { part_left: false });
        assert_eq!(*heard.borrow(), [failed]);
    }
}

#[test]
fn a_copy_of_an_earlier_request_stays_when_its_number_comes_again() {
    let mut android = Android::new("number");
    android.saves(table());
    android.wait(1);
    let number = android.calls[0].1;
    let earlier = android.folder.join(format!("out-{}", number + 1));
    fs::write(&earlier, "earlier").expect("a copy");
    let heard = android.saves(table());
    android.wait(2);
    let failed = SaveResult::Failed(FileError::Unwritten { part_left: false });
    assert_eq!(*heard.borrow(), [failed]);
    assert_eq!(fs::read_to_string(&earlier).expect("a copy"), "earlier");
}

#[test]
fn a_copy_that_cannot_be_made_opens_no_screen() {
    let mut android = Android::new("source");
    let pipe = std::env::temp_dir().join(format!("smudge-pipe-{}", std::process::id()));
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo").success());
    for path in [
        android.folder.join("none"),
        android.folder.clone(),
        pipe.clone(),
    ] {
        android.calls.clear();
        let heard = android.saves(Export::file("a", "a/b", path));
        android.wait(1);
        assert_eq!(android.names(), ["drop"]);
        let failed = SaveResult::Failed(FileError::Unreadable);
        assert_eq!(*heard.borrow(), [failed]);
        assert_eq!(android.copies(), 0);
    }
    fs::remove_file(pipe).expect("the pipe");
    fs::remove_dir(&android.folder).expect("an empty folder");
    android.calls.clear();
    let heard = android.shares(table());
    android.wait(1);
    assert_eq!(android.names(), ["drop"]);
    assert_eq!(*heard.borrow(), [FileError::Unwritten { part_left: false }]);
}

#[test]
fn a_request_fails_while_another_one_waits_for_the_person() {
    let mut android = Android::new("busy");
    android.busy = true;
    let saved = android.saves(table());
    let shared = android.shares(table());
    let opened = android.opens(1);
    assert_eq!(*saved.borrow(), [SaveResult::Failed(FileError::Busy)]);
    assert_eq!(*shared.borrow(), [FileError::Busy]);
    assert_eq!(*opened.borrow(), [OpenResult::Failed(FileError::Busy)]);
    assert_eq!(android.names(), [""; 0]);
}

#[test]
fn a_call_that_java_fails_or_cancels_ends_the_request() {
    let failed = || Reply::Failed(String::from("no"));
    for (method, reply, result) in [
        (
            "begin",
            failed(),
            SaveResult::Failed(FileError::Unavailable),
        ),
        ("begin", Reply::Cancelled, SaveResult::Cancelled),
        ("save", failed(), SaveResult::Failed(FileError::Unavailable)),
        ("save", Reply::Cancelled, SaveResult::Cancelled),
    ] {
        let mut android = Android::new("fails");
        android.answers = vec![(method, reply)];
        let heard = android.saves(table());
        if method == "save" {
            android.wait(2);
            assert_eq!(android.names(), ["save", "drop"]);
            assert_eq!(android.copies(), 0);
        }
        assert_eq!(*heard.borrow(), [result], "{method}");
    }
}

#[test]
fn a_share_tells_only_what_goes_wrong() {
    let mut android = Android::new("share");
    let heard = android.shares(table());
    android.wait(1);
    let (method, number, message) = android.calls[0].clone();
    assert_eq!(
        (method.as_str(), message.as_slice()),
        ("share", b"text/csv\na.csv".as_slice())
    );
    android.tell(number, DONE, "");
    assert_eq!(*heard.borrow(), []);

    android.answers = vec![("share", Reply::Cancelled)];
    let heard = android.shares(table());
    android.wait(3);
    assert_eq!(*heard.borrow(), [FileError::Unavailable]);
}

#[test]
fn a_text_goes_out_as_it_is_and_not_when_it_is_too_long() {
    let mut android = Android::new("text");
    let heard: Heard<FileError> = Heard::default();
    for length in [LONGEST_TEXT, LONGEST_TEXT + 1] {
        let ear = Rc::clone(&heard);
        let text = "\n".repeat(length);
        android.app(|| share_text(text, move |error| ear.borrow_mut().push(error)));
    }
    assert_eq!(*heard.borrow(), [FileError::TooLarge]);
    assert_eq!(android.names(), ["share_text", "drop"]);
    assert_eq!(android.calls[0].2.len(), LONGEST_TEXT);
}

#[test]
fn a_file_is_saved_when_the_scope_that_asked_is_gone() {
    let mut android = Android::new("scope");
    let heard = Heard::default();
    let ear = Rc::clone(&heard);
    android.app(|| {
        let page = Owner::new();
        page.with(|| save(table(), move |result| ear.borrow_mut().push(result)));
    });
    android.wait(1);
    let number = android.calls[0].1;
    assert_eq!(android.names(), ["save"]);
    assert_eq!(
        Rc::strong_count(&heard),
        1,
        "nothing holds what it captured"
    );
    android.tell(number, DONE, "");
    assert_eq!(*heard.borrow(), []);
}

#[test]
fn a_copy_that_is_late_for_the_end_of_the_app_does_not_stay() {
    for finished in [false, true] {
        let mut android = Android::new("late");
        android.saves(table());
        let end = Instant::now() + Duration::from_secs(5);
        while finished && android.copies() == 0 {
            assert!(Instant::now() < end, "no copy is made");
            thread::sleep(Duration::from_millis(1));
        }
        android.phone.app(window::close);
        android.phone.host.destroyed(1, true);
        while android.copies() > 0 {
            assert!(Instant::now() < end, "the copy stays");
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn a_request_without_an_app_is_answered_at_once() {
    assert!(supported());
    let heard = Heard::default();
    let ear = || {
        let heard = Rc::clone(&heard);
        move |error| heard.borrow_mut().push(error)
    };
    let (saved, opened) = (ear(), ear());
    save(table(), move |result| {
        assert_eq!(result, SaveResult::Failed(FileError::Unavailable));
        saved(FileError::Unavailable);
    });
    open(&[], "a", 1, move |result| {
        assert_eq!(result, OpenResult::Failed(FileError::Unavailable));
        opened(FileError::Unavailable);
    });
    share(table(), ear());
    share_text("a", ear());
    assert_eq!(*heard.borrow(), [FileError::Unavailable; 4]);
}

#[test]
fn java_and_rust_agree_on_the_numbers() {
    let java = numbers(JAVA, "static final int ");
    assert_eq!(java.len(), 7);
    assert_eq!(java, numbers(RUST, "const "));
    assert!(JAVA.contains("FIRST = 1 << 30;") && RUST.contains("FIRST: i32 = 1 << 30;"));
}
