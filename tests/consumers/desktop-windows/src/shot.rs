//! Screenshots and the colors in them.

use std::fs::File;
use std::io::{BufReader, Write};
use std::path::Path;

use png::{BitDepth, ColorType, Decoder, Encoder, Transformations};

use crate::desktop;

/// A color as red, green and blue.
pub type Rgb = [u8; 3];

/// How far a channel may be off, because the system converts the colors for
/// the screen.
const TOLERANCE: u8 = 28;

/// The pixels of the whole screen.
pub struct Shot {
    width: usize,
    pixels: Vec<Rgb>,
}

impl Shot {
    /// Takes a screenshot, keeps it as the PNG file `path` and reads it.
    pub fn take(path: &Path) -> Result<Self, String> {
        desktop::screenshot(path)?;
        Self::read(path).map_err(|error| format!("the screenshot is unreadable: {error}"))
    }

    fn read(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let mut decoder = Decoder::new(BufReader::new(File::open(path)?));
        decoder.set_transformations(Transformations::normalize_to_color8());
        let mut reader = decoder.read_info()?;
        let mut bytes = vec![0; reader.output_buffer_size().ok_or("it is too large")?];
        let info = reader.next_frame(&mut bytes)?;
        let samples = info.color_type.samples();
        if samples < 3 {
            return Err("it has no colors".into());
        }
        let pixels = bytes[..info.buffer_size()].chunks_exact(samples);
        Ok(Self {
            width: info.width as usize,
            pixels: pixels.map(|p| [p[0], p[1], p[2]]).collect(),
        })
    }

    /// Counts the pixels that have about the color `color`.
    pub fn count(&self, color: Rgb) -> usize {
        let near = |pixel: &&Rgb| near(**pixel, color, TOLERANCE);
        self.pixels.iter().filter(near).count()
    }

    /// Returns the color at a point of the screen.
    pub fn at(&self, (x, y): (usize, usize)) -> Option<Rgb> {
        let row = self.pixels.chunks_exact(self.width).nth(y)?;
        row.get(x).copied()
    }
}

/// Returns the width of the PNG file `path` and its pixels with their alpha.
pub fn read_picture(path: &str) -> Result<(u32, Vec<u8>), Box<dyn std::error::Error>> {
    let mut reader = Decoder::new(BufReader::new(File::open(path)?)).read_info()?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or("it is too large")?];
    let info = reader.next_frame(&mut bytes)?;
    bytes.truncate(info.buffer_size());
    Ok((info.width, bytes))
}

/// Writes a square picture into the PNG file `path`, with the `pixels` that are there
/// even if that is not all of them.
pub fn write_picture(
    path: &str,
    side: u32,
    pixels: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = Encoder::new(File::create(path)?, side, side);
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let mut rows = writer.stream_writer()?;
    rows.write_all(pixels)?;
    let _ = rows.finish();
    Ok(())
}

/// Returns whether no channel of the two colors is more than `tolerance` apart.
pub fn near(one: Rgb, other: Rgb, tolerance: u8) -> bool {
    let mut channels = one.iter().zip(other);
    channels.all(|(one, other)| one.abs_diff(other) <= tolerance)
}
