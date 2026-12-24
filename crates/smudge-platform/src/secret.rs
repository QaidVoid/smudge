//! Which fields keep their text from an input method.

use smudge_core::editor::FocusedEditor;
use smudge_core::input::ImePurpose;

/// Returns whether an input method learns only where the text of a field is,
/// and what it is for.
pub(crate) fn is_secret(field: &FocusedEditor<'_>, purpose: ImePurpose) -> bool {
    field.is_sensitive() || purpose == ImePurpose::Password
}
