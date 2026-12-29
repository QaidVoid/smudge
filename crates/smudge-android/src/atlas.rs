//! Glyphs in pages, which are bitmaps that Android keeps on the GPU.
//!
//! A glyph is rasterized once, by the code that draws it on the desktop, and
//! copied from its page after that. It first goes into a strip, a low page, so
//! a frame with one new glyph sends little. Strips that together fill a whole
//! page become one, so text draws from few pages.
//!
//! The pages have a limit. The one that was unused for the longest time makes
//! room for a new one, and its glyphs are rasterized again when text needs
//! them.

use std::cell::Cell;
use std::collections::HashMap;

use smudge_core::geometry::{Color, PixelRect, Point};
use smudge_core::paint::{GlyphRun, Shift};
use smudge_cpu::glyphs::{GlyphKey, GlyphMask, Glyphs};

use crate::bitmaps::{Bitmaps, Pixels};

/// The width and the height of a page.
const PAGE: u32 = 512;

/// The height of a strip for small text. A strip for larger text is as high as
/// one of its lines.
const STRIP: u32 = 64;

/// The most height of a strip that becomes a part of a whole page. Few glyphs
/// fit into a higher one, so it gains little from that.
const JOINED: u32 = PAGE / 4;

/// The longest side of a glyph that goes into a strip. A larger one gets a
/// bitmap of its own.
const LARGEST: u32 = 256;

/// The most memory all pages take, in bytes. Only a frame that shows more
/// than this passes it.
pub(crate) const LIMIT: usize = 8 << 20;

/// The most glyphs without pixels of their own that are remembered.
const MARKS: usize = 1 << 14;

/// How many bands of a glyph tell where its pixels are.
const BANDS: usize = 8;

/// The most coverage of a pixel that counts as free. Where one letter covers
/// so little of a pixel of another one, a faded color looks the same as a faded
/// layer.
const FREE: u8 = 16;

/// The most glyphs that [`touch`] compares.
const COMPARED: usize = 256;

/// A run as an operation draws it.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    pub(crate) run: &'a GlyphRun,
    pub(crate) origin: Point,
    pub(crate) ink: Color,
}

/// The glyphs of the pictures.
pub(crate) struct Atlas {
    glyphs: Glyphs,
    pages: Pages,
    /// The glyphs of the current run, before their pages are known.
    placed: Vec<(GlyphKey, i64, i64)>,
}

/// The pages, and where each glyph lies in them.
#[derive(Default)]
struct Pages {
    /// The pages by the number of their bitmap.
    list: Vec<Option<Page>>,
    entries: HashMap<GlyphKey, Entry>,
    /// How many entries are no [`Entry::Slot`].
    marks: usize,
    /// The strip that takes new coverage, and the one that takes new colors.
    open: [Option<usize>; 2],
    /// The number of the current frame.
    frame: u64,
    /// The memory of all pages.
    bytes: usize,
    /// The most memory that they take together.
    limit: usize,
    /// Whether new coverage, and new colors, go into whole pages in this frame.
    whole: [bool; 2],
}

/// What is known of a glyph.
#[derive(Clone, Copy)]
enum Entry {
    Slot(Slot),
    /// It shows nothing.
    Blank,
    /// Its pixels hold the color of the text, and lie under the key for it.
    Tinted,
    /// It lay outside every clip so far, so no page has it.
    Hidden(Extent),
}

/// The size of a glyph and where it lies around its origin.
#[derive(Clone, Copy)]
struct Extent {
    width: u32,
    height: u32,
    left: i32,
    top: i32,
}

/// How many columns are free at the left and at the right of each band of a
/// glyph, from its top to its bottom. Bands share a row where the height does
/// not divide. The default says that all of it can have pixels.
#[derive(Clone, Copy, Default)]
struct Gaps([[u8; 2]; BANDS]);

impl Gaps {
    fn new(mask: &GlyphMask<'_>) -> Gaps {
        let depth = depth(mask.color);
        let (width, height) = (mask.width as usize, mask.height as usize);
        Gaps(std::array::from_fn(|band| {
            let rows = band * height / BANDS..((band + 1) * height).div_ceil(BANDS);
            let covers = |column: &usize| {
                rows.clone()
                    .any(|row| mask.pixels[(row * width + column + 1) * depth - 1] > FREE)
            };
            let left = (0..width).find(covers).unwrap_or(width);
            let right = (0..width).rev().find(covers);
            let right = right.map_or(width, |last| width - 1 - last);
            [left, right].map(|gap| gap.min(255) as u8)
        }))
    }

