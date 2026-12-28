//! One running process for each app, to which every later start hands its
//! arguments.
//!
//! The process that holds a lock is the primary one. It listens for the others,
//! which send what they were started with and end. A lock that the system takes back
//! with its process tells for sure whether the primary one lives, which a socket
//! that it left behind does not.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use smudge_core::app::Activation;

use crate::backend::{PlatformEvent, Waker};

mod message;
#[cfg(any(windows, test))]
mod tcp;
#[cfg(unix)]
mod unix;

#[cfg(windows)]
use tcp as system;
#[cfg(unix)]
use unix as system;

/// How long a later start looks for a primary process that listens.
const LOOKING: Duration = Duration::from_secs(2);

/// How long each part of a conversation may take: a whole message, and the answer to
/// it.
const PATIENCE: Duration = Duration::from_secs(1);

/// The first and the longest pause between two looks.
const PAUSES: [Duration; 2] = [Duration::from_millis(5), Duration::from_millis(80)];

/// How many starts are heard at the same time.
const MAX_OPEN: usize = 8;

/// How many starts wait for the app to run.
const MAX_WAITING: usize = 64;

/// The byte that says that the app has the message.
const TAKEN: u8 = 1;

/// Makes this process the only one of the app `app_id`, or hands `args` to the one
/// that runs already.
///
/// Call it first thing in `main`, on the thread that runs the app, and end the
/// process when it returns [`Instance::Forwarded`]. The app that runs hears of the
/// start through [`on_activate`](smudge_core::app::on_activate), and so does this
/// process of its own start when it is the first one. A start carries `args`, the
/// working directory and the token in `XDG_ACTIVATION_TOKEN` or
/// `DESKTOP_STARTUP_ID`, with which a window of the running app can come to the front.
///
/// `app_id` is a name like `org.example.Notes`, with letters, digits, `-` and `_`
/// between its dots. It names the files that the processes meet at. They are in
/// `$XDG_RUNTIME_DIR` on Linux and the BSDs, in the temporary directory of the
/// person on macOS and in the local application data on Windows. So the apps of two
/// people do not meet, and neither do those of two sessions with directories of
/// their own.
///
/// It waits only for an app that starts at the same time or does not answer, for four
/// seconds at the most. Once the app runs, one thread of it sleeps until another
/// start comes.
///
/// # Errors
///
/// Returns an [`InstanceError`] when it cannot tell whether the app runs, or when the
/// one that runs does not answer. Nothing has started then, so most apps report the
/// error and end, or go on by themselves.
///
/// # Examples
///
/// ```no_run
/// use smudge_core::app::on_activate;
/// use smudge_core::widget::panel;
/// use smudge_platform::{Instance, WindowOptions, run, single_instance};
///
/// fn main() -> Result<(), Box<dyn std::error::Error>> {
///     let args = std::env::args_os().skip(1);
///     let Instance::Primary(_guard) = single_instance("org.example.Notes", args)? else {
///         return Ok(());
///     };
///     run(WindowOptions::default(), || {
///         on_activate(|start| println!("{} files to open", start.args.len()));
///         panel()
///     })?;
///     Ok(())
/// }
/// ```
pub fn single_instance(
    app_id: &str,
    args: impl IntoIterator<Item = OsString>,
) -> Result<Instance, InstanceError> {
    let mut start = Activation::new(args);
    start.cwd = std::env::current_dir().ok();
    if !is_app_id(app_id) {
        return Err(InstanceError::InvalidAppId);
    }
    let directory = system::directory()?;
    let place = system::Place::new(&directory, app_id)?;
    match elect(&directory, app_id, &place, &start)? {
        Role::Primary(lock) => InstanceGuard::new(lock, place, start).map(Instance::Primary),
        Role::Forwarded => Ok(Instance::Forwarded),
    }
}

/// What [`single_instance`] made of this process.
#[derive(Debug)]
pub enum Instance {
    /// This is the only process of the app. It stays that for as long as the guard
    /// lives, so keep it until the run ends.
    Primary(InstanceGuard),
    /// The app runs already and has the arguments, so this process can end.
    Forwarded,
}

