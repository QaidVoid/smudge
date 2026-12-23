//! The bitmaps that Java keeps for the pictures, each under a number.
//!
//! Rust fills a bitmap once and Java copies it, together with the picture
//! that draws it first. A strip of glyphs is copied again when it got more of
//! them. The number of a bitmap that is gone goes to a later one, for which
//! Java makes a new object, because Android can still draw the old one.

use std::cell::Cell;

use smudge_core::image::Image;

use crate::encode::Stream;
use crate::wire;

/// The bitmaps by number, and what Java does not know of them yet.
#[derive(Default)]
pub(crate) struct Bitmaps {
    places: Vec<Place>,
    /// The places whose change Java learns with the next picture.
    changed: Vec<usize>,
    /// The number of the current picture.
    picture: u64,
}

/// One number.
#[derive(Default)]
struct Place {
    bitmap: Option<Bitmap>,
    change: Change,
    /// The picture that brought the bitmap.
    made: u64,
    /// The last picture with a part that Java kept and that draws from it.
    used: u64,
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
    /// The pixels, or nothing once Java has them, unless they are kept.
    pixels: Pixels,
    /// Whether the pixels stay after Java has them.
    kept: bool,
}

/// The memory with the pixels of a bitmap.
pub(crate) enum Pixels {
    /// Java has a buffer over them, so they only change through the cells.
    Own(Vec<Cell<u8>>),
    /// The colors of an image, which never change.
    Image(Image),
}

impl Pixels {
    /// Copies the bytes into memory that Java can have a buffer over.
    pub(crate) fn new(pixels: impl IntoIterator<Item = u8>) -> Pixels {
        Pixels::Own(pixels.into_iter().map(Cell::new).collect())
    }

    /// Returns where the pixels are, and how many bytes.
    pub(crate) fn memory(&self) -> (*const u8, usize) {
        match self {
            Pixels::Own(pixels) => (pixels.as_ptr().cast(), pixels.len()),
            Pixels::Image(image) => (image.pixels().as_ptr(), image.pixels().len()),
        }
    }
}

impl Bitmaps {
    /// Starts the next picture. Java has copied the last one, so its
    /// pixels are let go, unless they are kept.
    pub(crate) fn begin(&mut self) {
        self.picture += 1;
        for place in self.changed.drain(..) {
            let place = &mut self.places[place];
            place.change = Change::None;
            if let Some(bitmap) = place.bitmap.as_mut().filter(|bitmap| !bitmap.kept) {
                bitmap.pixels = Pixels::Own(Vec::new());
            }
        }
    }

    /// Adds a bitmap and returns its number. Its pixels are `kept` until
    /// it goes, or only until Java has them.
    pub(crate) fn add(
        &mut self,
        (width, height): (u32, u32),
        color: bool,
        pixels: Pixels,
        kept: bool,
    ) -> usize {
        let free = self.places.iter().position(|place| place.bitmap.is_none());
        let number = free.unwrap_or(self.places.len());
        if free.is_none() {
            self.places.push(Place::default());
        }
        let place = &mut self.places[number];
        (place.made, place.used) = (self.picture, 0);
        place.bitmap = Some(Bitmap {
            width,
            height,
            color,
            pixels,
            kept,
        });
        self.change(number, Change::Replaced);
        number
    }

    /// Returns the number of the current picture.
    pub(crate) fn picture(&self) -> u64 {
        self.picture
    }

    /// Returns the picture that brought a bitmap, or `None` when it is gone.
    pub(crate) fn made(&self, number: usize) -> Option<u64> {
        let place = self.places.get(number)?;
        place.bitmap.as_ref().map(|_| place.made)
    }

    /// Returns the last picture with a kept part that draws from a bitmap.
    pub(crate) fn used(&self, number: usize) -> u64 {
        self.places[number].used
    }

    /// Notes that the picture shows a kept part that draws from a bitmap.
    pub(crate) fn keep(&mut self, number: usize) {
        self.places[number].used = self.picture;
    }

    /// Lends the pixels of a bitmap that keeps them, which are about to change.
    pub(crate) fn pixels(&mut self, number: usize) -> &[Cell<u8>] {
        if self.places[number].change == Change::None {
            self.change(number, Change::Grown);
        }
        self.kept(number)
    }

    /// Lends the pixels of a bitmap that keeps them.
    pub(crate) fn kept(&self, number: usize) -> &[Cell<u8>] {
        match &self.places[number].bitmap {
            Some(Bitmap {
                pixels: Pixels::Own(pixels),
                ..
            }) => pixels,
            _ => &[],
        }
    }

    /// Notes that the pixels of a bitmap can go once Java has them.
    pub(crate) fn close(&mut self, number: usize) {
        let place = &mut self.places[number];
        if let Some(bitmap) = &mut place.bitmap {
            bitmap.kept = false;
            if place.change == Change::None {
                bitmap.pixels = Pixels::Own(Vec::new());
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
    pub(crate) fn changed(&self, number: usize) -> Option<&Pixels> {
        let bitmap = self.places.get(number)?.bitmap.as_ref()?;
        Some(&bitmap.pixels)
    }
}