    /// Returns the areas between `edges` that can have pixels.
    fn areas(self, [left, top, right, bottom]: [f32; 4]) -> impl Iterator<Item = [f32; 4]> {
        let height = bottom - top;
        let row = move |band: usize| height * band as f32 / BANDS as f32;
        (0..BANDS).zip(self.0).map(move |(band, gaps)| {
            [
                left + f32::from(gaps[0]),
                top + row(band).floor(),
                right - f32::from(gaps[1]),
                top + row(band + 1).ceil(),
            ]
        })
    }
}

/// Where the pixels of a glyph lie.
#[derive(Clone, Copy)]
struct Slot {
    page: usize,
    x: u32,
    y: u32,
    extent: Extent,
    gaps: Gaps,
    /// The last frame that drew it.
    used: u64,
}

struct Page {
    height: u32,
    /// Whether it becomes a part of a whole page once it is full.
    strip: bool,
    bytes: usize,
    /// The bytes of its glyphs.
    filled: usize,
    /// The bytes of its glyphs that the frame [`Page::used`] drew.
    drawn: usize,
    /// The last frame with a command that draws from it.
    used: u64,
    color: bool,
    shelves: Vec<Shelf>,
}

/// Glyphs side by side in a page.
struct Shelf {
    y: u32,
    height: u32,
    /// Where the next glyph goes.
    x: u32,
}

/// The part of a glyph that shows, in whole pixels.
pub(crate) struct Quad {
    /// The number of the bitmap that holds it.
    pub(crate) bitmap: usize,
    /// Whether it has colors of its own.
    pub(crate) color: bool,
    /// The color of coverage, or white with the alpha of the text.
    pub(crate) tint: Color,
    /// The quads of a run that must not draw before the ones with a lower
    /// number. Coverage of one color looks the same in any order.
    pub(crate) turn: u32,
    /// Its left, top, right and bottom edges on the surface.
    pub(crate) edges: [f32; 4],
    /// Its left, top, right and bottom edges in the bitmap.
    pub(crate) source: [f32; 4],
    /// Where its pixels are between its edges.
    gaps: Gaps,
}

/// Returns whether two of the glyphs can cover a pixel together, which more
/// glyphs than [`COMPARED`] always can.
pub(crate) fn touch(quads: &[Quad]) -> bool {
    let meet = |one: [f32; 4], other: [f32; 4]| {
        (0..2).all(|axis| one[axis].max(other[axis]) < one[axis + 2].min(other[axis + 2]))
    };
    let touches = |one: &Quad, other: &Quad| {
        let ([left, top, right, bottom], edges) = (one.edges, other.edges);
        let near = (left < edges[2]) & (edges[0] < right) & (top < edges[3]) & (edges[1] < bottom);
        near && one.gaps.areas(one.edges).any(|area| {
            let mut areas = other.gaps.areas(other.edges);
            areas.any(|other| meet(area, other))
        })
    };
    let mut pairs = quads.iter().enumerate();
    quads.len() > COMPARED
        || pairs.any(|(at, one)| quads[at + 1..].iter().any(|other| touches(one, other)))
}

impl Atlas {
    /// Creates an atlas without pages, which then take up to `limit` bytes.
    pub(crate) fn new(limit: usize) -> Atlas {
        Atlas {
            glyphs: Glyphs::new(),
            pages: Pages {
                limit,
                ..Pages::default()
            },
            placed: Vec::new(),
        }
    }

    /// Starts the next frame. `whole` tells whether the last one asked for all
    /// glyphs that it showed, or left out the ones of kept parts. Returns
    /// whether the pages are within the limit. If not, the frame has to ask for
    /// all of them, so the next one knows what it can let go.
    pub(crate) fn begin(&mut self, bitmaps: &mut Bitmaps, whole: bool) -> bool {
        self.pages.begin(bitmaps, whole);
        self.pages.bytes <= self.pages.limit
    }

    /// Ends the frame, and lets pages go that it did not draw from until the
    /// rest is within the limit.
    pub(crate) fn end(&mut self, bitmaps: &mut Bitmaps) {
        self.pages.end(bitmaps);
    }

