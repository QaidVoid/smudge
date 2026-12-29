//! What one row of a terminal holds.

use std::cell::Cell as Count;
use std::rc::Rc;

/// The most bytes of the marks that one cell takes, such as accents.
const MOST_MARKS: usize = 32;

/// A color as a program names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Ink(u32);

impl Ink {
    /// The color that the terminal has without a program.
    pub(super) const DEFAULT: Ink = Ink(0);

    pub(super) const fn indexed(index: u8) -> Ink {
        Ink(1 << 24 | index as u32)
    }

    pub(super) const fn rgb(red: u8, green: u8, blue: u8) -> Ink {
        Ink(2 << 24 | (red as u32) << 16 | (green as u32) << 8 | blue as u32)
    }

    /// Returns the index of the color in the palette, if it has one.
    pub(super) fn index(self) -> Option<u8> {
        (self.0 >> 24 == 1).then_some(self.0 as u8)
    }

    /// Returns red, green and blue, if the program gave them.
    pub(super) fn channels(self) -> Option<[u8; 3]> {
        let [kind, red, green, blue] = self.0.to_be_bytes();
        (kind == 2).then_some([red, green, blue])
    }
}

/// How a cell looks and what part of a character it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Flags(pub(super) u16);

impl Flags {
    pub(super) const BOLD: Flags = Flags(1);
    pub(super) const DIM: Flags = Flags(1 << 1);
    pub(super) const ITALIC: Flags = Flags(1 << 2);
    pub(super) const INVERSE: Flags = Flags(1 << 3);
    pub(super) const HIDDEN: Flags = Flags(1 << 4);
    pub(super) const STRUCK: Flags = Flags(1 << 5);
    /// The first cell of a character that is two cells wide.
    pub(super) const WIDE: Flags = Flags(1 << 6);
    /// The second cell of such a character.
    pub(super) const TAIL: Flags = Flags(1 << 7);
    /// An empty cell at the end of a row that such a character did not fit in.
    pub(super) const GAP: Flags = Flags(1 << 8);
    const UNDERLINE: u32 = 9;

    pub(super) fn has(self, flag: Flags) -> bool {
        self.0 & flag.0 != 0
    }

    pub(super) fn with(self, flag: Flags) -> Flags {
        Flags(self.0 | flag.0)
    }

    pub(super) fn without(self, flag: Flags) -> Flags {
        Flags(self.0 & !flag.0)
    }

    pub(super) fn underline(self) -> Underline {
        match self.0 >> Self::UNDERLINE {
            0 => Underline::None,
            1 => Underline::Single,
            2 => Underline::Double,
            3 => Underline::Curly,
            4 => Underline::Dotted,
            _ => Underline::Dashed,
        }
    }

