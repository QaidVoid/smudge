//! What an input method hears of the focused field, and what it sends back.

use smudge_core::app::App;
use smudge_core::editor::{EditorEdit, EditorKey, EditorSpan, EditorText, FocusedEditor};
use smudge_core::geometry::Rect;
use smudge_core::input::ImePurpose;
use smudge_core::window::SurfaceId;

/// The most bytes of text the host gets, which is what one message of the
/// Wayland protocols for text input holds.
const AROUND: usize = 4000;

/// The most bytes that a character has beyond its first.
const WITHIN_CHARACTER: usize = 3;

/// Names a field while it takes text, and the state of that text.
///
/// Every time the host hears of a field after there was none, or after another
/// one, the key is a new one. A key from before that never counts again, also
/// when the same field has the focus once more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextInputKey {
    pub(crate) editor: EditorKey,
    /// The number of the time that the field takes text.
    pub(crate) stay: u64,
}

/// The field that takes the text of the input method now.
///
/// It comes with [`HostRequest::TextInput`](super::HostRequest::TextInput)
/// whenever something of it changed.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HostTextInput {
    /// Names the field and the state of its text, for
    /// [`Embedded::compose`](super::Embedded::compose).
    pub key: TextInputKey,
    /// What the text is for.
    pub purpose: ImePurpose,
    /// Whether the text is a secret, as a password always is. The input method
    /// should neither learn from it nor suggest anything.
    pub sensitive: bool,
    /// Whether the text may have several lines.
    pub multiline: bool,
    /// The composed text, or else the caret with what is selected on its line,
    /// in the logical pixels of the surface. The input method shows its
    /// suggestions beside this. There is some room around the text, so that
    /// they do not move with every letter.
    pub area: Rect,
    /// The text around the cursor and the selection in it, or `None` when the
    /// field keeps its text to itself.
    ///
    /// The offsets count bytes of UTF-8 from the start of this text. It has at
    /// most 4,000 bytes and ends between characters. That is the limit of one
    /// message of text-input and input-method on Wayland, so a compositor
    /// passes it on as it is. Of a selection that is longer, only the part
    /// around the cursor is here, and the anchor lies at its end.
    pub text: Option<EditorText>,
    /// Whether the input method alone changed the text and the selection since
    /// the host took the last request. After any other change it should start
    /// over.
    pub by_input_method: bool,
}

/// What an input method sends in one go, for
/// [`Embedded::compose`](super::Embedded::compose).
///
/// The fields are those of `zwp_input_method_v2` on Wayland, collected until
/// its `commit`.
///
/// # Examples
///
/// ```
/// use smudge_platform::embed::InputMethodEdit;
///
/// let mut edit = InputMethodEdit::default();
/// edit.commit = "日本".into();
/// edit.preedit = "go".into();
/// edit.preedit_cursor = Some((2, 2));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InputMethodEdit {
    /// How many bytes to delete before the selection.
    pub delete_before: usize,
    /// How many bytes to delete after the selection.
    pub delete_after: usize,
    /// The finished text, which replaces the selection.
    pub commit: String,
    /// The text that the input method still composes, which shows behind the
    /// finished one. It replaces the one before it, and an empty one ends the
    /// composition.
    pub preedit: String,
    /// The range of the cursor in the composed text, in bytes, or `None` to
    /// hide it.
    pub preedit_cursor: Option<(usize, usize)>,
}

impl InputMethodEdit {
    /// Returns the change of a field's text, or `None` when only the composed
    /// text changes. `known` is the text that a deletion may reach into.
    pub(super) fn of_text(
        &self,
        span: &EditorSpan,
        known: Option<&EditorText>,
    ) -> Option<EditorEdit> {
        let (anchor, cursor) = span.selection();
        let (low, high) = (anchor.min(cursor), anchor.max(cursor));
        let (start, end) = self.reach(low, high, known);
        let starts = !self.preedit.is_empty() && low < high;
        let mut edit = span.edit();
        edit.composing = None;
        edit.alone = true;
        if starts || !self.commit.is_empty() {
            let caret = start + self.commit.len();
            edit.replace = vec![(start..end, self.commit.clone())];
            edit.selection = (caret, caret);
        } else if (start, end) != (low, high) {
            let gone = low - start;
            let sides = [start..low, high..end];
            edit.replace = sides
                .into_iter()
                .filter(|side| !side.is_empty())
                .map(|side| (side, String::new()))
                .collect();
            edit.selection = (anchor - gone, cursor - gone);
        } else {
            return None;
        }
        Some(edit)
    }