    /// Adds the glyphs of `text` that show inside `area` to `quads`.
    pub(crate) fn draw(
        &mut self,
        bitmaps: &mut Bitmaps,
        text: Text<'_>,
        scale: f32,
        shift: Shift,
        area: PixelRect,
        quads: &mut Vec<Quad>,
    ) {
        self.placed.clear();
        let placed = &mut self.placed;
        let Text { run, origin, ink } = text;
        self.glyphs
            .place(run, origin, ink, scale, shift, |key, x, y| {
                placed.push((key, x, y));
            });
        let [left, top] = [area.x, area.y].map(i64::from);
        let (right, bottom) = (left + i64::from(area.width), top + i64::from(area.height));
        let cut = |extent: Extent, x: i64, y: i64| {
            let (x, y) = (x + i64::from(extent.left), y + i64::from(extent.top));
            let edges = [
                x.max(left),
                y.max(top),
                (x + i64::from(extent.width)).min(right),
                (y + i64::from(extent.height)).min(bottom),
            ];
            (edges[0] < edges[2] && edges[1] < edges[3]).then_some((edges, x, y))
        };
        let mut turn = 0;
        let mut last: Option<(bool, [i64; 4])> = None;
        for &(key, x, y) in &self.placed {
            let shows = |extent| cut(extent, x, y).is_some();
            let Some(slot) = self
                .pages
                .slot(&mut self.glyphs, bitmaps, key, text, scale, shows)
            else {
                continue;
            };
            let Some((edges, x, y)) = cut(slot.extent, x, y) else {
                continue;
            };
            let color = self.pages.color(slot.page);
            let mut drawn = edges;
            if let Some((before, [x0, y0, x1, y1])) = last {
                let apart = edges[0] >= x1 || x0 >= edges[2] || edges[1] >= y1 || y0 >= edges[3];
                if before != color || color && !apart {
                    turn += 1;
                } else {
                    drawn = [
                        x0.min(drawn[0]),
                        y0.min(drawn[1]),
                        x1.max(drawn[2]),
                        y1.max(drawn[3]),
                    ];
                }
            }
            last = Some((color, drawn));
            let (across, down) = (i64::from(slot.x) - x, i64::from(slot.y) - y);
            let source = [
                edges[0] + across,
                edges[1] + down,
                edges[2] + across,
                edges[3] + down,
            ];
            quads.push(Quad {
                bitmap: slot.page,
                color,
                tint: if color {
                    Color::rgba(255, 255, 255, ink.a)
                } else {
                    ink
                },
                turn,
                gaps: if edges[2] - edges[0] == i64::from(slot.extent.width)
                    && edges[3] - edges[1] == i64::from(slot.extent.height)
                {
                    slot.gaps
                } else {
                    Gaps::default()
                },
                edges: edges.map(|edge| edge as f32),
                source: source.map(|edge| edge as f32),
            });
        }
    }
}

impl Pages {
    /// Starts the next frame, and makes whole pages of the strips that fill
    /// them.
    ///
    /// When the last frame needed at most half of the limit but drew from more
    /// pages than it allows, the ones it drew least from go too, until their
    /// glyphs fit into the limit in new pages. A page whose glyphs all show
    /// stays, so a picture that does not change packs its glyphs once.
    fn begin(&mut self, bitmaps: &mut Bitmaps, whole: bool) {
        self.join(bitmaps);
        let last = self.frame;
        self.frame = bitmaps.picture();
        let drawn = |page: &Page| if page.used == last { page.drawn } else { 0 };
        let all: usize = self.list.iter().flatten().map(drawn).sum();
        if self.bytes <= self.limit || !whole || all > self.limit / 2 {
            return;
        }
        let mut again = [0; 2];
        while self.bytes + self.needs(again) > self.limit {
            let least = self
                .numbered()
                .filter(|(_, page)| drawn(page) < page.filled)
                .min_by_key(|(_, page)| (drawn(page), page.used))
                .map(|(number, page)| (number, usize::from(page.color), drawn(page)));
            let Some((number, kind, drawn)) = least else {
                break;
            };
            again[kind] += drawn;
            self.remove(number, bitmaps);
        }
        self.whole = [0, 1].map(|kind| again[kind] > 0 && self.rows(kind, again[kind]) >= PAGE);
        for kind in [0, 1] {
            self.open[kind].take_if(|_| self.whole[kind]);
        }
        self.join(bitmaps);
    }

