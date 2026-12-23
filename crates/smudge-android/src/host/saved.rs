//! The state of the app while Android has ended its process.
//!
//! `SavedState.java` gives Android a record in the bundle of the activity, and
//! gets it back when the person returns. Android limits what all bundles hold
//! together, so a large record goes into a file that belongs to the task, and
//! an empty one stands for it in the bundle.
//!
//! Android never tells whether it kept a bundle, so an older one can come back
//! at any time, and more than once. For that the file always holds one whole
//! record, and it stays after it was read. Once there is a file, a small record
//! goes there as well, so that an older bundle finds the newest state, and no
//! text stays on the disk that the person has removed since.
//!
//! The file goes away when the activity finishes. A task that the person
//! removes while the process is dead tells nobody. Its file has the number of
//! the task in its name, and goes away at the next start, because Android no
//! longer knows that task. Where that says nothing, a file goes away after
//! [`KEPT_FOR`].

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use smudge_core::app::App;
use smudge_core::restore::without_elements;

use super::Host;

/// The size in bytes of the largest record that goes into the bundle.
const MOST_IN_BUNDLE: usize = 64 * 1024;

/// How long the file of a task stays that nobody returns to.
const KEPT_FOR: Duration = Duration::from_hours(7 * 24);

/// What the next app starts from.
pub(super) struct Restored {
    record: RefCell<Option<Vec<u8>>>,
    log: fn(&str),
}

impl Restored {
    /// Has no record. `log` takes the reason why one is not restored.
    pub(super) fn new(log: fn(&str)) -> Restored {
        Restored {
            record: RefCell::default(),
            log,
        }
    }

    /// Gives the record to `app`, which has built nothing yet.
    pub(super) fn give(&self, app: &mut App) {
        if let Some(record) = self.record.take()
            && let Err(error) = app.restore_state(&record)
        {
            let size = record.len();
            (self.log)(&format!(
                "the saved state of {size} bytes was not restored: {error}"
            ));
        }
    }
}

impl Host {
    /// Takes the `record` from the bundle of an activity, before its first
    /// view, and returns whether the activity goes on with the state of
    /// `task`. A name that no activity gives itself is not from a bundle of
    /// this app, and then the activity starts afresh.
    ///
    /// An empty record stands for the file of the task in `folder`. An app that
    /// still runs has its state and needs no record. `tasks` begins with the
    /// number of the task of the activity, and then has the tasks that Android
    /// knows.
    pub(crate) fn restore(
        &mut self,
        folder: &Path,
        task: &str,
        record: Option<Vec<u8>>,
        tasks: &[i32],
        now: SystemTime,
    ) -> bool {
        let goes_on = number_of(task).is_some();
        remove_old(folder, task, tasks, now);
        let record = record
            .filter(|_| goes_on && self.app.is_none())
            .and_then(|record| {
                if !record.is_empty() {
                    return Some(record);
                }
                fs::read(folder.join(task))
                    .inspect_err(|error| {
                        (self.log)(&format!("the saved state cannot be read: {error}"));
                    })
                    .ok()
            });
        self.canvas.restored.record.replace(record);
        goes_on
    }

    /// Returns what goes into the bundle of the activity with `view`: a record,
    /// an empty one for the record that `file` has now, or nothing when the app
    /// keeps nothing.
    ///
    /// Android saves each window of the app. State that waits for its element
    /// comes nearer to being dropped only with the window that shows the app.
    pub(crate) fn save(&mut self, view: i32, file: &Path) -> Option<Vec<u8>> {
        let counts = self.shows(view);
        let record = (self.app.as_mut()).and_then(|app| app.app().save_state(counts, self.log));
        let Some(record) = record else {
            forget(file);
            return None;
        };
        let fits = record.len() <= MOST_IN_BUNDLE;
        if fits && !file.exists() {
            return Some(record);
        }
        let Err(error) = write(file, &record) else {
            return Some(Vec::new());
        };
        let size = record.len();
        (self.log)(&format!(
            "the state of {size} bytes could not be saved in a file: {error}"
        ));
        if fits {
            forget(file);
            return Some(record);
        }
        without_elements(&record).filter(|record| record.len() <= MOST_IN_BUNDLE)
    }
}

/// Removes the `file` of an activity that finished, which Android never
/// restores.
pub(crate) fn forget(file: &Path) {
    let _ = fs::remove_file(file);
    let _ = fs::remove_file(unfinished(file));
}

/// Returns where the next record of `file` is written.
fn unfinished(file: &Path) -> PathBuf {
    file.with_extension("new")
}

/// Replaces `file` in one step, so that a process that ends meanwhile leaves the
/// record from before. Nothing waits for the disk, because Android drops the
/// bundles itself when the phone starts anew.
fn write(file: &Path, record: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = unfinished(file);
    fs::write(&new, record)
        .and_then(|()| fs::rename(&new, file))
        .inspect_err(|_| {
            let _ = fs::remove_file(&new);
        })
}

/// Returns the number of the task in the name that an activity gave itself: a
/// random identifier as `java.util.UUID` writes it, a hyphen and the number.
fn number_of(name: &str) -> Option<i32> {
    let (random, number) = name.split_at_checked(36)?;
    let is_random = random.bytes().enumerate().all(|(at, byte)| match at {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
    });
    let digits = number.strip_prefix('-')?;
    let number = digits.parse::<i32>().ok()?;
    (is_random && number.to_string() == digits).then_some(number)
}

/// Removes from `folder` what tasks other than `task` have left: that of tasks
/// that Android no longer knows, and that from long ago. A list of `tasks`
/// without the task that it begins with is not complete and says nothing.
fn remove_old(folder: &Path, task: &str, tasks: &[i32], now: SystemTime) {
    let known = tasks
        .split_first()
        .and_then(|(own, known)| known.contains(own).then_some(known));
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = path.file_stem().and_then(|name| name.to_str());
        let Some((name, number)) = name.and_then(|name| Some((name, number_of(name)?))) else {
            continue;
        };
        let written = entry.metadata().and_then(|data| data.modified());
        let is_old = written
            .is_ok_and(|written| now.duration_since(written).is_ok_and(|age| age > KEPT_FOR));
        let is_gone = known.is_some_and(|known| !known.contains(&number));
        if name != task && (is_old || is_gone) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
#[path = "saved_tests.rs"]
mod tests;
