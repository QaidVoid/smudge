//! The dialogs of the desktop in which the person picks a file or a place.

use std::error::Error;
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;

use smudge_core::channel::channel;
use smudge_core::reactive::{Owner, RenderEffect};
use smudge_core::window::{self, WindowHandle};

use super::plain_name;

#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
#[path = "portal.rs"]
mod system;
#[cfg(all(feature = "_window", any(target_os = "windows", target_os = "macos")))]
#[path = "native.rs"]
mod system;
#[cfg(not(any(
    all(feature = "_window", any(target_os = "windows", target_os = "macos")),
    all(
        feature = "_window",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    )
)))]
#[path = "none.rs"]
mod system;

/// Whether this system shows the dialogs of [`FileDialog`].
///
/// It is true for an app with windows on a desktop, also for one of Linux and the BSDs
/// that lacks the service for it, which only a request finds out. Elsewhere each request
/// fails with [`DialogError::Unsupported`]. [`supported`](super::supported) is
/// about the other functions of this module.
pub fn dialogs_supported() -> bool {
    system::SUPPORTED
}

/// A dialog of the desktop, in which the person picks files, a folder or a place to
/// save.
///
/// The app gets paths, and reads or writes the files itself. The dialog opens over the
/// window of the code that asks, or over the window below when that code is in a popup,
/// and the app goes on beside it. Several can be open at once.
///
/// Each of the four functions that open one takes `done`, which gets the answer:
///
/// - It runs once, on the thread of the app and after the function returned.
/// - It belongs to the app and not to the view that asked, because a menu is gone by the
///   time the person has chosen from it. So it runs in the scope of the first window,
///   and never once the app is gone. What it writes to has to live as long.
/// - When the window that asked closes, the dialog closes too and `done` gets
///   [`DialogResult::Cancelled`].
/// - While no app runs, it gets [`DialogError::Unavailable`] at once.
///
/// Linux and the BSDs tell why a dialog did not open. Windows and macOS do not, and the
/// answer is [`DialogResult::Cancelled`] then.
///
/// # Examples
///
/// ```
/// use std::path::PathBuf;
///
/// use smudge_core::element::IntoElement;
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::widget::panel;
/// use smudge_platform::files::{DialogResult, FileDialog};
///
/// fn open(pictures: RwSignal<Vec<PathBuf>>, problem: RwSignal<String>) -> impl IntoElement {
///     panel().on_press(move || {
///         let (pictures, problem) = (pictures.clone(), problem.clone());
///         FileDialog::new()
///             .title("Add pictures")
///             .filter("Pictures", &["png", "jpg"])
///             .filter("All files", &[])
///             .pick_files(move |answer| match answer {
///                 DialogResult::Chosen(paths) => pictures.set(paths),
///                 DialogResult::Failed(error) => problem.set(error.to_string()),
///                 _ => {}
///             });
///     })
/// }
/// ```
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileDialog {
    pub(crate) title: String,
    pub(crate) folder: Option<PathBuf>,
    pub(crate) name: Option<String>,
    pub(crate) filters: Vec<Filter>,
}

/// The files that one entry of the dialog's list of types shows.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Filter {
    pub(crate) name: String,
    pub(crate) extensions: Vec<String>,
}

/// What the person picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Folder,
    File,
    Files,
    Save,
}

impl FileDialog {
    /// Describes a dialog that leaves everything to the desktop.
    pub fn new() -> FileDialog {
        FileDialog::default()
    }

    /// Sets what the title of the dialog says.
    pub fn title(mut self, title: impl Into<String>) -> FileDialog {
        self.title = title.into();
        self
    }

    /// Sets the folder that the dialog shows first. The desktop decides what it does with
    /// one that is not there.
    pub fn start_in(mut self, folder: impl Into<PathBuf>) -> FileDialog {
        self.folder = Some(folder.into());
        self
    }

    /// Proposes a name for the file to save, which the person can change. Only
    /// [`save_file`](FileDialog::save_file) uses it.
    ///
    /// Path separators, control characters and marks for the direction of text are taken
    /// out of it, and a long name is cut before its extension.
    pub fn file_name(mut self, name: impl AsRef<str>) -> FileDialog {
        self.name = Some(plain_name(name.as_ref()));
        self
    }

    /// Adds an entry to the list of types that the person can choose from, of which the
    /// first one is set at the start. A dialog for a folder shows none.
    ///
    /// `name` is what the entry says. `extensions` are names such as `png`, and match in
    /// upper and lower case alike. A dot in front makes no difference. An empty list shows every file. Without any entry the dialog
    /// shows every file too.
    ///
    /// macOS has no such list. Its dialog lets the person choose whatever one of the
    /// entries shows. On Windows a saved file whose name has no extension gets the first
    /// one of the first entry that has any.
    ///
    /// Check the file all the same, because the person can pick another one in many
    /// dialogs.
    pub fn filter(mut self, name: impl Into<String>, extensions: &[&str]) -> FileDialog {
        self.filters.push(Filter {
            name: name.into(),
            extensions: extensions
                .iter()
                .map(|extension| extension.trim_start_matches('.').into())
                .collect(),
        });
        self
    }