    /// Returns the memory that glyphs of these sizes, of coverage and of
    /// colors, take at most in new pages, if they fill half of them.
    fn needs(&self, glyphs: [usize; 2]) -> usize {
        let needs = |kind: usize| {
            let row = PAGE as usize * depth(kind == 1);
            let rows = (2 * glyphs[kind]).div_ceil(row);
            if self.rows(kind, glyphs[kind]) >= PAGE {
                rows.next_multiple_of(PAGE as usize) * row
            } else {
                rows * row
            }
        };
        needs(0) + needs(1)
    }

    /// Returns how high all strips of one kind are together, with new ones for
    /// glyphs of this size.
    fn rows(&self, kind: usize, glyphs: usize) -> u32 {
        let color = kind == 1;
        let pages = self.list.iter().flatten();
        let strips = pages.filter(|page| page.strip && page.color == color);
        let new = (2 * glyphs).div_ceil(PAGE as usize * depth(color));
        strips.map(|page| page.height).sum::<u32>() + new as u32
    }

    /// Lets the pages that the frame did not draw from go, the ones that were
    /// unused for the longest time first, until the rest is within the limit.
    fn end(&mut self, bitmaps: &mut Bitmaps) {
        while self.bytes > self.limit
            && let Some(number) = self.oldest(bitmaps, self.frame)
        {
            self.remove(number, bitmaps);
        }
        for kind in [0, 1] {
            if std::mem::take(&mut self.whole[kind])
                && let Some(number) = self.open[kind].take()
            {
                bitmaps.close(number);
            }
        }
    }

    /// Returns the page that was unused for the longest time, if no frame from
    /// `since` on drew from it.
    fn oldest(&self, bitmaps: &Bitmaps, since: u64) -> Option<usize> {
        self.numbered()
            .map(|(number, page)| (page.used.max(bitmaps.used(number)), number))
            .filter(|(used, _)| *used < since)
            .min_by_key(|(used, _)| *used)
            .map(|(_, number)| number)
    }

    /// Copies strips that are full into new pages, as many as they fill.
    fn join(&mut self, bitmaps: &mut Bitmaps) {
        for color in [false, true] {
            while self.join_page(color, bitmaps) {}
        }
    }

    /// Copies strips that are full into a new page, if they fill one, and
    /// returns whether they did.
    fn join_page(&mut self, color: bool, bitmaps: &mut Bitmaps) -> bool {
        let open = self.open[usize::from(color)];
        let full =
            |number: usize, page: &Page| page.strip && page.color == color && Some(number) != open;
        let strips = self.numbered().filter(|(number, page)| full(*number, page));
        if strips.map(|(_, page)| page.height).sum::<u32>() < PAGE {
            return false;
        }
        let pixels = blank(PAGE * PAGE, color);
        let row = PAGE as usize * depth(color);
        let mut whole = Page {
            height: 0,
            strip: false,
            bytes: pixels.len(),
            filled: 0,
            drawn: 0,
            used: 0,
            color,
            shelves: Vec::new(),
        };
        let mut tops = Vec::new();
        for (number, place) in self.list.iter_mut().enumerate() {
            let fits = |page: &mut Page| full(number, page) && whole.height + page.height <= PAGE;
            let Some(strip) = place.take_if(fits) else {
                continue;
            };
            let to = pixels[whole.height as usize * row..].iter();
            for (from, to) in bitmaps.kept(number).iter().zip(to) {
                to.set(from.get());
            }
            bitmaps.remove(number);
            tops.push((number, whole.height));
            if strip.used > whole.used {
                (whole.used, whole.drawn) = (strip.used, 0);
            }
            whole.drawn += if strip.used == whole.used {
                strip.drawn
            } else {
                0
            };
            whole.height += strip.height;
            whole.filled += strip.filled;
            self.bytes -= strip.bytes;
        }
        self.bytes += whole.bytes;
        let number = bitmaps.add((PAGE, PAGE), color, Pixels::Own(pixels), false);
        self.put(number, whole);
        for entry in self.entries.values_mut() {
            if let Entry::Slot(slot) = entry
                && let Some((_, top)) = tops.iter().find(|(strip, _)| *strip == slot.page)
            {
                (slot.page, slot.y) = (number, slot.y + top);
            }
        }
        true
    }

    fn put(&mut self, number: usize, page: Page) {
        if number >= self.list.len() {
            self.list.resize_with(number + 1, || None);
        }
        self.list[number] = Some(page);
    }

