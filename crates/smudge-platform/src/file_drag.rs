//! The files that another app drags over a window of the windowing library.

use std::io::ErrorKind;

use smudge_core::dropped_file::DroppedFile;
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use winit::data_transfer::{DataTransferId, TypedData};
use winit::event::WindowEvent;

use crate::events::logical_point;
use crate::file_uri;

/// The drag over a window, if there is one.
#[derive(Default)]
pub(crate) struct FileDrag(Option<Drag>);

/// Files that another app drags over the window.
struct Drag {
    /// The number the windowing library gave the drag.
    id: DataTransferId,
    /// Where it is, in logical pixels, once that is known.
    at: Option<Point>,
    /// The files, once the other app told them.
    files: Option<Vec<DroppedFile>>,
    /// Whether they were dropped before that.
    dropped: bool,
}

impl Drag {
    fn hover(&self) -> Option<InputEvent> {
        Some(InputEvent::FileHovered {
            files: self.files.clone().unwrap_or_default(),
            position: self.at?,
        })
    }

    /// Ends the drag with a drop. One without files ends as if it had left.
    fn finish(self) -> InputEvent {
        match self.files.filter(|files| !files.is_empty()) {
            Some(files) => InputEvent::FileDropped {
                files,
                position: self.at.unwrap_or_default(),
            },
            None => InputEvent::FileHoverCancelled,
        }
    }
}

impl FileDrag {
    /// Returns what the app hears of `event`, if that is about a drag. `scale` is the
    /// number of physical pixels per logical pixel.
    pub(crate) fn event(&mut self, event: &WindowEvent, scale: f32) -> Option<InputEvent> {
        match event {
            WindowEvent::DragEntered { id, position } => {
                let drag = self.0.insert(Drag {
                    id: *id,
                    at: position.map(|at| logical_point(at, scale)),
                    files: None,
                    dropped: false,
                });
                drag.hover()
            }
            WindowEvent::DragPosition { id, position, .. } => {
                let drag = self.0.as_mut().filter(|drag| drag.id == *id)?;
                let at = logical_point(*position, scale);
                let moved = drag.at.replace(at) != Some(at);
                drag.hover().filter(|_| moved && !drag.dropped)
            }
            WindowEvent::DataTransferReceived { id, value, .. } => self.files_told(*id, &**value),
            WindowEvent::DragDropped { id, .. } => {
                let drag = self.0.as_mut().filter(|drag| drag.id == *id)?;
                drag.dropped = true;
                let told = self.0.take_if(|drag| drag.files.is_some())?;
                Some(told.finish())
            }
            WindowEvent::DragLeft { id } => {
                self.0.take_if(|drag| drag.id == *id)?;
                Some(InputEvent::FileHoverCancelled)
            }
            _ => None,
        }
    }

    /// Takes the files of the drag `id` out of `value`, which can have more of them
    /// to come.
    fn files_told(&mut self, id: DataTransferId, value: &dyn TypedData) -> Option<InputEvent> {
        let drag = self.0.as_mut().filter(|drag| drag.id == id)?;
        let uris = match value.try_as_uris() {
            Ok(uris) => uris,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return None,
            Err(_) => Vec::new(),
        };
        let paths = uris.iter().filter_map(file_uri::path_of);
        drag.files = Some(paths.map(DroppedFile::from_path).collect());
        if drag.dropped {
            return self.0.take().map(Drag::finish);
        }
        drag.hover()
    }
}
