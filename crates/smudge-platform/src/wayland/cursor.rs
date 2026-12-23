//! Pictures of the cursor from the person's cursor theme, for a compositor that
//! does not know cursors by name.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use smudge_core::geometry::PixelRect;
use smudge_core::window::{Cursor, ResizeEdge};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::Format;
use xcursor::CursorTheme;
use xcursor::parser::{Image, parse_xcursor};

use super::Shell;
use crate::shm::OutgoingBuffer;

/// The size of a cursor in logical pixels where the person chose none.
const SIZE: u32 = 24;

/// The first picture of a cursor, which stays as it is.
pub(super) struct Picture {
    /// What the compositor calls it.
    pub(super) buffer: WlBuffer,
    /// Its width and height in pixels.
    pub(super) size: (u32, u32),
    /// The pixel that points.
    pub(super) tip: (u32, u32),
    /// How many of its pixels make a logical one.
    pub(super) scale: u32,
    /// Owns the pixels of the buffer.
    _memory: OutgoingBuffer,
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// The cursors of the theme that were used so far.
#[derive(Default)]
pub(super) struct Theme {
    /// Each cursor at a scale, or nothing where the theme has none.
    pictures: Vec<(Cursor, u32, Option<Picture>)>,
}

impl Theme {
    /// Returns the picture of `cursor` for a window at `scale`, or that of the
    /// default cursor if the theme lacks it.
    pub(super) fn picture(
        &mut self,
        shell: &Shell,
        cursor: Cursor,
        scale: u32,
    ) -> Option<&Picture> {
        let wanted = [cursor, Cursor::Default];
        let at = wanted.iter().find_map(|cursor| {
            let at = self.load(shell, *cursor, scale);
            self.pictures[at].2.is_some().then_some(at)
        })?;
        self.pictures[at].2.as_ref()
    }

    /// Returns the place of `cursor` at `scale`, which it reads the first time.
    fn load(&mut self, shell: &Shell, cursor: Cursor, scale: u32) -> usize {
        let mut each = self.pictures.iter();
        if let Some(at) = each.position(|(known, at, _)| (*known, *at) == (cursor, scale)) {
            return at;
        }
        let size = number("XCURSOR_SIZE").unwrap_or(SIZE);
        let picture = read(cursor, size.saturating_mul(scale))
            .and_then(|image| shell.cursor_picture(&image, scale));
        self.pictures.push((cursor, scale, picture));
        self.pictures.len() - 1
    }
}

/// Reads a size from the environment.
fn number(name: &str) -> Option<u32> {
    let number = std::env::var(name).ok()?.parse().ok()?;
    (1..=512).contains(&number).then_some(number)
}

/// Reads the image of `cursor` whose size is closest to `size`.
fn read(cursor: Cursor, size: u32) -> Option<Image> {
    let theme = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| String::from("default"));
    let theme = CursorTheme::load(&theme);
    let path = names(cursor)
        .iter()
        .find_map(|name| theme.load_icon(name))?;
    let images = parse_xcursor(&std::fs::read(path).ok()?)?;
    images
        .into_iter()
        .min_by_key(|image| image.size.abs_diff(size))
}

/// Returns what themes call `cursor`, today's name first.
fn names(cursor: Cursor) -> &'static [&'static str] {
    match cursor {
        Cursor::Pointer => &["pointer", "hand2", "hand1"],
        Cursor::Text => &["text", "xterm"],
        Cursor::ColumnResize => &["col-resize", "sb_h_double_arrow"],
        Cursor::RowResize => &["row-resize", "sb_v_double_arrow"],
        Cursor::Resize(edge) => match edge {
            ResizeEdge::North => &["n-resize", "top_side"],
            ResizeEdge::South => &["s-resize", "bottom_side"],
            ResizeEdge::East => &["e-resize", "right_side"],
            ResizeEdge::West => &["w-resize", "left_side"],
            ResizeEdge::NorthEast => &["ne-resize", "top_right_corner"],
            ResizeEdge::NorthWest => &["nw-resize", "top_left_corner"],
            ResizeEdge::SouthEast => &["se-resize", "bottom_right_corner"],
            ResizeEdge::SouthWest => &["sw-resize", "bottom_left_corner"],
        },
        _ => &["default", "left_ptr"],
    }
}

impl Shell {
    /// Hands `image` to the compositor for a window at `scale`. One that is no
    /// whole number of logical pixels counts as an image at scale 1, because
    /// the protocol allows no other.
    fn cursor_picture(&self, image: &Image, scale: u32) -> Option<Picture> {
        let size = (image.width, image.height);
        let mut memory = OutgoingBuffer::new(size.0, size.1).ok()?;
        let (pixels, _) = image.pixels_rgba.as_chunks::<4>();
        let pixels: Vec<u32> = pixels.iter().map(|one| u32::from_le_bytes(*one)).collect();
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        memory.write(&pixels, &[whole]).ok()?;
        let released = Arc::new(AtomicBool::new(false));
        let fits = size.0.is_multiple_of(scale) && size.1.is_multiple_of(scale);
        Some(Picture {
            buffer: self.buffer(&memory, size, Format::Argb8888, released),
            size,
            tip: (image.xhot, image.yhot),
            scale: if fits { scale } else { 1 },
            _memory: memory,
        })
    }
}
