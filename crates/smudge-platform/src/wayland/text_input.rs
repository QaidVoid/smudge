//! What an input method types, through the text input of each seat.

use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;

use smudge_core::diagnostics::warn;
use smudge_core::editor::{EditorEdit, EditorKey, EditorSpan, EditorText};
use smudge_core::geometry::Rect;
use smudge_core::input::{ImePurpose, InputEvent};
use smudge_core::window::SurfaceId;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};

use super::{Run, Shell, State, pointer};
use crate::backend::{Backend, BackendEvent};
use crate::driver::{Driver, Pane};
use crate::secret::is_secret;

/// The most bytes of text that the protocol lets a client send.
const AROUND: usize = 4000;

/// How many commits are remembered to check a deletion against.
const RECORDS: usize = 8;

const STALE: &str = "an input method answered for a state that the text field does not have \
                     anymore or never had, so its text was dropped";
const REFUSED: &str = "an input method wanted to delete text that it does not know, so nothing \
                       was deleted";
const ROUNDED: &str = "an input method wanted to delete a part of a character, so the whole \
                       character went";

/// The text input of a seat.
pub(super) struct TextInput {
    /// The number of the seat's global.
    global: u32,
    handle: ZwpTextInputV3,
    /// The window it is on.
    over: Option<u64>,
    /// How many commits it sent, which is the serial of the last one.
    commits: u32,
    /// What came since the last `done`.
    pending: Batch,
    /// The field it is on for.
    field: Option<Field>,
    /// The field that `reported` is about.
    reports: Option<EditorKey>,
    /// What went wrong there already.
    reported: Vec<&'static str>,
}

impl Drop for TextInput {
    fn drop(&mut self) {
        self.handle.destroy();
    }
}

/// A field while a text input is on for it.
struct Field {
    /// The serial of the first commit since the field got the focus or another seat
    /// took the composition over. Finished text needs no newer one.
    since: u32,
    /// The serial of the commit that turned the text input on last.
    enabled: u32,
    /// What the run loop saw last.
    seen: Look,
    /// Whether the input method knows the text around the cursor.
    shares: bool,
    /// The newest commits, of which the last one sent `seen` unless it is `owed`.
    records: VecDeque<Record>,
    /// The state of the field if only the input method changed it since the last
    /// commit.
    own: EditorKey,
    /// Whether the compositor has yet to hear the last commit, up to which its
    /// answers leave the state as it is.
    holds: bool,
    /// Whether something changed meanwhile.
    owed: bool,
    /// Whether the field shows composed text of this text input.
    composes: bool,
    /// Whether another seat took the composition over, so that this one has to
    /// start again. What it answers before that is dropped.
    restarts: bool,
}

/// What the compositor learns of a field besides its text.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    key: EditorKey,
    area: Rect,
    purpose: ImePurpose,
    secret: bool,
    multiline: bool,
}

/// The state of a field with one commit.
struct Record {
    serial: u32,
    key: EditorKey,
    text: Option<Rc<EditorText>>,
}

impl Record {
    /// Returns the text that a deletion was counted in, if the field with `key`
    /// still has that text `around` its cursor.
    fn proof(&self, key: EditorKey, around: Option<&EditorText>) -> Option<&EditorText> {
        let text = self.text.as_deref()?;
        (self.key == key && Some(text) == around).then_some(text)
    }
}

/// What an input method sends in one go.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Batch {
    /// How many bytes to delete before and after the selection.
    delete: (u32, u32),
    /// The finished text.
    commit: String,
    /// The composed text behind it.
    preedit: String,
    /// The range of the cursor in the composed text, unless it is hidden.
    cursor: Option<(usize, usize)>,
}

impl Batch {
    /// Returns whether the input method wants text around the selection to go.
    fn deletes(&self) -> bool {
        self.delete != (0, 0)
    }

