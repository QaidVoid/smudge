//! The answers of the file dialogs of the portal.

use std::path::PathBuf;

use super::wire::In;
use crate::file_uri::path_of;

/// What the portal told of a dialog.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Reply {
    /// The code of the portal, or the largest number when it gave none.
    pub(super) code: u32,
    /// Missing unless it named at least one file, and only files of this machine.
    pub(super) paths: Option<Vec<PathBuf>>,
}

/// Reads the body of an answer, whose type is `signature`.
pub(super) fn read(signature: &str, mut body: In<'_>) -> Reply {
    let code = (signature == "ua{sv}").then(|| body.u32()).flatten();
    let paths = code.and_then(|_| paths(body));
    Reply {
        code: code.unwrap_or(u32::MAX),
        paths: paths.filter(|paths| !paths.is_empty()),
    }
}

fn paths(mut results: In<'_>) -> Option<Vec<PathBuf>> {
    let end = results.array(8)?;
    while results.is_before(end) {
        results.align(8);
        let name = results.str()?;
        let signature = results.signature()?;
        if (name, signature) != ("uris", "as") {
            results.skip(signature)?;
            continue;
        }
        let end = results.array(4)?;
        let mut paths = Vec::new();
        while results.is_before(end) {
            paths.push(path_of(results.str()?)?);
        }
        return Some(paths);
    }
    None
}
