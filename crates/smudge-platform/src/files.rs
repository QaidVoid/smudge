//! Files that the person picks, in the dialogs of a desktop and the screens of
//! Android.
//!
//! [`FileDialog`] is for a desktop. It gives the app the path of a file or of a
//! folder, which the app then reads or writes itself. So far only Linux and the
//! BSDs have it, and [`dialogs_supported`] is false elsewhere. On Windows and macOS
//! an app brings a dialog library and gives it the window as its parent, which
//! `smudge_platform::handle` is for.
//!
//! [`save`], [`share`], [`share_text`] and [`open`] are for Android. They hand
//! over the content of a file and never a path. Elsewhere [`supported`] is false
//! and each request fails with [`FileError::Unsupported`].
//!
//! All of it exists on every system, so shared code needs no `cfg`. None of it
//! needs a permission, because the person names the file in a dialog of the
//! system.
//!
//! # Examples
//!
//! On Android:
//!
//! ```
//! use smudge_core::element::IntoElement;
//! use smudge_core::reactive::{RwSignal, prelude::*};
//! use smudge_core::widget::panel;
//! use smudge_platform::files::{self, Export, SaveResult};
//!
//! fn export(rows: RwSignal<String>, told: RwSignal<&'static str>) -> impl IntoElement {
//!     panel().hidden(|| !files::supported()).on_press(move || {
//!         let told = told.clone();
//!         let table = Export::bytes("sleep.csv", "text/csv", rows.get());
//!         files::save(table, move |result| {
//!             told.set(match result {
//!                 SaveResult::Saved => "Saved",
//!                 SaveResult::Cancelled => "",
//!                 _ => "The file was not saved",
//!             });
//!         });
//!     })
//! }
//! ```

use std::error::Error;
use std::fmt;
use std::path::PathBuf;
#[cfg(not(target_os = "android"))]
use std::time::Duration;

#[cfg(not(target_os = "android"))]
use smudge_core::{reactive::Owner, timer};

pub(crate) mod dialog;

pub use dialog::{DialogError, DialogResult, FileDialog, dialogs_supported};

/// How many bytes of a name are kept. File systems take 255, and a system adds
/// a number to a name that is taken.
const LONGEST_NAME: usize = 200;

/// What to save or to share.
#[derive(Clone, PartialEq, Eq)]
pub struct Export {
    name: String,
    mime: String,
    content: Content,
}

/// Where the content of an [`Export`] is.
#[doc(hidden)]
#[derive(Clone, PartialEq, Eq)]
pub enum Content {
    /// In memory.
    Bytes(Vec<u8>),
    /// In a file that the app can read.
    File(PathBuf),
}

impl Export {
    /// Describes a file with these `bytes`.
    ///
    /// `name` is what the person sees and can change, such as `sleep.csv`. Path
    /// separators, control characters and marks for the direction of text are
    /// taken out of it, and a long name is cut before its extension. `mime` is the type, such as `text/csv`,
    /// which decides which apps are offered.
    pub fn bytes(
        name: impl AsRef<str>,
        mime: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
    ) -> Export {
        Export::new(name.as_ref(), mime.into(), Content::Bytes(bytes.into()))
    }

    /// Describes a file with the content of the file at `path`, which suits
    /// content that is too large to hold in memory.
    ///
    /// It is read once, on another thread and soon after the request. `name` and
    /// `mime` are as in [`Export::bytes`].
    pub fn file(
        name: impl AsRef<str>,
        mime: impl Into<String>,
        path: impl Into<PathBuf>,
    ) -> Export {
        Export::new(name.as_ref(), mime.into(), Content::File(path.into()))
    }

    fn new(name: &str, mime: String, content: Content) -> Export {
        Export {
            name: plain_name(name),
            mime,
            content,
        }
    }

    /// Returns the name, the type and the content.
    #[doc(hidden)]
    pub fn into_parts(self) -> (String, String, Content) {
        (self.name, self.mime, self.content)
    }
}

/// Shows neither the name nor the content, which can belong to the person.
impl fmt::Debug for Export {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Export")
    }
}

/// Whether `letter` starts a new line or changes the direction of the text around
/// it, which can show an extension that a name does not have.
fn is_layout(letter: char) -> bool {
    matches!(
        letter,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// Returns `name` without what could make it a path, break a line or turn its
/// letters around. It has at most 200 bytes, and is `file` when nothing else is
/// left.
#[doc(hidden)]
pub fn plain_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|&letter| {
            !letter.is_control() && !is_layout(letter) && !matches!(letter, '/' | '\\')
        })
        .collect();
    let kept = kept.trim();
    if kept.trim_matches('.').is_empty() {
        return String::from("file");
    }
    if kept.len() <= LONGEST_NAME {
        return String::from(kept);
    }
    let end = kept.rfind('.').filter(|dot| kept.len() - dot <= 20);
    let end = &kept[end.unwrap_or(kept.len())..];
    let mut stem = LONGEST_NAME - end.len();
    while !kept.is_char_boundary(stem) {
        stem -= 1;
    }
    format!("{}{end}", &kept[..stem])
}

