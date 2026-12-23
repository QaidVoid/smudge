//! What a field keeps for the time after the system has ended the app.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::geometry::Point;
use smudge_core::restore::Keeper;
use smudge_core::semantics::TextAffinity;

use crate::chrome::InputChrome;
use crate::input::CaretRange;

/// What a field had when the app ended.
struct Saved<'a> {
    selection: CaretRange,
    scroll: Point,
    text: &'a str,
}

/// What a field keeps besides its text.
#[derive(Default)]
pub(crate) struct Kept {
    /// The one key of the field.
    keeper: Keeper,
    /// How far the text was scrolled when the system ended the app, until
    /// the first layout scrolls it there again.
    pub(crate) scroll: Cell<Option<Point>>,
    /// What the field had before its key brought something back, until the
    /// first layout. Another key begins from it.
    before: RefCell<Option<(String, CaretRange)>>,
    /// Whether the keyboard is told that the text is a password.
    pub(crate) is_password: Cell<bool>,
}

impl Kept {
    /// Returns the scrolling to begin with at the first layout.
    pub(crate) fn begin(&self) -> Option<Point> {
        self.before.take();
        self.scroll.take()
    }
}

/// Keeps the text, the selection and the scrolling of the field under `key`,
/// and gives it back what it had there. A second key takes the place of the
/// first. Returns the selection that came back.
pub(crate) fn keep(chrome: &Rc<InputChrome>, key: String) -> Option<CaretRange> {
    let (editor, kept) = (&chrome.editor, &chrome.kept);
    let saves = Rc::downgrade(chrome);
    let state = kept.keeper.keep(key, move || save(&*saves.upgrade()?));
    if let Some((text, selection)) = kept.before.take() {
        editor.set_text(&text);
        editor.set_caret_range(selection);
        kept.scroll.set(None);
    }
    let Saved {
        selection,
        scroll,
        text,
    } = read(state.as_deref()?)?;
    editor.synchronize_binding();
    let before = (editor.text(), editor.caret_range());
    kept.before.replace(Some(before));
    editor.set_text(text);
    editor.set_caret_range(selection);
    kept.scroll.set(Some(scroll));
    Some(editor.caret_range())
}

/// Returns what the field has, or `None` when its text is a secret.
fn save(chrome: &InputChrome) -> Option<Vec<u8>> {
    let editor = &chrome.editor;
    if editor.is_sensitive() || chrome.kept.is_password.get() {
        return None;
    }
    let CaretRange {
        anchor,
        caret,
        affinity,
    } = editor.caret_range();
    let scroll = chrome.kept.scroll.get().unwrap_or(Point {
        x: chrome.scroll_x.get(),
        y: chrome.scroll_y.get(),
    });
    let mut state = Vec::new();
    for offset in [anchor, caret] {
        state.extend((editor.text_offset(offset) as u64).to_le_bytes());
    }
    state.push((affinity == TextAffinity::Upstream).into());
    state.extend(scroll.x.to_le_bytes());
    state.extend(scroll.y.to_le_bytes());
    state.extend(editor.text().into_bytes());
    Some(state)
}

/// Reads what [`save`] wrote.
fn read(state: &[u8]) -> Option<Saved<'_>> {
    let offset = |bytes: &[u8; 8]| usize::try_from(u64::from_le_bytes(*bytes)).ok();
    let (anchor, state) = state.split_first_chunk()?;
    let (caret, state) = state.split_first_chunk()?;
    let (upstream, state) = state.split_first()?;
    let (x, state) = state.split_first_chunk()?;
    let (y, text) = state.split_first_chunk()?;
    let scroll = Point {
        x: f32::from_le_bytes(*x),
        y: f32::from_le_bytes(*y),
    };
    let affinity = if *upstream == 0 {
        TextAffinity::Downstream
    } else {
        TextAffinity::Upstream
    };
    Some(Saved {
        selection: CaretRange::with_affinity(offset(anchor)?, offset(caret)?, affinity),
        scroll,
        text: std::str::from_utf8(text).ok()?,
    })
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
