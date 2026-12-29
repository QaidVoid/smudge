//! The cursors that the windows show.

use smudge_core::window::{Cursor, ResizeEdge};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::render::{self, ConnectionExt as _, PictType, Pictformat};
use x11rb::protocol::xproto::{
    self, ConnectionExt as _, CreateGCAux, ImageFormat, ImageOrder, Pixmap,
};
use xcursor::parser::Image;

use super::Shell;
use crate::cursor_theme;

/// The cursors that were used so far, each with what the server calls it.
#[derive(Default)]
pub(super) struct Cursors {
    known: Vec<(Option<Cursor>, xproto::Cursor)>,
    /// What the server calls a picture with alpha, once it was asked.
    format: Option<Option<Pictformat>>,
}

impl Shell {
    /// Returns what the server calls `cursor`, or one that nobody sees.
    pub(super) fn cursor(&self, cursor: Option<Cursor>) -> Option<xproto::Cursor> {
        let known = |cursors: &Cursors| {
            let found = cursors.known.iter().find(|(known, _)| *known == cursor);
            found.map(|(_, id)| *id)
        };
        if let Some(id) = known(&self.cursors.borrow()) {
            return Some(id);
        }
        let id = match cursor {
            None => self.empty_cursor(),
            Some(cursor) => self.themed_cursor(cursor),
        };
        let id = id.ok()?;
        self.cursors.borrow_mut().known.push((cursor, id));
        Some(id)
    }

    /// Creates a cursor without a visible pixel.
    fn empty_cursor(&self) -> Result<xproto::Cursor, ReplyOrIdError> {
        let connection = &self.connection;
        let (pixmap, cursor) = (connection.generate_id()?, connection.generate_id()?);
        let gc = connection.generate_id()?;
        connection.create_pixmap(1, pixmap, self.root, 1, 1)?;
        connection.create_gc(gc, pixmap, &CreateGCAux::new().foreground(0))?;
        let whole = xproto::Rectangle {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        connection.poly_fill_rectangle(pixmap, gc, &[whole])?;
        connection.create_cursor(cursor, pixmap, pixmap, 0, 0, 0, 0, 0, 0, 0, 0)?;
        connection.free_gc(gc)?;
        connection.free_pixmap(pixmap)?;
        Ok(cursor)
    }

    /// Creates `cursor` from the person's theme, or from the server's own font where the
    /// theme or the server has no pictures.
    fn themed_cursor(&self, cursor: Cursor) -> Result<xproto::Cursor, ReplyOrIdError> {
        if let Some(format) = self.cursor_format() {
            let size = cursor_theme::chosen_size().or(self.cursor_size);
            let own = f64::from(cursor_theme::SIZE) * f64::from(self.scale_on(None));
            let size = size.unwrap_or(own.round() as u32);
            let image = cursor_theme::read(cursor, self.cursor_theme.as_deref(), size);
            if let Some(image) = image.filter(is_sensible) {
                return self.drawn_cursor(&image, format);
            }
        }
        let connection = &self.connection;
        let (font, id) = (connection.generate_id()?, connection.generate_id()?);
        connection.open_font(font, b"cursor")?;
        let (sign, white) = (glyph(cursor), u16::MAX);
        connection.create_glyph_cursor(
            id,
            font,
            font,
            sign,
            sign + 1,
            0,
            0,
            0,
            white,
            white,
            white,
        )?;
        connection.close_font(font)?;
        Ok(id)
    }

    /// Hands `image` to the server as a cursor.
    fn drawn_cursor(
        &self,
        image: &Image,
        format: Pictformat,
    ) -> Result<xproto::Cursor, ReplyOrIdError> {
        let connection = &self.connection;
        let (width, height) = (image.width as u16, image.height as u16);
        let pixmap: Pixmap = connection.generate_id()?;
        let gc = connection.generate_id()?;
        connection.create_pixmap(32, pixmap, self.root, width, height)?;
        connection.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let mut pixels = image.pixels_rgba.clone();
        if connection.setup().image_byte_order == ImageOrder::MSB_FIRST {
            let (each, _) = pixels.as_chunks_mut::<4>();
            each.iter_mut().for_each(|pixel| pixel.reverse());
        }
        let kind = ImageFormat::Z_PIXMAP;
        connection.put_image(kind, pixmap, gc, width, height, 0, 0, 0, 32, &pixels)?;
        let (picture, id) = (connection.generate_id()?, connection.generate_id()?);
        let plain = render::CreatePictureAux::new();
        connection.render_create_picture(picture, pixmap, format, &plain)?;
        let (x, y) = (
            image.xhot.min(image.width - 1),
            image.yhot.min(image.height - 1),
        );
        connection.render_create_cursor(id, picture, x as u16, y as u16)?;
        connection.render_free_picture(picture)?;
        connection.free_gc(gc)?;
        connection.free_pixmap(pixmap)?;
        Ok(id)
    }

    /// Returns what the server calls a picture with alpha, if it draws cursors from one.
    fn cursor_format(&self) -> Option<Pictformat> {
        if let Some(format) = self.cursors.borrow().format {
            return format;
        }
        let format = self.ask_for_format();
        self.cursors.borrow_mut().format = Some(format);
        format
    }

    fn ask_for_format(&self) -> Option<Pictformat> {
        let connection = &self.connection;
        connection
            .extension_information(render::X11_EXTENSION_NAME)
            .ok()??;
        let version = connection.render_query_version(0, 5).ok()?.reply().ok()?;
        if (version.major_version, version.minor_version) < (0, 5) {
            return None;
        }
        let formats = connection.render_query_pict_formats().ok()?.reply().ok()?;
        let format = formats.formats.iter().find(|format| {
            let own = &format.direct;
            format.type_ == PictType::DIRECT
                && format.depth == 32
                && (own.alpha_shift, own.alpha_mask) == (24, 0xff)
                && (own.red_shift, own.red_mask) == (16, 0xff)
                && (own.green_shift, own.green_mask) == (8, 0xff)
                && (own.blue_shift, own.blue_mask) == (0, 0xff)
        });
        format.map(|format| format.id)
    }
}

/// Returns whether `image` is one that a cursor can show and one request can carry.
fn is_sensible(image: &Image) -> bool {
    let (width, height) = (image.width as usize, image.height as usize);
    (1..=128).contains(&width)
        && (1..=128).contains(&height)
        && image.pixels_rgba.len() == width * height * 4
}

/// Returns the sign of the server's cursor font that stands for `cursor`.
fn glyph(cursor: Cursor) -> u16 {
    match cursor {
        Cursor::Pointer => 60,
        Cursor::Text => 152,
        Cursor::ColumnResize => 108,
        Cursor::RowResize => 116,
        Cursor::Resize(edge) => match edge {
            ResizeEdge::North => 138,
            ResizeEdge::South => 16,
            ResizeEdge::East => 96,
            ResizeEdge::West => 70,
            ResizeEdge::NorthEast => 136,
            ResizeEdge::NorthWest => 134,
            ResizeEdge::SouthEast => 14,
            ResizeEdge::SouthWest => 12,
        },
        _ => 68,
    }
}
