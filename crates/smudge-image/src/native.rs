use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use crate::cache::{Cache, Key, Request, Revision};
use crate::{FileFormat, ImageError, Job, Waiter, catch_decode};

static WORKERS: OnceLock<Sender<Job>> = OnceLock::new();

pub(super) fn submit(job: Job) -> Result<(), Job> {
    WORKERS
        .get_or_init(|| {
            let (send, recv) = mpsc::channel::<Job>();
            let recv = Arc::new(Mutex::new(recv));
            for index in 0..2 {
                let recv = Arc::clone(&recv);
                let _ = thread::Builder::new()
                    .name(format!("smudge-image-{index}"))
                    .spawn(move || {
                        loop {
                            let job = {
                                let Ok(recv) = recv.lock() else { break };
                                recv.recv()
                            };
                            let Ok(job) = job else { break };
                            job.run();
                        }
                    });
            }
            send
        })
        .send(job)
        .map_err(|error| error.0)
}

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
/// by a pathname lookup before opening.
fn open_checked(path: &Path) -> Result<(File, Metadata), ImageError> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags};

        // Opening a FIFO with the usual read flags could wait for a writer
        // before we even get the chance to reject it.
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

    Some(Revision {
        device: metadata.dev(),
        inode: metadata.ino(),
        len: metadata.len(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    })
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
