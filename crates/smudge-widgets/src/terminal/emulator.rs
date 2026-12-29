//! What the output of a program does to the screen.

use std::cell::Cell as Count;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use unicode_width::UnicodeWidthChar;

use super::cell::{Cell, Extra, Flags, Ink, Link, Underline};
use super::grid::{Cursor, Grid, MOST_CELLS, Place};
use super::input::Outbox;
use super::parser::{Flow, Params, Perform};

/// The most characters of a title. The rest is cut off.
const MOST_TITLE: usize = 256;

/// The most bytes of an address, and of what tells links apart.
const MOST_ADDRESS: usize = 2048;

/// The shape of the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Shape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// Which moves of the mouse a program wants to hear of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Mouse {
    #[default]
    None,
    /// Presses alone.
    Presses,
    /// Presses and releases.
    Clicks,
    /// Moves with a button held as well.
    Drags,
    /// Every move.
    Moves,
}

/// What a program switched on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Modes {
    pub(super) cursor_keys: bool,
    pub(super) keypad: bool,
    pub(super) bracketed: bool,
    pub(super) mouse: Mouse,
    pub(super) mouse_sgr: bool,
    pub(super) focus: bool,
    pub(super) wheel_keys: bool,
    pub(super) line_feed: bool,
    pub(super) visible: bool,
    pub(super) shape: Shape,
    pub(super) blinks: bool,
    wraps: bool,
    origin: bool,
    insert: bool,
}

impl Default for Modes {
    fn default() -> Modes {
        Modes {
            cursor_keys: false,
            keypad: false,
            bracketed: false,
            mouse: Mouse::None,
            mouse_sgr: false,
            focus: false,
            wheel_keys: true,
            line_feed: false,
            visible: true,
            shape: Shape::Block,
            blinks: true,
            wraps: true,
            origin: false,
            insert: false,
        }
    }
}

/// How the next character is written.
#[derive(Clone, Debug, Default)]
struct Pen {
    cell: Cell,
    /// The color of the underline.
    line: Ink,
    link: Option<Rc<Link>>,
    /// Which of the two sets draws lines instead of letters.
    lines: [bool; 2],
    /// Which set is in use.
    set: usize,
}

impl Pen {
    fn extra(&self) -> Option<Extra> {
        (self.link.is_some() || self.line != Ink::DEFAULT).then(|| Extra {
            marks: None,
            link: self.link.clone(),
            line: self.line,
        })
    }
}

#[derive(Clone, Default)]
struct Saved {
    cursor: Cursor,
    pen: Pen,
    origin: bool,
}

/// The colors that a program can ask for, each as red, green and blue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Colors {
    pub(super) text: [u8; 3],
    pub(super) back: [u8; 3],
    pub(super) cursor: [u8; 3],
}

/// The state of a terminal.
pub(super) struct Emulator {
    main: Grid,
    /// The screen of programs that fill it, which has no history.
    other: Grid,
    pub(super) in_other: bool,
    pub(super) modes: Modes,
    pen: Pen,
    /// `pen` as the few cells need it that have a link or a colored underline.
    extra: Option<Extra>,
    saved: [Saved; 2],
    tabs: Vec<bool>,
    last: Option<char>,
    links: Rc<Count<usize>>,
    pub(super) colors: Colors,
    /// What goes to the program.
    pub(super) outbox: Outbox,
    /// The new title, until the app hears of it.
    pub(super) title: Option<String>,
    /// Whether the bell rang since the app heard of it.
    pub(super) bell: bool,
}

fn new_tabs(columns: Range<usize>) -> impl Iterator<Item = bool> {
    columns.map(|column| column % 8 == 0)
}

impl Emulator {
    pub(super) fn new(columns: usize, rows: usize, limit: usize, outbox: Outbox) -> Emulator {
        Emulator {
            main: Grid::new(columns, rows, limit),
            other: Grid::new(columns, rows, 0),
            in_other: false,
            modes: Modes::default(),
            pen: Pen::default(),
            extra: None,
            saved: Default::default(),
            tabs: new_tabs(0..columns).collect(),
            last: None,
            links: Rc::default(),
            colors: Colors::default(),
            outbox,
            title: None,
            bell: false,
        }
    }

