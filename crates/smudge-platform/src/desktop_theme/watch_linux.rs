//! A live window has one inotify reader, sleeping until an edit, the
//! trailing deadline of a burst, a byte on its pipe, or the closing of it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use smudge_core::diagnostics::warn;

/// The reader never holds the app or a window. A byte on the pipe reports
/// an edit that focus found. Closing the write end wakes even an idle poll
/// before joining the reader.
pub(super) struct Watcher {
    shared: Arc<Shared>,
    signal: Option<PipeWriter>,
    reader: Option<JoinHandle<()>>,
}

struct Shared {
    fd: OwnedFd,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    files: Files,
    quiet: Quiet,
}

impl Watcher {
    /// Post a wake after the last relevant event of a burst.
    pub(super) fn start(wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            fd: inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?,
            state: Mutex::default(),
        });
        let (receiver, signal) = io::pipe()?;
        let source = Arc::clone(&shared);
        let reader = std::thread::Builder::new()
            .name("smudge-theme".into())
            .spawn(move || {
                if let Err(error) = source.listen(receiver, wake) {
                    warn(&format!(
                        "desktop theme watch stopped, checking on focus instead: {error}"
                    ));
                }
            })?;
        Ok(Self {
            shared,
            signal: Some(signal),
            reader: Some(reader),
        })
    }

    /// Start or extend the quiet interval, as an edit the reader saw would.
    /// Returns whether the reader is there to wake the window afterwards.
    pub(super) fn report_edit(&self) -> bool {
        self.signal
            .as_ref()
            .is_some_and(|mut signal| signal.write_all(&[0]).is_ok())
    }

    /// Arm new watches before reading. The reader sees no intermediate set
    /// and the old descriptors survive until every new path is known.
    pub(super) fn update(&self, load: impl FnOnce(&mut dyn FnMut(&Path))) -> bool {
        let mut state = self.shared.lock();
        if state.quiet.until.is_some() && self.reader.as_ref().is_some_and(|r| !r.is_finished()) {
            return false;
        }
        let mut files = Files::default();
        load(&mut |path| {
            files.watch(&self.shared.fd, path);
            files.paths.push(path.to_owned());
        });
        state.files.replace(&self.shared.fd, files);
        true
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.signal.take();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn listen(&self, mut signal: PipeReader, wake: impl Fn()) -> io::Result<()> {
        let mut timeout = None;
        let mut buffer = [MaybeUninit::uninit(); 8192];
        let mut reader = inotify::Reader::new(&self.fd, &mut buffer);
        loop {
            let mut fds = [
                PollFd::new(&signal, PollFlags::IN),
                PollFd::new(&self.fd, PollFlags::IN),
            ];
            match poll(&mut fds, timeout.as_ref()) {
                Err(Errno::INTR) => continue,
                Err(error) => return Err(error.into()),
                Ok(_) => {}
            }
            let [signaled, changed] = fds.map(|fd| fd.revents());
            if signaled.intersects(!PollFlags::IN) {
                return Ok(());
            }
            let reported = !signaled.is_empty();
            if reported {
                let _ = signal.read(&mut [0; 64])?;
            }
            let mut state = self.lock();
            let edited = if changed.is_empty() {
                reported
            } else if changed.contains(PollFlags::IN) {
                state.files.read_batch(&self.fd, &mut reader)? || reported
            } else {
                return Err(io::Error::other("the theme notification descriptor closed"));
            };
            let now = Instant::now();
            let ready = state.quiet.advance(now, edited);
            timeout = state.quiet.until.map(|until| {
                Timespec::try_from(until.saturating_duration_since(now))
                    .expect("the 50 ms edit interval fits a timespec")
            });
            drop(state);
            if ready {
                wake();
            }
        }
    }
}

#[derive(Default)]
struct Quiet {
    until: Option<Instant>,
}

impl Quiet {
    fn advance(&mut self, now: Instant, edited: bool) -> bool {
        if edited {
            self.until = Some(now + Duration::from_millis(50));
        }
        if self.until.is_some_and(|deadline| deadline <= now) {
            self.until = None;
            return true;
        }
        false
    }
}

/// Bound kernel subscriptions per load, not how many files an app reads.
/// The window checks every stamp on focus, so a path left out of the set
/// still updates then.
const WATCH_LIMIT: usize = 1024;

/// Linux follows at most forty links while resolving a pathname.
const LINK_LIMIT: usize = 40;

#[derive(Default)]
struct Files {
    paths: Vec<PathBuf>,
    ancestors: HashSet<PathBuf>,
    /// A name maps to true for file edits and false for identity changes only.
    names: HashMap<i32, HashMap<OsString, bool>>,
    partial: bool,
}

impl Files {
    /// Preserve each intermediate name even if canonicalization skips it
    /// or fails because the last target has not been created yet.
    fn watch(&mut self, fd: &OwnedFd, path: &Path) {
        let mut current = Cow::Borrowed(path);
        for _ in 0..=LINK_LIMIT {
            if self.names.len() >= WATCH_LIMIT {
                break;
            }
            self.nearest(fd, &current);
            let Some(next) = self.next_link(fd, &current) else {
                return;
            };
            if next == *current {
                break;
            }
            current = Cow::Owned(next);
        }
        self.partial = true;
    }

