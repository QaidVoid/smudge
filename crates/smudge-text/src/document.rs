//! A revisioned text value for editing large documents.

use std::fmt;
use std::sync::Arc;

use crop::Rope;

/// Text that shares its storage when cloned.
///
/// Two values compare equal only when they share a revision. Cloning a
/// value preserves its revision. Creating a new value or editing it in a
/// [`text_area_document`](crate::text_area_document) creates a new revision,
/// even if its text matches an older one. Use the string representation
/// when comparing contents rather than revisions.
///
/// ```
/// use smudge_text::TextDocument;
///
/// let draft = TextDocument::from("First line\nSecond line");
/// assert_eq!(draft, draft.clone());
/// assert_eq!(draft.to_string(), "First line\nSecond line");
/// ```
#[derive(Clone)]
pub struct TextDocument {
    pub(super) rope: Rope,
    pub(super) has_cr: bool,
    revision: Arc<()>,
}

impl TextDocument {
    /// Creates a revision from the editor's already normalized text.
    pub(super) fn normalized(rope: Rope) -> Self {
        Self {
            rope,
            has_cr: false,
            revision: Arc::new(()),
        }
    }
}

impl From<&str> for TextDocument {
    fn from(text: &str) -> Self {
        Self {
            rope: Rope::from(text),
            has_cr: text.contains('\r'),
            revision: Arc::new(()),
        }
    }
}

impl From<String> for TextDocument {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl Default for TextDocument {
    fn default() -> Self {
        Self::from("")
    }
}

impl PartialEq for TextDocument {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.revision, &other.revision)
    }
}

impl Eq for TextDocument {}

impl fmt::Display for TextDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.rope.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl fmt::Debug for TextDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextDocument")
            .field("bytes", &self.rope.byte_len())
            .finish_non_exhaustive()
    }
}
