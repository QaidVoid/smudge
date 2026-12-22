//! The bitmaps that Java keeps for the pictures, each under a number.
//!
//! Rust fills a bitmap once and Java copies it, together with the picture
//! that draws it first. A strip of glyphs is copied again when it got more of
//! them. The number of a bitmap that is gone goes to a later one, for which
//! Java makes a new object, because Android can still draw the old one.

use std::cell::Cell;

use crate::encode::Stream;
use crate::wire;

/// The bitmaps by number, and what Java does not know of them yet.
#[derive(Default)]
pub(crate) struct Bitmaps {
    places: Vec<Place>,
    /// The places whose change Java learns with the next picture.
    changed: Vec<usize>,
}

/// One number.
#[derive(Default)]
struct Place {
    bitmap: Option<Bitmap>,
    change: Change,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Change {
    #[default]
    None,
    /// The bitmap is a new one, or gone.
    Replaced,
    /// The bitmap got more pixels.
    Grown,
}

/// One bitmap.
struct Bitmap {
    width: u32,
    height: u32,
    /// Whether a pixel is four bytes of premultiplied RGBA instead of one
    /// byte of coverage.
    color: bool,
    /// The pixels, or nothing once Java has them, unless they are kept. Java
    /// has a buffer over them, so they only change through the cells.
    pixels: Vec<Cell<u8>>,
    /// Whether the pixels stay after Java has them.
    kept: bool,
}

impl Bitmaps {
    /// Starts the next picture. Java has copied the last one, so its
    /// pixels are let go, unless they are kept.
    pub(crate) fn begin(&mut self) {
        for place in self.changed.drain(..) {
            let place = &mut self.places[place];
            place.change = Change::None;
            if let Some(bitmap) = place.bitmap.as_mut().filter(|bitmap| !bitmap.kept) {
                bitmap.pixels = Vec::new();
            }
        }
    }

    /// Adds a bitmap and returns its number. Its pixels are `kept` until
    /// it goes, or only until Java has them.
    pub(crate) fn add(
        &mut self,
        (width, height): (u32, u32),
        color: bool,
        pixels: Vec<Cell<u8>>,
        kept: bool,
    ) -> usize {
        let free = self.places.iter().position(|place| place.bitmap.is_none());
        let number = free.unwrap_or(self.places.len());
        if free.is_none() {
            self.places.push(Place::default());
        }
        self.places[number].bitmap = Some(Bitmap {
            width,
            height,
            color,
            pixels,
            kept,
        });
        self.change(number, Change::Replaced);
        number
    }

    /// Lends the pixels of a bitmap that keeps them, which are about to change.
    pub(crate) fn pixels(&mut self, number: usize) -> &[Cell<u8>] {
        if self.places[number].change == Change::None {
            self.change(number, Change::Grown);
        }
        self.places[number]
            .bitmap
            .as_ref()
            .map_or(&[], |bitmap| &bitmap.pixels)
    }

    /// Lends the pixels of a bitmap that keeps them.
    pub(crate) fn kept(&self, number: usize) -> &[Cell<u8>] {
        let bitmap = self.places[number].bitmap.as_ref();
        bitmap.map_or(&[], |bitmap| &bitmap.pixels)
    }

    /// Notes that the pixels of a bitmap can go once Java has them.
    pub(crate) fn close(&mut self, number: usize) {
        let place = &mut self.places[number];
        if let Some(bitmap) = &mut place.bitmap {
            bitmap.kept = false;
            if place.change == Change::None {
                bitmap.pixels = Vec::new();
            }
        }
    }

    /// Removes a bitmap, which no later picture draws.
    pub(crate) fn remove(&mut self, number: usize) {
        self.places[number].bitmap = None;
        self.change(number, Change::Replaced);
    }

    fn change(&mut self, number: usize, change: Change) {
        let place = &mut self.places[number];
        if place.change == Change::None {
            self.changed.push(number);
        }
        place.change = change;
    }

    /// Writes what Java has to do before it draws the picture.
    pub(crate) fn write(&self, ints: &mut Stream<i32>) {
        for &number in &self.changed {
            let place = &self.places[number];
            let name = number as i32;
            match &place.bitmap {
                None => ints.put([wire::FREE, name]),
                Some(_) if place.change == Change::Grown => ints.put([wire::REFILL, name]),
                Some(bitmap) => ints.put([
                    wire::BITMAP,
                    name,
                    bitmap.width as i32,
                    bitmap.height as i32,
                    i32::from(bitmap.color),
                ]),
            }
        }
    }

    /// Lends the pixels of a bitmap that the last picture changed, or nothing
    /// for any other number.
    pub(crate) fn changed(&self, number: usize) -> &[Cell<u8>] {
        self.places
            .get(number)
            .and_then(|place| place.bitmap.as_ref())
            .map_or(&[], |bitmap| &bitmap.pixels)
    }
}
