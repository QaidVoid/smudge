//! The bitmaps of images and shadows, and the shaders that stretch images.
//!
//! An image reaches Java once, and its later uses name the bitmap. The masks
//! of shadows stand beside the images, because a screen has few of either.
//! The app has the pixels of an image anyway, so a copy that goes is cheap to
//! make again. After a picture the bitmaps may take a few times what it drew
//! from. When they take more, the ones that were unused for the longest time
//! go, and never one that the picture draws.

use std::collections::HashMap;
use std::ops::Range;

use smudge_core::geometry::PixelRect;
use smudge_core::image::Image;
use smudge_cpu::shadows::{self, Inset, ShadowKey};

use crate::bitmaps::{Bitmaps, Pixels};

/// The most memory for the bitmaps, in bytes of pixels. Only a picture that
/// draws from more passes it.
pub(crate) const LIMIT: usize = 64 << 20;

/// The memory that the bitmaps may take whatever the last picture drew.
const LEAST: usize = 4 << 20;

/// How many times the bitmaps of the last picture all of them may take.
const TIMES: usize = 3;

/// The longest side of a bitmap. Every device can draw one of this size.
const LARGEST: u32 = 4096;

/// How many parts of a pixel tell the sizes of shaders apart, which depend a
/// little on the place of the image.
const PARTS: f32 = 256.0;

/// What a bitmap shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    /// The colors of an image, by its number.
    Colors(u64),
    /// Only the alpha of an image, which a tint colors.
    Alpha(u64),
    Shadow(ShadowKey),
    /// The pixels of a shadow whose mask is too large to stretch.
    Sharp(Sharp),
    /// An inner shadow: its edges, radii, hole, the radius of the hole and its
    /// deviation in small parts of a pixel, and the size of the bitmap.
    Inset([i32; 14], (u32, u32)),
}

/// A shadow on the pixels that show it: its four edges around their corner,
/// the radius and the deviation of its blur in small parts of a pixel, and the
/// size of the area.
type Sharp = ([i32; 6], (u32, u32));

struct Entry {
    bitmap: usize,
    bytes: usize,
    /// The number of the last picture with a command that draws it.
    used: u64,
}

impl Entry {
    /// Returns the number of the last picture that shows it.
    fn used(&self, bitmaps: &Bitmaps) -> u64 {
        self.used.max(bitmaps.used(self.bitmap))
    }
}

/// The bitmaps by what they show.
pub(crate) struct Pictures {
    limit: usize,
    entries: HashMap<Key, Entry>,
    /// One clone of every image with a bitmap, by its number. It tells whether
    /// the app still has the image.
    images: HashMap<u64, Image>,
    shaders: Shaders,
    bytes: usize,
    /// The number of the current picture.
    picture: u64,
}

/// The numbers of the shaders that Java keeps, one for each bitmap in each
/// size.
#[derive(Default)]
struct Shaders {
    /// The number of each, and the last picture that drew with it.
    numbers: HashMap<(usize, [i32; 2]), (usize, u64)>,
    /// The numbers that no shader has.
    free: Vec<usize>,
}

impl Shaders {
    fn retain(&mut self, mut keep: impl FnMut(usize, u64) -> bool) {
        let free = &mut self.free;
        self.numbers.retain(|(bitmap, _), (number, used)| {
            let kept = keep(*bitmap, *used);
            if !kept {
                free.push(*number);
            }
            kept
        });
    }
}

impl Pictures {
    /// Creates a set without bitmaps, which then take up to `limit` bytes.
    pub(crate) fn new(limit: usize) -> Pictures {
        Pictures {
            limit,
            entries: HashMap::new(),
            images: HashMap::new(),
            shaders: Shaders::default(),
            bytes: 0,
            picture: 0,
        }
    }

    /// Starts the next picture, and lets the images go that the app dropped.
    pub(crate) fn begin(&mut self, bitmaps: &mut Bitmaps) {
        self.picture = bitmaps.picture();
        let dropped = self.images.extract_if(|_, image| !image.is_shared());
        for number in dropped.map(|(number, _)| number).collect::<Vec<_>>() {
            for key in [Key::Colors(number), Key::Alpha(number)] {
                self.remove(bitmaps, key);
            }
        }
    }

    fn remove(&mut self, bitmaps: &mut Bitmaps, key: Key) {
        let Some(entry) = self.entries.remove(&key) else {
            return;
        };
        bitmaps.remove(entry.bitmap);
        self.bytes -= entry.bytes;
        self.shaders.retain(|bitmap, _| bitmap != entry.bitmap);
        let (Key::Colors(number) | Key::Alpha(number)) = key else {
            return;
        };
        let [colors, alpha] = [Key::Colors(number), Key::Alpha(number)];
        if !self.entries.contains_key(&colors) && !self.entries.contains_key(&alpha) {
            self.images.remove(&number);
        }
    }

    /// Returns the bitmap with the colors of `image`, or with its alpha alone
    /// when it is `tinted`.
    pub(crate) fn image(&mut self, bitmaps: &mut Bitmaps, image: &Image, tinted: bool) -> usize {
        let size = shrunk(image);
        let whole = size == (image.width(), image.height());
        let key = if tinted {
            Key::Alpha(image.id())
        } else {
            Key::Colors(image.id())
        };
        self.images
            .entry(image.id())
            .or_insert_with(|| image.clone());
        self.find(bitmaps, key, size, || match (whole, tinted) {
            (true, true) => Pixels::new(image.pixels().iter().skip(3).step_by(4).copied()),
            (true, false) => Pixels::Image(image.clone()),
            (false, _) => {
                let channels = if tinted { 3..4 } else { 0..4 };
                Pixels::new(shrink(image, size, channels))
            }
        })
    }