    /// Returns the change of the text whose selection is in `span`, or `None` when
    /// only the composed text changes. `gone` is what is deleted, with the selection
    /// in it. If it is missing although the input method deletes, the new text comes
    /// behind the selection, so that nothing is lost.
    fn edit(&self, span: &EditorSpan, gone: Option<Range<usize>>) -> Option<EditorEdit> {
        let (anchor, cursor) = span.selection();
        let selected = anchor.min(cursor)..anchor.max(cursor);
        let starts = !self.preedit.is_empty() && !selected.is_empty();
        let writes = starts || !self.commit.is_empty();
        let gone = match gone {
            Some(gone) => gone,
            None if self.deletes() && writes => selected.end..selected.end,
            None => selected.clone(),
        };
        let mut edit = span.edit();
        edit.composing = None;
        edit.alone = true;
        if writes {
            let caret = gone.start + self.commit.len();
            edit.replace = vec![(gone, self.commit.clone())];
            edit.selection = (caret, caret);
        } else if gone != selected {
            let before = selected.start - gone.start;
            edit.replace = [gone.start..selected.start, selected.end..gone.end]
                .into_iter()
                .filter(|side| !side.is_empty())
                .map(|side| (side, String::new()))
                .collect();
            edit.selection = (anchor - before, cursor - before);
        } else {
            return None;
        }
        Some(edit)
    }
}

/// Returns the part of the whole text that goes with `before` and `after` bytes
/// around the selection of `known`, and whether it had to grow to whole characters.
/// A deletion that leaves the known text is none.
fn reach(known: &EditorText, (before, after): (u32, u32)) -> Option<(Range<usize>, bool)> {
    let text = known.text();
    let (anchor, cursor) = (known.anchor(), known.cursor());
    let start = anchor.min(cursor).checked_sub(before as usize)?;
    let end = anchor.max(cursor).checked_add(after as usize)?;
    if end > text.len() {
        return None;
    }
    let whole = text.floor_char_boundary(start)..text.ceil_char_boundary(end);
    let rounded = whole != (start..end);
    let at = known.start();
    Some((at + whole.start..at + whole.end, rounded))
}

/// Returns whether `serial` is one of the commits from `first` to `last`, whose
/// numbers start again at zero after the highest one.
fn is_among(serial: u32, first: u32, last: u32) -> bool {
    last.wrapping_sub(serial) <= last.wrapping_sub(first)
}

/// Returns whether two keys name the same stay of the focus on a field.
fn is_same_field(one: EditorKey, other: EditorKey) -> bool {
    (one.surface, one.node, one.focus) == (other.surface, other.node, other.focus)
}

/// What the compositor said to a text input.
pub(super) enum Said {
    /// It is on the window of this name now, or on none of the app's windows.
    Enter(Option<u64>),
    /// It is on no window anymore.
    Leave,
    /// Its seat is gone.
    Gone,
    /// An input method answered the commit of this serial.
    Done(Batch, u32),
}

impl Shell {
    /// Creates the text input of `seat`, whose global is numbered `global`, where
    /// the compositor has input methods.
    pub(super) fn add_text_input(&self, seat: &WlSeat, global: u32) {
        let Some(all) = &self.text_inputs else {
            return;
        };
        self.seats.borrow_mut().text_inputs.push(TextInput {
            global,
            handle: all.get_text_input(seat, &self.queue, global),
            over: None,
            commits: 0,
            pending: Batch::default(),
            field: None,
            reports: None,
            reported: Vec::new(),
        });
    }
}

impl TextInput {
    /// Reports `what`, once for each time that a field gets the focus.
    fn report(&mut self, what: &'static str) {
        if !self.reported.contains(&what) {
            self.reported.push(what);
            warn(what);
        }
    }

    /// Turns the text input on for the field that looks like `look`, with the
    /// `text` around its cursor. If it was on for the same stay of the focus,
    /// `before` is what it knew of that.
    fn turn_on(&mut self, look: Look, text: Option<Rc<EditorText>>, before: Option<Field>) {
        if !self.reports.is_some_and(|key| is_same_field(key, look.key)) {
            self.reports = Some(look.key);
            self.reported.clear();
        }
        if before.is_none() {
            self.pending = Batch::default();
        }
        self.handle.enable();
        let enabled = self.commits.wrapping_add(1);
        self.field = Some(Field {
            since: before.as_ref().map_or(enabled, |field| field.since),
            enabled,
            seen: look,
            shares: text.is_some(),
            records: VecDeque::with_capacity(RECORDS),
            own: look.key,
            holds: false,
            owed: false,
            composes: before.is_some_and(|field| field.composes),
            restarts: false,
        });
        self.send(look, text);
    }

