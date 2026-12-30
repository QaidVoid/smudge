//! Screenshots and the colors in them.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use png::{Decoder, Transformations};

use crate::desktop;

/// A color as red, green and blue.
pub type Rgb = [u8; 3];

/// How far a channel may be off, because the system converts the colors for
/// the screen.
const TOLERANCE: u8 = 28;

/// The pixels of the whole screen.
pub struct Shot(Vec<Rgb>);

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
        Ok(Self(pixels.map(|p| [p[0], p[1], p[2]]).collect()))
    }

    /// Returns how many pixels the screenshot has.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Counts the pixels that have about the color `color`.
    pub fn count(&self, color: Rgb) -> usize {
        let near = |pixel: &&Rgb| {
            let mut channels = pixel.iter().zip(color);
            channels.all(|(have, want)| have.abs_diff(want) <= TOLERANCE)
        };
        self.0.iter().filter(near).count()
    }
}
