//! Finds words, lines and links in a grid, and reads its text.

use std::ops::Range;
use std::rc::Rc;

use super::cell::{Cell, Flags, Link};
use super::grid::{Grid, Place};

/// The most cells that a word or a link is followed in one direction.
const REACH: usize = 2048;

/// How much a selection takes at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Cell,
    Word,
    Line,
}

/// A selected text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Selection {
    /// What the selection started with, which stays part of it.
    pub(super) anchor: (Place, Place),
    pub(super) unit: Unit,
    pub(super) from: Place,
    pub(super) to: Place,
}

impl Selection {
    pub(super) fn new(grid: &Grid, at: Place, unit: Unit) -> Selection {
        let (from, to) = grid.unit(at, unit);
        Selection {
            anchor: (from, to),
            unit,
            from,
            to,
        }
    }

    /// Makes the selection reach from its anchor to `at`.
    pub(super) fn extend(&mut self, grid: &Grid, at: Place) {
        let (from, to) = grid.unit(at, self.unit);
        self.from = self.anchor.0.min(from);
        self.to = self.anchor.1.max(to);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.from >= self.to
    }

    /// Returns the end of the selection that moves.
    pub(super) fn focus(&self) -> Place {
        if self.from < self.anchor.0 {
            self.from
        } else {
            self.to
        }
    }

    /// Returns the selected columns of the row with `number`.
    pub(super) fn columns(&self, number: u64, columns: usize) -> Range<usize> {
        span_columns(self.from, self.to, number, columns)
    }
}

/// Returns the columns between two places that lie in the row with `number`.
pub(super) fn span_columns(from: Place, to: Place, number: u64, columns: usize) -> Range<usize> {
    if number < from.row || number > to.row {
        return 0..0;
    }
    let start = if number == from.row { from.column } else { 0 };
    let end = if number == to.row { to.column } else { columns };
    start..end.min(columns).max(start)
}

/// A link in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) address: Rc<str>,
    pub(super) from: Place,
    pub(super) to: Place,
}

/// What a character is to someone who selects a word.
fn class(cell: &Cell) -> u8 {
    match cell.character {
        '\0' | ' ' | '\t' => 0,
        character if character.is_alphanumeric() => 1,
        '_' | '-' | '.' | '/' | '~' | '+' | '%' | '@' | '#' | '?' | '&' | '=' | ':' => 1,
        _ => 2,
    }
}

impl Grid {
    pub(super) fn cell(&self, at: Place) -> Option<&Cell> {
        self.line(at.row)?.cells.get(at.column)
    }

    /// Returns the first cell of the character at `at`.
    fn lead(&self, at: Place) -> Place {
        let tail = self.cell(at).is_some_and(|c| c.flags.has(Flags::TAIL));
        Place {
            column: at.column.saturating_sub(usize::from(tail)),
            ..at
        }
    }

    /// Returns the cell after `at` in the same line, over the ends of rows that
    /// belong together.
    fn following(&self, at: Place) -> Option<Place> {
        let line = self.line(at.row)?;
        if at.column + 1 < line.cells.len() {
            return Some(Place {
                column: at.column + 1,
                ..at
            });
        }
        let next = Place {
            row: at.row + 1,
            column: 0,
        };
        (line.wrapped && self.line(next.row).is_some()).then_some(next)
    }

    fn preceding(&self, at: Place) -> Option<Place> {
        if at.column > 0 {
            return Some(Place {
                column: at.column - 1,
                ..at
            });
        }
        let row = at.row.checked_sub(1)?;
        let line = self.line(row).filter(|line| line.wrapped)?;
        Some(Place {
            row,
            column: line.cells.len() - 1,
        })
    }

    /// Returns the cells around `at` that `belongs` accepts.
    fn around(&self, at: Place, belongs: impl Fn(Place, &Cell) -> bool) -> (Place, Place) {
        let belongs = |at: &Place| {
            let lead = self.lead(*at);
            self.cell(lead)
                .is_some_and(|cell| cell.flags.has(Flags::GAP) || belongs(lead, cell))
        };
        let back = std::iter::successors(Some(at), |at| self.preceding(*at).filter(belongs));
        let on = std::iter::successors(Some(at), |at| self.following(*at).filter(belongs));
        let from = self.lead(back.take(REACH).last().unwrap_or(at));
        let gap = self.cell(from).is_some_and(|c| c.flags.has(Flags::GAP));
        let from = self.following(from).filter(|_| gap).unwrap_or(from);
        let to = on.take(REACH).last().unwrap_or(at);
        (
            from,
            Place {
                column: to.column + 1,
                ..to
            },
        )
    }

    /// Returns what a selection takes when it reaches `at`.
    pub(super) fn unit(&self, at: Place, unit: Unit) -> (Place, Place) {
        match unit {
            Unit::Cell => (at, at),
            Unit::Word => {
                let at = self.lead(at);
                let Some(cell) = self.cell(at) else {
                    return (at, at);
                };
                let kind = class(cell);
                self.around(at, |_, cell| class(cell) == kind)
            }
            Unit::Line => {
                let mut from = at.row;
                while from > 0 && self.line(from - 1).is_some_and(|line| line.wrapped) {
                    from -= 1;
                }
                let mut to = at.row;
                while self.line(to).is_some_and(|line| line.wrapped) && self.line(to + 1).is_some()
                {
                    to += 1;
                }
                (
                    Place {
                        row: from,
                        column: 0,
                    },
                    Place {
                        row: to,
                        column: self.columns(),
                    },
                )
            }
        }
    }

