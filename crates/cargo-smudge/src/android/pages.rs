//! The check that a finished APK runs on devices with memory pages of 16 KB.
//!
//! Android maps a native library from the APK itself, a page at a time. So
//! the library has to be stored as it is and at the start of a page, and its
//! segments must not share a page.

use std::path::Path;

use super::archive;
use crate::inspect::{Library, PAGE};

/// Checks every native library in the APK at `apk`.
///
/// # Errors
///
/// Returns the APK, the library, what is wrong with it and what helps, or why
/// the APK could not be read.
pub(super) fn check(apk: &Path) -> Result<(), String> {
    let file = apk.display();
    let bytes = std::fs::read(apk).map_err(|error| format!("{file}: {error}"))?;
    check_bytes(&bytes).map_err(|reason| {
        format!("{file} does not run on devices with memory pages of 16 KB: {reason}")
    })
}

fn check_bytes(bytes: &[u8]) -> Result<(), String> {
    let mut checked = 0;
    for entry in archive::entries(bytes)? {
        let name = &entry.name;
        if !name.starts_with("lib/") || !name.ends_with(".so") {
            continue;
        }
        checked += 1;
        if !entry.stored {
            return Err(format!(
                "the archive holds {name} compressed, and Android can only map a library that is \
                 stored as it is"
            ));
        }
        if !(entry.offset as u64).is_multiple_of(PAGE) {
            return Err(format!(
                "the archive holds {name} at the offset {:#x}, which is no multiple of {PAGE:#x}. \
                 `zipalign -P 16 -f 4` moves it, and has to run before the APK is signed",
                entry.offset
            ));
        }
        Library::read(entry.data)
            .and_then(|library| library.check_pages())
            .map_err(|reason| {
                format!(
                    "{name}: {reason}. The linker takes `-z max-page-size=16384` for this, which \
                     the NDK sets by itself from version 28 on. Look for an older NDK, or for \
                     another page size in RUSTFLAGS or in the linker arguments of a build \
                     script. A library that somebody else built needs a newer version from them"
                )
            })?;
    }
    if checked == 0 {
        return Err(String::from("the archive holds no native library"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
