//! The rows of a screen and the ones that scrolled out of it.
//!
//! Every row has a number that stays while the row moves up into the history,
//! so what points at a row still does after new output.

use std::collections::VecDeque;
use std::ops::Range;

use super::cell::{Cell, Extra, Flags, Ink, Row};

/// The most rows and columns that a screen has.
pub(super) const MOST_CELLS: usize = 1000;

/// A place in the text, in front of the cell at `column`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Place {
    /// The number of the row.
    pub(super) row: u64,
    pub(super) column: usize,
}

/// Where the next character goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Cursor {
    pub(super) row: usize,
    pub(super) column: usize,
    /// Whether the last column was written, so the next character starts a row.
    pub(super) full: bool,
}

/// A screen with its history.
pub(super) struct Grid {
    /// The history, and then the rows of the screen.
    lines: VecDeque<Row>,
    /// The number of the first line.
    first: u64,
    columns: usize,
    rows: usize,
    /// The most rows of the history.
    limit: usize,
    pub(super) cursor: Cursor,
    /// The rows that scroll.
    region: Range<usize>,
    /// The rows with these numbers are watched for changes.
    pub(super) watched: Option<(u64, u64)>,
    /// Whether a watched row changed.
    pub(super) stirred: bool,
}

impl Grid {
    pub(super) fn new(columns: usize, rows: usize, limit: usize) -> Grid {
        Grid {
            lines: (0..rows).map(|_| Row::new(columns, Ink::DEFAULT)).collect(),
            first: 0,
            columns,
            rows,
            limit,
            cursor: Cursor::default(),
            region: 0..rows,
            watched: None,
            stirred: false,
        }
    }

    pub(super) fn columns(&self) -> usize {
        self.columns
    }

    pub(super) fn rows(&self) -> usize {
        self.rows
    }

    pub(super) fn region(&self) -> Range<usize> {
        self.region.clone()
    }

    /// Returns the numbers of all rows.
    pub(super) fn numbers(&self) -> Range<u64> {
        self.first..self.first + self.lines.len() as u64
    }

    /// Returns the number of the first row of the screen.
    pub(super) fn top(&self) -> u64 {
        self.first + self.start() as u64
    }

    /// Returns the row with `number`.
    pub(super) fn line(&self, number: u64) -> Option<&Row> {
        self.lines.get(number.checked_sub(self.first)? as usize)
    }

    /// Notes that the row with `number` is drawn as it is.
    pub(super) fn drawn(&mut self, number: u64) -> bool {
        let line = number
            .checked_sub(self.first)
            .and_then(|at| self.lines.get_mut(at as usize));
        line.is_some_and(|line| std::mem::take(&mut line.changed))
    }

    pub(super) fn cursor_place(&self) -> Place {
        Place {
            row: self.top() + self.cursor.row as u64,
            column: self.cursor.column,
        }
    }

    fn start(&self) -> usize {
        self.lines.len() - self.rows
    }

    fn touch(&mut self, rows: Range<usize>) {
        let top = self.top();
        if let Some((from, to)) = self.watched {
            self.stirred |= top + (rows.start as u64) <= to && top + (rows.end as u64) > from;
        }
        let start = self.start();
        for line in self.lines.range_mut(start + rows.start..start + rows.end) {
            line.changed = true;
        }
    }

    /// Returns the row of the screen at `row` to change it.
    pub(super) fn row(&mut self, row: usize) -> &mut Row {
        self.touch(row..row + 1);
        let start = self.start();
        &mut self.lines[start + row]
    }

    /// Marks the whole screen as changed.
    pub(super) fn redraw(&mut self) {
        self.touch(0..self.rows);
    }

    pub(super) fn set_region(&mut self, region: Range<usize>) {
        self.region = region;
    }

    pub(super) fn go_to(&mut self, row: usize, column: usize) {
        self.cursor = Cursor {
            row: row.min(self.rows - 1),
            column: column.min(self.columns - 1),
            full: false,
        };
    }

