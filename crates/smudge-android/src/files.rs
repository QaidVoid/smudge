//! Saving a file where the person chooses, sharing one with another app, and
//! opening one that the person picks.
//!
//! `smudge::files` holds the same functions for every system.
//!
//! What goes out is first copied into a private folder of the app, on a thread
//! of its own. Java brings it from there to its place, also when Android has
//! ended the process of the app while the person was choosing that place.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use smudge_core::channel::channel;
use smudge_core::reactive::{Owner, WeakOwner, provide_context};
use smudge_platform::files::{Content, Export, FileError, OpenResult, SaveResult, plain_name};

use crate::bridge::{Bridge, Reply, bridge};

/// What an event of Java tells. The name of an opened file follows the first.
const DONE: u8 = 1;
const CANCELLED: u8 = 2;
const BUSY: u8 = 3;
const TOO_LARGE: u8 = 4;
const UNREADABLE: u8 = 5;
const UNWRITTEN: u8 = 6;
const PART_LEFT: u8 = 7;

/// The smallest number of a request. Android gives it back with the answer, so
/// it stays away from the small numbers that other Java code picks.
const FIRST: i32 = 1 << 30;

/// The longest text in bytes. Android puts it twice into the message that opens
/// the chooser, at two bytes for each character, and drops one that is too
/// long, sometimes without a word.
const LONGEST_TEXT: usize = 64 * 1024;

/// Whether this system saves, shares and opens files through this module, which
/// is true here.
pub fn supported() -> bool {
    true
}

/// Has the person choose a place for `export` in the system's own screen, and
/// calls `on_result` once.
///
/// `on_result` runs later in the scope that asked, and goes away with it. The
/// file is saved even then, and also when Android ends the app while the screen
/// is open or the file is written. The next start of the app goes on with it. When
/// that is more than a day later, it only finishes what was being written.
///
/// - The content is copied to a private folder first, so the app can change or
///   delete its own file as soon as the screen appears. The copy goes away when
///   the file is saved, cancelled or failed.
/// - Nothing is written on the UI thread.
/// - The person can choose a file that exists and replace it.
/// - A file that could not be written to its end stays, because nothing tells for
///   certain whether the person had it before. [`FileError::Unwritten`] says so.
/// - A request while another one waits for the person fails with
///   [`FileError::Busy`], and so does a second save to a file that is still being
///   written.
/// - The answer can take as long as the app that holds the place does, for
///   example without a connection. Let no page wait for it.
///
/// While no app runs, `on_result` gets [`FileError::Unavailable`] at once.
pub fn save(export: Export, on_result: impl FnOnce(SaveResult) + 'static) {
    ask(export, "save", move |answer| {
        on_result(match answer {
            Answer::Done(_) => SaveResult::Saved,
            Answer::Cancelled => SaveResult::Cancelled,
            Answer::Failed(error) => SaveResult::Failed(error),
        });
    });
}

/// Has the person choose an app that gets `export`, and calls `on_error` when
/// that does not work.
///
/// Android does not say whether the person chose an app, so nothing is called
/// when all goes well. `on_error` runs later in the scope that asked, and goes
/// away with it.
///
/// The other app reads a copy, and nothing else of this app. Android lets it do
/// so until its screen is closed. The copy is private to the two, can be read
/// for a day, and is deleted when this app starts after that. What the other app
/// has read is its own, and nobody can take it back.
///
/// When no app takes the type, Android's own screen tells the person, and nothing
/// is called. An app that has gone to the background before the copy is made gets
/// [`FileError::Unavailable`], because Android opens no screen for it. The request
/// is over once the screen opens, so another one can follow while it is there.
///
/// While no app runs, `on_error` gets [`FileError::Unavailable`] at once.
pub fn share(export: Export, on_error: impl FnOnce(FileError) + 'static) {
    ask(export, "share", move |answer| match answer {
        Answer::Done(_) => {}
        Answer::Cancelled => on_error(FileError::Unavailable),
        Answer::Failed(error) => on_error(error),
    });
}