    /// Appends the text of one row between two columns to `to`.
    pub(super) fn read(&self, number: u64, columns: Range<usize>, to: &mut String) {
        let Some(line) = self.line(number) else {
            return;
        };
        let end = columns.end.min(line.cells.len());
        for cell in line.cells.get(columns.start..end).unwrap_or_default() {
            if cell.flags.has(Flags::TAIL) || cell.flags.has(Flags::GAP) {
                continue;
            }
            to.push(if cell.character == '\0' {
                ' '
            } else {
                cell.character
            });
            if let Some(marks) = line.extra(cell).and_then(|extra| extra.marks.as_deref()) {
                to.push_str(marks);
            }
        }
    }

    /// Returns the text between two places. Blanks at the end of a line are not
    /// part of it.
    pub(super) fn text(&self, from: Place, to: Place) -> String {
        let mut text = String::new();
        let numbers = self.numbers();
        for number in from.row.max(numbers.start)..to.row.saturating_add(1).min(numbers.end) {
            let start = text.len();
            self.read(
                number,
                span_columns(from, to, number, self.columns()),
                &mut text,
            );
            if self.line(number).is_some_and(|line| line.wrapped) {
                continue;
            }
            text.truncate(start + text[start..].trim_end_matches(' ').len());
            if number < to.row {
                text.push('\n');
            }
        }
        text
    }

    /// Returns the link at `at`, which a program gave or which the text spells.
    pub(super) fn link_at(&self, at: Place) -> Option<Found> {
        let at = self.lead(at);
        let covers = |found: &Found| found.from <= at && at < found.to;
        self.links_around(at).0.into_iter().find(covers)
    }

    /// Returns the links in the rows with `numbers`, from the top. The first and
    /// the last can go on outside of them.
    pub(super) fn links(&self, numbers: Range<u64>) -> Vec<Found> {
        let mut links = Vec::new();
        let mut at = Place {
            row: numbers.start,
            column: 0,
        };
        while at.row < numbers.end {
            let (found, end) = self.links_around(at);
            links.extend(found);
            at = end.max(Place {
                column: at.column + 1,
                ..at
            });
            if at.column >= self.columns() {
                at = Place {
                    row: at.row + 1,
                    column: 0,
                };
            }
        }
        links
    }

    fn link_of(&self, at: Place) -> Option<&Link> {
        let line = self.line(at.row)?;
        line.extra(line.cells.get(at.column)?)?.link.as_deref()
    }

    /// Returns the links in the text around `at` that has no blanks, and where
    /// that text ends.
    fn links_around(&self, at: Place) -> (Vec<Found>, Place) {
        if let Some(link) = self.link_of(at) {
            let (from, to) = self.around(at, |place, _| {
                let other = self.link_of(place);
                other.is_some_and(|other| other.address == link.address && other.id == link.id)
            });
            let address = Rc::clone(&link.address);
            return (vec![Found { address, from, to }], to);
        }
        if self.cell(at).is_none_or(|cell| class(cell) == 0) {
            return (Vec::new(), at);
        }
        let (from, to) = self.around(at, |place, cell| {
            class(cell) != 0 && self.link_of(place).is_none()
        });
        (self.addresses(from, to), to)
    }

    /// Finds the addresses in the text between two places.
    fn addresses(&self, from: Place, to: Place) -> Vec<Found> {
        const SCHEMES: [&str; 5] = ["https://", "http://", "ftp://", "file://", "mailto:"];
        let mut text = String::new();
        let mut places = Vec::new();
        for place in std::iter::successors(Some(from), |at| self.following(*at)) {
            if place >= to {
                break;
            }
            let start = text.len();
            self.read(place.row, place.column..place.column + 1, &mut text);
            places.extend((start..text.len()).map(|_| place));
        }
        let mut found = Vec::new();
        let mut start = 0;
        while let Some((next, scheme)) = SCHEMES
            .iter()
            .filter_map(|scheme| Some((start + text[start..].find(scheme)?, scheme)))
            .min()
        {
            start = next + scheme.len();
            let address = address(&text[next..]);
            if address.len() <= scheme.len()
                || text[..next].ends_with(|before: char| before.is_ascii_alphanumeric())
            {
                continue;
            }
            start = next + address.len();
            let last = places[start - 1];
            let wide = self
                .cell(last)
                .is_some_and(|cell| cell.flags.has(Flags::WIDE));
            found.push(Found {
                address: address.into(),
                from: places[next],
                to: Place {
                    column: last.column + 1 + usize::from(wide),
                    ..last
                },
            });
        }
        found
    }
}

/// Returns the address that `text` starts with, without what belongs to the
/// sentence around it.
fn address(text: &str) -> &str {
    let end = text.find(['<', '>', '"', '\'', '`', '{', '}', '|', '\\', '^']);
    let mut address = &text[..end.unwrap_or(text.len())];
    loop {
        let open = |open, close| {
            address.ends_with(close)
                && address.matches(close).count() > address.matches(open).count()
        };
        let last = address.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if last.len() < address.len() {
            address = last;
        } else if open('(', ')') || open('[', ']') {
            address = &address[..address.len() - 1];
        } else {
            return address;
        }
    }
}
