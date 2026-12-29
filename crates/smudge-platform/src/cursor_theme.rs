//! The pictures of the person's cursor theme.

use smudge_core::window::{Cursor, ResizeEdge};
use xcursor::CursorTheme;
use xcursor::parser::{Image, parse_xcursor};

/// The size of a cursor in logical pixels where the person chose none.
pub(crate) const SIZE: u32 = 24;

/// Returns the size that the person chose in the environment.
pub(crate) fn chosen_size() -> Option<u32> {
    sensible(&std::env::var("XCURSOR_SIZE").ok()?)
}

/// Returns the size that `text` names, if a cursor can have it.
pub(crate) fn sensible(text: &str) -> Option<u32> {
    let size = text.trim().parse().ok()?;
    (1..=512).contains(&size).then_some(size)
}

/// Reads the image of `cursor` whose size is closest to `size`, from the theme that the
/// environment names, or else from `theme`.
pub(crate) fn read(cursor: Cursor, theme: Option<&str>, size: u32) -> Option<Image> {
    let chosen = std::env::var("XCURSOR_THEME").ok();
    let theme = CursorTheme::load(chosen.as_deref().or(theme).unwrap_or("default"));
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