/// Has the person choose an app that gets `text`, and calls `on_error` when that
/// does not work, such as with [`FileError::TooLarge`] for more than 64 KiB. A
/// longer text goes out as a file, with [`share`]. The request is over once
/// Android's screen opens, as with that function.
///
/// `on_error` runs later in the scope that asked, and goes away with it. While
/// no app runs, it gets [`FileError::Unavailable`] at once.
pub fn share_text(text: impl Into<String>, on_error: impl FnOnce(FileError) + 'static) {
    let Some((files, owner)) = Files::here() else {
        return on_error(FileError::Unavailable);
    };
    let text = text.into();
    let number = files.add(&owner, move |answer| match answer {
        Answer::Done(_) => {}
        Answer::Cancelled => on_error(FileError::Unavailable),
        Answer::Failed(error) => on_error(error),
    });
    if text.len() > LONGEST_TEXT {
        return files.refuse(number, FileError::TooLarge);
    }
    files.request("share_text", number, text.as_bytes(), None);
}

/// Has the person pick a file in the system's own screen, copies it to `into`,
/// and calls `on_result` once.
///
/// `types` are the types that can be picked, such as `text/csv` or `image/*`,
/// and an empty list means all. `into` is a path in the app's own storage, whose
/// folder exists. A path that is no UTF-8 or has a zero character fails with
/// [`FileError::Unwritten`] before the screen opens. `on_result` runs later in the
/// scope that asked, and goes away with it.
///
/// - `into` appears once the copy is whole. What was there before is replaced,
///   and stays as it is when the request is cancelled or fails. Until then the
///   copy is beside it, in a file whose name begins with `.smudge-`.
/// - A file of more than `max_bytes` fails with [`FileError::TooLarge`]. The
///   bytes are counted, whatever the file says of itself.
/// - Nothing is read on the UI thread.
/// - The app cannot read the original again later.
/// - A request while another one waits for the person fails with
///   [`FileError::Busy`].
/// - The answer can take as long as the app that holds the file does, for example
///   without a connection. Let no page wait for it.
///
/// When Android ends the app while the screen is open, the answer is dropped,
/// because the app that waited for it is gone.
///
/// While no app runs, `on_result` gets [`FileError::Unavailable`] at once.
pub fn open(
    types: &[&str],
    into: impl Into<PathBuf>,
    max_bytes: u64,
    on_result: impl FnOnce(OpenResult) + 'static,
) {
    let Some((files, owner)) = Files::here() else {
        return on_result(OpenResult::Failed(FileError::Unavailable));
    };
    let number = files.add(&owner, move |answer| {
        on_result(match answer {
            Answer::Done(name) => OpenResult::Opened {
                name: plain_name(&name),
            },
            Answer::Cancelled => OpenResult::Cancelled,
            Answer::Failed(error) => OpenResult::Failed(error),
        });
    });
    let into = into.into().into_os_string().into_string();
    let Some(into) = into.ok().filter(|into| !into.contains('\0')) else {
        return files.refuse(number, FileError::Unwritten { part_left: false });
    };
    let most = i64::try_from(max_bytes).unwrap_or(i64::MAX);
    let types: Vec<String> = types.iter().map(|kind| one_line(kind)).collect();
    let mut message = most.to_be_bytes().to_vec();
    message.extend(types.join("\t").as_bytes());
    message.push(b'\n');
    message.extend(into.as_bytes());
    files.begin(number, move |files, _| {
        files.request("open", number, &message, None);
    });
}