    /// Returns the range that is replaced together with what is deleted around
    /// the selection. A deletion that leaves the `known` text or cuts a
    /// character deletes nothing on its side.
    fn reach(&self, low: usize, high: usize, known: Option<&EditorText>) -> (usize, usize) {
        let is_known = |at: usize| {
            known.is_some_and(|known| {
                let at = at.checked_sub(known.start());
                at.is_some_and(|at| known.text().is_char_boundary(at))
            })
        };
        let start = low.checked_sub(self.delete_before);
        let end = high.checked_add(self.delete_after);
        (
            start
                .filter(|&at| is_known(at) && is_known(low))
                .unwrap_or(low),
            end.filter(|&at| is_known(at) && is_known(high))
                .unwrap_or(high),
        )
    }
}

/// Returns whether two keys name the same stay of the focus on a field, however
/// its text changed in between.
pub(super) fn is_same_field(one: EditorKey, other: EditorKey) -> bool {
    (one.surface, one.node, one.focus) == (other.surface, other.node, other.focus)
}

/// Returns whether the host learns only where the text of a field is.
fn is_secret(field: &FocusedEditor<'_>, purpose: ImePurpose) -> bool {
    field.is_sensitive() || purpose == ImePurpose::Password
}

/// Returns the text around the cursor that the host learns of a field, which
/// is all that it can count a deletion in.
pub(super) fn shared(field: &FocusedEditor<'_>, purpose: ImePurpose) -> Option<EditorText> {
    if is_secret(field, purpose) {
        return None;
    }
    around(field)
}

/// Returns the text of a field around its cursor.
fn around(field: &FocusedEditor<'_>) -> Option<EditorText> {
    field.text_around(AROUND).or_else(|| {
        let span = field.span();
        let (anchor, cursor) = span.selection();
        let first = cursor.saturating_sub(AROUND / 2);
        let last = span.len().min(cursor + AROUND / 2);
        let mut skips = 0..=WITHIN_CHARACTER;
        let before = skips.find_map(|skip| field.text((first + skip).min(cursor)..cursor))?;
        let mut skips = 0..=WITHIN_CHARACTER;
        let after = skips.find_map(|skip| field.text(cursor..(last - skip).max(cursor)))?;
        let start = cursor - before.len();
        let anchor = anchor.clamp(start, cursor + after.len()) - start;
        let text = EditorText::new(before + &after, cursor - start, anchor).ok()?;
        Some(text.with_start(start))
    })
}

/// What there is to tell of the field that takes text.
pub(super) enum News {
    /// The host knows it as it is.
    None,
    Field(HostTextInput),
}

/// Reads the focused field of a surface, which `app` acts on. The host knows
/// `told`, and `own` is the key if only the input method changed something
/// since. A field that the host does not know yet gets the number `stay`.
pub(super) fn read(
    app: &mut App,
    surface: SurfaceId,
    told: Option<&HostTextInput>,
    own: Option<EditorKey>,
    stay: u64,
) -> Option<News> {
    app.editor_key(surface)?;
    app.apply_updates();
    let editor = app.editor_key(surface)?;
    let area = app.ime_area()?;
    let purpose = app.ime_purpose();
    let field = app.focused_editor(editor)?;
    let told = told.filter(|told| is_same_field(told.key.editor, editor));
    let stay = told.map_or(stay, |told| told.key.stay);
    let key = TextInputKey { editor, stay };
    let sensitive = is_secret(&field, purpose);
    let multiline = field.is_multiline();
    if told.is_some_and(|told| {
        (told.key, told.area, told.purpose) == (key, area, purpose)
            && (told.sensitive, told.multiline) == (sensitive, multiline)
    }) {
        return Some(News::None);
    }
    Some(News::Field(HostTextInput {
        key,
        purpose,
        sensitive,
        multiline,
        area,
        text: shared(&field, purpose),
        by_input_method: own == Some(editor),
    }))
}

#[cfg(test)]
#[path = "text_input_tests.rs"]
mod tests;
