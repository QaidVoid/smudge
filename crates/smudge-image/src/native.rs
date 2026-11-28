use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use crate::{ImageError, Job, MAX_INPUT_BYTES};

static WORKERS: OnceLock<Sender<Job>> = OnceLock::new();

pub(super) fn submit(job: Job) -> bool {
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
        .is_ok()
}

pub(super) fn read_file(path: &Path) -> Result<Vec<u8>, ImageError> {
    if !std::fs::metadata(path).map_err(file_error)?.is_file() {
        return Err(ImageError::Unreadable);
    }
    let file = File::open(path).map_err(file_error)?;
    let metadata = file.metadata().map_err(file_error)?;
    if !metadata.is_file() {
        return Err(ImageError::Unreadable);
    }
    if metadata.len() > MAX_INPUT_BYTES as u64 {
        return Err(ImageError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(file_error)?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    Ok(bytes)
}

fn file_error(error: io::Error) -> ImageError {
    match error.kind() {
        io::ErrorKind::NotFound => ImageError::NotFound,
        _ => ImageError::Unreadable,
    }
}
