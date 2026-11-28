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
    let (path, revision) = match locate(path) {
        Ok(file) => file,
        Err(error) => return waiter.deliver(Err(error)),
    };
    let Some(revision) = revision else {
        return waiter.deliver(catch_decode(|| {
            format.decode(&read_file(&path, None, format.max_input())?.0)
        }));
    };
    let key = Key::File(path.clone(), revision, format);
    match cache.request(&key, waiter) {
        Request::Hit(image, waiter) => waiter.deliver(Ok(image)),
        Request::Pending => (),
        Request::Decode => {
            if !cache.needed(&key) {
                return;
            }
            let mut reusable = false;
            let result = catch_decode(|| {
                let (bytes, unchanged) = read_file(&path, Some(revision), format.max_input())?;
                reusable = unchanged;
                format.decode(&bytes)
            });
            cache.finish(key, result, reusable);
        }
    }
}

fn locate(path: PathBuf) -> Result<(PathBuf, Option<Revision>), ImageError> {
    #[cfg(unix)]
    let path = if path.is_relative() && !path.as_os_str().is_empty() {
        std::env::current_dir().map_err(file_error)?.join(path)
    } else {
        path
    };
    #[cfg(not(unix))]
    let path = std::path::absolute(path).map_err(file_error)?;
    let metadata = std::fs::metadata(&path).map_err(file_error)?;
    if !metadata.is_file() {
        return Err(ImageError::Unreadable);
    }
    Ok((path, revision(&metadata)))
}

fn revision(metadata: &Metadata) -> Option<Revision> {
    Some(Revision {
        modified: metadata.modified().ok()?,
        len: metadata.len(),
    })
}

fn read_file(
    path: &Path,
    expected: Option<Revision>,
    max_input: usize,
) -> Result<(Vec<u8>, bool), ImageError> {
    let mut file = File::open(path).map_err(file_error)?;
    let metadata = file.metadata().map_err(file_error)?;
    if !metadata.is_file() {
        return Err(ImageError::Unreadable);
    }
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
        && expected == revision(&metadata)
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
