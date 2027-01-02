//! A system without a dialog that gives paths.

use std::path::PathBuf;

use smudge_core::channel::UiSender;
use smudge_core::window::SurfaceId;

use super::{DialogError, DialogResult, FileDialog, Kind};

pub(super) const SUPPORTED: bool = false;

pub(super) fn open(
    _: u64,
    _: Kind,
    _: FileDialog,
    _: Option<SurfaceId>,
    answer: UiSender<DialogResult<Vec<PathBuf>>>,
) {
    let _ = answer.send(DialogResult::Failed(DialogError::Unsupported));
}

pub(super) fn close(_: u64) {}
