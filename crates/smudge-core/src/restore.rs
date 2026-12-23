//! What an app keeps when the system ends it in the background.
//!
//! A system such as Android takes the memory of an app that nobody sees by
//! ending its process, and starts it anew when the person comes back. The app
//! then opens as it was left: its windowing layer asks for a record with
//! [`App::save_state`] before the app can end, and hands it to
//! [`App::restore_state`] before the first build.
//!
//! A record holds the bytes of [`on_save_state`] and what each element with a
//! restore key kept. Text fields and scroll views take a key through a
//! builder, and a widget of your own keeps its state with [`keep`].
//!
//! On the desktop and on the web nothing ends an app that way, so there no
//! windowing layer asks for a record.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::{Rc, Weak};

use crate::app::App;
use crate::reactive::Owner;
use crate::reactive::runtime::{self, ContextGuard, OwnerData};
use crate::window::WindowBook;

/// The version of the records this module writes and reads.
const VERSION: u16 = 1;

/// The length of what stands before the content of a record: the version and
/// the hash of the content.
const HEADER: usize = size_of::<u16>() + size_of::<u64>();

/// At which save state is dropped that no element has claimed.
const WAITS: u8 = 2;

/// Runs `handler` when the system may end the app in the background, and
/// keeps the bytes it returns until the app starts again. [`restored_state`]
/// returns them then.
///
/// The bytes are the app's own format. Begin them with a version, because an
/// update of the app can come between the save and the restore. Return little
/// and return fast, because the system waits. The bytes leave the process, so
/// leave passwords and other secrets out.
///
/// The handler lives as long as the scope that calls this. The newest one
/// runs, so a page or a dialog can have its own, and the one from before is
/// back when that goes. With no live application it is dropped.
///
/// Android asks when the app leaves the screen. Elsewhere this does nothing,
/// and the handler never runs.
///
/// ```
/// use smudge_core::app::{on_save_state, restored_state};
/// use smudge_core::reactive::{RwSignal, prelude::*};
///
/// let page = restored_state().and_then(|bytes| bytes.first().copied());
/// let page = RwSignal::new(page.unwrap_or(0));
/// let open = page.clone();
/// on_save_state(move || vec![open.get()]);
/// ```
pub fn on_save_state(handler: impl Fn() -> Vec<u8> + 'static) {
    let (Some(book), Some(owner)) = (crate::window::running_book(), runtime::current_owner())
    else {
        return;
    };
    let id = runtime::next_gesture();
    let handler = Handler {
        id,
        owner: Rc::downgrade(&owner),
        run: Rc::new(crate::hot::wrap(handler)),
    };
    book.borrow_mut().restore.handlers.push(handler);
    let book = Rc::downgrade(&book);
    Owner::on_cleanup(move || {
        let removed = book.upgrade().and_then(|book| {
            let handlers = &mut book.borrow_mut().restore.handlers;
            let at = handlers.iter().position(|handler| handler.id == id)?;
            Some(handlers.remove(at))
        });
        drop(removed);
    });
}

/// Returns the bytes of [`on_save_state`] when the system ended the app and
/// the person came back to it.
///
/// They are there from the first build on, and are given out once, so keep
/// what is needed later. This is `None` in every other
/// start, also after the person ended the app, and when the record is damaged
/// or from a version of Smudge that kept it differently.
///
/// Android restores apps. Elsewhere this does nothing and returns `None`.
pub fn restored_state() -> Option<Vec<u8>> {
    crate::window::running_book().and_then(|book| book.borrow_mut().restore.restored.take())
}

/// Keeps what `save` returns under `key` when the system may end the app, for
/// as long as the scope that calls this lives. Returns what was kept under
/// `key` before the app started again.
///
/// This is for a widget that has state of its own, such as how far it has
/// been scrolled. A key names the thing that the state belongs to, so it is
/// different for each note or page that the same widget shows. Of two with
/// the same key, only the state of the first is kept.
///
/// State whose widget is not there yet waits for it, also when the app is
/// saved again, and is dropped at the second save. It is given out once.
/// `save` returns `None` when there is nothing to keep, which it has to do
/// for a secret.
///
/// With no live application this does nothing and returns `None`.
///
/// ```
/// use std::cell::Cell;
/// use std::rc::Rc;
/// use smudge_core::restore;
///
/// let volume = Rc::new(Cell::new(50));
/// let kept = Rc::clone(&volume);
/// if let Some([level]) = restore::keep("volume", move || Some(vec![kept.get()])).as_deref() {
///     volume.set(*level);
/// }
/// ```
pub fn keep(
    key: impl Into<String>,
    save: impl Fn() -> Option<Vec<u8>> + 'static,
) -> Option<Vec<u8>> {
    Keeper::default().keep(key, save)
}