    /// Turns the text input off, if it is on, and returns the field it was on for.
    fn turn_off(&mut self) -> Option<Field> {
        let field = self.field.take()?;
        self.handle.disable();
        self.commit();
        Some(field)
    }

    fn commit(&mut self) {
        self.handle.commit();
        self.commits = self.commits.wrapping_add(1);
    }

    /// Sends the state of the field in one commit.
    fn send(&mut self, look: Look, text: Option<Rc<EditorText>>) {
        let Some(field) = &mut self.field else {
            return;
        };
        let last = field.records.back().map(|record| record.key);
        if let Some(text) = &text
            && last != Some(look.key)
        {
            let at = |byte: usize| byte as i32;
            let (cursor, anchor) = (at(text.cursor()), at(text.anchor()));
            self.handle
                .set_surrounding_text(text.text().to_owned(), cursor, anchor);
        }
        if field.own != look.key {
            self.handle.set_text_change_cause(ChangeCause::Other);
        }
        let mut hint = ContentHint::None;
        hint.set(ContentHint::SensitiveData, look.secret);
        hint.set(ContentHint::Multiline, look.multiline);
        self.handle.set_content_type(hint, purpose(look.purpose));
        let (left, top) = (look.area.x0.floor(), look.area.y0.floor());
        let right = look.area.x1.ceil();
        let bottom = look.area.y1.ceil();
        self.handle.set_cursor_rectangle(
            left as i32,
            top as i32,
            (right - left) as i32,
            (bottom - top) as i32,
        );
        field.own = look.key;
        field.owed = false;
        if field.records.len() == RECORDS {
            field.records.pop_front();
        }
        field.records.push_back(Record {
            serial: self.commits.wrapping_add(1),
            key: look.key,
            text,
        });
        self.commit();
    }

    /// Returns the text around the cursor of the field that looks like `look`,
    /// which `read` reads if the last commit did not send it. The protocol ends a
    /// text at its first zero byte, so one with such a byte is not available.
    fn text(
        &self,
        look: Look,
        read: impl FnOnce() -> Option<EditorText>,
    ) -> Option<Rc<EditorText>> {
        if look.secret {
            return None;
        }
        let last = self.field.as_ref().and_then(|field| field.records.back());
        let last = last.filter(|record| record.key == look.key);
        let known = last.and_then(|record| record.text.clone());
        known.or_else(|| {
            let text = read().filter(|text| !text.text().contains('\0'));
            text.map(Rc::new)
        })
    }
}

/// Returns the name of `purpose`.
fn purpose(purpose: ImePurpose) -> ContentPurpose {
    match purpose {
        ImePurpose::Password => ContentPurpose::Password,
        ImePurpose::Number => ContentPurpose::Number,
        ImePurpose::Email => ContentPurpose::Email,
        ImePurpose::Phone => ContentPurpose::Phone,
        ImePurpose::Url => ContentPurpose::Url,
        _ => ContentPurpose::Normal,
    }
}

/// Returns the surface of the app that the window called `key` shows, while the
/// app gets the keys that are typed there.
fn surface_of(driver: &Driver, key: u64) -> Option<SurfaceId> {
    let pane = pane_of(driver, key);
    #[cfg(feature = "_devtools")]
    let pane = pane.filter(|pane| !pane.devtools.has_keys());
    pane.map(|pane| pane.id)
}

/// Returns the surface of the app that the window called `key` shows.
pub(super) fn shown_by(driver: &Driver, key: u64) -> Option<SurfaceId> {
    pane_of(driver, key).map(|pane| pane.id)
}

fn pane_of(driver: &Driver, key: u64) -> Option<&Pane> {
    let mut panes = driver.panes.iter().filter(|pane| pane.is_shown());
    panes.find(|pane| match &pane.backend {
        Backend::Layer(window) => window.0.is(key),
        _ => false,
    })
}

