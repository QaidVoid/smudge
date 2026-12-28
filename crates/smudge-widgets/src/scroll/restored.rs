//! What a scroll view keeps for the time after the system has ended the app.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::restore::Keeper;

use super::{Along, ScrollChrome, current_along, current_offset};

/// What a view keeps under its key, and what came back.
#[derive(Default)]
pub(super) struct Kept {
    keeper: Keeper,
    /// Whether the view followed its end, until it has a signal for that.
    following: Cell<Option<bool>>,
    /// What that signal was before.
    followed: Cell<Option<bool>>,
}

/// An offset that came back, which the view holds until its content is long
/// enough for it. Another write to the signal ends that.
#[derive(Clone, Copy)]
pub(super) struct Held {
    offset: f32,
    /// The write of the signal that the view made last.
    revision: Option<u32>,
    /// What the signal was before the offset came back.
    before: f32,
}

impl Held {
    pub(super) fn new(signal: &RwSignal<f32>, offset: f32) -> Held {
        let before = signal.get();
        signal.set(offset);
        Held {
            offset,
            revision: signal.write_revision(),
            before,
        }
    }
}

impl super::BoundOffset {
    /// Returns the offset that the view still holds.
    pub(super) fn held(&self) -> Option<f32> {
        let held = self.held.get()?;
        if held.revision != self.signal.borrow().write_revision() {
            self.held.set(None);
            return None;
        }
        Some(held.offset)
    }

    /// Goes on holding after the view itself wrote the signal.
    pub(super) fn go_on_holding(&self) {
        if let Some(held) = self.held.get() {
            let revision = self.signal.borrow().write_revision();
            self.held.set(Some(Held { revision, ..held }));
        }
    }

    /// Takes `signal` in place of the one from before, and gives it what the
    /// view holds.
    pub(super) fn attach(&self, signal: RwSignal<f32>) {
        let held = self.held().map(|offset| Held::new(&signal, offset));
        self.held.set(held);
        *self.signal.borrow_mut() = signal;
    }

    fn hold(&self, offset: f32) {
        self.held
            .set(Some(Held::new(&self.signal.borrow(), offset)));
    }

    /// Puts the signal back to what it was before an offset came back.
    fn let_go(&self) {
        if self.held().is_some()
            && let Some(held) = self.held.take()
        {
            self.signal.borrow().set(held.before);
        }
    }
}

/// A row at the top of a list, and how far into it the view begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row {
    /// The place of the row.
    pub(crate) index: u64,
    /// The hash of its key, in a list with keys.
    pub(crate) key: Option<u64>,
    /// How much of the row is above the view, in logical pixels.
    pub(crate) above: f32,
    /// How high the row was.
    pub(crate) height: f32,
}

impl Row {
    /// Returns how much of the row is above the view when it is `height` high.
    pub(crate) fn above_at(&self, height: f32) -> f32 {
        if height == self.height {
            self.above
        } else if self.height > 0.0 {
            self.above / self.height * height
        } else {
            0.0
        }
    }
}

/// A list that finds its place by the row at the top. Its rows can have other
/// heights when the app starts again, or not be measured yet.
pub(crate) trait Rows {
    /// Returns the row at `offset`.
    fn row(&self, offset: f32) -> Option<Row>;

    /// Shows `row` at the top again, or gives up an earlier one with `None`.
    /// Returns the offset for the view to hold, or `None` when the list holds
    /// the row itself.
    fn show(&self, row: Option<Row>) -> Option<f32>;

    /// Hears that the view goes to its first row, or to its last one with
    /// `at_end`, to take the focus there.
    fn enter(&self, _at_end: bool) {}
}

/// Keeps the place of the view under `key`, and brings it back to where it was
/// there. A second key takes the place of the first.
pub(super) fn keep(chrome: &Rc<ScrollChrome>, key: String) {
    let kept = Rc::downgrade(chrome);
    let state = (chrome.kept.keeper).keep(key, move || Some(save(&*kept.upgrade()?)));
    chrome.horizontal.let_go();
    chrome.offset.let_go();
    chrome.kept.following.set(None);
    let following = chrome.following.read(Clone::clone);
    if let Some((signal, followed)) = following.zip(chrome.kept.followed.take()) {
        signal.set(followed);
    }
    let rows = chrome.rows.borrow();
    if let Some(rows) = &*rows {
        rows.show(None);
    }
    let Some(place) = state.as_deref().and_then(read) else {
        return;
    };
    chrome.horizontal.hold(place.x);
    let y = match (&*rows, place.row) {
        (Some(rows), Some(row)) => rows.show(Some(row)),
        _ => Some(place.y),
    };
    if let Some(y) = y {
        chrome.offset.hold(y);
    }
    chrome.kept.following.set(place.following);
    give_following(chrome);
}

/// Writes whether the view followed its end into the signal for it, once.
pub(super) fn give_following(chrome: &ScrollChrome) {
    if let Some(signal) = chrome.following.read(Clone::clone)
        && let Some(following) = chrome.kept.following.take()
    {
        chrome.kept.followed.set(Some(signal.get()));
        signal.set(following);
    }
}

/// Where a view was when the app ended.
#[derive(Clone, Copy)]
pub(super) struct Place {
    x: f32,
    y: f32,
    /// Whether it followed the end of its content, if it could.
    following: Option<bool>,
    row: Option<Row>,
}

fn save(chrome: &ScrollChrome) -> Vec<u8> {
    let x = chrome.horizontal.held();
    let x = x.or_else(|| current_along(chrome, Along::X));
    let x = x.unwrap_or_else(|| chrome.horizontal_signal().get());
    let y = chrome.offset.held();
    let y = y.or_else(|| current_offset(chrome));
    let y = y.unwrap_or_else(|| chrome.signal().get());
    let following = chrome.following.read(Clone::clone);
    let following = following.map(|following| following.get());
    let rows = chrome.rows.borrow();
    let mut state = vec![following.map_or(0, |on| 1 + u8::from(on))];
    state.extend(x.to_le_bytes());
    state.extend(y.to_le_bytes());
    if let Some(row) = rows.as_ref().and_then(|rows| rows.row(y)) {
        state.extend(row.index.to_le_bytes());
        state.push(row.key.is_some().into());
        state.extend(row.key.unwrap_or_default().to_le_bytes());
        state.extend(row.above.to_le_bytes());
        state.extend(row.height.to_le_bytes());
    }
    state
}

/// Reads what [`save`] wrote, and nothing else.
pub(super) fn read(state: &[u8]) -> Option<Place> {
    let number = |bytes: &[u8; 4]| Some(f32::from_le_bytes(*bytes)).filter(|n| n.is_finite());
    let (following, state) = state.split_first()?;
    let (x, state) = state.split_first_chunk()?;
    let (y, state) = state.split_first_chunk()?;
    let row = if state.is_empty() {
        None
    } else {
        let (index, state) = state.split_first_chunk()?;
        let (has_key, state) = state.split_first()?;
        let (key, state) = state.split_first_chunk()?;
        let (above, state) = state.split_first_chunk()?;
        Some(Row {
            index: u64::from_le_bytes(*index),
            key: match has_key {
                0 => None,
                1 => Some(u64::from_le_bytes(*key)),
                _ => return None,
            },
            above: number(above)?,
            height: number(state.try_into().ok()?)?,
        })
    };
    Some(Place {
        x: number(x)?,
        y: number(y)?,
        following: match following {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => return None,
        },
        row,
    })
}