    fn numbered(&self) -> impl Iterator<Item = (usize, &Page)> {
        let pages = self.list.iter().enumerate();
        pages.filter_map(|(number, page)| Some((number, page.as_ref()?)))
    }

    fn color(&self, number: usize) -> bool {
        self.list[number].as_ref().is_some_and(|page| page.color)
    }

    /// Returns where the pixels of a glyph lie, after rasterizing them if no
    /// page has them, or `None` when it has none or does not show at all.
    fn slot(
        &mut self,
        glyphs: &mut Glyphs,
        bitmaps: &mut Bitmaps,
        mut key: GlyphKey,
        text: Text<'_>,
        scale: f32,
        shows: impl Fn(Extent) -> bool,
    ) -> Option<Slot> {
        let Text { run, ink, .. } = text;
        let mut entry = self.entries.get_mut(&key);
        if let Some(Entry::Tinted) = entry {
            key = key.tinted(ink);
            entry = self.entries.get_mut(&key);
        }
        match entry {
            Some(Entry::Slot(slot)) if !shows(slot.extent) => return None,
            Some(Entry::Slot(slot)) => {
                let first = slot.used != self.frame;
                slot.used = self.frame;
                let slot = *slot;
                if first {
                    self.draws(slot);
                }
                return Some(slot);
            }
            Some(Entry::Hidden(extent)) if shows(*extent) => {}
            Some(_) => return None,
            None => {}
        }
        let mask = glyphs.mask(key, run, ink);
        let Some(mask) = mask.filter(|mask| mask.width > 0 && mask.height > 0) else {
            self.mark(key, Entry::Blank);
            return None;
        };
        if mask.tinted {
            let tinted = key.tinted(ink);
            if tinted != key {
                self.mark(key, Entry::Tinted);
            }
            key = tinted;
        }
        let extent = Extent {
            width: mask.width,
            height: mask.height,
            left: mask.left,
            top: mask.top,
        };
        if !shows(extent) {
            self.mark(key, Entry::Hidden(extent));
            return None;
        }
        let line = (run.size * scale).ceil().max(0.0) as u32;
        let slot = self.fit(bitmaps, &mask, extent, line);
        self.entries.insert(key, Entry::Slot(slot));
        self.draws(slot);
        Some(slot)
    }

    /// Notes that the current frame draws the glyph in `slot`.
    fn draws(&mut self, slot: Slot) {
        if let Some(page) = &mut self.list[slot.page] {
            if page.used != self.frame {
                page.used = self.frame;
                page.drawn = 0;
            }
            let pixels = slot.extent.width as usize * slot.extent.height as usize;
            page.drawn += pixels * depth(page.color);
        }
    }

    /// Remembers a glyph without pixels, and forgets the ones before it when
    /// there are too many.
    fn mark(&mut self, key: GlyphKey, entry: Entry) {
        if self.marks == MARKS {
            self.marks = 0;
            self.entries
                .retain(|_, entry| matches!(entry, Entry::Slot(_)));
        }
        self.marks += 1;
        self.entries.insert(key, entry);
    }

    /// Copies the pixels of `mask` into a strip with room for them.
    fn fit(
        &mut self,
        bitmaps: &mut Bitmaps,
        mask: &GlyphMask<'_>,
        extent: Extent,
        line: u32,
    ) -> Slot {
        let size = (mask.width, mask.height);
        let (page, (x, y)) = if mask.width.max(mask.height) > LARGEST {
            let pixels = mask.pixels.iter().copied().map(Cell::new).collect();
            (self.add(bitmaps, size, mask.color, pixels, false), (0, 0))
        } else {
            let (page, (x, y)) = self.room(bitmaps, size, mask.color, line);
            let depth = depth(mask.color);
            let row = mask.width as usize * depth;
            let start = (y * PAGE + x) as usize * depth;
            let rows = bitmaps.pixels(page)[start..].chunks(PAGE as usize * depth);
            for (from, to) in mask.pixels.chunks_exact(row).zip(rows) {
                for (from, to) in from.iter().zip(to) {
                    to.set(*from);
                }
            }
            (page, (x, y))
        };
        if let Some(page) = &mut self.list[page] {
            page.filled += mask.pixels.len();
        }
        Slot {
            page,
            x,
            y,
            extent,
            gaps: Gaps::new(mask),
            used: self.frame,
        }
    }

