//! The name, optional desktop path and bounded contents of a dropped file.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A file dropped onto the app, from a desktop path or a browser file.
///
/// The browser never exposes the user's filesystem path. Call [Self::read]
/// on either platform to read the contents without blocking the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub struct DroppedFile {
    /// The display name, kept even if the desktop file later moves.
    name: Arc<str>,
    /// The actual platform file reference.
    source: Source,
}

/// How to reach the file without forging a browser path.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// The path reported by the desktop's drag-and-drop system.
    Desktop(Arc<PathBuf>),
    /// A browser-owned file reference, kept for a later read.
    #[cfg(target_arch = "wasm32")]
    Browser(web_sys::File),
}

/// Why a dropped file could not be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ReadError {
    /// The file contains more bytes than the caller allowed.
    TooLarge {
        /// The limit the caller set, in bytes.
        limit: usize,
    },
    /// The file disappeared, is not a regular file, or could not be read.
    Unreadable,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { limit } => {
                write!(f, "dropped file exceeds the {limit}-byte read limit")
            }
            Self::Unreadable => f.write_str("could not read the dropped file"),
        }
    }
}

impl std::error::Error for ReadError {}

impl DroppedFile {
    /// Builds a dropped file from a desktop path.
    ///
    /// This does not open or stat the path. It is useful to window backends
    /// and to tests that inject desktop drops.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        Self {
            name: Arc::from(name.as_ref()),
            source: Source::Desktop(Arc::new(path)),
        }
    }

    /// Wraps the browser file delivered during a canvas drop.
    #[cfg(target_arch = "wasm32")]
    pub fn from_browser_file(file: web_sys::File) -> Self {
        Self {
            name: Arc::from(file.name()),
            source: Source::Browser(file),
        }
    }

    /// The name shown by the drag source, without a parent path.
    ///
    /// A desktop name that is not valid UTF-8 is shown with replacement
    /// characters; [Self::path] preserves the original native filename.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The file size in bytes, or none if a desktop path cannot be inspected
    /// or no longer names a regular file.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn len(&self) -> Option<u64> {
        match &self.source {
            Source::Desktop(path) => {
                let meta = std::fs::metadata(path.as_path()).ok()?;
                meta.is_file().then_some(meta.len())
            }
            #[cfg(target_arch = "wasm32")]
            Source::Browser(file) => Some(file.size() as u64),
        }
    }

    /// Whether the file is known to have no bytes.
    pub fn is_empty(&self) -> Option<bool> {
        self.len().map(|len| len == 0)
    }

    /// The original filesystem path on desktop. Browser files have no path.
    pub fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::Desktop(path) => Some(path.as_path()),
            #[cfg(target_arch = "wasm32")]
            Source::Browser(_) => None,
        }
    }

    /// Reads at most the allowed bytes and delivers the result to the app.
    ///
    /// Start the read from a live scope that belongs to an app, such as an
    /// event handler or the app's build closure. A detached reactive owner
    /// is not enough. The callback runs once on the app's UI thread, in that
    /// scope, on a frame after the result is ready. It does not run if the
    /// scope or app is disposed before delivery.
    ///
    /// A file beyond the limit returns an error rather than truncated
    /// contents. The desktop reads a path on a background thread.
    ///
    /// # Panics
    ///
    /// In debug builds, panics when no app-owned scope is running. In release
    /// builds, a read started outside such a scope discards its result and
    /// never calls the callback.
    pub fn read(&self, limit: usize, done: impl FnOnce(Result<Vec<u8>, ReadError>) + 'static) {
        let mut done = Some(done);
        let ui = crate::channel::channel(move |result| {
            if let Some(done) = done.take() {
                done(result);
            }
        });
        match &self.source {
            #[cfg(not(target_arch = "wasm32"))]
            Source::Desktop(path) => {
                let path = Arc::clone(path);
                let failure = ui.clone();
                if std::thread::Builder::new()
                    .name("smudge-dropped-file".into())
                    .spawn(move || {
                        let _ = ui.send(read_path(&path, limit));
                    })
                    .is_err()
                {
                    let _ = failure.send(Err(ReadError::Unreadable));
                }
            }
            #[cfg(target_arch = "wasm32")]
            Source::Desktop(_) => {
                let _ = ui.send(Err(ReadError::Unreadable));
            }
            #[cfg(target_arch = "wasm32")]
            Source::Browser(file) => {
                let file = file.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let _ = ui.send(read_browser(file, limit).await);
                });
            }
        }
    }
}

/// Opens a native file in a worker, rejects special descriptors and bounds the
/// read even if the file grows after checking its length.
#[cfg(not(target_arch = "wasm32"))]
fn read_path(path: &Path, limit: usize) -> Result<Vec<u8>, ReadError> {
    use std::io::Read as _;
    let file = open_path(path).map_err(|_| ReadError::Unreadable)?;
    let metadata = file.metadata().map_err(|_| ReadError::Unreadable)?;
    if !metadata.is_file() {
        return Err(ReadError::Unreadable);
    }
    let max = u64::try_from(limit).unwrap_or(u64::MAX);
    if metadata.len() > max {
        return Err(ReadError::TooLarge { limit });
    }
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Unreadable)?;
    if bytes.len() > limit {
        return Err(ReadError::TooLarge { limit });
    }
    Ok(bytes)
}

/// Avoids blocking in open for a named pipe that was dropped or swapped in.
#[cfg(all(unix, not(target_arch = "wasm32")))]
fn open_path(path: &Path) -> std::io::Result<std::fs::File> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    #[cfg(not(any(
        target_os = "espidf",
        target_os = "horizon",
        target_os = "l4re",
        target_os = "redox",
        target_os = "vita"
    )))]
    let flags = flags | OFlags::NOCTTY;
    Ok(std::fs::File::from(open(path, flags, Mode::empty())?))
}

/// Opens a native path on platforms that do not use Unix FIFO semantics.
#[cfg(all(not(unix), not(target_arch = "wasm32")))]
fn open_path(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

/// Rejects oversized browser files before asking JavaScript for their bytes.
#[cfg(target_arch = "wasm32")]
async fn read_browser(file: web_sys::File, limit: usize) -> Result<Vec<u8>, ReadError> {
    if file.size() > f64::from(u32::try_from(limit).unwrap_or(u32::MAX)) {
        return Err(ReadError::TooLarge { limit });
    }
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| ReadError::Unreadable)?;
    let bytes = js_sys::Uint8Array::new(&buffer);
    if usize::try_from(bytes.length()).map_or(true, |len| len > limit) {
        return Err(ReadError::TooLarge { limit });
    }
    Ok(bytes.to_vec())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "dropped_file_tests.rs"]
mod dropped_file_tests;
