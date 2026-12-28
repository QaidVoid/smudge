//! The meeting place on Unix: a socket in a directory that only its owner can enter.

use std::fs::{self, File, Permissions};
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::{Duration, Instant};

use super::{InstanceError, Stream, limit};

/// Returns the directory of the person for running programs, which nobody else can
/// enter.
pub(super) fn directory() -> Result<PathBuf, InstanceError> {
    #[cfg(target_os = "macos")]
    let directory = std::env::temp_dir();
    #[cfg(not(target_os = "macos"))]
    let directory = super::named_directory("XDG_RUNTIME_DIR")?;
    is_private(&directory, user()?)
        .then_some(directory)
        .ok_or(InstanceError::UnsafeDirectory)
}

/// Returns whether `directory` belongs to `user`, and nobody else can enter it.
pub(super) fn is_private(directory: &Path, user: u32) -> bool {
    fs::metadata(directory).is_ok_and(|about| {
        about.is_dir() && about.uid() == user && about.permissions().mode() & 0o777 == 0o700
    })
}

/// Returns for whom this process runs, who owns the pipes that it opens.
pub(super) fn user() -> io::Result<u32> {
    let (reader, _) = io::pipe()?;
    Ok(File::from(OwnedFd::from(reader)).metadata()?.uid())
}

/// The address of the socket.
pub(super) struct Place(PathBuf);

impl Place {
    pub(super) fn new(directory: &Path, app_id: &str) -> Result<Place, InstanceError> {
        let path = directory.join(format!("{app_id}.instance"));
        SocketAddr::from_pathname(&path).map_err(|_| InstanceError::InvalidAppId)?;
        Ok(Place(path))
    }
}

impl super::Place for Place {
    type Stream = UnixStream;
    type Listener = UnixListener;

    fn listen(&mut self) -> io::Result<UnixListener> {
        self.clear();
        let listener = UnixListener::bind(&self.0)?;
        if let Err(error) = fs::set_permissions(&self.0, Permissions::from_mode(0o600)) {
            self.clear();
            return Err(error);
        }
        Ok(listener)
    }

    fn accept(listener: &UnixListener) -> io::Result<UnixStream> {
        listener.accept().map(|(stream, _)| stream)
    }

    /// Nobody else gets to the socket.
    fn check(&self, _: &mut UnixStream, _: Instant) -> io::Result<()> {
        Ok(())
    }

    /// Connects on a thread of its own, because the system waits without an end for a
    /// process that stands still with many connections before this one.
    fn connect(&self, until: Instant) -> io::Result<Option<UnixStream>> {
        if fs::symlink_metadata(&self.0).is_err() {
            return Ok(None);
        }
        let Ok(left) = limit(until) else {
            return Ok(None);
        };
        let path = self.0.clone();
        let (done, connected) = sync_channel(1);
        thread::Builder::new().spawn(move || {
            let _ = done.send(UnixStream::connect(path));
        })?;
        match connected.recv_timeout(left) {
            Ok(Ok(stream)) => Ok(Some(stream)),
            Ok(Err(error))
                if !matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                Err(error)
            }
            _ => Ok(None),
        }
    }

    fn wake(&self) -> bool {
        UnixStream::connect(&self.0).is_ok()
    }

    fn clear(&self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Stream for UnixStream {
    fn limit_reads(&self, time: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(time))
    }

    fn limit_writes(&self, time: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(time))
    }
}