/// Returns the state of the field that has the focus on `surface`, with all that
/// the app wrote in it.
fn newest(driver: &mut Driver, surface: SurfaceId) -> Option<EditorKey> {
    let mut app = driver.app.surface_mut(surface)?;
    app.editor_key(surface)?;
    app.apply_updates();
    app.editor_key(surface)
}

/// Looks at the field that has the focus on `surface`. On one that `covers` a
/// monitor of the locked session no input method gets what somebody types in a
/// secret field, so there is none to look at.
fn look(driver: &mut Driver, surface: SurfaceId, covers: bool) -> Option<Look> {
    let key = newest(driver, surface)?;
    let app = driver.app.surface_mut(surface)?;
    let (area, purpose) = (app.ime_area()?, app.ime_purpose());
    let field = app.focused_editor(key)?;
    let secret = is_secret(&field, purpose);
    (!(covers && secret)).then(|| Look {
        key,
        area,
        purpose,
        secret,
        multiline: field.is_multiline(),
    })
}

/// Shows `text` as what the input method composes on `surface`.
fn compose(driver: &mut Driver, surface: SurfaceId, text: String, cursor: Option<(usize, usize)>) {
    let input = InputEvent::ImePreedit { text, cursor };
    driver.event(surface, BackendEvent::Input(vec![input]));
}

impl Run {
    /// Does what the compositor `said` to the text input of the seat `global`.
    pub(super) fn hear_text_input(&mut self, driver: &mut Driver, global: u32, said: Said) {
        let mut all = std::mem::take(&mut self.state.0.seats.borrow_mut().text_inputs);
        if let Some(at) = all.iter().position(|one| one.global == global) {
            match said {
                Said::Enter(window) => all[at].over = window,
                Said::Leave | Said::Gone => {
                    all[at].over = None;
                    if let Some(field) = all[at].field.take().filter(|field| field.composes) {
                        let surface = field.seen.key.surface;
                        let now = newest(driver, surface);
                        if now.is_some_and(|now| is_same_field(now, field.seen.key)) {
                            compose(driver, surface, String::new(), None);
                        }
                    }
                    if let Said::Gone = said {
                        all.remove(at);
                    }
                }
                Said::Done(batch, serial) => self.apply(driver, &mut all, at, batch, serial),
            }
        }
        self.state.0.seats.borrow_mut().text_inputs = all;
    }

    /// Applies the `batch` that answers the commit `serial` of the text input
    /// numbered `at`, in the order of the protocol.
    ///
    /// The input method counted a deletion in the text of that commit, so only a
    /// field that still has this very state loses any text. Finished text counts
    /// during the whole stay of the focus, also when the text input started again.
    fn apply(
        &mut self,
        driver: &mut Driver,
        all: &mut [TextInput],
        at: usize,
        mut batch: Batch,
        serial: u32,
    ) {
        let over = all[at].over;
        let now = over
            .filter(|window| self.state.0.hearing(*window).is_some())
            .and_then(|window| surface_of(driver, window))
            .and_then(|surface| newest(driver, surface));
        let commits = all[at].commits;
        let field = all[at].field.as_mut();
        let finished = !batch.commit.is_empty();
        let field = field.filter(|field| {
            let first = if finished { field.since } else { field.enabled };
            !field.restarts && is_among(serial, first, commits)
        });
        let now = now.zip(field);
        let Some((key, field)) = now.filter(|(key, field)| is_same_field(*key, field.seen.key))
        else {
            if batch != Batch::default() {
                all[at].report(STALE);
            }
            return;
        };
        if !is_among(serial, field.enabled, commits) {
            batch.preedit.clear();
        }
        let records = &mut field.records;
        records.retain(|record| is_among(record.serial, serial, commits));
        field.holds = serial != commits;
        if batch == Batch::default() && !field.composes {
            return;
        }
        let Some(editor) = driver.app.focused_editor(key) else {
            return;
        };
        let around = editor.text_around(AROUND);
        let record = field.records.iter().find(|one| one.serial == serial);
        let known = record.and_then(|record| record.proof(key, around.as_ref()));
        let gone = known.and_then(|known| reach(known, batch.delete));
        let wrong = match gone {
            None if batch.deletes() => Some(REFUSED),
            Some((_, true)) => Some(ROUNDED),
            _ => None,
        };
        let edit = batch.edit(&editor.span(), gone.map(|(gone, _)| gone));
        if let Some(wrong) = wrong {
            all[at].report(wrong);
        }
        for (_, other) in all.iter_mut().enumerate().filter(|(other, _)| *other != at) {
            if let Some(field) = other.field.as_mut().filter(|_| other.over == over) {
                field.restarts |= field.composes;
                field.composes = false;
            }
        }
        let surface = key.surface;
        let changes = edit.is_some();
        if let Some(edit) = edit {
            let input = InputEvent::ImeEdit { key, edit };
            driver.event(surface, BackendEvent::Input(vec![input]));
        }
        let composes = !batch.preedit.is_empty();
        let stays = |now: &EditorKey| is_same_field(*now, key);
        let mut after = newest(driver, surface).filter(stays);
        if (composes || !changes) && after.is_some() {
            compose(driver, surface, batch.preedit, batch.cursor);
            after = newest(driver, surface).filter(stays);
        }
        if let (Some(field), Some(after)) = (&mut all[at].field, after) {
            field.composes = composes;
            if field.own == key {
                field.own = after;
            }
        }
    }