/// Keeps the process the only one of its app, and takes what later starts send.
///
/// The app can go on without a window meanwhile, with
/// [`RunUntil::Quit`](crate::RunUntil::Quit). When this is dropped, the next start is
/// the first one again. What still arrives by then is not delivered, and its sender
/// gets an error.
#[must_use = "another process can become the only one as soon as the guard is dropped"]
pub struct InstanceGuard {
    _seat: Seat<system::Place>,
    _inbox: Arc<Inbox>,
}

impl InstanceGuard {
    fn new(
        lock: File,
        place: system::Place,
        start: Activation,
    ) -> Result<InstanceGuard, InstanceError> {
        let inbox = Arc::new(Inbox::default());
        inbox.keep(start, None);
        let server = Server::start(place, Arc::clone(&inbox))?;
        INBOX.set(Arc::downgrade(&inbox));
        Ok(InstanceGuard {
            _seat: Seat {
                _server: server,
                _lock: lock,
            },
            _inbox: inbox,
        })
    }
}

impl fmt::Debug for InstanceGuard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InstanceGuard")
    }
}

/// Why [`single_instance`] could not tell whether the app runs, or could not reach the
/// one that does.
#[derive(Debug)]
#[non_exhaustive]
pub enum InstanceError {
    /// The app id is no name like `org.example.Notes`, or it is too long for the
    /// address of a socket.
    InvalidAppId,
    /// The person has no directory of their own for running programs, or others can
    /// reach into it.
    UnsafeDirectory,
    /// The lock, the socket or the thread that listens failed, or the arguments are
    /// longer than a mebibyte.
    Io(io::Error),
    /// Another process is the only one, but did not listen within two seconds.
    NoPrimary,
    /// The arguments are on their way, but the app that runs did not confirm them
    /// within a second. It may still take them later.
    Unacknowledged,
}

impl fmt::Display for InstanceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstanceError::InvalidAppId => {
                formatter.write_str("the app id is no reverse domain name, or it is too long")
            }
            InstanceError::UnsafeDirectory => {
                formatter.write_str("the person has no private directory for running programs")
            }
            InstanceError::Io(error) => {
                write!(
                    formatter,
                    "the running app could not be looked for: {error}"
                )
            }
            InstanceError::NoPrimary => formatter.write_str("the running app does not listen"),
            InstanceError::Unacknowledged => {
                formatter.write_str("the running app did not confirm the arguments in time")
            }
        }
    }
}

impl std::error::Error for InstanceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            InstanceError::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for InstanceError {
    fn from(error: io::Error) -> InstanceError {
        InstanceError::Io(error)
    }
}

/// Returns whether `id` has at least two parts of letters, digits, `-` and `_` with
/// a dot between them, so it names a file on every system.
fn is_app_id(id: &str) -> bool {
    let is_part = |part: &str| {
        let mut letters = part.bytes();
        !part.is_empty()
            && letters.all(|one| one.is_ascii_alphanumeric() || matches!(one, b'-' | b'_'))
    };
    id.contains('.') && id.split('.').all(is_part)
}

/// What makes a process the only one.
struct Seat<P: Place> {
    _server: Server<P>,
    /// The system gives the lock to the next process once this closes, which is
    /// after the server took its socket away.
    _lock: File,
}

/// What the election made of the process.
enum Role {
    Primary(File),
    Forwarded,
}

/// Takes the lock of `app_id` in `directory`, or sends `start` to the process that has
/// it and listens at `place`.
///
/// Only the lock decides. A process that finds nobody listening tries it again, because
/// the one that had it may be gone, until it has sent a byte. From then on it never
/// sends again, so that no start arrives twice.
fn elect<P: Place>(
    directory: &Path,
    app_id: &str,
    place: &P,
    start: &Activation,
) -> Result<Role, InstanceError> {
    let lock = open_private(&directory.join(format!("{app_id}.lock")))?;
    let until = Instant::now() + LOOKING;
    let [mut pause, longest] = PAUSES;
    let mut message = None;
    loop {
        if takes(&lock)? {
            return Ok(Role::Primary(lock));
        }
        if message.is_none() {
            let mut start = start.clone();
            start.token = token();
            message = Some(message::encode(&start)?);
        }
        if let Some(message) = &message
            && let Some(stream) = place.connect(until)?
            && send(stream, message)?
        {
            return Ok(Role::Forwarded);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(InstanceError::NoPrimary);
        }
        thread::sleep(pause.min(left));
        pause = (pause * 2).min(longest);
    }
}