    /// Moves the cursor down, and the text up when it is at the end of the rows
    /// that scroll.
    pub(super) fn line_feed(&mut self, back: Ink) {
        if self.cursor.row + 1 == self.region.end {
            self.scroll_up(self.region(), 1, back);
        } else if self.cursor.row + 1 < self.rows {
            self.cursor.row += 1;
        }
    }

    /// Moves the text of `region` up by `count` rows. What leaves the top of the
    /// screen goes to the history.
    pub(super) fn scroll_up(&mut self, region: Range<usize>, count: usize, back: Ink) {
        let count = count.min(region.len());
        if region.start > 0 || self.limit == 0 {
            self.take_out(region, count, back);
            return;
        }
        for _ in 0..count {
            let row = if self.start() >= self.limit {
                self.first += 1;
                let mut row = self.lines.pop_front().unwrap_or_default();
                row.clear(back);
                row
            } else {
                Row::new(self.columns, back)
            };
            let below = self.rows - region.end;
            self.lines.insert(self.lines.len() - below, row);
            let start = self.start();
            self.lines[start - 1].pack();
            if below > 0 {
                self.touch(region.end - 1..self.rows);
            }
        }
    }

    /// Moves the text of `region` up by `count` rows.
    /// What leaves it is gone.
    pub(super) fn take_out(&mut self, region: Range<usize>, count: usize, back: Ink) {
        let count = count.min(region.len());
        self.touch(region.clone());
        let start = self.start();
        for row in region.start..region.end - count {
            self.lines.swap(start + row, start + row + count);
        }
        for row in region.end - count..region.end {
            self.lines[start + row].clear(back);
        }
    }

    /// Moves the text of `region` down by `count` rows.
    pub(super) fn scroll_down(&mut self, region: Range<usize>, count: usize, back: Ink) {
        let count = count.min(region.len());
        self.touch(region.clone());
        let start = self.start();
        for row in (region.start + count..region.end).rev() {
            self.lines.swap(start + row, start + row - count);
        }
        for row in region.start..region.start + count {
            self.lines[start + row].clear(back);
        }
    }

    /// Writes cells of one column each from the cursor on, and goes on in the
    /// next row if `wraps`. Each byte is an ASCII character.
    pub(super) fn write(
        &mut self,
        mut text: &[u8],
        cell: Cell,
        extra: Option<&Extra>,
        wraps: bool,
    ) {
        while !text.is_empty() {
            if self.cursor.full {
                if wraps {
                    self.wrap(cell.back);
                } else {
                    text = &text[text.len() - 1..];
                }
            }
            let at = self.cursor.column;
            let count = text.len().min(self.columns - at);
            let (now, rest) = text.split_at(count);
            let line = self.row(self.cursor.row);
            line.sever(at);
            line.sever(at + count);
            if extra.is_some() {
                for (column, byte) in (at..).zip(now) {
                    let character = char::from(*byte);
                    line.put(column, Cell { character, ..cell }, extra);
                }
            } else {
                for (to, byte) in line.cells[at..at + count].iter_mut().zip(now) {
                    *to = Cell {
                        character: char::from(*byte),
                        ..cell
                    };
                }
            }
            self.advance(count);
            text = rest;
        }
    }

    /// Writes one character that is one or two columns wide.
    pub(super) fn write_one(&mut self, cell: Cell, wide: bool, extra: Option<&Extra>, wraps: bool) {
        let width = 1 + usize::from(wide);
        if width > self.columns {
            return;
        }
        if self.cursor.full && wraps {
            self.wrap(cell.back);
        }
        if self.cursor.column + width > self.columns {
            if wraps {
                let last = self.columns - 1;
                let line = self.row(self.cursor.row);
                line.sever(last);
                line.cells[last] = Cell {
                    flags: Flags::GAP,
                    ..Cell::blank(cell.back)
                };
                self.wrap(cell.back);
            } else {
                self.cursor.column = self.columns - width;
            }
        }
        let at = self.cursor.column;
        let line = self.row(self.cursor.row);
        line.sever(at);
        line.sever(at + width);
        if wide {
            let flags = cell.flags.with(Flags::WIDE);
            line.put(at, Cell { flags, ..cell }, extra);
            let tail = Cell {
                character: '\0',
                flags: cell.flags.with(Flags::TAIL),
                ..cell
            };
            line.put(at + 1, tail, extra);
        } else {
            line.put(at, cell, extra);
        }
        self.advance(width);
    }