    /// Returns the screen that shows.
    pub(super) fn grid(&self) -> &Grid {
        if self.in_other {
            &self.other
        } else {
            &self.main
        }
    }

    pub(super) fn grid_mut(&mut self) -> &mut Grid {
        if self.in_other {
            &mut self.other
        } else {
            &mut self.main
        }
    }

    pub(super) fn set_limit(&mut self, limit: usize) {
        self.main.set_limit(limit);
    }

    /// Changes the size. `places` on the screen that shows move along.
    pub(super) fn resize(&mut self, columns: usize, rows: usize, places: &mut [Place]) {
        let columns = columns.clamp(2, MOST_CELLS);
        let rows = rows.clamp(1, MOST_CELLS);
        if (columns, rows) == (self.main.columns(), self.main.rows()) {
            return;
        }
        let on_main: &mut [Place] = if self.in_other { &mut [] } else { places };
        self.main.reflow(columns, rows, on_main);
        self.other.cut(columns, rows);
        self.other.redraw();
        self.tabs.truncate(columns);
        self.tabs.extend(new_tabs(self.tabs.len()..columns));
        self.tabs.shrink_to_fit();
        for saved in &mut self.saved {
            saved.cursor.row = saved.cursor.row.min(rows - 1);
            saved.cursor.column = saved.cursor.column.min(columns - 1);
            saved.cursor.full = false;
        }
    }

    /// Returns the bytes that the terminal takes for its text.
    pub(super) fn size(&self) -> usize {
        self.main.size() + self.other.size() + self.links.get()
    }

    /// Returns a number that stands for all of the text with its looks.
    pub(super) fn checksum(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for grid in [&self.main, &self.other] {
            (grid.columns(), grid.rows(), grid.cursor).hash(&mut hasher);
            for line in grid.numbers().filter_map(|number| grid.line(number)) {
                line.wrapped.hash(&mut hasher);
                for cell in &line.cells {
                    (cell.character, cell.text, cell.back, cell.flags).hash(&mut hasher);
                    if let Some(extra) = line.extra(cell) {
                        let address = extra.link.as_ref().map(|link| &link.address);
                        (&extra.marks, address, extra.line).hash(&mut hasher);
                    }
                }
            }
        }
        (self.in_other, self.modes).hash(&mut hasher);
        hasher.finish()
    }

    fn back(&self) -> Ink {
        self.pen.cell.back
    }

    fn put(&mut self, character: char) {
        let Some(width) = character.width() else {
            return;
        };
        if width == 0 {
            self.grid_mut().mark(character);
            return;
        }
        let cell = Cell {
            character,
            ..self.pen.cell
        };
        let (wraps, inserts) = (self.modes.wraps, self.modes.insert);
        let back = self.back();
        let extra = self.extra.take();
        let grid = self.grid_mut();
        if inserts && !(grid.cursor.full && wraps) {
            let Cursor { row, column, .. } = grid.cursor;
            grid.row(row).insert(column, width, back);
        }
        grid.write_one(cell, width > 1, extra.as_ref(), wraps);
        self.extra = extra;
        self.last = Some(character);
    }

    fn reset(&mut self) {
        let main = &self.main;
        let (columns, rows) = (main.columns(), main.rows());
        self.main.clear_history();
        for grid in [&mut self.main, &mut self.other] {
            for row in 0..rows {
                grid.row(row).clear(Ink::DEFAULT);
            }
            grid.set_region(0..rows);
            grid.go_to(0, 0);
        }
        self.in_other = false;
        self.modes = Modes::default();
        self.pen = Pen::default();
        self.extra = None;
        self.saved = Default::default();
        self.tabs = new_tabs(0..columns).collect();
        self.last = None;
    }

    fn save(&mut self) {
        self.saved[usize::from(self.in_other)] = Saved {
            cursor: self.grid().cursor,
            pen: self.pen.clone(),
            origin: self.modes.origin,
        };
    }

    fn restore(&mut self) {
        let saved = self.saved[usize::from(self.in_other)].clone();
        self.grid_mut().cursor = saved.cursor;
        self.modes.origin = saved.origin;
        self.pen = saved.pen;
        self.extra = self.pen.extra();
    }

