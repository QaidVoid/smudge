use std::path::{Path, PathBuf};
use std::{panic, thread};

use super::{files_dir, keep_files_dir};

#[test]
fn every_thread_gets_the_folder_that_java_named_first() {
    let early = panic::catch_unwind(files_dir);
    assert!(early.is_err(), "there is no folder yet");
    keep_files_dir(PathBuf::from("/data/files"));
    keep_files_dir(PathBuf::from("/elsewhere"));
    let there = thread::spawn(files_dir).join().expect("a folder");
    assert_eq!(there, Path::new("/data/files"));
    assert_eq!(files_dir(), there);
}