    /// Has the person pick a folder that is there, and calls `done` once as
    /// [`FileDialog`] describes.
    pub fn pick_folder(self, done: impl FnOnce(DialogResult<PathBuf>) + 'static) {
        self.open(Kind::Folder, |answer| done(answer.single()));
    }

    /// Has the person pick a file that is there, and calls `done` once as [`FileDialog`]
    /// describes.
    pub fn pick_file(self, done: impl FnOnce(DialogResult<PathBuf>) + 'static) {
        self.open(Kind::File, |answer| done(answer.single()));
    }

    /// Has the person pick one or several files that are there, and calls `done` once as
    /// [`FileDialog`] describes. There is at least one path.
    pub fn pick_files(self, done: impl FnOnce(DialogResult<Vec<PathBuf>>) + 'static) {
        self.open(Kind::Files, done);
    }

    /// Has the person pick where to save a file, and calls `done` once as [`FileDialog`]
    /// describes.
    ///
    /// Nothing is written. The path can be that of a file that is there, which the app is to
    /// replace then, and it can lack the extension.
    pub fn save_file(self, done: impl FnOnce(DialogResult<PathBuf>) + 'static) {
        self.open(Kind::Save, |answer| done(answer.single()));
    }

    fn open(self, kind: Kind, done: impl FnOnce(DialogResult<Vec<PathBuf>>) + 'static) {
        let Some((app, window)) = window::origin() else {
            return done(DialogResult::Failed(DialogError::Unavailable));
        };
        let id = RandomState::new().hash_one(());
        let request = app.child();
        request.with(|| Owner::on_cleanup(move || system::close(id)));
        let mut waits = Some((done, request.clone()));
        let answer = app.with(|| {
            channel(move |answer| {
                if let Some((done, request)) = waits.take() {
                    request.cleanup();
                    done(answer);
                }
            })
        });
        let surface = window.as_ref().map(WindowHandle::id);
        if let Some(window) = window {
            let answer = answer.clone();
            let mut was_there = false;
            request.with(|| {
                RenderEffect::new(move || {
                    let is_there = !window.state().is_over();
                    if was_there && !is_there {
                        let _ = answer.send(DialogResult::Cancelled);
                    }
                    was_there = is_there;
                })
            });
        }
        request.with(|| system::open(id, kind, self, surface, answer));
    }
}

/// Shows neither the folder nor the names, which can belong to the person.
impl fmt::Debug for FileDialog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FileDialog")
    }
}

/// What became of a [`FileDialog`]. `T` is a path, or a list of them for
/// [`FileDialog::pick_files`].
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DialogResult<T> {
    /// The person chose this.
    Chosen(T),
    /// The person closed the dialog without a choice, or the window that asked went away.
    Cancelled,
    /// There was no dialog, or it gave no answer that the app can use. An app can offer a
    /// field for the path then, or a folder of its own.
    Failed(DialogError),
}

impl DialogResult<Vec<PathBuf>> {
    fn single(self) -> DialogResult<PathBuf> {
        match self {
            DialogResult::Chosen(paths) => paths.into_iter().next().map_or(
                DialogResult::Failed(DialogError::NoPath),
                DialogResult::Chosen,
            ),
            DialogResult::Cancelled => DialogResult::Cancelled,
            DialogResult::Failed(error) => DialogResult::Failed(error),
        }
    }
}

/// Leaves out what was chosen, which belongs to the person.
impl<T> fmt::Debug for DialogResult<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DialogResult::Chosen(_) => formatter.write_str("Chosen(..)"),
            DialogResult::Cancelled => formatter.write_str("Cancelled"),
            DialogResult::Failed(error) => write!(formatter, "Failed({error:?})"),
        }
    }
}

/// Why a [`FileDialog`] gave the app no path, although the person did not cancel it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DialogError {
    /// This system has no such dialog. [`dialogs_supported`] says so beforehand.
    Unsupported,
    /// No app runs that could ask, or the desktop showed no dialog. On Linux and the BSDs
    /// it lacks the session bus, the desktop portal or the dialog program of the portal
    /// then, or one of them refused.
    Unavailable,
    /// The service of the desktop that showed the dialog ended before the person chose.
    Ended,
    /// What the person chose has no path on this machine, as a place on a server can.
    NoPath,
}

impl fmt::Display for DialogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            DialogError::Unsupported => "this system shows no file dialog for an app",
            DialogError::Unavailable => "the desktop showed no file dialog",
            DialogError::Ended => "the file dialog of the desktop ended without an answer",
            DialogError::NoPath => "what was chosen has no path on this machine",
        })
    }
}

impl Error for DialogError {}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
