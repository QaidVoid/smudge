//! What a drag carries out of the app, and what the app that takes it does with it.
//!
//! [`Element::drag_out`](crate::element::Element::drag_out) names both.

use std::ops::BitOr;
use std::path::PathBuf;

/// What a drag gives to other apps.
///
/// Paths, links and custom bytes leave the app as they are, and another app may read
/// all of them as soon as the drag is over its window.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DragPayload {
    /// Plain text.
    Text(String),
    /// Links, such as `https://example.org`, each a whole URI. One with a line break
    /// in it is left out.
    Uris(Vec<String>),
    /// Files and directories of this computer, with absolute paths. One with a
    /// relative path is left out.
    Files(Vec<PathBuf>),
    /// Bytes of a MIME type, such as `application/x-notes`, which only an app that
    /// knows the type takes.
    Custom(String, Vec<u8>),
}

/// What the app that takes a drag does with it, as
/// [`Element::on_drag_action`](crate::element::Element::on_drag_action) hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragAction {
    /// The other app has a copy.
    Copy,
    /// The other app has it now, so the source removes its own.
    Move,
    /// The other app refers to the source.
    Link,
}

/// What other apps may do with a drag.
///
/// ```
/// use smudge_core::drag::{DragAction, DragActions};
///
/// let actions = DragActions::COPY | DragActions::MOVE;
/// assert!(actions.contains(DragAction::Move));
/// assert!(!actions.contains(DragAction::Link));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DragActions(u8);

impl DragActions {
    /// Taking a copy.
    pub const COPY: DragActions = DragActions(1);
    /// Taking it away from the source, which has to handle
    /// [`DragAction::Move`].
    pub const MOVE: DragActions = DragActions(2);
    /// Referring to the source, where the window system has
    /// [`Capability::DragLink`](crate::window::Capability::DragLink).
    pub const LINK: DragActions = DragActions(4);

    /// Returns whether `action` is one of these.
    pub fn contains(self, action: DragAction) -> bool {
        let DragActions(one) = match action {
            DragAction::Copy => DragActions::COPY,
            DragAction::Move => DragActions::MOVE,
            DragAction::Link => DragActions::LINK,
        };
        self.0 & one != 0
    }
}

impl BitOr for DragActions {
    type Output = DragActions;

    fn bitor(self, other: DragActions) -> DragActions {
        DragActions(self.0 | other.0)
    }
}
