//! The transfers of drags multiplexed with the window's Wayland socket.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, PipeReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use super::READ_CHUNK;
use crate::exchange::{Dragged, Part};

/// Identifies a transfer independently from its seat and the next drag there.
pub(super) type ReadId = u64;

/// The result of a finished transfer, including rejection or timeout.
pub(super) struct Completion {
    /// Identifies the original receive.
    pub(super) id: ReadId,
    /// What was read, or none if reading failed or brought nothing.
    pub(super) content: Option<Dragged>,
}

/// A request from the main queue to the reader thread.
enum Command {
    /// Start polling this pipe, optionally with an absolute drop deadline.
    Read(ReadId, PipeReader, Part, Option<Instant>),
    /// Start the existing hover transfer's budget at the drop.
    FinishBy(ReadId, Instant),
    /// Discard this read. A completion already sent may still be in flight.
    Cancel(ReadId),
}

/// The window queue's end of the transfer channel.
pub(super) struct Transfers {
    commands: Sender<Command>,
    signal: UnixStream,
    replies: Receiver<Completion>,
    next_id: ReadId,
}

impl Transfers {
    /// Opens one nonblocking signal socket pair and the two message channels.
    pub(super) fn pair() -> io::Result<(Self, Reader)> {
        let (send_signal, read_signal) = UnixStream::pair()?;
        send_signal.set_nonblocking(true)?;
        read_signal.set_nonblocking(true)?;
        let (commands, inbox) = mpsc::channel();
        let (outbox, replies) = mpsc::channel();
        Ok((
            Self {
                commands,
                signal: send_signal,
                replies,
                next_id: 0,
            },
            Reader {
                inbox,
                signal: read_signal,
                replies: outbox,
                reads: BTreeMap::new(),
            },
        ))
    }

    /// Hands a new pipe, which brings `part`, to the reader without waiting for bytes.
    pub(super) fn read(
        &mut self,
        pipe: PipeReader,
        part: Part,
        deadline: Option<Instant>,
    ) -> Option<ReadId> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let command = Command::Read(id, pipe, part, deadline);
        self.commands.send(command).ok()?;
        self.wake();
        Some(id)
    }

    /// Sets a deadline on a prefetched pipe without requesting its bytes twice.
    pub(super) fn finish_by(&self, id: ReadId, deadline: Instant) {
        if self.commands.send(Command::FinishBy(id, deadline)).is_ok() {
            self.wake();
        }
    }

    /// Tells the reader to close a pipe when the drag no longer needs it.
    pub(super) fn cancel(&self, id: ReadId) {
        if self.commands.send(Command::Cancel(id)).is_ok() {
            self.wake();
        }
    }

    /// Pulls finished reads and reports whether the reader is still alive.
    pub(super) fn take_ready(&self) -> (Vec<Completion>, bool) {
        let mut completed = Vec::new();
        loop {
            match self.replies.try_recv() {
                Ok(result) => completed.push(result),
                Err(TryRecvError::Empty) => return (completed, true),
                Err(TryRecvError::Disconnected) => return (completed, false),
            }
        }
    }

    /// Ends every wait of the reader, the present one and those to come, so it finds
    /// that it should stop.
    pub(super) fn end(&self) {
        let _ = self.signal.shutdown(Shutdown::Write);
    }

    /// Wakes the poll for queued work. If the buffer is full it already contains a
    /// wake byte.
    pub(super) fn wake(&self) {
        loop {
            match (&self.signal).write(&[0]) {
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                _ => break,
            }
        }
    }
}

/// The reader thread's end, driving all outstanding transfer pipes fairly.
pub(super) struct Reader {
    inbox: Receiver<Command>,
    signal: UnixStream,
    replies: Sender<Completion>,
    reads: BTreeMap<ReadId, ReadJob>,
}

/// Results of one readiness poll, for socket dispatch and the main-loop wake.
pub(super) struct Readiness {
    /// The shared display has bytes (or reported closure).
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "the loop of the windows reads the display there")
    )]
    pub(super) display: bool,
    /// One or more completed pipes have replies for the window.
    pub(super) transfers: bool,
}

/// Bytes accumulated for one part of a drag.
struct ReadJob {
    pipe: PipeReader,
    part: Part,
    deadline: Option<Instant>,
    bytes: Vec<u8>,
}

impl ReadJob {
    /// Hover reads are byte-bounded and cancelled with the offer. The time
    /// bound begins only at drop, so hovering does not spend that budget.
    fn expired(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }

    /// One nonblocking read, with a cap on total storage per offer.
    fn step(&mut self) -> Option<Option<Dragged>> {
        let mut chunk = [0; READ_CHUNK];
        match self.pipe.read(&mut chunk) {
            Ok(0) => Some(self.part.parse(std::mem::take(&mut self.bytes))),
            Ok(count) if count <= self.part.limit().saturating_sub(self.bytes.len()) => {
                self.bytes.extend_from_slice(&chunk[..count]);
                None
            }
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                None
            }
            _ => Some(None),
        }
    }
}

impl Reader {
    /// Polls the shared display, command wake socket, and all ongoing reads.
    /// The caller holds Wayland's read guard only for this polling turn and reads
    /// the display only when flagged ready. The turn ends after `most`, if there is
    /// a limit.
    pub(super) fn poll(
        &mut self,
        display: Option<BorrowedFd<'_>>,
        watch_write: bool,
        most: Option<Duration>,
    ) -> Result<Readiness, Errno> {
        let mut replies = self.commands();
        let now = Instant::now();
        let wait = self
            .reads
            .values()
            .filter_map(|job| {
                job.deadline
                    .map(|deadline| deadline.saturating_duration_since(now))
            })
            .chain(most)
            .min();
        let timeout = wait.map(|wait| Timespec::try_from(wait).expect("drag poll duration fits"));
        let mut fds = vec![PollFd::new(&self.signal, PollFlags::IN)];
        if let Some(fd) = &display {
            let interest = if watch_write {
                PollFlags::IN | PollFlags::OUT
            } else {
                PollFlags::IN
            };
            fds.push(PollFd::new(fd, interest));
        }
        let first_pipe = fds.len();
        fds.extend(
            self.reads
                .values()
                .map(|job| PollFd::new(&job.pipe, PollFlags::IN)),
        );
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => return Err(error),
        }
        let display = display.is_some()
            && fds[1]
                .revents()
                .intersects(PollFlags::IN | PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL);
        let signaled = !fds[0].revents().is_empty();
        let ready: Vec<_> = self
            .reads
            .keys()
            .copied()
            .zip(&fds[first_pipe..])
            .filter_map(|(id, fd)| (!fd.revents().is_empty()).then_some(id))
            .collect();
        drop(fds);

        if signaled {
            replies |= self.commands();
        }
        let now = Instant::now();
        for id in ready {
            if let Some(job) = self.reads.get_mut(&id) {
                let outcome = if job.expired(now) {
                    Some(None)
                } else {
                    job.step()
                };
                if let Some(content) = outcome {
                    replies |= self.complete(id, content);
                }
            }
        }
        let expired: Vec<_> = self
            .reads
            .iter()
            .filter_map(|(&id, job)| (job.expired(now)).then_some(id))
            .collect();
        for id in expired {
            replies |= self.complete(id, None);
        }
        Ok(Readiness {
            display,
            transfers: replies,
        })
    }

    /// Retires all outstanding requests on display or thread failure.
    pub(super) fn fail_all(&mut self) {
        let _ = self.commands();
        for (id, _) in std::mem::take(&mut self.reads) {
            let _ = self.replies.send(Completion { id, content: None });
        }
    }

    /// Drains wake bytes and commands, returning whether any request failed.
    fn commands(&mut self) -> bool {
        let mut buffer = [0; 64];
        loop {
            match (&self.signal).read(&mut buffer) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let mut failed = false;
        for command in self.inbox.try_iter() {
            match command {
                Command::Read(id, pipe, part, deadline) => {
                    if rustix::io::ioctl_fionbio(&pipe, true).is_ok() {
                        self.reads.insert(
                            id,
                            ReadJob {
                                pipe,
                                part,
                                deadline,
                                bytes: Vec::new(),
                            },
                        );
                    } else {
                        let failure = Completion { id, content: None };
                        failed |= self.replies.send(failure).is_ok();
                    }
                }
                Command::FinishBy(id, deadline) => {
                    if let Some(job) = self.reads.get_mut(&id) {
                        job.deadline = Some(deadline);
                    }
                }
                Command::Cancel(id) => {
                    self.reads.remove(&id);
                }
            }
        }
        failed
    }

    /// Closes one pipe and publishes its final result.
    fn complete(&mut self, id: ReadId, content: Option<Dragged>) -> bool {
        self.reads.remove(&id);
        self.replies.send(Completion { id, content }).is_ok()
    }
}