    pub(super) fn with_underline(self, underline: Underline) -> Flags {
        let rest = self.0 & ((1 << Self::UNDERLINE) - 1);
        Flags(rest | (underline as u16) << Self::UNDERLINE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Underline {
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// One cell. It holds the null character while nothing was written to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) character: char,
    pub(super) text: Ink,
    pub(super) back: Ink,
    pub(super) flags: Flags,
    /// The place of what else belongs to the cell in the row's list, from 1.
    pub(super) extra: u16,
}

impl Cell {
    pub(super) fn blank(back: Ink) -> Cell {
        Cell {
            back,
            ..Cell::default()
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.character == '\0' && !self.flags.has(Flags::TAIL)
    }
}

/// A link that a program gave for a text.
#[derive(Debug)]
pub(super) struct Link {
    pub(super) address: Rc<str>,
    /// What tells links with one address apart.
    pub(super) id: Box<str>,
    /// The bytes that all links of the terminal take together.
    total: Rc<Count<usize>>,
}

impl Link {
    /// The most bytes that the links of one terminal take together.
    const MOST: usize = 1 << 20;

    /// Creates a link, unless the links that `total` counts take too much room.
    pub(super) fn new(address: &str, id: &str, total: &Rc<Count<usize>>) -> Option<Rc<Link>> {
        let link = Link {
            address: address.into(),
            id: id.into(),
            total: Rc::clone(total),
        };
        total.set(total.get() + link.size());
        (total.get() <= Self::MOST).then(|| Rc::new(link))
    }

    fn size(&self) -> usize {
        size_of::<Link>() + self.address.len() + self.id.len()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.total.set(self.total.get() - self.size());
    }
}

/// What few cells have. Neighbors with the same link share one.
#[derive(Clone, Debug, Default)]
pub(super) struct Extra {
    /// The characters without a width of their own.
    pub(super) marks: Option<Box<str>>,
    pub(super) link: Option<Rc<Link>>,
    /// The color of the underline.
    pub(super) line: Ink,
}

impl Extra {
    fn is_same(&self, other: &Extra) -> bool {
        let link = match (&self.link, &other.link) {
            (Some(one), Some(other)) => Rc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        link && self.marks == other.marks && self.line == other.line
    }
}

/// One row of cells.
#[derive(Debug, Default)]
pub(super) struct Row {
    pub(super) cells: Vec<Cell>,
    extras: Vec<Extra>,
    /// Whether the text goes on in the next row.
    pub(super) wrapped: bool,
    /// Whether the row changed since it was last drawn.
    pub(super) changed: bool,
}

impl Row {
    pub(super) fn new(columns: usize, back: Ink) -> Row {
        let mut cells = Vec::with_capacity(columns);
        cells.resize(columns, Cell::blank(back));
        Row {
            cells,
            extras: Vec::new(),
            wrapped: false,
            changed: true,
        }
    }

    pub(super) fn clear(&mut self, back: Ink) {
        self.cells.fill(Cell::blank(back));
        self.extras.clear();
        self.wrapped = false;
        self.changed = true;
    }

    pub(super) fn extra(&self, cell: &Cell) -> Option<&Extra> {
        self.extras.get(usize::from(cell.extra).checked_sub(1)?)
    }

    /// Returns the length up to the last cell that something was written to.
    pub(super) fn len(&self) -> usize {
        let last = self.cells.iter().rposition(|cell| !cell.is_empty());
        last.map_or(0, |last| last + 1)
    }

    pub(super) fn is_blank(&self) -> bool {
        self.cells.iter().all(|cell| *cell == Cell::default())
    }

    /// Makes `at` an edge between two characters. A wide one across it goes.
    pub(super) fn sever(&mut self, at: usize) {
        if at > 0 && self.cells.get(at).is_some_and(|c| c.flags.has(Flags::TAIL)) {
            for cell in &mut self.cells[at - 1..=at] {
                *cell = Cell::blank(cell.back);
            }
        }
    }

    pub(super) fn erase(&mut self, from: usize, to: usize, back: Ink) {
        let to = to.min(self.cells.len());
        if from >= to {
            return;
        }
        self.sever(from);
        self.sever(to);
        self.cells[from..to].fill(Cell::blank(back));
        if to == self.cells.len() {
            self.wrapped = false;
        }
    }

    /// Moves the cells from `at` on to the right by `count`.
    pub(super) fn insert(&mut self, at: usize, count: usize, back: Ink) {
        let len = self.cells.len();
        let count = count.min(len.saturating_sub(at));
        if count == 0 {
            return;
        }
        self.sever(at);
        self.sever(len - count);
        self.cells.copy_within(at..len - count, at + count);
        self.cells[at..at + count].fill(Cell::blank(back));
        self.wrapped = false;
    }

    /// Takes `count` cells out at `at`, and moves the ones after them there.
    pub(super) fn remove(&mut self, at: usize, count: usize, back: Ink) {
        let len = self.cells.len();
        let count = count.min(len.saturating_sub(at));
        if count == 0 {
            return;
        }
        self.sever(at);
        self.sever(at + count);
        self.cells.copy_within(at + count.., at);
        self.cells[len - count..].fill(Cell::blank(back));
        self.wrapped = false;
    }

    /// Writes `cell` with `extra` to `at`.
    pub(super) fn put(&mut self, at: usize, cell: Cell, extra: Option<&Extra>) {
        let extra = extra.map_or(0, |extra| self.share(extra));
        self.cells[at] = Cell { extra, ..cell };
    }

    /// Adds `mark` to the character at `at`, as far as there is room.
    pub(super) fn mark(&mut self, at: usize, mark: char) {
        let mut extra = self.extra(&self.cells[at]).cloned().unwrap_or_default();
        let mut marks = String::from(extra.marks.take().unwrap_or_default());
        if marks.len() + mark.len_utf8() > MOST_MARKS {
            return;
        }
        marks.push(mark);
        extra.marks = Some(marks.into());
        let extra = self.share(&extra);
        let cell = &mut self.cells[at];
        cell.extra = extra;
        if cell.is_empty() {
            cell.character = ' ';
        }
    }

    /// Returns the place of `extra` in the list, which never gets longer than
    /// two for each cell.
    fn share(&mut self, extra: &Extra) -> u16 {
        if !self.extras.last().is_some_and(|last| last.is_same(extra)) {
            if self.extras.len() >= self.cells.len() * 2 {
                self.collect();
            }
            self.extras.push(extra.clone());
        }
        self.extras.len() as u16
    }

    /// Drops what no cell has any more.
    fn collect(&mut self) {
        let mut places = vec![0; self.extras.len() + 1];
        let mut kept = Vec::new();
        for cell in &mut self.cells {
            let old = usize::from(cell.extra);
            if old != 0 && places[old] == 0 {
                kept.push(std::mem::take(&mut self.extras[old - 1]));
                places[old] = kept.len() as u16;
            }
            cell.extra = places[old];
        }
        self.extras = kept;
    }

    /// Lets go of what the row does not need while nothing changes it.
    pub(super) fn pack(&mut self) {
        if !self.extras.is_empty() {
            self.collect();
            self.extras.shrink_to_fit();
        }
    }

    /// Makes the row `columns` wide without moving a text to another row.
    pub(super) fn resize(&mut self, columns: usize) {
        self.sever(columns);
        self.cells.resize(columns, Cell::default());
        self.cells.shrink_to_fit();
        self.changed = true;
    }

    /// Returns the bytes that the row keeps on the heap, without its links.
    pub(super) fn size(&self) -> usize {
        let marks = self.extras.iter().filter_map(|extra| extra.marks.as_ref());
        self.cells.capacity() * size_of::<Cell>()
            + self.extras.capacity() * size_of::<Extra>()
            + marks.map(|marks| marks.len()).sum::<usize>()
    }
}