    /// Returns the bitmap with the mask of a shadow.
    pub(crate) fn shadow(&mut self, bitmaps: &mut Bitmaps, key: ShadowKey) -> usize {
        self.find(bitmaps, Key::Shadow(key), key.size(), || {
            Pixels::new(key.mask())
        })
    }

    /// Returns the bitmap with the pixels of `area` that a shadow covers. Its
    /// lengths are the ones of [`shadows::mask`].
    pub(crate) fn sharp(
        &mut self,
        bitmaps: &mut Bitmaps,
        edges: [f32; 4],
        radius: f32,
        deviation: f32,
        area: PixelRect,
    ) -> usize {
        let [x, y] = [area.x, area.y].map(|corner| corner as f32);
        let [left, top, right, bottom] = edges;
        let lengths = [left - x, top - y, right - x, bottom - y, radius, deviation];
        let size = (area.width, area.height);
        let key = Key::Sharp((lengths.map(|length| (length * 1024.0).round() as i32), size));
        self.find(bitmaps, key, size, || {
            Pixels::new(shadows::mask(edges, radius, deviation, area))
        })
    }

    /// Returns the bitmap with the first pixels of an inner shadow.
    pub(crate) fn inset(
        &mut self,
        bitmaps: &mut Bitmaps,
        inset: &Inset,
        size: (u32, u32),
    ) -> usize {
        let mut lengths = [0; 14];
        let parts = inset.edges.iter().chain(&inset.radii).chain(&inset.hole);
        let parts = parts.chain([&inset.hole_radius, &inset.deviation]);
        for (length, part) in lengths.iter_mut().zip(parts) {
            *length = (part * 1024.0).round() as i32;
        }
        self.find(bitmaps, Key::Inset(lengths, size), size, || {
            Pixels::new(inset.mask(size))
        })
    }

    /// Returns the number of the shader that stretches a bitmap to this width
    /// and height.
    pub(crate) fn shader(&mut self, bitmap: usize, size: [f32; 2]) -> usize {
        let size = size.map(|length| (length * PARTS).round() as i32);
        let Shaders { numbers, free } = &mut self.shaders;
        let count = numbers.len() + free.len();
        let shader = numbers
            .entry((bitmap, size))
            .or_insert_with(|| (free.pop().unwrap_or(count), 0));
        shader.1 = self.picture;
        shader.0
    }

    fn find(
        &mut self,
        bitmaps: &mut Bitmaps,
        key: Key,
        size: (u32, u32),
        pixels: impl FnOnce() -> Pixels,
    ) -> usize {
        let entry = self.entries.entry(key).or_insert_with(|| {
            let color = matches!(key, Key::Colors(_));
            let bytes = size.0 as usize * size.1 as usize * if color { 4 } else { 1 };
            self.bytes += bytes;
            Entry {
                bitmap: bitmaps.add(size, color, pixels(), false),
                bytes,
                used: 0,
            }
        });
        entry.used = self.picture;
        entry.bitmap
    }

    /// Ends the picture, and lets bitmaps go that it does not draw until the
    /// rest is within the limit.
    pub(crate) fn end(&mut self, bitmaps: &mut Bitmaps) {
        let picture = self.picture;
        let drawn = self.entries.values();
        let drawn = drawn.filter(|entry| entry.used(bitmaps) == picture);
        let drawn: usize = drawn.map(|entry| entry.bytes).sum();
        let limit = (TIMES * drawn).max(LEAST).min(self.limit);
        while self.bytes > limit {
            let unused = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.used(bitmaps) < picture);
            let Some((&key, _)) = unused.min_by_key(|(_, entry)| entry.used(bitmaps)) else {
                break;
            };
            self.remove(bitmaps, key);
        }
        let shaders = &mut self.shaders;
        let drawn = shaders
            .numbers
            .values()
            .filter(|(_, used)| *used == picture);
        if shaders.numbers.len() > 16 + 4 * drawn.count() {
            shaders.retain(|_, used| used == picture);
        }
    }
}

/// Returns the size of the bitmap for an image, which is smaller than the
/// image if that is too large to draw.
fn shrunk(image: &Image) -> (u32, u32) {
    let (width, height) = (image.width(), image.height());
    let most = width.max(height);
    if most <= LARGEST {
        return (width, height);
    }
    let side = |side: u32| {
        let shrunk = u64::from(side) * u64::from(LARGEST) / u64::from(most);
        (shrunk as u32).max(1)
    };
    (side(width), side(height))
}

/// Returns some channels of an image in a smaller size, each pixel the mean of
/// the ones it stands for.
fn shrink(image: &Image, size: (u32, u32), channels: Range<usize>) -> Vec<u8> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let part = |place: u32, count: u32, length: usize| {
        let edge = |place: u32| place as usize * length / count as usize;
        edge(place)..edge(place + 1)
    };
    let mut shrunk = Vec::with_capacity(size.0 as usize * size.1 as usize * channels.len());
    for row in 0..size.1 {
        let rows = part(row, size.1, height);
        for column in 0..size.0 {
            let columns = part(column, size.0, width);
            let count = rows.len() * columns.len();
            let mut sums = [0; 4];
            for y in rows.clone() {
                let line = &image.pixels()[(y * width + columns.start) * 4..][..columns.len() * 4];
                for pixel in line.as_chunks::<4>().0 {
                    for (sum, channel) in sums.iter_mut().zip(pixel) {
                        *sum += usize::from(*channel);
                    }
                }
            }
            let means = sums[channels.clone()].iter();
            shrunk.extend(means.map(|sum| ((sum + count / 2) / count) as u8));
        }
    }
    shrunk
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
