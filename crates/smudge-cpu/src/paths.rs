//! What the CPU renderer keeps of the paths that it draws.
//!
//! A path is always rasterized as a whole, so that every part of it has the
//! bytes that a full repaint gives it. A frame that repaints a small part of a
//! large path, such as a crosshair over the line of a chart, would pay for the
//! whole line each time. So the renderer keeps the pixels of such a path until
//! it changes or goes unused. On the web it keeps none, because the code for it
//! would be downloaded by every app.

use std::sync::Arc;

use smudge_core::geometry::{PixelRect, Point};
use smudge_core::path::PathPaint;

/// How many paints pass between two looks at what is still in use.
const WINDOW: u32 = 32;

/// The fewest pixels that the bounds of a path cover for it to be kept.
const LEAST_AREA: u64 = 64 * 64;

/// The most paths that are kept.
const MOST_PATHS: usize = 8;

/// What decides the pixels of a path.
#[derive(Clone, PartialEq)]
pub(crate) struct PathKey {
    pub(crate) paint: Arc<PathPaint>,
    /// Whether the fill and the stroke are drawn.
    pub(crate) parts: (bool, bool),
    /// The pixels of the surface that its bounds cover.
    pub(crate) bounds: PixelRect,
    /// The place of its coordinates on the surface, in logical pixels.
    pub(crate) origin: Point,
    pub(crate) scale: f32,
}

/// The pixels of a path that have ink, row by row.
struct Ink {
    /// Where the pixels of each row start, and where the last ones end.
    rows: Vec<u32>,
    /// The column of each pixel within the bounds, with its premultiplied color.
    pixels: Vec<(u32, [u8; 4])>,
}

struct Kept {
    key: PathKey,
    /// What the path looks like, once it was drawn a second time.
    ink: Option<Ink>,
    /// Whether there was no room for its ink.
    is_refused: bool,
    /// Whether a paint drew it since the last look.
    is_used: bool,
}

/// The pixels a path is rasterized into, reused between paints, and those of the
/// paths that are kept.
///
/// The buffer covers a whole path, so one window-sized path would otherwise
/// hold a surface's worth of pixels on every thread that painted it. Every
/// [`WINDOW`] paints it shrinks to the largest path of those paints, so a path
/// drawn at least that often never allocates again, and an unused buffer or
/// path is gone within twice as many paints.
#[derive(Default)]
pub(crate) struct PathScratch {
    /// Premultiplied RGBA8 pixels of the last path, row-major.
    pixels: Vec<u8>,
    /// The most bytes a path needed since the buffer last shrank.
    largest: usize,
    /// The paints since the buffer last shrank.
    paints: u32,
    kept: Vec<Kept>,
}

/// Where the pixels of a path come from.
pub(crate) enum Source {
    /// They have to be rasterized. A number says which path keeps them.
    New(Option<usize>),
    /// The path with this number has them.
    Kept(usize),
}

impl PathScratch {
    /// Returns where the pixels of the path come from when a paint draws `area`
    /// of it.
    ///
    /// A path is kept from the second time that a paint draws less than half of
    /// its bounds, so one that changes in every frame costs nothing more.
    pub(crate) fn source(&mut self, key: &PathKey, area: PixelRect) -> Source {
        let whole = key.bounds.area();
        if cfg!(target_family = "wasm") || whole < LEAST_AREA {
            return Source::New(None);
        }
        let is_part = area.area() * 2 < whole;
        if let Some(at) = self.kept.iter().position(|kept| kept.key == *key) {
            let kept = &mut self.kept[at];
            kept.is_used = true;
            return match kept.ink {
                Some(_) => Source::Kept(at),
                None => Source::New((is_part && !kept.is_refused).then_some(at)),
            };
        }
        if is_part && self.kept.len() < MOST_PATHS {
            self.kept.push(Kept {
                key: key.clone(),
                ink: None,
                is_refused: false,
                is_used: true,
            });
        }
        Source::New(None)
    }

    /// Returns `length` transparent bytes for the next path.
    pub(crate) fn take(&mut self, length: usize) -> &mut [u8] {
        self.largest = self.largest.max(length);
        self.pixels.clear();
        self.pixels.resize(length, 0);
        &mut self.pixels
    }

    /// Returns the pixels of the last path.
    pub(crate) fn pixels(&self) -> &[[u8; 4]] {
        self.pixels.as_chunks().0
    }

    /// Keeps the pixels of the last path as those of the path with the number
    /// `at`, unless all kept ones would then need more memory than the
    /// `surface` pixels. Returns whether it did.
    pub(crate) fn keep(&mut self, at: usize, surface: u64) -> bool {
        let inks = self.kept.iter().filter_map(|kept| kept.ink.as_ref());
        let held: usize = inks.map(|ink| ink.pixels.len()).sum();
        let has_ink = |pixel: &&[u8; 4]| pixel[3] != 0;
        let count = self.pixels().iter().filter(has_ink).count();
        if (held + count) as u64 * 2 > surface {
            self.kept[at].is_refused = true;
            return false;
        }
        let PixelRect { width, height, .. } = self.kept[at].key.bounds;
        let mut ink = Ink {
            rows: Vec::with_capacity(height as usize + 1),
            pixels: Vec::with_capacity(count),
        };
        for row in self.pixels().chunks_exact(width as usize) {
            ink.rows.push(ink.pixels.len() as u32);
            let row = (0..).zip(row.iter().copied());
            ink.pixels.extend(row.filter(|(_, pixel)| pixel[3] != 0));
        }
        ink.rows.push(ink.pixels.len() as u32);
        self.kept[at].ink = Some(ink);
        true
    }

    /// Returns the pixels with ink in a row of the path with the number `at`,
    /// from the column `start` to before `end`. All count from its bounds.
    pub(crate) fn row(&self, at: usize, row: u32, start: u32, end: u32) -> &[(u32, [u8; 4])] {
        let Some(ink) = &self.kept[at].ink else {
            return &[];
        };
        let row = row as usize;
        let pixels = &ink.pixels[ink.rows[row] as usize..ink.rows[row + 1] as usize];
        let place = |column: u32| pixels.partition_point(|(x, _)| *x < column);
        &pixels[place(start)..place(end)]
    }

    /// Ends a paint, whether or not it drew a path, and lets go of what the
    /// last ones did not need when the paint is the last of its window.
    pub(crate) fn settle(&mut self) {
        self.paints += 1;
        if self.paints == WINDOW {
            self.pixels.clear();
            self.pixels.shrink_to(self.largest);
            self.largest = 0;
            self.paints = 0;
            if !cfg!(target_family = "wasm") {
                let is_used = |kept: &mut Kept| std::mem::take(&mut kept.is_used);
                self.kept.retain_mut(is_used);
            }
        }
    }

    /// Returns how many bytes the buffer holds.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.pixels.capacity()
    }

    /// Returns how many paths have kept pixels.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.kept.iter().filter(|kept| kept.ink.is_some()).count()
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
