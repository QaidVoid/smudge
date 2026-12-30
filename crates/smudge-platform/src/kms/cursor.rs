//! The pictures of the pointer, from the cursor theme of the machine or drawn here.

use smudge_core::window::Cursor;

use crate::cursor_theme;

/// The arrow for a machine without a cursor theme. `#` is its edge and `.` its body.
const ARROW: [&str; 16] = [
    "#          ",
    "##         ",
    "#.#        ",
    "#..#       ",
    "#...#      ",
    "#....#     ",
    "#.....#    ",
    "#......#   ",
    "#.......#  ",
    "#........# ",
    "#.....#####",
    "#..#..#    ",
    "#.# #..#   ",
    "##  #..#   ",
    "#    #..#  ",
    "      ##   ",
];

/// One picture of the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picture {
    /// Its width and height in pixels.
    pub(super) size: (u32, u32),
    /// The pixel that points.
    pub(super) tip: (u32, u32),
    /// Its rows, as `0xAARRGGBB` with the colors multiplied by the alpha.
    pub(super) pixels: Vec<u32>,
}

impl Picture {
    /// Returns what `cursor` looks like where `scale` pixels make a logical one.
    pub(super) fn of(cursor: Cursor, scale: f32) -> Picture {
        let size = cursor_theme::chosen_size().unwrap_or(cursor_theme::SIZE);
        let size = (size as f32 * scale).round() as u32;
        let read = |cursor| cursor_theme::read(cursor, None, size);
        let image = read(cursor).or_else(|| read(Cursor::Default));
        let image = image.filter(|image| {
            let pixels = u64::from(image.width) * u64::from(image.height);
            pixels > 0 && image.pixels_rgba.len() as u64 == pixels * 4
        });
        image.map_or_else(
            || Picture::arrow(scale.round().max(1.0) as u32),
            |image| Picture {
                size: (image.width, image.height),
                tip: (image.xhot, image.yhot),
                pixels: {
                    let (pixels, _) = image.pixels_rgba.as_chunks::<4>();
                    pixels.iter().map(|one| u32::from_le_bytes(*one)).collect()
                },
            },
        )
    }

    /// Draws the arrow, each of its pixels `scale` wide and high.
    fn arrow(scale: u32) -> Picture {
        let mut pixels = Vec::new();
        for row in ARROW {
            let row = row.bytes().map(|pixel| match pixel {
                b'#' => 0xff00_0000,
                b'.' => 0xffff_ffff,
                _ => 0,
            });
            let row = row.flat_map(|pixel| std::iter::repeat_n(pixel, scale as usize));
            let row: Vec<u32> = row.collect();
            for _ in 0..scale {
                pixels.extend_from_slice(&row);
            }
        }
        Picture {
            size: (ARROW[0].len() as u32 * scale, ARROW.len() as u32 * scale),
            tip: (0, 0),
            pixels,
        }
    }
}