    /// Tells each text input what the field is that it types into.
    pub(super) fn tell_text_inputs(&mut self, driver: &mut Driver) {
        let mut all = std::mem::take(&mut self.state.0.seats.borrow_mut().text_inputs);
        for one in &mut all {
            let Some(over) = one.over else {
                continue;
            };
            if let Some(window) = self.state.0.hearing(over)
                && let Some(surface) = surface_of(driver, over)
                && let Some(now) = look(driver, surface, window.guard.is_some())
            {
                one.tell(driver, now);
            } else {
                one.turn_off();
            }
        }
        self.state.0.seats.borrow_mut().text_inputs = all;
    }
}

impl TextInput {
    /// Tells the compositor what changed of the field that looks like `now`.
    fn tell(&mut self, driver: &Driver, now: Look) {
        let field = self.field.as_ref();
        let known = field.filter(|field| is_same_field(field.seen.key, now.key));
        if known.is_some_and(|field| {
            field.seen == now && !field.restarts && (field.holds || !field.owed)
        }) {
            return;
        }
        let text = self.text(now, || {
            driver.app.focused_editor(now.key)?.text_around(AROUND)
        });
        if let Some(field) = &mut self.field
            && is_same_field(field.seen.key, now.key)
            && !field.restarts
            && field.shares == text.is_some()
        {
            field.seen = now;
            if field.holds {
                field.owed = true;
            } else {
                self.send(now, text);
            }
            return;
        }
        let before = self
            .turn_off()
            .filter(|field| is_same_field(field.seen.key, now.key) && !field.restarts);
        self.turn_on(now, text, before);
    }
}

impl Dispatch<ZwpTextInputV3, u32> for State {
    fn event(
        state: &mut Self,
        handle: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_text_input_v3::Event;
        let shell = &state.0;
        let mut seats = shell.seats.borrow_mut();
        let mut each = seats.text_inputs.iter_mut();
        let Some(one) = each.find(|one| one.handle == *handle) else {
            return;
        };
        let pending = &mut one.pending;
        let said = match event {
            Event::Enter { surface } => Said::Enter(shell.owner(&surface)),
            Event::Leave { .. } => {
                *pending = Batch::default();
                Said::Leave
            }
            Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                pending.preedit = text.unwrap_or_default();
                let at = |byte: i32| usize::try_from(byte).ok();
                pending.cursor = at(cursor_begin).zip(at(cursor_end));
                return;
            }
            Event::CommitString { text } => {
                pending.commit = text.unwrap_or_default();
                return;
            }
            Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                pending.delete = (before_length, after_length);
                return;
            }
            Event::Done { serial } => {
                let batch = std::mem::take(pending);
                if !batch.preedit.is_empty() {
                    seats.end_repeat(*global);
                }
                Said::Done(batch, serial)
            }
            _ => return,
        };
        seats.hear_said(pointer::Said::TextInput(*global, said));
    }
}

#[cfg(test)]
#[path = "text_input_tests.rs"]
mod tests;
