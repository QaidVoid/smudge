//! What another app drags over a window of the windowing library.

use std::io::{Error, ErrorKind};

use smudge_core::dropped_text::DroppedText;
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use winit::data_transfer::{DataTransferId, TypeHint, TypedData};
use winit::event::WindowEvent;

use crate::events::logical_point;
use crate::exchange::{Dragged, Part};

/// The drag over a window, if there is one.
#[derive(Default)]
pub(crate) struct DragIn(Option<Drag>);

/// A drag of another app over the window.
struct Drag {
    /// The number the windowing library gave the drag.
    id: DataTransferId,
    /// Where it is, in logical pixels, once that is known.
    at: Option<Point>,
    /// What it carries, once the other app told that.
    content: Content,
    /// Whether it was dropped before that.
    dropped: bool,
}

enum Content {
    Awaited,
    Useless,
    Here(Dragged),
}

impl Drag {
    fn hover(&self) -> Option<InputEvent> {
        match &self.content {
            Content::Here(dragged) => Some(dragged.hovers(self.at?)),
            _ => None,
        }
    }

    /// Ends the drag with a drop. One without a use ends as if it had left.
    fn finish(self) -> InputEvent {
        match self.content {
            Content::Here(dragged) => dragged.falls(self.at.unwrap_or_default()),
            _ => InputEvent::FileHoverCancelled,
        }
    }
}

impl DragIn {
    /// Returns what the app hears of `event`, if that is about a drag. `scale` is the
    /// number of physical pixels per logical pixel.
    pub(crate) fn event(&mut self, event: &WindowEvent, scale: f32) -> Option<InputEvent> {
        match event {
            WindowEvent::DragEntered { id, position } => {
                self.0 = Some(Drag {
                    id: *id,
                    at: position.map(|at| logical_point(at, scale)),
                    content: Content::Awaited,
                    dropped: false,
                });
                None
            }
            WindowEvent::DragPosition { id, position, .. } => {
                let drag = self.0.as_mut().filter(|drag| drag.id == *id)?;
                let at = logical_point(*position, scale);
                let moved = drag.at.replace(at) != Some(at);
                drag.hover().filter(|_| moved && !drag.dropped)
            }
            WindowEvent::DataTransferReceived { id, value, .. } => self.told(*id, &**value),
            WindowEvent::DragDropped { id, .. } => {
                let drag = self.0.as_mut().filter(|drag| drag.id == *id)?;
                drag.dropped = true;
                let told = self
                    .0
                    .take_if(|drag| !matches!(drag.content, Content::Awaited))?;
                Some(told.finish())
            }
            WindowEvent::DragLeft { id } => {
                self.0.take_if(|drag| drag.id == *id)?;
                Some(InputEvent::FileHoverCancelled)
            }
            _ => None,
        }
    }

    /// Takes the content of the drag `id` out of `value`, which can have more of it to
    /// come.
    fn told(&mut self, id: DataTransferId, value: &dyn TypedData) -> Option<InputEvent> {
        let drag = self.0.as_mut().filter(|drag| drag.id == id)?;
        drag.content = match content_of(value) {
            Ok(Some(dragged)) => Content::Here(dragged),
            Err(error) if error.kind() == ErrorKind::WouldBlock => return None,
            Ok(None) | Err(_) => Content::Useless,
        };
        if drag.dropped {
            return self.0.take().map(Drag::finish);
        }
        drag.hover()
    }
}

/// Returns what `value` has for the app, if anything. A type without a hint is that of
/// a link.
fn content_of(value: &dyn TypedData) -> Result<Option<Dragged>, Error> {
    let hint = value.type_().hint();
    if hint == Some(TypeHint::UriList) {
        return Ok(Part::List.parse(value.try_as_uris()?.join("\n").into_bytes()));
    }
    let text = value.try_as_string()?;
    if text.len() > Part::Text.limit() {
        return Ok(None);
    }
    let link = DroppedText::from_uri_list(&text).filter(|_| hint.is_none());
    Ok(match link {
        Some(link) => Some(Dragged::Text(link)),
        None => Part::Text.parse(text.into_bytes()),
    })
}