/// Copies `export` to the app's private folder and has Java do `method` with it.
fn ask(export: Export, method: &'static str, done: impl FnOnce(Answer) + 'static) {
    let Some((files, owner)) = Files::here() else {
        return done(Answer::Failed(FileError::Unavailable));
    };
    let number = files.add(&owner, done);
    files.begin(number, move |files, folder| {
        let (name, mime, content) = export.into_parts();
        let message = format!("{}\n{name}", one_line(&mime));
        let next = Rc::downgrade(files);
        let path = folder.join(format!("out-{number}"));
        let copied = channel(move |copied: Result<Outgoing, FileError>| {
            let Some(files) = next.upgrade() else {
                return;
            };
            match copied {
                Ok(copy) => {
                    let place = copy.hand_over();
                    files.request(method, number, message.as_bytes(), place);
                }
                Err(error) => files.give_up(number, error),
            }
        });
        thread::spawn(move || {
            let _ = copied.send(copy(&content, &path));
        });
    });
}

/// A copy that Java does not have yet. It is deleted when nobody hands it over,
/// because the app has ended. A copy that cannot be deleted goes at the next
/// start of the app.
struct Outgoing(Option<PathBuf>);

impl Outgoing {
    /// Leaves the file to Java, and returns its place.
    fn hand_over(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Writes `content` to a new file at `path`, which only the app can read. On an
/// error this makes no file there. A pipe is no content, because opening one can
/// take forever.
fn copy(content: &Content, path: &Path) -> Result<Outgoing, FileError> {
    let mut source = match content {
        Content::File(from) if from.is_file() => {
            Some(File::open(from).map_err(|_| FileError::Unreadable)?)
        }
        Content::File(_) => return Err(FileError::Unreadable),
        Content::Bytes(_) => None,
    };
    let unwritten = |_| FileError::Unwritten { part_left: false };
    let mut options = OpenOptions::new();
    let made = options.write(true).create_new(true).mode(0o600).open(path);
    let mut file = made.map_err(unwritten)?;
    let copy = Outgoing(Some(path.to_path_buf()));
    match (content, &mut source) {
        (Content::Bytes(bytes), _) => file.write_all(bytes),
        (_, Some(source)) => io::copy(source, &mut file).map(drop),
        _ => Ok(()),
    }
    .and_then(|()| file.sync_all())
    .map_err(unwritten)?;
    Ok(copy)
}

/// Returns `text` without control characters, which separate the parts of a
/// message.
fn one_line(text: &str) -> String {
    text.chars().filter(|letter| !letter.is_control()).collect()
}

/// What became of a request.
enum Answer {
    /// It worked. An opened file has a name.
    Done(String),
    Cancelled,
    Failed(FileError),
}

/// A request that has no answer yet.
struct Ask {
    number: i32,
    owner: WeakOwner,
    done: Box<dyn FnOnce(Answer)>,
    /// Lets go of the request when the scope that asked ends.
    _scope: Owner,
}

/// The requests of the app that runs, which its root scope owns.
struct Files {
    bridge: Bridge,
    root: WeakOwner,
    asks: RefCell<Vec<Ask>>,
    /// The number of the last request. It starts anywhere, because Android can
    /// give an answer to a process that did not make the request.
    last: Cell<i32>,
}

impl Files {
    /// Returns those of the current app and the scope that asks.
    fn here() -> Option<(Rc<Files>, Owner)> {
        let (owner, root) = Owner::app_scope()?;
        if let Some(files) = root.local_context::<Rc<Files>>() {
            return Some((files, owner));
        }
        let files = root.with(|| {
            let anywhere = RandomState::new().build_hasher().finish();
            let files = Rc::new(Files {
                bridge: bridge("dev.smudge.FileRequests"),
                root: root.downgrade(),
                asks: RefCell::default(),
                last: Cell::new(FIRST | (anywhere >> 34) as i32),
            });
            provide_context(Rc::clone(&files));
            let heard = Rc::downgrade(&files);
            files.bridge.on_event(move |event| {
                if let Some(files) = heard.upgrade() {
                    files.hear(event);
                }
            });
            files
        });
        Some((files, owner))
    }

    /// Notes a request and returns its number.
    fn add(self: &Rc<Self>, owner: &Owner, done: impl FnOnce(Answer) + 'static) -> i32 {
        let number = self.last.get().checked_add(1).unwrap_or(FIRST);
        self.last.set(number);
        let scope = owner.child();
        let files = Rc::downgrade(self);
        scope.with(|| {
            Owner::on_cleanup(move || drop(files.upgrade().and_then(|files| files.take(number))));
        });
        self.asks.borrow_mut().push(Ask {
            number,
            owner: owner.downgrade(),
            done: Box::new(done),
            _scope: scope,
        });
        number
    }

    /// Takes the request with this number out, unless it has had its answer.
    fn take(&self, number: i32) -> Option<Ask> {
        let mut asks = self.asks.borrow_mut();
        let place = asks.iter().position(|ask| ask.number == number)?;
        Some(asks.remove(place))
    }

    /// Calls Java from the root scope, because a request goes on when the scope
    /// that made it is gone.
    fn call(
        self: &Rc<Self>,
        method: &str,
        number: i32,
        message: &[u8],
        on_reply: impl FnOnce(&Rc<Files>, Reply) + 'static,
    ) {
        let message = [&number.to_be_bytes(), message].concat();
        let weak = Rc::downgrade(self);
        self.root.with(|| {
            self.bridge.call(method, &message, move |reply| {
                if let Some(files) = weak.upgrade() {
                    on_reply(&files, reply);
                }
            });
        });
    }

    /// Has Java hold a place for a request that waits for the person, and goes
    /// on with the folder for copies.
    fn begin(self: &Rc<Self>, number: i32, next: impl FnOnce(&Rc<Files>, &Path) + 'static) {
        self.call("begin", number, &[], move |files, reply| match reply {
            Reply::Ok(folder) if folder.is_empty() => {
                files.finish(number, Answer::Failed(FileError::Busy));
            }
            Reply::Ok(folder) => next(files, Path::new(&OsString::from_vec(folder))),
            Reply::Cancelled => files.finish(number, Answer::Cancelled),
            Reply::Failed(_) => files.give_up(number, FileError::Unavailable),
        });
    }

    /// Has Java carry out a request, whose answer is an event. Its copy goes when
    /// Java does not take the request.
    fn request(self: &Rc<Self>, method: &str, number: i32, message: &[u8], copy: Option<PathBuf>) {
        self.call(method, number, message, move |files, reply| {
            if matches!(reply, Reply::Ok(_)) {
                return;
            }
            drop(Outgoing(copy));
            if reply == Reply::Cancelled {
                files.call("drop", number, &[], |_, _| {});
                files.finish(number, Answer::Cancelled);
            } else {
                files.give_up(number, FileError::Unavailable);
            }
        });
    }

    /// Answers later that a request cannot be made.
    fn refuse(self: &Rc<Self>, number: i32, error: FileError) {
        self.call("drop", number, &[], move |files, _| {
            files.finish(number, Answer::Failed(error));
        });
    }

    /// Ends a request that Java still has a place for.
    fn give_up(self: &Rc<Self>, number: i32, error: FileError) {
        self.call("drop", number, &[], |_, _| {});
        self.finish(number, Answer::Failed(error));
    }

    fn hear(&self, event: &[u8]) {
        let Some((&[a, b, c, d, kind], name)) = event.split_first_chunk() else {
            return;
        };
        let answer = match kind {
            DONE => Answer::Done(String::from_utf8_lossy(name).into_owned()),
            CANCELLED => Answer::Cancelled,
            BUSY => Answer::Failed(FileError::Busy),
            TOO_LARGE => Answer::Failed(FileError::TooLarge),
            UNREADABLE => Answer::Failed(FileError::Unreadable),
            UNWRITTEN | PART_LEFT => Answer::Failed(FileError::Unwritten {
                part_left: kind == PART_LEFT,
            }),
            _ => return,
        };
        self.finish(i32::from_be_bytes([a, b, c, d]), answer);
    }

    /// Answers the request with this number, unless it has its answer.
    fn finish(&self, number: i32, answer: Answer) {
        if let Some(Ask {
            owner,
            done,
            _scope,
            ..
        }) = self.take(number)
        {
            owner.with(|| done(answer));
        }
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
