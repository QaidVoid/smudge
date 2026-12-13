//! Native drop metadata and app-thread read results, without a window.

use std::cell::RefCell;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::app::{App, AppConfig, RepaintMode};
use crate::geometry::{Color, Size};
use crate::widget::panel;

use super::{DroppedFile, ReadError};

struct Fixture(PathBuf);

impl Fixture {
    /// Creates an exclusive test file under the configured scratch location.
    fn new(contents: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from))
            .unwrap_or_else(std::env::temp_dir);
        let root = root.join("smudge-dropped-file");
        std::fs::create_dir_all(&root).expect("create the private test directory");
        loop {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("{}-{index}.txt", std::process::id()));
            match std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
            {
                Ok(mut file) => {
                    let fixture = Self(path);
                    file.write_all(contents).expect("write the drop fixture");
                    return fixture;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create the drop fixture: {error}"),
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_native_drop_reports_metadata_and_delivers_two_bounded_read_results() {
    let fixture = Fixture::new(b"small file");
    let file = DroppedFile::from_path(fixture.0.clone());
    assert_eq!(file.path(), Some(fixture.0.as_path()));
    assert_eq!(file.name(), fixture.0.file_name().expect("its filename"));
    assert_eq!(file.len(), Some(10));
    assert_eq!(file.is_empty(), Some(false));

    let data = Rc::new(RefCell::new(None));
    let too_large = Rc::new(RefCell::new(None));
    let delivered = Rc::clone(&data);
    let rejected = Rc::clone(&too_large);
    let owner_thread = std::thread::current().id();
    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 24.0,
                height: 20.0,
            },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            file.read(10, move |result| {
                assert_eq!(std::thread::current().id(), owner_thread);
                *delivered.borrow_mut() = Some(result);
            });
            file.read(9, move |result| *rejected.borrow_mut() = Some(result));
            panel()
        },
    );

    assert!(data.borrow().is_none());
    let until = Instant::now() + Duration::from_secs(2);
    while data.borrow().is_none() || too_large.borrow().is_none() {
        assert!(
            Instant::now() < until,
            "the app did not receive the read result"
        );
        app.frame();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        data.borrow().as_ref().expect("bytes delivered").as_deref(),
        Ok(b"small file".as_slice())
    );
    assert_eq!(
        *too_large.borrow(),
        Some(Err(ReadError::TooLarge { limit: 9 }))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_unwritten_fifo_is_rejected_without_stalling_the_read() {
    use rustix::fs::{CWD, Mode, mkfifoat};
    use std::sync::mpsc;

    let fixture = Fixture::new(b"");
    std::fs::remove_file(&fixture.0).expect("replace our own test file");
    mkfifoat(CWD, &fixture.0, Mode::RUSR | Mode::WUSR).expect("create the private FIFO fixture");
    let path = fixture.0.clone();
    let (send, receive) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = send.send(super::read_path(&path, 8));
    });
    assert_eq!(
        receive
            .recv_timeout(Duration::from_secs(1))
            .expect("the FIFO open cannot wait for a writer"),
        Err(ReadError::Unreadable)
    );
    worker.join().expect("the bounded reader returned");
}

#[test]
fn a_read_without_an_app_never_calls_its_callback() {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let file = DroppedFile::from_path(PathBuf::new());
    let called = Rc::new(Cell::new(false));
    let mark_called = called.clone();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        file.read(0, move |_| mark_called.set(true));
    }));
    assert_eq!(outcome.is_err(), cfg!(debug_assertions));
    assert!(!called.get());
    assert_eq!(Rc::strong_count(&called), 1, "the callback was discarded");
}
