use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::cache::{Cache, Content, Key, Request, Revision};
use crate::decode::{self, Raster};
use crate::{FileFormat, ImageError, MAX_INPUT_BYTES, Waiter, catch_decode};

/// How much of a file is read first for the size of its image.
const HEADER: usize = 64 * 1024;

pub(super) fn load_file(cache: &Cache, path: PathBuf, format: FileFormat, waiter: Waiter) {
    if !waiter.is_live() {
        return;
    }
    let (path, file, metadata) = match locate(path) {
        Ok(file) => file,
        Err(error) => return waiter.deliver(Err(error)),
    };
    let Some(revision) = revision(&metadata) else {
        return waiter.deliver(catch_decode(|| {
            format.decode(&read_file(file, &metadata, None, format.max_input())?.0)
        }));
    };
    let key = Key::File(path, revision, format);
    match cache.request(&key, waiter) {
        Request::Hit(image, waiter) => waiter.deliver(Ok(image)),
        Request::Pending => (),
        Request::Decode => {
            if !cache.needed(&key) {
                return;
            }
            let mut reusable = false;
            let result = catch_decode(|| {
                let (bytes, unchanged) =
                    read_file(file, &metadata, Some(revision), format.max_input())?;
                reusable = unchanged;
                format.decode(&bytes)
            });
            cache.finish(key, result, reusable);
        }
    }
}

/// What [`read_display`] found in a file.
pub(super) struct Reading {
    pub(super) content: Content,
    pub(super) bytes: Vec<u8>,
    /// The size of the image, if only that was asked for.
    pub(super) size: Option<Raster>,
}

/// Reads the image at `path`, or only its start when `size` asks for no more
/// than its size. Returns `None` when the file changed meanwhile or when the
/// path leads to another one now.
///
/// Where the metadata does not tell every change, the whole file is read, and
/// its content stands for it.
pub(super) fn read_display(
    cache: &Cache,
    path: PathBuf,
    size: bool,
) -> Result<Option<Reading>, ImageError> {
    let (path, mut file, metadata) = locate(path)?;
    let before = revision(&metadata);
    let strong = before.filter(|_| tells_every_change());
    if metadata.len() > MAX_INPUT_BYTES as u64 {
        return Err(ImageError::TooLarge);
    }
    let mut bytes = Vec::new();
    let mut read = |bytes: &mut Vec<u8>, most: usize| {
        let more = (&mut file).take((most - bytes.len()) as u64);
        let read = { more }.read_to_end(bytes).map_err(file_error);
        read.map(|_| ())
    };
    let mut found = None;
    if size && strong.is_some() {
        read(&mut bytes, HEADER)?;
        found = measure(&bytes).ok();
    }
    if found.is_none() {
        read(&mut bytes, MAX_INPUT_BYTES + 1)?;
    }
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    let after = file.metadata().ok();
    #[cfg(all(test, feature = "png"))]
    crate::display::before_lookup();
    let named = std::fs::metadata(&path).ok();
    let is_same = |now: Option<Metadata>| now.as_ref().map(revision) == Some(before);
    if !is_same(after) || !is_same(named) {
        return Ok(None);
    }
    let content = match strong {
        Some(revision) => Content::File(revision),
        None => Content::Bytes(cache.hash(&bytes), bytes.len()),
    };
    if size && found.is_none() {
        found = Some(measure(&bytes)?);
    }
    Ok(Some(Reading {
        content,
        bytes,
        size: found,
    }))
}

fn measure(bytes: &[u8]) -> Result<Raster, ImageError> {
    std::panic::catch_unwind(|| decode::natural_size(bytes)).unwrap_or(Err(ImageError::Corrupt))
}

/// Whether a file that was changed or replaced always has another revision.
fn tells_every_change() -> bool {
    #[cfg(all(test, feature = "png"))]
    if crate::display::is_weak() {
        return false;
    }
    cfg!(unix)
}

fn locate(path: PathBuf) -> Result<(PathBuf, File, Metadata), ImageError> {
    #[cfg(unix)]
    let path = if path.is_relative() && !path.as_os_str().is_empty() {
        std::env::current_dir().map_err(file_error)?.join(path)
    } else {
        path
    };
    #[cfg(not(unix))]
    let path = std::path::absolute(path).map_err(file_error)?;
    let (file, metadata) = open_checked(&path)?;
    Ok((path, file, metadata))
}

/// Checks the actual open handle, not a potentially different object found
/// by a pathname lookup before opening. On Unix a nonblocking open lets a
/// named pipe be rejected without waiting for a writer.
fn open_checked(path: &Path) -> Result<(File, Metadata), ImageError> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags};

        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        #[cfg(not(any(
            target_os = "espidf",
            target_os = "horizon",
            target_os = "l4re",
            target_os = "redox",
            target_os = "vita",
        )))]
        let flags = flags | OFlags::NOCTTY;
        let fd = rustix::fs::open(path, flags, Mode::empty())
            .map_err(|err| file_error(io::Error::from_raw_os_error(err.raw_os_error())))?;
        File::from(fd)
    };
    #[cfg(not(unix))]
    let file = File::open(path).map_err(file_error)?;

    let metadata = file.metadata().map_err(file_error)?;
    if !metadata.is_file() {
        return Err(ImageError::Unreadable);
    }
    Ok((file, metadata))
}

#[cfg(unix)]
fn revision(metadata: &Metadata) -> Option<Revision> {
    use std::os::unix::fs::MetadataExt;

    let revision = Revision {
        device: metadata.dev(),
        inode: metadata.ino(),
        len: metadata.len(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    };
    #[cfg(all(test, feature = "png"))]
    if crate::display::is_weak() {
        return Some(Revision {
            inode: 0,
            changed: (0, 0),
            ..revision
        });
    }
    Some(revision)
}

#[cfg(not(unix))]
fn revision(metadata: &Metadata) -> Option<Revision> {
    Some(Revision {
        modified: metadata.modified().ok()?,
        len: metadata.len(),
    })
}

fn read_file(
    mut file: File,
    metadata: &Metadata,
    expected: Option<Revision>,
    max_input: usize,
) -> Result<(Vec<u8>, bool), ImageError> {
    if metadata.len() > max_input as u64 {
        return Err(ImageError::TooLarge);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(max_input as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(file_error)?;
    if bytes.len() > max_input {
        return Err(ImageError::TooLarge);
    }
    let unchanged = expected.is_some()
        && expected
            == file
                .metadata()
                .ok()
                .and_then(|metadata| revision(&metadata));
    Ok((bytes, unchanged))
}

fn file_error(error: io::Error) -> ImageError {
    match error.kind() {
        io::ErrorKind::NotFound => ImageError::NotFound,
        _ => ImageError::Unreadable,
    }
}

#[cfg(all(test, unix))]
#[path = "native_tests.rs"]
mod tests;