    /// Watch the nearest existing parent for the missing child. Try the
    /// descent again once armed, in case that child was just created.
    fn nearest(&mut self, fd: &OwnedFd, path: &Path) {
        let mut missing = Vec::new();
        for child in path.ancestors().take(WATCH_LIMIT) {
            if self.add(fd, child, child == path) {
                for deeper in missing.into_iter().rev() {
                    if !self.add(fd, deeper, deeper == path) {
                        break;
                    }
                }
                return;
            }
            missing.push(child);
        }
        self.partial = true;
    }

    /// Watch ancestor moves, then replace only the first link with its raw
    /// target. A following parent component applies after resolving that link.
    fn next_link(&mut self, fd: &OwnedFd, path: &Path) -> Option<PathBuf> {
        let mut pending = Vec::new();
        for (depth, entry) in path.ancestors().enumerate() {
            if self.ancestors.contains(entry) {
                break;
            }
            if depth == WATCH_LIMIT {
                self.partial = true;
                return None;
            }
            if entry.file_name().is_some() {
                pending.push(entry);
            }
        }
        for entry in pending.into_iter().rev() {
            if entry != path {
                let flags =
                    WatchFlags::DONT_FOLLOW | WatchFlags::MOVE_SELF | WatchFlags::DELETE_SELF;
                self.subscribe(fd, entry, flags)?;
            }
            let metadata = match entry.symlink_metadata() {
                Ok(metadata) => metadata,
                Err(error) => {
                    self.partial |= !matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    );
                    return None;
                }
            };
            if metadata.is_symlink() {
                self.add(fd, entry, false);
                let target = entry
                    .read_link()
                    .inspect_err(|_| self.partial = true)
                    .ok()?;
                let mut next = entry.parent()?.join(target);
                if entry != path {
                    next.push(path.strip_prefix(entry).ok()?);
                }
                return Some(next);
            }
            if entry != path {
                self.ancestors.insert(entry.to_owned());
            }
        }
        None
    }

    fn add(&mut self, fd: &OwnedFd, child: &Path, contents: bool) -> bool {
        let (Some(directory), Some(name)) = (child.parent(), child.file_name()) else {
            return false;
        };
        let mut flags = WatchFlags::ONLYDIR
            | WatchFlags::MOVE
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVE_SELF
            | WatchFlags::DELETE_SELF;
        if contents {
            flags |= WatchFlags::MODIFY | WatchFlags::ATTRIB | WatchFlags::CLOSE_WRITE;
        }
        let Some(names) = self.subscribe(fd, directory, flags) else {
            return false;
        };
        *names.entry(name.to_owned()).or_default() |= contents;
        true
    }

    fn subscribe(
        &mut self,
        fd: &OwnedFd,
        path: &Path,
        flags: WatchFlags,
    ) -> Option<&mut HashMap<OsString, bool>> {
        if self.names.len() >= WATCH_LIMIT {
            self.partial = true;
            return None;
        }
        match inotify::add_watch(fd, path, flags | WatchFlags::MASK_ADD) {
            Ok(wd) => Some(self.names.entry(wd).or_default()),
            Err(Errno::NOENT | Errno::NOTDIR) => None,
            Err(_) => {
                self.partial = true;
                None
            }
        }
    }

    fn replace(&mut self, fd: &OwnedFd, next: Self) {
        for &id in self.names.keys() {
            if !next.names.contains_key(&id) {
                let _ = inotify::remove_watch(fd, id);
            }
        }
        if next.partial && !self.partial {
            warn("some desktop theme paths cannot be watched, checking on focus too");
        }
        *self = next;
    }

    /// Drain the whole buffer before polling again. A shutdown can interrupt
    /// even a continuous stream of unrelated events between two batches.
    fn read_batch(
        &mut self,
        fd: &OwnedFd,
        reader: &mut inotify::Reader<'_, &OwnedFd>,
    ) -> io::Result<bool> {
        let mut edited = false;
        let mut rearm = false;
        loop {
            let event = match reader.next() {
                Ok(event) => event,
                Err(Errno::AGAIN | Errno::INTR) => break,
                Err(error) => return Err(error.into()),
            };
            let flags = event.events();
            let identity = flags.intersects(
                ReadFlags::CREATE
                    | ReadFlags::MOVED_TO
                    | ReadFlags::MOVED_FROM
                    | ReadFlags::DELETE
                    | ReadFlags::MOVE_SELF
                    | ReadFlags::DELETE_SELF
                    | ReadFlags::IGNORED
                    | ReadFlags::UNMOUNT
                    | ReadFlags::QUEUE_OVERFLOW,
            );
            if flags.contains(ReadFlags::QUEUE_OVERFLOW)
                || self.names.get(&event.wd()).is_some_and(|names| {
                    event.file_name().is_none_or(|name| {
                        names
                            .get(OsStr::from_bytes(name.to_bytes()))
                            .is_some_and(|contents| *contents || identity)
                    })
                })
            {
                edited = true;
                rearm |= identity;
            }
            if reader.is_buffer_empty() {
                break;
            }
        }
        if rearm {
            let mut next = Self::default();
            for path in &self.paths {
                next.watch(fd, path);
            }
            next.paths = std::mem::take(&mut self.paths);
            self.replace(fd, next);
        }
        Ok(edited)
    }
}

#[cfg(test)]
#[path = "watch_linux_tests.rs"]
mod tests;
