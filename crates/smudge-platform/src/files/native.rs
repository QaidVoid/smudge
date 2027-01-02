//! The dialogs of Windows and macOS.

use std::path::PathBuf;
use std::pin::Pin;

use rfd::{AsyncFileDialog, FileHandle};
use smudge_core::channel::UiSender;
use smudge_core::task::spawn;
use smudge_core::window::SurfaceId;

use super::{DialogResult, FileDialog, Filter, Kind};
use crate::handle::handles_of;

pub(super) const SUPPORTED: bool = true;

type Chosen = Pin<Box<dyn Future<Output = Option<Vec<FileHandle>>>>>;

/// Opens the dialog at once, while the handles of its window are good. The library
/// keeps no handle after that which the system does not check or hold by itself.
pub(super) fn open(
    _: u64,
    kind: Kind,
    dialog: FileDialog,
    window: Option<SurfaceId>,
    answer: UiSender<DialogResult<Vec<PathBuf>>>,
) {
    let handles = window.and_then(handles_of);
    let mut own = describe(kind, &dialog);
    if let Some(handles) = &handles {
        own = own.set_parent(handles);
    }
    let chosen = match kind {
        Kind::Folder => one(own.pick_folder()),
        Kind::File => one(own.pick_file()),
        Kind::Files => Box::pin(own.pick_files()),
        Kind::Save => one(own.save_file()),
    };
    spawn(async move {
        let paths = chosen.await.map(|files| {
            let paths = files.iter().map(|file| file.path().to_path_buf());
            paths.collect()
        });
        let _ = answer.send(paths.map_or(DialogResult::Cancelled, DialogResult::Chosen));
    })
    .detach();
}

/// Does nothing, because the system closes a dialog with its window.
pub(super) fn close(_: u64) {}

fn one(chosen: impl Future<Output = Option<FileHandle>> + 'static) -> Chosen {
    Box::pin(async { chosen.await.map(|file| vec![file]) })
}

fn describe(kind: Kind, dialog: &FileDialog) -> AsyncFileDialog {
    let mut own = AsyncFileDialog::new();
    if !dialog.title.is_empty() {
        own = own.set_title(&dialog.title);
    }
    let folder = dialog.folder.as_deref();
    if let Some(folder) = folder.and_then(|folder| std::path::absolute(folder).ok()) {
        own = own.set_directory(folder);
    }
    if let Some(name) = dialog.name.as_ref().filter(|_| kind == Kind::Save) {
        own = own.set_file_name(name);
    }
    for filter in types(kind, &dialog.filters) {
        let all = filter.extensions.is_empty().then_some("*");
        let extensions = filter.extensions.iter().map(|own| ending(own));
        let extensions: Vec<&str> = extensions.chain(all).collect();
        own = own.add_filter(&filter.name, &extensions);
    }
    own
}

/// Returns the entries that the dialog can show as they are meant.
///
/// macOS has no list and takes every ending of every entry, so an entry for all files
/// leaves nothing to tell it. Windows gives a name without an ending that of the first
/// entry, which therefore has to have one when a file is saved.
fn types(kind: Kind, filters: &[Filter]) -> Vec<&Filter> {
    let all = |filter: &&Filter| filter.extensions.is_empty();
    let mut types: Vec<&Filter> = filters.iter().collect();
    if kind == Kind::Save {
        types.sort_by_key(all);
    }
    let pointless = kind == Kind::Folder
        || (kind == Kind::Save && types.first().is_some_and(all))
        || (cfg!(target_os = "macos") && types.iter().any(all));
    if pointless {
        types.clear();
    }
    types
}

/// Returns what the system compares of `extension`, which is the last part on macOS.
fn ending(extension: &str) -> &str {
    if cfg!(target_os = "macos") {
        extension.rsplit('.').next().unwrap_or(extension)
    } else {
        extension
    }
}