    fn show_other(&mut self, other: bool, clears: bool) {
        if self.in_other == other {
            return;
        }
        let cursor = self.grid().cursor;
        self.in_other = other;
        let grid = self.grid_mut();
        grid.cursor = cursor;
        if other && clears {
            for row in 0..grid.rows() {
                grid.row(row).clear(Ink::DEFAULT);
            }
        }
        grid.redraw();
    }

    /// Goes to a row and a column that a program counts from 1.
    fn go_to(&mut self, row: usize, column: usize) {
        let grid = &self.grid();
        let region = if self.modes.origin {
            grid.region()
        } else {
            0..grid.rows()
        };
        let row = (region.start + row - 1).min(region.end - 1);
        self.grid_mut().go_to(row, column - 1);
    }

    /// Moves the cursor by some rows, and not over an edge of the rows that
    /// scroll.
    fn go_down(&mut self, by: isize) {
        let grid = self.grid_mut();
        let (row, column) = (grid.cursor.row, grid.cursor.column);
        let region = grid.region();
        let (least, most) = if by < 0 && row >= region.start {
            (region.start, row)
        } else if by > 0 && row < region.end {
            (row, region.end - 1)
        } else {
            (0, grid.rows() - 1)
        };
        grid.go_to(row.saturating_add_signed(by).clamp(least, most), column);
    }

    fn go_right(&mut self, by: isize) {
        let grid = self.grid_mut();
        let (row, column) = (grid.cursor.row, grid.cursor.column);
        grid.go_to(row, column.saturating_add_signed(by));
    }

    fn tab(&mut self, count: usize) {
        let Cursor { row, column, .. } = self.grid().cursor;
        let mut stops = (column + 1..self.tabs.len()).filter(|at| self.tabs[*at]);
        let to = stops.nth(count - 1).unwrap_or(self.tabs.len() - 1);
        self.grid_mut().go_to(row, to);
    }

    fn tab_back(&mut self, count: usize) {
        let Cursor { row, column, .. } = self.grid().cursor;
        let mut stops = (0..column).rev().filter(|at| self.tabs[*at]);
        let to = stops.nth(count - 1).unwrap_or(0);
        self.grid_mut().go_to(row, to);
    }

    fn reverse_line_feed(&mut self) {
        let back = self.back();
        let grid = self.grid_mut();
        if grid.cursor.row == grid.region().start {
            grid.scroll_down(grid.region(), 1, back);
        } else {
            let Cursor { row, column, .. } = grid.cursor;
            grid.go_to(row.saturating_sub(1), column);
        }
    }

    fn erase_screen(&mut self, what: u16) {
        let back = self.back();
        let grid = self.grid_mut();
        let Cursor { row, column, .. } = grid.cursor;
        let columns = grid.columns();
        let whole = match what {
            0 => {
                grid.row(row).erase(column, columns, back);
                row + 1..grid.rows()
            }
            1 => {
                grid.row(row).erase(0, column + 1, back);
                0..row
            }
            2 => 0..grid.rows(),
            3 => {
                self.main.clear_history();
                return;
            }
            _ => return,
        };
        for row in whole {
            grid.row(row).clear(back);
        }
    }

    fn erase_line(&mut self, what: u16) {
        let back = self.back();
        let grid = self.grid_mut();
        let Cursor { row, column, .. } = grid.cursor;
        let columns = grid.columns();
        let range = match what {
            0 => column..columns,
            1 => 0..column + 1,
            2 => 0..columns,
            _ => return,
        };
        grid.row(row).erase(range.start, range.end, back);
    }

    /// Moves the rows from the cursor to the end of the ones that scroll.
    fn shift_lines(&mut self, count: usize, down: bool) {
        let back = self.back();
        let grid = self.grid_mut();
        let row = grid.cursor.row;
        let region = grid.region();
        if !region.contains(&row) {
            return;
        }
        if down {
            grid.scroll_down(row..region.end, count, back);
        } else {
            grid.take_out(row..region.end, count, back);
        }
        grid.go_to(row, 0);
    }

