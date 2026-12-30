//! Drags between an embedded app and the other programs of its host.

#[cfg(unix)]
use std::sync::Arc;

use smudge_core::drag::{DragAction, DragActions, DragPayload};
#[cfg(unix)]
use smudge_core::dropped_file::DroppedFile;
use smudge_core::geometry::Point;
use smudge_core::window::SurfaceId;

use super::Embedded;
use crate::drag_out::{DragIcon, DragNews};
#[cfg(unix)]
use crate::exchange;

/// What the host carries for a drag that began in the app.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HostDrag {
    /// What other programs get.
    pub payload: DragPayload,
    /// What they may do with it.
    pub actions: DragActions,
}

#[cfg(unix)]
impl HostDrag {
    /// Returns the payload as bytes under the name of each MIME type that other
    /// programs may ask for, best first. A payload without a usable part has
    /// none.
    pub fn types(&self) -> Vec<(String, Arc<[u8]>)> {
        exchange::types_of(&self.payload)
    }
}

/// The picture that goes along with the pointer during a drag.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HostDragIcon {
    /// The rows of pixels from the top without gaps, as
    /// [`PixelFormat::Argb8888`](super::PixelFormat::Argb8888) describes them.
    pub pixels: Vec<u8>,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// How many pixels each logical one takes on a side.
    pub scale: u32,
    /// Where the picture starts from the pointer, in logical pixels.
    pub offset: Point,
}

impl HostDragIcon {
    pub(crate) fn of(icon: &DragIcon) -> HostDragIcon {
        HostDragIcon {
            pixels: icon
                .pixels
                .iter()
                .flat_map(|one| one.to_le_bytes())
                .collect(),
            width: icon.size.0,
            height: icon.size.1,
            scale: icon.scale,
            offset: Point {
                x: icon.at.0 as f32,
                y: icon.at.1 as f32,
            },
        }
    }
}

/// Returns the files of this computer that a `text/uri-list` names, which is what
/// a program that drags files offers. The host hands them over with
/// [`InputEvent::FileHovered`](smudge_core::input::InputEvent::FileHovered) and
/// [`InputEvent::FileDropped`](smudge_core::input::InputEvent::FileDropped).
///
/// Links to anything else and files of another computer are left out. A list without
/// files can have links, which
/// [`DroppedText::from_uri_list`](smudge_core::dropped_text::DroppedText::from_uri_list)
/// returns.
///
/// ```
/// use smudge_platform::embed::dropped_files;
///
/// let files = dropped_files(b"file:///home/me/a%20note.txt\r\nhttps://example.org\r\n");
/// assert_eq!(files.len(), 1);
/// assert_eq!(files[0].name(), "a note.txt");
/// ```
#[cfg(unix)]
pub fn dropped_files(uri_list: &[u8]) -> Vec<DroppedFile> {
    let paths = exchange::paths_from_uri_list(uri_list);
    paths.into_iter().map(DroppedFile::from_path).collect()
}

/// The drag that the host runs after [`HostRequest::Drag`](super::HostRequest::Drag).
/// Without one, these calls do nothing.
impl Embedded {
    /// Moves the drag over a place of a surface, in its logical pixels, or over
    /// none of the app. A target of the app that takes it lights up.
    pub fn drag_over(&mut self, at: Option<(SurfaceId, Point)>) {
        self.hear_of_drag(DragNews::Over(at));
    }

    /// Drops the drag on a place of a surface, in its logical pixels. A target of
    /// the app there gets the value that the source made for the app, and the
    /// drag is over.
    pub fn drop_drag(&mut self, surface: SurfaceId, position: Point) {
        self.hear_of_drag(DragNews::Dropped(surface, position));
    }

    /// Ends the drag with what another program did with it, or with `None` when
    /// nobody took it. The source removes its own after [`DragAction::Move`], so
    /// the host waits until the other program has everything.
    pub fn end_drag(&mut self, action: Option<DragAction>) {
        self.hear_of_drag(DragNews::Ended(action));
    }

    fn hear_of_drag(&mut self, news: DragNews) {
        let Some(_watch) = self.enter() else {
            return;
        };
        self.driver.hear_of_drag(news);
        self.catch_up();
    }
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;