/// Returns whether something came back under `key` after the system ended the
/// app: state that still waits for its element, or that an element took which
/// is still there.
///
/// An app that loads a text after the build asks this before it writes the
/// text into the signal of a field. What the field got back is newer, because
/// it is what the person saw last.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::restore;
///
/// fn loaded(id: u32, text: String, draft: &RwSignal<String>) {
///     if !restore::came_back(&format!("note-{id}")) {
///         draft.set(text);
///     }
/// }
/// ```
pub fn came_back(key: &str) -> bool {
    crate::window::running_book().is_some_and(|book| {
        let restore = &book.borrow().restore;
        let waits = restore.waiting.iter().any(|state| state.key == key);
        waits
            || restore
                .kept
                .iter()
                .any(|kept| kept.came_back && kept.key == key)
    })
}

/// What an element keeps under its key, of which it has one at a time.
///
/// [`keep`] is enough for a widget that takes its key once. A builder can be
/// called twice, and then the second key takes the place of the first.
#[derive(Default)]
pub struct Keeper {
    /// The number of the key it has now.
    now: Cell<Option<u64>>,
}

impl Keeper {
    /// Does what [`keep`] does, after it gave up the key from before. What
    /// came back under that one waits again for another element.
    pub fn keep(
        &self,
        key: impl Into<String>,
        save: impl Fn() -> Option<Vec<u8>> + 'static,
    ) -> Option<Vec<u8>> {
        let (book, owner) = (crate::window::running_book()?, runtime::current_owner()?);
        if let Some(before) = self.now.take().and_then(|id| remove(&book, id))
            && before.came_back
            && let Some(state) = before.state()
        {
            book.borrow_mut().restore.waiting.push(Waiting {
                key: before.key,
                saves: 0,
                state,
            });
        }
        let key = key.into();
        let id = runtime::next_gesture();
        self.now.set(Some(id));
        let mut held = book.borrow_mut();
        let waiting = &mut held.restore.waiting;
        let at = waiting.iter().position(|state| state.key == key);
        let state = at.map(|at| waiting.remove(at).state);
        held.restore.kept.push(Kept {
            id,
            key,
            came_back: state.is_some(),
            owner: Rc::downgrade(&owner),
            save: Rc::new(save),
        });
        drop(held);
        let book = Rc::downgrade(&book);
        Owner::on_cleanup(move || {
            drop(book.upgrade().and_then(|book| remove(&book, id)));
        });
        state
    }
}

/// Takes what was kept with this number out of the book.
fn remove(book: &RefCell<WindowBook>, id: u64) -> Option<Kept> {
    let kept = &mut book.borrow_mut().restore.kept;
    let at = kept.iter().position(|kept| kept.id == id)?;
    Some(kept.remove(at))
}

/// What the app keeps, and what it got back.
#[derive(Default)]
pub(crate) struct RestoreBook {
    /// Who returns the bytes of the app, oldest first. The last one is asked.
    handlers: Vec<Handler>,
    /// Who keeps state of its own, oldest first.
    kept: Vec<Kept>,
    /// The bytes of the app from before it ended.
    restored: Option<Vec<u8>>,
    /// The state that no element has claimed yet.
    waiting: Vec<Waiting>,
}

/// What returns the bytes of the app.
struct Handler {
    id: u64,
    /// The scope that added it and that it runs in.
    owner: Weak<OwnerData>,
    run: Rc<dyn Fn() -> Vec<u8>>,
}

/// One that keeps state under a key.
#[derive(Clone)]
struct Kept {
    id: u64,
    key: String,
    /// Whether it got state back that was under the key.
    came_back: bool,
    /// The scope that added it and that it runs in.
    owner: Weak<OwnerData>,
    save: Rc<dyn Fn() -> Option<Vec<u8>>>,
}

impl Kept {
    fn state(&self) -> Option<Vec<u8>> {
        ContextGuard::enter_live(&self.owner).and_then(|_scope| (self.save)())
    }
}

/// State under a key that no element has claimed.
#[derive(Clone)]
struct Waiting {
    key: String,
    /// In how many saves it has waited.
    saves: u8,
    state: Vec<u8>,
}

/// Why a record restores nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RestoreError {
    /// It was written in this other version of the format.
    Version(u16),
    /// It is cut off, or its content is not what was written.
    Damaged,
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RestoreError::Version(version) => {
                write!(f, "it has version {version} and not version {VERSION}")
            }
            RestoreError::Damaged => f.write_str("it is damaged"),
        }
    }
}

impl std::error::Error for RestoreError {}