    fn set_region(&mut self, params: &Params) {
        let rows = self.grid().rows();
        let top = params.count(0) - 1;
        let bottom = match params.get(1) {
            0 => rows,
            bottom => usize::from(bottom).min(rows),
        };
        if top + 1 < bottom {
            self.grid_mut().set_region(top..bottom);
            self.go_to(1, 1);
        }
    }

    fn set_private(&mut self, mode: u16, on: bool) {
        let modes = &mut self.modes;
        let mouse = |mouse| if on { mouse } else { Mouse::None };
        match mode {
            1 => modes.cursor_keys = on,
            6 => {
                modes.origin = on;
                self.go_to(1, 1);
            }
            7 => modes.wraps = on,
            9 => modes.mouse = mouse(Mouse::Presses),
            12 => modes.blinks = on,
            25 => modes.visible = on,
            47 | 1047 => self.show_other(on, mode == 1047),
            66 => modes.keypad = on,
            1000 => modes.mouse = mouse(Mouse::Clicks),
            1002 => modes.mouse = mouse(Mouse::Drags),
            1003 => modes.mouse = mouse(Mouse::Moves),
            1004 => modes.focus = on,
            1006 => modes.mouse_sgr = on,
            1007 => modes.wheel_keys = on,
            1048 => {
                if on {
                    self.save();
                } else {
                    self.restore();
                }
            }
            1049 if on != self.in_other => {
                if on {
                    self.save();
                    self.show_other(true, true);
                } else {
                    self.show_other(false, false);
                    self.restore();
                }
            }
            2004 => modes.bracketed = on,
            _ => {}
        }
    }

    /// Returns whether a mode is on, or `None` for one that nothing knows.
    fn private(&self, mode: u16) -> Option<bool> {
        let modes = &self.modes;
        Some(match mode {
            1 => modes.cursor_keys,
            6 => modes.origin,
            7 => modes.wraps,
            9 => modes.mouse == Mouse::Presses,
            12 => modes.blinks,
            25 => modes.visible,
            47 | 1047 | 1049 => self.in_other,
            66 => modes.keypad,
            1000 => modes.mouse == Mouse::Clicks,
            1002 => modes.mouse == Mouse::Drags,
            1003 => modes.mouse == Mouse::Moves,
            1004 => modes.focus,
            1006 => modes.mouse_sgr,
            1007 => modes.wheel_keys,
            2004 => modes.bracketed,
            _ => return None,
        })
    }

    fn reply(&mut self, reply: &str) -> Flow {
        if self.outbox.push(reply.as_bytes()) {
            Flow::Done
        } else {
            Flow::Wait
        }
    }

    fn report_mode(&mut self, params: &Params) -> Flow {
        let mode = params.get(0);
        let private = params.private == Some(b'?');
        let state = match (private, mode) {
            (true, _) => self.private(mode),
            (false, 4) => Some(self.modes.insert),
            (false, 20) => Some(self.modes.line_feed),
            _ => None,
        };
        let state = state.map_or(0, |on| if on { 1 } else { 2 });
        let mark = if private { "?" } else { "" };
        self.reply(&format!("\x1b[{mark}{mode};{state}$y"))
    }

    fn report_status(&mut self, params: &Params) -> Flow {
        let mark = if params.private.is_some() { "?" } else { "" };
        match params.get(0) {
            5 if mark.is_empty() => self.reply("\x1b[0n"),
            6 => {
                let grid = self.grid();
                let Cursor {
                    mut row, column, ..
                } = grid.cursor;
                if self.modes.origin {
                    row = row.saturating_sub(grid.region().start);
                }
                self.reply(&format!("\x1b[{mark}{};{}R", row + 1, column + 1))
            }
            _ => Flow::Done,
        }
    }