/// Returns whether `lock` is free and this process has it now. An error says nothing
/// about another process.
fn takes(lock: &File) -> io::Result<bool> {
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Sends `message` and waits until the app that runs has it. Returns `false` when the
/// other side was gone before it got a byte.
fn send(mut stream: impl Stream, message: &[u8]) -> Result<bool, InstanceError> {
    let until = Instant::now() + PATIENCE;
    let mut sent = 0;
    while sent < message.len() {
        let written = limit(until).and_then(|left| {
            stream.limit_writes(left)?;
            stream.write(&message[sent..])
        });
        match written {
            Ok(0) | Err(_) if sent == 0 => return Ok(false),
            Ok(written) if written > 0 => sent += written,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            _ => return Err(InstanceError::Unacknowledged),
        }
    }
    let mut answer = [0];
    match read_by(&mut stream, &mut answer, Instant::now() + PATIENCE) {
        Ok(()) if answer == [TAKEN] => Ok(true),
        _ => Err(InstanceError::Unacknowledged),
    }
}

/// Returns what lets a window come to the front, if the program that started this one
/// passed it on.
fn token() -> Option<String> {
    ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|token| !token.is_empty() && token.len() <= message::MAX_TOKEN)
}

/// Opens the file at `path`, and creates it for the person alone.
fn open_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Returns how long is left before `until`, or an error once nothing is.
fn limit(until: Instant) -> io::Result<Duration> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(ErrorKind::TimedOut.into());
    }
    Ok(left)
}

/// Fills `buffer` from `stream`, whose bytes all have to be there before `until`.
fn read_by(stream: &mut impl Stream, buffer: &mut [u8], until: Instant) -> io::Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        stream.limit_reads(limit(until)?)?;
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(read) => filled += read,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// A connection between two processes of an app.
trait Stream: Read + Write + Send + 'static {
    /// Lets each read wait for `time` at the most, which is not zero.
    fn limit_reads(&self, time: Duration) -> io::Result<()>;

    /// Lets each write wait for `time` at the most, which is not zero.
    fn limit_writes(&self, time: Duration) -> io::Result<()>;
}

/// Where the processes of an app meet.
trait Place: Send + Sync + 'static {
    type Stream: Stream;
    type Listener: Send + 'static;

    /// Listens here, in the place of whoever did before. Only the process with the lock
    /// may do that.
    fn listen(&mut self) -> io::Result<Self::Listener>;

    /// Waits for the next process.
    fn accept(listener: &Self::Listener) -> io::Result<Self::Stream>;

    /// Makes sure, before `until`, that `stream` comes from the same person.
    fn check(&self, stream: &mut Self::Stream, until: Instant) -> io::Result<()>;

    /// Connects to whoever listens here, before `until`. Returns `None` when nobody
    /// does yet.
    fn connect(&self, until: Instant) -> io::Result<Option<Self::Stream>>;

    /// Ends the wait of the listener, and returns whether that worked.
    fn wake(&self) -> bool;

    /// Takes away what [`listen`](Self::listen) left in the directory.
    fn clear(&self);
}

/// The thread that hears later starts, and its handlers.
struct Server<P: Place> {
    place: Arc<P>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl<P: Place> Server<P> {
    fn start(mut place: P, inbox: Arc<Inbox>) -> io::Result<Server<P>> {
        let listener = place.listen()?;
        let place = Arc::new(place);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (place, stop) = (Arc::clone(&place), Arc::clone(&stop));
            thread::Builder::new()
                .name("smudge-instance".into())
                .spawn(move || listen::<P>(&listener, &place, &stop, &inbox))
        };
        match thread {
            Ok(thread) => Ok(Server {
                place,
                stop,
                thread: Some(thread),
            }),
            Err(error) => {
                place.clear();
                Err(error)
            }
        }
    }
}

impl<P: Place> Drop for Server<P> {
    /// Ends the thread while its listener still takes the connection that wakes it. A
    /// thread that cannot be woken, because somebody took the socket away, ends with
    /// the process.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.place.wake()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
        self.place.clear();
    }
}