    /// Adds `mark` to the character before the cursor.
    pub(super) fn mark(&mut self, mark: char) {
        let Cursor { row, column, full } = self.cursor;
        let Some(at) = (column + usize::from(full)).checked_sub(1) else {
            return;
        };
        let line = self.row(row);
        let at = if at > 0 && line.cells[at].flags.has(Flags::TAIL) {
            at - 1
        } else {
            at
        };
        line.mark(at, mark);
    }

    fn advance(&mut self, count: usize) {
        self.cursor.column += count;
        self.cursor.full = self.cursor.column >= self.columns;
        self.cursor.column = self.cursor.column.min(self.columns - 1);
    }

    fn wrap(&mut self, back: Ink) {
        self.row(self.cursor.row).wrapped = true;
        self.cursor.column = 0;
        self.cursor.full = false;
        self.line_feed(back);
    }

    /// Forgets the history.
    pub(super) fn clear_history(&mut self) {
        let history = self.start();
        self.stirred |= self.watched.is_some_and(|(from, _)| from < self.top());
        self.lines.drain(..history);
        self.lines.shrink_to(self.rows * 2);
        self.first += history as u64;
    }

    /// Changes how many rows the history has at the most.
    pub(super) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        let excess = self.start().saturating_sub(limit);
        self.lines.drain(..excess);
        self.first += excess as u64;
    }

    /// Changes the size of a screen without a history. Text that does not fit
    /// is cut off.
    pub(super) fn cut(&mut self, columns: usize, rows: usize) {
        while self.lines.len() > rows {
            if self.cursor.row + 1 < self.lines.len() {
                self.lines.pop_back();
            } else {
                self.lines.pop_front();
                self.cursor.row -= 1;
            }
        }
        for line in &mut self.lines {
            line.resize(columns);
        }
        let missing = rows - self.lines.len();
        self.lines
            .extend((0..missing).map(|_| Row::new(columns, Ink::DEFAULT)));
        self.cursor.full = false;
        self.finish(columns, rows);
    }

    /// Changes the size, and breaks rows that belong together anew. `places`
    /// move along with their text.
    pub(super) fn reflow(&mut self, columns: usize, rows: usize, places: &mut [Place]) {
        let cursor_line = self.start() + self.cursor.row;
        let mut below = 0;
        while self.lines.len() > cursor_line + 1 && self.lines.back().is_some_and(Row::is_blank) {
            self.lines.pop_back();
            below += 1;
        }
        let first = self.first;
        let old_top = first + (self.lines.len() + below - self.rows) as u64;
        let mut marks: Vec<Place> = vec![
            self.cursor_at(first + cursor_line as u64),
            Place {
                row: old_top,
                column: 0,
            },
        ];
        marks.extend_from_slice(places);
        if columns != self.columns {
            self.break_lines(columns, rows, &mut marks);
        }
        let screen = (marks[1].row.max(self.first) - self.first) as usize;
        let least = if below == 0 { rows } else { screen + rows };
        while self.lines.len() < least.max(rows) {
            self.lines.push_back(Row::new(columns, Ink::DEFAULT));
        }
        let excess = (self.lines.len() - rows).saturating_sub(self.limit);
        self.lines.drain(..excess);
        self.first += excess as u64;
        places.copy_from_slice(&marks[2..]);
        let numbers = self.numbers();
        for place in places {
            if place.row < numbers.start {
                *place = Place {
                    row: numbers.start,
                    column: 0,
                };
            }
        }
        let top = self.first + (self.lines.len() - rows) as u64;
        let at = marks[0];
        self.cursor = Cursor {
            row: at.row.saturating_sub(top) as usize,
            column: at.column,
            full: at.column >= columns,
        };
        self.cursor.column = self.cursor.column.min(columns - 1);
        self.finish(columns, rows);
        self.redraw();
    }

    fn cursor_at(&self, row: u64) -> Place {
        Place {
            row,
            column: self.cursor.column + usize::from(self.cursor.full),
        }
    }

    fn finish(&mut self, columns: usize, rows: usize) {
        (self.columns, self.rows) = (columns, rows);
        self.region = 0..rows;
        self.cursor.row = self.cursor.row.min(rows - 1);
        self.cursor.column = self.cursor.column.min(columns - 1);
    }

    /// Breaks the lines at `columns`. All rows get new numbers, so that nothing
    /// takes one for the row that had its number before.
    fn break_lines(&mut self, columns: usize, rows: usize, places: &mut [Place]) {
        let old_first = self.first;
        let mut old = std::mem::take(&mut self.lines);
        self.first += old.len() as u64;
        let mut moved = places.to_vec();
        let mut at = old_first;
        while let Some(mut line) = old.pop_front() {
            let rest = |places: &[Place], at| {
                let on = places.iter().filter(|place| place.row == at);
                on.map(|place| place.column).max().unwrap_or(0)
            };
            let whole = !line.wrapped && line.len().max(rest(places, at)) <= columns;
            if whole {
                line.resize(columns);
                let number = self.push(line, rows);
                for (place, moved) in places.iter().zip(&mut moved) {
                    if place.row == at {
                        moved.row = number;
                    }
                }
                at += 1;
                continue;
            }
            let mut to = Row::new(columns, Ink::DEFAULT);
            let mut next = self.numbers().end;
            let mut column = 0;
            loop {
                let end = if line.wrapped {
                    line.cells.len()
                } else {
                    line.len().max(rest(places, at)).min(line.cells.len())
                };
                for from in 0..=end {
                    let cell = line.cells.get(from).copied().unwrap_or_default();
                    let gone = from == end || cell.flags.has(Flags::GAP);
                    let width = 1 + usize::from(cell.flags.has(Flags::WIDE));
                    if !gone && column + width > columns && column > 0 {
                        if column < columns {
                            to.cells[column].flags = Flags::GAP;
                        }
                        to.wrapped = true;
                        let full = std::mem::replace(&mut to, Row::new(columns, Ink::DEFAULT));
                        next = self.push(full, rows) + 1;
                        column = 0;
                    }
                    for (place, moved) in places.iter().zip(&mut moved) {
                        let past = from == end && place.column > end;
                        if place.row == at && (place.column == from || past) {
                            *moved = Place { row: next, column };
                        }
                    }
                    if gone || width > columns {
                        continue;
                    }
                    if cell.flags.has(Flags::TAIL) && column == 0 {
                        continue;
                    }
                    to.put(column, cell, line.extra(&cell));
                    column += 1;
                }
                at += 1;
                if !line.wrapped {
                    break;
                }
                let Some(following) = old.pop_front() else {
                    break;
                };
                line = following;
            }
            self.push(to, rows);
        }
        places.copy_from_slice(&moved);
    }

    /// Adds a row while lines are broken, drops the oldest one if there are too
    /// many, and returns the number of the new one.
    fn push(&mut self, row: Row, rows: usize) -> u64 {
        if self.lines.len() >= self.limit.saturating_add(rows) {
            self.lines.pop_front();
            self.first += 1;
        }
        self.lines.push_back(row);
        self.numbers().end - 1
    }

    /// Returns the bytes that the rows take.
    pub(super) fn size(&self) -> usize {
        let rows: usize = self.lines.iter().map(Row::size).sum();
        self.lines.capacity() * size_of::<Row>() + rows
    }
}