    fn style(&mut self, params: &Params) {
        let mut groups = params.groups();
        while let Some(group) = groups.next() {
            let flags = &mut self.pen.cell.flags;
            match group[0] {
                0 => {
                    self.pen.cell = Cell::default();
                    self.pen.line = Ink::DEFAULT;
                }
                1 => *flags = flags.with(Flags::BOLD),
                2 => *flags = flags.with(Flags::DIM),
                3 => *flags = flags.with(Flags::ITALIC),
                4 => {
                    let underline = match group.get(1) {
                        Some(0) => Underline::None,
                        Some(2) => Underline::Double,
                        Some(3) => Underline::Curly,
                        Some(4) => Underline::Dotted,
                        Some(5) => Underline::Dashed,
                        _ => Underline::Single,
                    };
                    *flags = flags.with_underline(underline);
                }
                7 => *flags = flags.with(Flags::INVERSE),
                8 => *flags = flags.with(Flags::HIDDEN),
                9 => *flags = flags.with(Flags::STRUCK),
                21 => *flags = flags.with_underline(Underline::Double),
                22 => *flags = flags.without(Flags::BOLD).without(Flags::DIM),
                23 => *flags = flags.without(Flags::ITALIC),
                24 => *flags = flags.with_underline(Underline::None),
                27 => *flags = flags.without(Flags::INVERSE),
                28 => *flags = flags.without(Flags::HIDDEN),
                29 => *flags = flags.without(Flags::STRUCK),
                code @ 30..=37 => self.pen.cell.text = Ink::indexed((code - 30) as u8),
                38 => self.pen.cell.text = color(group, &mut groups).unwrap_or(self.pen.cell.text),
                39 => self.pen.cell.text = Ink::DEFAULT,
                code @ 40..=47 => self.pen.cell.back = Ink::indexed((code - 40) as u8),
                48 => self.pen.cell.back = color(group, &mut groups).unwrap_or(self.pen.cell.back),
                49 => self.pen.cell.back = Ink::DEFAULT,
                58 => self.pen.line = color(group, &mut groups).unwrap_or(self.pen.line),
                59 => self.pen.line = Ink::DEFAULT,
                code @ 90..=97 => self.pen.cell.text = Ink::indexed((code - 82) as u8),
                code @ 100..=107 => self.pen.cell.back = Ink::indexed((code - 92) as u8),
                _ => {}
            }
        }
        self.extra = self.pen.extra();
    }

    /// Starts or ends a link. An address that is too long or has control
    /// characters gives none.
    fn link(&mut self, command: &str) {
        let Some((params, address)) = command.split_once(';') else {
            return;
        };
        let id = params
            .split(':')
            .find_map(|param| param.strip_prefix("id="));
        let id = id.unwrap_or_default();
        let fits = |text: &str| text.len() <= MOST_ADDRESS && !text.contains(char::is_control);
        let same = |link: &&Rc<Link>| *link.address == *address && *link.id == *id;
        self.pen.link = if address.is_empty() || !fits(address) || !fits(id) {
            None
        } else if let Some(link) = self.pen.link.as_ref().filter(same) {
            Some(Rc::clone(link))
        } else {
            Link::new(address, id, &self.links)
        };
        self.extra = self.pen.extra();
    }

    fn test_pattern(&mut self) {
        let grid = self.grid_mut();
        grid.set_region(0..grid.rows());
        for row in 0..grid.rows() {
            let line = grid.row(row);
            line.clear(Ink::DEFAULT);
            line.cells.fill(Cell {
                character: 'E',
                ..Cell::default()
            });
        }
        grid.go_to(0, 0);
    }
}

/// Reads a color from the values that belong to `group`, which colons join or
/// the next groups hold.
fn color<'a>(group: &[u16], more: &mut impl Iterator<Item = &'a [u16]>) -> Option<Ink> {
    let byte = |value: u16| u8::try_from(value).ok();
    if group.len() > 1 {
        return match *group {
            [_, 5, index, ..] => Some(Ink::indexed(byte(index)?)),
            [_, 2, red, green, blue] | [_, 2, _, red, green, blue, ..] => {
                Some(Ink::rgb(byte(red)?, byte(green)?, byte(blue)?))
            }
            _ => None,
        };
    }
    let mut next = || more.next().map(|group| group[0]);
    match next()? {
        5 => next().and_then(byte).map(Ink::indexed),
        2 => {
            let channels = [next()?, next()?, next()?].map(byte);
            let [red, green, blue] = channels;
            Some(Ink::rgb(red?, green?, blue?))
        }
        _ => None,
    }
}

