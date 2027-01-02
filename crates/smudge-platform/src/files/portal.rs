//! The dialogs of a Linux or BSD desktop, which its portal shows.

use std::path::PathBuf;

use smudge_core::channel::UiSender;
use smudge_core::window::SurfaceId;

use super::{DialogResult, FileDialog, Kind};
use crate::bus::dialogs::Wish;
use crate::handle::portal_name;

pub(super) const SUPPORTED: bool = true;

pub(super) fn open(
    id: u64,
    kind: Kind,
    dialog: FileDialog,
    window: Option<SurfaceId>,
    answer: UiSender<DialogResult<Vec<PathBuf>>>,
) {
    Wish::Open {
        id,
        kind,
        parent: window.and_then(portal_name).unwrap_or_default(),
        dialog,
        answer: Box::new(move |result| drop(answer.send(result))),
    }
    .post();
}

pub(super) fn close(id: u64) {
    Wish::Close(id).post();
}