    /// Returns a strip and the place in it for a glyph of this size, in a new
    /// strip when the open one has no room, which suits text with lines of this
    /// height. The full one never changes again,
    /// because Android can still draw from it.
    fn room(
        &mut self,
        bitmaps: &mut Bitmaps,
        size: (u32, u32),
        color: bool,
        line: u32,
    ) -> (usize, (u32, u32)) {
        let kind = usize::from(color);
        if let Some(number) = self.open[kind] {
            let page = self.list[number].as_mut();
            if let Some(place) = page.and_then(|page| page.room(size)) {
                return (number, place);
            }
            if self.list[number].as_ref().is_some_and(|page| !page.strip) {
                bitmaps.close(number);
            }
        }
        let line = (size.1.max(line.min(LARGEST)) + 2).next_multiple_of(8);
        let height = if self.whole[kind] {
            PAGE
        } else {
            line * (STRIP / line).max(1)
        };
        let pixels = blank(PAGE * height, color);
        let number = self.add(bitmaps, (PAGE, height), color, pixels, true);
        self.open[kind] = Some(number);
        let page = self.list[number].as_mut();
        let place = page.and_then(|page| page.room(size));
        (
            number,
            place.expect("an empty strip has room for the glyph it was made for"),
        )
    }

    /// Adds a page with these pixels, after pages made room for it that
    /// neither this frame nor the last one drew from. This frame can still get
    /// to the ones of the last.
    fn add(
        &mut self,
        bitmaps: &mut Bitmaps,
        size: (u32, u32),
        color: bool,
        pixels: Vec<Cell<u8>>,
        kept: bool,
    ) -> usize {
        let bytes = pixels.len();
        while self.bytes + bytes > self.limit
            && let Some(number) = self.oldest(bitmaps, self.frame - 1)
        {
            self.remove(number, bitmaps);
        }
        let number = bitmaps.add(size, color, Pixels::Own(pixels), kept);
        self.bytes += bytes;
        let page = Page {
            height: size.1,
            strip: kept && size.1 <= JOINED,
            bytes,
            filled: 0,
            drawn: 0,
            used: self.frame,
            color,
            shelves: Vec::new(),
        };
        self.put(number, page);
        number
    }

    /// Lets a page and its glyphs go.
    fn remove(&mut self, number: usize, bitmaps: &mut Bitmaps) {
        if let Some(page) = self.list[number].take() {
            self.bytes -= page.bytes;
        }
        for open in &mut self.open {
            open.take_if(|open| *open == number);
        }
        self.entries
            .retain(|_, entry| !matches!(entry, Entry::Slot(slot) if slot.page == number));
        bitmaps.remove(number);
    }
}

impl Page {
    /// Returns the place of a new glyph of this size, a pixel away from every
    /// other glyph and from the edges, or `None` when the page is full.
    ///
    /// A shelf that is much higher than the glyph is taken only when the page
    /// has no room for another shelf.
    fn room(&mut self, (width, height): (u32, u32)) -> Option<(u32, u32)> {
        let below = self
            .shelves
            .last()
            .map_or(1, |shelf| shelf.y + shelf.height + 1);
        let another = below + height < self.height;
        if let Some(last) = self.shelves.last_mut().filter(|_| !another) {
            last.height = self.height - last.y - 1;
        }
        let shelf = self
            .shelves
            .iter()
            .enumerate()
            .filter(|(_, shelf)| shelf.height >= height && shelf.x + width < PAGE)
            .filter(|(_, shelf)| !another || shelf.height <= height + height / 4 + 1)
            .min_by_key(|(_, shelf)| shelf.height)
            .map(|(place, _)| place);
        let place = match shelf {
            Some(place) => place,
            None if another => {
                self.shelves.push(Shelf {
                    y: below,
                    height,
                    x: 1,
                });
                self.shelves.len() - 1
            }
            None => return None,
        };
        let shelf = &mut self.shelves[place];
        let x = shelf.x;
        shelf.x += width + 1;
        Some((x, shelf.y))
    }
}

/// Returns memory for this many pixels.
fn blank(pixels: u32, color: bool) -> Vec<Cell<u8>> {
    vec![Cell::new(0); pixels as usize * depth(color)]
}

/// The bytes of one pixel.
fn depth(color: bool) -> usize {
    if color { 4 } else { 1 }
}

#[cfg(test)]
#[path = "atlas_tests.rs"]
mod tests;