/// Returns the character for lines and corners that takes the place of a letter.
fn line_character(byte: u8) -> char {
    const LINES: [char; 31] = [
        '◆', '▒', '␉', '␌', '␍', '␊', '°', '±', '␤', '␋', '┘', '┐', '┌', '└', '┼', '⎺', '⎻', '─',
        '⎼', '⎽', '├', '┤', '┴', '┬', '│', '≤', '≥', 'π', '≠', '£', '·',
    ];
    let line = byte.checked_sub(b'`').map(usize::from);
    line.and_then(|at| LINES.get(at).copied())
        .unwrap_or(char::from(byte))
}

impl Perform for Emulator {
    fn print(&mut self, mut text: &str) {
        while !text.is_empty() {
            let plain = text.bytes().position(|byte| byte >= 0x80);
            let (ascii, rest) = text.split_at(plain.unwrap_or(text.len()));
            if let Some(&last) = ascii.as_bytes().last() {
                if self.pen.lines[self.pen.set] {
                    for byte in ascii.bytes() {
                        self.put(line_character(byte));
                    }
                } else if self.modes.insert {
                    for byte in ascii.bytes() {
                        self.put(char::from(byte));
                    }
                } else {
                    let (cell, wraps) = (self.pen.cell, self.modes.wraps);
                    let extra = self.extra.take();
                    self.grid_mut()
                        .write(ascii.as_bytes(), cell, extra.as_ref(), wraps);
                    self.extra = extra;
                    self.last = Some(char::from(last));
                }
            }
            let mut characters = rest.chars();
            while let Some(character) = characters.clone().next().filter(|c| !c.is_ascii()) {
                self.put(character);
                characters.next();
            }
            text = characters.as_str();
        }
    }