impl App {
    /// Returns a record of what this surface keeps for the time after the
    /// system has ended the app, or `None` when it keeps nothing.
    ///
    /// The windowing layer calls this when the system may end the app next,
    /// and gives the record to [`App::restore_state`] when it starts again.
    /// This runs the handler of [`on_save_state`] and asks everything with a
    /// restore key, so it takes as long as they do. It passes a line for the
    /// app's log to `warn` for each key that two of them have.
    ///
    /// `counts` says whether the state that waits for its element comes one
    /// step nearer to being dropped. A system that saves the app once for each
    /// of its windows lets one of them count.
    pub fn save_state(&mut self, counts: bool, mut warn: impl FnMut(&str)) -> Option<Vec<u8>> {
        let book = Rc::clone(self.window_book());
        let (handler, kept) = {
            let mut book = book.borrow_mut();
            let restore = &mut book.restore;
            if counts {
                restore.waiting.retain_mut(|state| {
                    state.saves = state.saves.saturating_add(1);
                    state.saves < WAITS
                });
            }
            let handler = restore.handlers.last();
            let handler = handler.map(|handler| (handler.owner.clone(), Rc::clone(&handler.run)));
            (handler, restore.kept.clone())
        };
        let app = handler.and_then(|(owner, run)| {
            let _scope = ContextGuard::enter_live(&owner)?;
            Some(run())
        });
        let mut keys = HashSet::new();
        let mut states = Vec::new();
        for kept in kept {
            let key = &kept.key;
            if !keys.insert(key.clone()) {
                warn(&format!(
                    "two elements have the restore key {key:?}, so only the first is saved"
                ));
                continue;
            }
            states.extend(kept.state().map(|state| Waiting {
                key: kept.key,
                saves: 0,
                state,
            }));
        }
        states.extend(book.borrow().restore.waiting.iter().cloned());
        (app.is_some() || !states.is_empty()).then(|| record(app.as_deref(), &states))
    }

    /// Takes the `record` that [`App::save_state`] returned before the system
    /// ended the app.
    ///
    /// The windowing layer calls this before the first build, in the setup of
    /// [`App::prepared`], so the elements find their state as they are built.
    ///
    /// # Errors
    ///
    /// Returns why the record cannot be used. The app then starts as if there
    /// were none.
    pub fn restore_state(&mut self, record: &[u8]) -> Result<(), RestoreError> {
        let (app, waiting) = read(record)?;
        let mut book = self.window_book().borrow_mut();
        book.restore.restored = app;
        book.restore.waiting = waiting;
        Ok(())
    }
}

/// Returns `record` with nothing but the bytes that [`on_save_state`] kept, or
/// `None` when there are none.
///
/// A windowing layer that has no room for the whole record keeps this one.
pub fn without_elements(record: &[u8]) -> Option<Vec<u8>> {
    let (app, _) = read(record).ok()?;
    app.map(|app| self::record(Some(&app), &[]))
}

/// Writes a record of the bytes of the app and the `states`. The bytes of the
/// app come first.
fn record(app: Option<&[u8]>, states: &[Waiting]) -> Vec<u8> {
    let mut record = vec![0; HEADER];
    record.push(app.is_some().into());
    put(&mut record, app.unwrap_or_default());
    for Waiting { key, saves, state } in states {
        record.push(*saves);
        put(&mut record, key.as_bytes());
        put(&mut record, state);
    }
    let (header, content) = record.split_at_mut(HEADER);
    let (version, hashed) = header.split_at_mut(size_of::<u16>());
    version.copy_from_slice(&VERSION.to_le_bytes());
    hashed.copy_from_slice(&hash(content).to_le_bytes());
    record
}

/// Appends the length of `bytes` and the bytes.
fn put(record: &mut Vec<u8>, bytes: &[u8]) {
    record.extend((bytes.len() as u64).to_le_bytes());
    record.extend(bytes);
}

/// Reads what [`record`] wrote.
fn read(record: &[u8]) -> Result<(Option<Vec<u8>>, Vec<Waiting>), RestoreError> {
    let damaged = RestoreError::Damaged;
    let (version, rest) = record.split_first_chunk().ok_or(damaged)?;
    let version = u16::from_le_bytes(*version);
    if version != VERSION {
        return Err(RestoreError::Version(version));
    }
    let (hashed, mut content) = rest.split_first_chunk().ok_or(damaged)?;
    if u64::from_le_bytes(*hashed) != hash(content) {
        return Err(damaged);
    }
    let has_app = *content.split_off_first().ok_or(damaged)?;
    let app = take(&mut content).ok_or(damaged)?;
    let app = match (has_app, app.is_empty()) {
        (0, true) => None,
        (1, _) => Some(app),
        _ => return Err(damaged),
    };
    let mut waiting = Vec::new();
    while let Some(&saves) = content.split_off_first() {
        let key = take(&mut content).and_then(|key| String::from_utf8(key).ok());
        waiting.push(Waiting {
            key: key.ok_or(damaged)?,
            saves,
            state: take(&mut content).ok_or(damaged)?,
        });
    }
    Ok((app, waiting))
}

/// Takes what [`put`] appended off the front of `content`.
fn take(content: &mut &[u8]) -> Option<Vec<u8>> {
    let (length, rest) = content.split_first_chunk()?;
    let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
    let (bytes, rest) = rest.split_at_checked(length)?;
    *content = rest;
    Some(bytes.to_vec())
}

/// The 64-bit FNV-1a hash of `content`, which is the same in every build of
/// the app.
fn hash(content: &[u8]) -> u64 {
    content.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
