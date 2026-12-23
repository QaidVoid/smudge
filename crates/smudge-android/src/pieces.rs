//! The parts of the picture that Java keeps drawn, each under a number.
//!
//! The display list names the parts that draw the same as before. The commands
//! of such a part reach Java once, and later pictures only place it. It counts
//! as gone when a bitmap or a path that it draws from goes, so it never holds
//! one back, and then the next picture that shows it brings it again.

use std::collections::HashMap;

use smudge_core::geometry::PixelRect;
use smudge_core::tree::WidgetId;

use crate::bitmaps::Bitmaps;
use crate::encode::Stream;
use crate::paths::Paths;
use crate::wire;

/// How many pictures a part stays that does not show, for a list that turns
/// back or a page that comes again at once.
const UNSEEN: u64 = 8;

/// How far a part may lie from the pixels it was drawn on, for lengths that are
/// rounded in another place.
const NEAR: f64 = 1.0 / 1024.0;

/// A part of the picture as Java has it.
#[derive(Default)]
pub(crate) struct Piece {
    pub(crate) version: u64,
    pub(crate) number: i32,
    /// Where its own pixels start, from the place of its node.
    pub(crate) start: [f64; 2],
    /// The place of its node in each direction in which something of it reaches
    /// the end of the layout, and so the end of the surface wherever that is.
    pub(crate) bound: [Option<f32>; 2],
    /// The right and bottom ends of its operations and clips, from the place of
    /// its node, in logical pixels.
    pub(crate) rims: Vec<[f32; 2]>,
    /// The pixels of its own that it draws on.
    pub(crate) drawn: PixelRect,
    /// The same, rounded to whole ones.
    pub(crate) shape: PixelRect,
    /// The part of them on which its shapes overlap.
    pub(crate) twice: PixelRect,
    /// How many of its operations are missing.
    pub(crate) skipped: u32,
    /// The bitmaps it draws from, with the pictures that brought them.
    pub(crate) bitmaps: Vec<(usize, u64)>,
    /// The paths it draws.
    pub(crate) paths: Vec<usize>,
}

impl Piece {
    /// Returns where its pixels start on the surface when its node is at
    /// `place`, or `None` when they would not fall on whole ones.
    pub(crate) fn origin(&self, place: [f64; 2]) -> Option<[i32; 2]> {
        let [x, y] = [0, 1].map(|axis| place[axis] + self.start[axis]);
        let whole = |at: f64| (at - at.round()).abs() < NEAR;
        (whole(x) && whole(y)).then_some([x.round() as i32, y.round() as i32])
    }

    /// Returns whether all bitmaps are there that it draws from.
    fn whole(&self, bitmaps: &Bitmaps) -> bool {
        let mut sources = self.bitmaps.iter();
        sources.all(|&(number, made)| bitmaps.made(number) == Some(made))
    }
}

/// The parts by their nodes.
#[derive(Default)]
pub(crate) struct Pieces {
    /// Each with the last picture that showed it.
    entries: HashMap<WidgetId, (Piece, u64)>,
    /// How many numbers were given.
    count: i32,
    /// The numbers that no part has.
    free: Vec<i32>,
    /// The numbers that Java lets go with the next picture.
    gone: Vec<i32>,
    /// The integers of [`wire::KEEP`] for each part that the picture brings.
    made: Vec<[i32; 7]>,
    /// The number of the current picture.
    picture: u64,
}

impl Pieces {
    /// Starts the next picture.
    pub(crate) fn begin(&mut self) {
        self.picture += 1;
        self.free.append(&mut self.gone);
    }

    /// Returns the part that `id` has in this version. Lets it go when it is
    /// another one or lost what it draws from.
    pub(crate) fn find(&mut self, id: WidgetId, version: u64, bitmaps: &Bitmaps) -> Option<&Piece> {
        let (piece, _) = self.entries.get(&id)?;
        if piece.version != version || !piece.whole(bitmaps) {
            self.remove(id);
        }
        self.entries.get(&id).map(|(piece, _)| piece)
    }

    /// Notes that the picture shows the part of `id`, with what it draws from.
    pub(crate) fn shows(&mut self, id: WidgetId, bitmaps: &mut Bitmaps, paths: &mut Paths) {
        if let Some((piece, used)) = self.entries.get_mut(&id) {
            *used = self.picture;
            piece
                .bitmaps
                .iter()
                .for_each(|&(number, _)| bitmaps.keep(number));
            piece.paths.iter().for_each(|&number| paths.keep(number));
        }
    }

    /// Returns the number for a new part.
    pub(crate) fn number(&mut self) -> i32 {
        self.free.pop().unwrap_or_else(|| {
            self.count += 1;
            self.count - 1
        })
    }

    /// Keeps a part for `id`, whose [`wire::KEEP`] is `made`.
    pub(crate) fn keep(&mut self, id: WidgetId, piece: Piece, made: [i32; 7]) {
        self.entries.insert(id, (piece, self.picture));
        self.made.push(made);
    }

    /// Lets the part of `id` go.
    pub(crate) fn remove(&mut self, id: WidgetId) {
        if let Some((piece, _)) = self.entries.remove(&id) {
            self.gone.push(piece.number);
        }
    }

    /// Lets all parts go.
    pub(crate) fn clear(&mut self) {
        for (_, (piece, _)) in self.entries.drain() {
            self.gone.push(piece.number);
        }
    }

    /// Ends the picture, lets parts go that did not show for a while or lost
    /// what they draw from, and writes what changed.
    pub(crate) fn write(&mut self, bitmaps: &Bitmaps, ints: &mut Stream<i32>) {
        let (gone, picture) = (&mut self.gone, self.picture);
        self.entries.retain(|_, (piece, used)| {
            if *used == picture {
                return true;
            }
            let kept = picture - *used < UNSEEN && piece.paths.is_empty() && piece.whole(bitmaps);
            if !kept {
                gone.push(piece.number);
            }
            kept
        });
        for number in &self.gone {
            ints.put([wire::DROP, *number]);
        }
        for made in self.made.drain(..) {
            ints.put([wire::KEEP]);
            ints.put(made);
        }
    }
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