    fn control(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell = true,
            0x08 => self.go_right(-1),
            b'\t' => self.tab(1),
            b'\n' | 0x0b | 0x0c => {
                let back = self.back();
                let returns = self.modes.line_feed;
                let grid = self.grid_mut();
                grid.cursor.full = false;
                grid.line_feed(back);
                if returns {
                    grid.cursor.column = 0;
                }
            }
            b'\r' => {
                let row = self.grid().cursor.row;
                self.grid_mut().go_to(row, 0);
            }
            0x0e => self.pen.set = 1,
            0x0f => self.pen.set = 0,
            _ => {}
        }
    }

    fn escape(&mut self, intermediate: Option<u8>, last: u8) -> Flow {
        match (intermediate, last) {
            (None, b'7') => self.save(),
            (None, b'8') => self.restore(),
            (None, b'D') => self.control(b'\n'),
            (None, b'E') => {
                self.control(b'\r');
                self.control(b'\n');
            }
            (None, b'H') => {
                let column = self.grid().cursor.column;
                self.tabs[column] = true;
            }
            (None, b'M') => self.reverse_line_feed(),
            (None, b'Z') => return self.reply("\x1b[?62;22c"),
            (None, b'c') => self.reset(),
            (None, b'=') => self.modes.keypad = true,
            (None, b'>') => self.modes.keypad = false,
            (Some(b'('), set) => self.pen.lines[0] = set == b'0',
            (Some(b')'), set) => self.pen.lines[1] = set == b'0',
            (Some(b'#'), b'8') => self.test_pattern(),
            _ => {}
        }
        Flow::Done
    }

    fn sequence(&mut self, params: &Params, last: u8) -> Flow {
        let count = params.count(0);
        let by = count as isize;
        let back = self.back();
        let row = self.grid().cursor.row;
        match (params.private, params.intermediate, last) {
            (None, None, b'@') => {
                let column = self.grid().cursor.column;
                self.grid_mut().row(row).insert(column, count, back);
            }
            (None, None, b'A') => self.go_down(-by),
            (None, None, b'B' | b'e') => self.go_down(by),
            (None, None, b'C' | b'a') => self.go_right(by),
            (None, None, b'D') => self.go_right(-by),
            (None, None, b'E') => {
                self.go_down(by);
                self.control(b'\r');
            }
            (None, None, b'F') => {
                self.go_down(-by);
                self.control(b'\r');
            }
            (None, None, b'G' | b'`') => self.grid_mut().go_to(row, count - 1),
            (None, None, b'H' | b'f') => self.go_to(count, params.count(1)),
            (None, None, b'I') => self.tab(count),
            (None, None, b'J') => self.erase_screen(params.get(0)),
            (None, None, b'K') => self.erase_line(params.get(0)),
            (None, None, b'L') => self.shift_lines(count, true),
            (None, None, b'M') => self.shift_lines(count, false),
            (None, None, b'P') => {
                let column = self.grid().cursor.column;
                self.grid_mut().row(row).remove(column, count, back);
            }
            (None, None, b'S') => {
                let grid = self.grid_mut();
                grid.scroll_up(grid.region(), count, back);
            }
            (None, None, b'T') => {
                let grid = self.grid_mut();
                grid.scroll_down(grid.region(), count, back);
            }
            (None, None, b'X') => {
                let column = self.grid().cursor.column;
                self.grid_mut().row(row).erase(column, column + count, back);
            }
            (None, None, b'Z') => self.tab_back(count),
            (None, None, b'b') => {
                let grid = self.grid();
                let most = grid.columns() * grid.rows();
                if let Some(character) = self.last {
                    for _ in 0..count.min(most) {
                        self.put(character);
                    }
                }
            }
            (None, None, b'c') if params.get(0) == 0 => return self.reply("\x1b[?62;22c"),
            (Some(b'>'), None, b'c') if params.get(0) == 0 => return self.reply("\x1b[>1;0;0c"),
            (None, None, b'd') => {
                let column = self.grid().cursor.column;
                self.go_to(count, column + 1);
            }
            (None, None, b'g') => match params.get(0) {
                0 => {
                    let column = self.grid().cursor.column;
                    self.tabs[column] = false;
                }
                3 => self.tabs.fill(false),
                _ => {}
            },
            (None, None, b'h' | b'l') => {
                for group in params.groups() {
                    match group[0] {
                        4 => self.modes.insert = last == b'h',
                        20 => self.modes.line_feed = last == b'h',
                        _ => {}
                    }
                }
            }
            (Some(b'?'), None, b'h' | b'l') => {
                for group in params.groups() {
                    self.set_private(group[0], last == b'h');
                }
            }
            (None, None, b'm') => self.style(params),
            (None | Some(b'?'), None, b'n') => return self.report_status(params),
            (None | Some(b'?'), Some(b'$'), b'p') => return self.report_mode(params),
            (None, Some(b'!'), b'p') => {
                self.modes = Modes {
                    mouse: self.modes.mouse,
                    mouse_sgr: self.modes.mouse_sgr,
                    ..Modes::default()
                };
                self.pen = Pen::default();
                self.extra = None;
                self.saved[usize::from(self.in_other)] = Saved::default();
                let grid = self.grid_mut();
                grid.set_region(0..grid.rows());
            }
            (None, Some(b' '), b'q') => {
                let style = params.get(0);
                self.modes.blinks = style == 0 || style % 2 == 1;
                self.modes.shape = match style {
                    0..=2 => Shape::Block,
                    3 | 4 => Shape::Underline,
                    _ => Shape::Bar,
                };
            }
            (None, None, b'r') => self.set_region(params),
            (None, None, b's') => self.save(),
            (None, None, b'u') => self.restore(),
            (None, None, b't') if params.get(0) == 18 => {
                let grid = self.grid();
                let size = format!("\x1b[8;{};{}t", grid.rows(), grid.columns());
                return self.reply(&size);
            }
            _ => {}
        }
        Flow::Done
    }

    fn command(&mut self, command: &[u8], bell: bool) -> Flow {
        let command = String::from_utf8_lossy(command);
        let (number, rest) = command.split_once(';').unwrap_or((&command, ""));
        match number {
            "0" | "2" => {
                let shown = rest.chars().filter(|character| !character.is_control());
                self.title = Some(shown.take(MOST_TITLE).collect());
            }
            "8" => self.link(rest),
            "10" | "11" | "12" if rest == "?" => {
                let [red, green, blue] = match number {
                    "10" => self.colors.text,
                    "11" => self.colors.back,
                    _ => self.colors.cursor,
                };
                let end = if bell { "\x07" } else { "\x1b\\" };
                return self.reply(&format!(
                    "\x1b]{number};rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}{end}"
                ));
            }
            _ => {}
        }
        Flow::Done
    }
}