/// Hears each process that connects to `listener` on a thread of its own.
fn listen<P: Place>(listener: &P::Listener, place: &Arc<P>, stop: &AtomicBool, inbox: &Arc<Inbox>) {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let stream = P::accept(listener);
        if stop.load(Ordering::Acquire) {
            return;
        }
        let Ok(mut stream) = stream else {
            thread::sleep(PAUSES[1]);
            continue;
        };
        let Some(turn) = Turn::take(&open) else {
            continue;
        };
        let (place, inbox) = (Arc::clone(place), Arc::clone(inbox));
        let _ = thread::Builder::new()
            .name("smudge-activation".into())
            .spawn(move || {
                let _turn = turn;
                let _ = hear(&mut stream, &*place, &inbox);
            });
    }
}

/// One of the few connections that can be open at the same time.
struct Turn(Arc<AtomicUsize>);

impl Turn {
    fn take(open: &Arc<AtomicUsize>) -> Option<Turn> {
        let before = open.fetch_add(1, Ordering::AcqRel);
        let turn = Turn(Arc::clone(open));
        (before < MAX_OPEN).then_some(turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Takes one message from `stream`, and confirms it once the app has it.
fn hear<P: Place>(stream: &mut P::Stream, place: &P, inbox: &Inbox) -> io::Result<()> {
    let until = Instant::now() + PATIENCE;
    place.check(stream, until)?;
    let mut length = [0; 4];
    read_by(stream, &mut length, until)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > message::MAX_LENGTH {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length];
    read_by(stream, &mut body, until)?;
    let start = message::decode(&body).ok_or(ErrorKind::InvalidData)?;
    if inbox.hand_over(start) {
        stream.limit_writes(PATIENCE)?;
        stream.write_all(&[TAKEN])?;
    }
    Ok(())
}

/// A start on its way to the app, and what to tell once the app has it.
type Letter = (Activation, Option<SyncSender<()>>);

/// Brings the starts to the thread of the app.
#[derive(Default)]
struct Inbox(Mutex<Way>);

/// How a start reaches the app.
enum Way {
    /// The app does not run yet.
    Waits(VecDeque<Letter>),
    /// Through its event loop, also when that has ended and drops what comes.
    Runs(Waker),
}

impl Default for Way {
    fn default() -> Way {
        Way::Waits(VecDeque::new())
    }
}

impl Inbox {
    /// Sends `start` to the app, or keeps it until the app runs. Drops it when too many
    /// wait.
    fn keep(&self, start: Activation, answer: Option<SyncSender<()>>) {
        match &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            Way::Runs(waker) => waker.post(PlatformEvent::Activation(start, answer)),
            Way::Waits(letters) if letters.len() < MAX_WAITING => {
                letters.push_back((start, answer));
            }
            Way::Waits(_) => {}
        }
    }

    /// Does what [`keep`](Self::keep) does, and returns whether the app has `start`
    /// within a second.
    fn hand_over(&self, start: Activation) -> bool {
        let (answer, taken) = sync_channel(1);
        self.keep(start, Some(answer));
        taken.recv_timeout(PATIENCE).is_ok()
    }

    /// Sends what waits and all that follows through `waker`.
    fn run_on(&self, waker: &Waker) {
        let mut way = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Way::Waits(letters) = std::mem::replace(&mut *way, Way::Runs(waker.clone())) {
            for (start, answer) in letters {
                waker.post(PlatformEvent::Activation(start, answer));
            }
        }
    }
}

thread_local! {
    /// Where the app that this thread runs gets its starts from.
    static INBOX: RefCell<Weak<Inbox>> = const { RefCell::new(Weak::new()) };
}

/// Sends the starts of the app that this thread runs through `waker`, if it is the
/// only process of its app.
pub(crate) fn follow(waker: &Waker) {
    if let Some(inbox) = INBOX.with_borrow(Weak::upgrade) {
        inbox.run_on(waker);
    }
}

/// Returns the absolute directory that the environment names in `variable`.
#[cfg(not(target_os = "macos"))]
fn named_directory(variable: &str) -> Result<PathBuf, InstanceError> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or(InstanceError::UnsafeDirectory)
}

#[cfg(test)]
#[path = "instance_tests.rs"]
mod tests;
