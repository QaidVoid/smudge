//! Folders for the unit tests.

use std::ops::Deref;
use std::path::{Path, PathBuf};

/// A folder of this process alone, because several runs of the tests can share
/// the system's folder for temporary files. It goes away with this value.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// Makes the folder. No other test of the crate may use the same `name`.
    pub(crate) fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("smudge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("the scratch folder could not be made");
        Scratch(path)
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
