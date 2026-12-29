//! What the pointer looks like. A client gives it a shape or a picture, the
//! surfaces of the app and the edges of the windows have a shape.

use smithay::input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{SurfaceAttributes, with_states};
use smudge::core::window::{Cursor, ResizeEdge};

use crate::Compositor;
use crate::pointer::Target;

impl Compositor {
    /// Returns the shape that the screen gives the pointer, or `None` for no
    /// shape. The pointer is hidden then, or the output shows a picture of a
    /// client at its place.
    pub fn cursor(&self) -> Option<CursorIcon> {
        if self.drag.is_some() {
            return Some(CursorIcon::Grabbing);
        }
        match &self.over {
            Some(Target::Client(..)) => match self.client_cursor {
                CursorImageStatus::Named(shape) => Some(shape),
                CursorImageStatus::Hidden | CursorImageStatus::Surface(_) => None,
            },
            Some(Target::Edge(_, pull)) => Some(match pull {
                (-1, -1) => CursorIcon::NwResize,
                (0, -1) => CursorIcon::NResize,
                (1, -1) => CursorIcon::NeResize,
                (-1, 0) => CursorIcon::WResize,
                (1, 0) => CursorIcon::EResize,
                (-1, 1) => CursorIcon::SwResize,
                (0, 1) => CursorIcon::SResize,
                _ => CursorIcon::SeResize,
            }),
            Some(Target::Menu(drawn) | Target::Panel(drawn) | Target::Bar(drawn)) => {
                shape_of(self.bars.app.cursor(*drawn))
            }
            None => Some(CursorIcon::Default),
        }
    }

    /// Takes over what a client wants the pointer to look like while it is over
    /// its surfaces. The seat asks for the default whenever the pointer leaves
    /// one.
    pub fn set_client_cursor(&mut self, cursor: CursorImageStatus) {
        if let CursorImageStatus::Surface(before) = &self.client_cursor {
            self.output.leave(before);
            self.screen.changed = true;
        }
        if let CursorImageStatus::Surface(now) = &cursor {
            self.output.enter(now);
            self.screen.changed = true;
        }
        self.client_cursor = cursor;
    }

    /// The surface of a client that is the pointer now, and its corner on the
    /// output. The place that points is at the pointer.
    pub fn cursor_picture(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        let CursorImageStatus::Surface(surface) = &self.client_cursor else {
            return None;
        };
        let shows = matches!(self.over, Some(Target::Client(..))) && self.drag.is_none();
        if !shows || !surface.is_alive() {
            return None;
        }
        let points_at = with_states(surface, |states| {
            let data = states.data_map.get::<CursorImageSurfaceData>();
            data.map(|data| data.lock().expect("no reader panicked").hotspot)
        });
        let corner = self.pointer - points_at.unwrap_or_default().to_f64();
        Some((surface.clone(), corner))
    }

    /// Whether a surface of a client goes along with the pointer.
    pub fn is_picture(&self, surface: &WlSurface) -> bool {
        let is_cursor =
            matches!(&self.client_cursor, CursorImageStatus::Surface(cursor) if cursor == surface);
        is_cursor || self.drag.as_ref().is_some_and(|drag| drag.is_icon(surface))
    }

    /// Takes over what a client committed to the surface that goes along with
    /// the pointer, and returns whether it is that one. The client can shift the
    /// picture against the pointer.
    pub fn picture_committed(&mut self, surface: &WlSurface) -> bool {
        if !self.is_picture(surface) {
            return false;
        }
        let drag = self.drag.as_mut().filter(|drag| drag.is_icon(surface));
        with_states(surface, |states| {
            let mut cached = states.cached_state.get::<SurfaceAttributes>();
            let Some(shift) = cached.current().buffer_delta.take() else {
                return;
            };
            if let Some(drag) = drag {
                drag.offset += shift;
            } else if let Some(data) = states.data_map.get::<CursorImageSurfaceData>() {
                data.lock().expect("no reader panicked").hotspot -= shift;
            }
        });
        self.screen.changed = true;
        true
    }
}

/// Finds the shape for what a surface of the app asks for.
fn shape_of(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::Hidden => return None,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::ColumnResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::Resize(ResizeEdge::North) => CursorIcon::NResize,
        Cursor::Resize(ResizeEdge::South) => CursorIcon::SResize,
        Cursor::Resize(ResizeEdge::East) => CursorIcon::EResize,
        Cursor::Resize(ResizeEdge::West) => CursorIcon::WResize,
        Cursor::Resize(ResizeEdge::NorthEast) => CursorIcon::NeResize,
        Cursor::Resize(ResizeEdge::NorthWest) => CursorIcon::NwResize,
        Cursor::Resize(ResizeEdge::SouthEast) => CursorIcon::SeResize,
        Cursor::Resize(ResizeEdge::SouthWest) => CursorIcon::SwResize,
        _ => CursorIcon::Default,
    })
}
