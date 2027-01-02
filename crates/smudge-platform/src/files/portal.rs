//! The dialogs of a Linux or BSD desktop, which its portal shows.

use std::path::PathBuf;

use smudge_core::channel::UiSender;

use super::{DialogResult, FileDialog, Kind};
use crate::bus::dialogs::Wish;
use crate::handle::portal_parent;

pub(super) const SUPPORTED: bool = true;

pub(super) fn open(
    id: u64,
    kind: Kind,
    dialog: FileDialog,
    answer: UiSender<DialogResult<Vec<PathBuf>>>,
) {
    Wish::Open {
        id,
        kind,
        parent: portal_parent().unwrap_or_default(),
        dialog,
        answer: Box::new(move |result| drop(answer.send(result))),
    }
    .post();
}

pub(super) fn close(id: u64) {
    Wish::Close(id).post();
}