/// What became of a request to save a file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveResult {
    /// The place that the person chose took every byte. When it belongs to
    /// another app, such as one that uploads its files, that app goes on by
    /// itself, and Android does not say whether it gets to the end.
    Saved,
    /// The person went back without choosing a place, or the window went away.
    Cancelled,
    /// The file is not there, or not whole.
    Failed(FileError),
}

/// What became of a request to open a file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenResult {
    /// The copy is whole and at the path that the app gave.
    Opened {
        /// The name of the file, to show to the person. It has no path
        /// separators, no control characters and no marks for the direction of
        /// text. Do not build a path from it, because whoever made the file chose
        /// it.
        name: String,
    },
    /// The person went back without choosing a file, or the window went away.
    Cancelled,
    /// There is no copy, and a file that was at the path before is as it was.
    Failed(FileError),
}

/// Why a file was not saved, shared or opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileError {
    /// This system has no such request. [`supported`] says so beforehand.
    Unsupported,
    /// Another request still waits for the person, or another save still writes
    /// to the same file.
    Busy,
    /// There is no window to ask in, or the app has gone to the background.
    Unavailable,
    /// The file is larger than the app allows, or the text is longer than 64
    /// KiB.
    TooLarge,
    /// The file that was to be read is not there, stopped halfway, or is not as
    /// long as it says.
    Unreadable,
    /// What was to be written did not get every byte.
    Unwritten {
        /// Whether a part of the file, or an empty one, can be at the place that
        /// the person chose. Tell them, because only they can remove it.
        part_left: bool,
    },
}

impl fmt::Display for FileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            FileError::Unsupported => "this system does not save, share or open files for an app",
            FileError::Busy => "another request is not over yet",
            FileError::Unavailable => "there is no window to ask in",
            FileError::TooLarge => "the file or the text is too large",
            FileError::Unreadable => "the file could not be read to its end",
            FileError::Unwritten { part_left: false } => "the file could not be written",
            FileError::Unwritten { part_left: true } => {
                "the file could not be written to its end, and a part of it may have stayed"
            }
        })
    }
}

impl Error for FileError {}

/// Whether this system saves, shares and opens files through this module, which
/// only Android does.
#[cfg(not(target_os = "android"))]
pub fn supported() -> bool {
    false
}

/// Has the person choose a place for `export`, and calls `on_result` once.
///
/// It always gets [`FileError::Unsupported`] here, because only Android saves a
/// file this way. `on_result` runs later in the scope that asked, and goes away
/// with it. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn save(export: Export, on_result: impl FnOnce(SaveResult) + 'static) {
    drop(export);
    later(move || on_result(SaveResult::Failed(FileError::Unsupported)));
}

/// Has the person choose an app that gets `export`, and calls `on_error` when
/// that does not work.
///
/// It always gets [`FileError::Unsupported`] here, because only Android shares a
/// file this way. `on_error` runs later in the scope that asked, and goes away
/// with it. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn share(export: Export, on_error: impl FnOnce(FileError) + 'static) {
    drop(export);
    later(move || on_error(FileError::Unsupported));
}

/// Has the person choose an app that gets `text`, and calls `on_error` when that
/// does not work.
///
/// It always gets [`FileError::Unsupported`] here, because only Android shares a
/// text this way. `on_error` runs later in the scope that asked, and goes away
/// with it. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn share_text(text: impl Into<String>, on_error: impl FnOnce(FileError) + 'static) {
    drop(text.into());
    later(move || on_error(FileError::Unsupported));
}

/// Has the person pick a file, copies it to `into`, and calls `on_result` once.
///
/// It always gets [`FileError::Unsupported`] here, because only Android opens a
/// file this way. `on_result` runs later in the scope that asked, and goes away
/// with it. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn open(
    types: &[&str],
    into: impl Into<PathBuf>,
    max_bytes: u64,
    on_result: impl FnOnce(OpenResult) + 'static,
) {
    let _ = (types, into.into(), max_bytes);
    later(move || on_result(OpenResult::Failed(FileError::Unsupported)));
}

#[cfg(not(target_os = "android"))]
fn later(run: impl FnOnce() + 'static) {
    if Owner::app_scope().is_none() {
        return run();
    }
    let mut run = Some(run);
    timer::after(Duration::ZERO, move || {
        if let Some(run) = run.take() {
            run();
        }
    });
}

#[cfg(all(test, not(target_os = "android")))]
#[path = "files_tests.rs"]
mod tests;
