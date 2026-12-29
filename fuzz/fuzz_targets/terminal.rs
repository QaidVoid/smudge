//! Runs arbitrary output through a terminal, with sizes that change in
//! between, and selects what is there.
//!
//! Output that arrives in pieces must mean the same as in one piece, every row
//! must keep its form, and the memory must stay within its bound.

#![no_main]
#![allow(dead_code)]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/smudge-widgets/src/terminal/cell.rs"]
mod cell;
#[path = "../../crates/smudge-widgets/src/terminal/emulator.rs"]
mod emulator;
#[path = "../../crates/smudge-widgets/src/terminal/grid.rs"]
mod grid;
#[path = "../../crates/smudge-widgets/src/terminal/input.rs"]
mod input;
#[path = "../../crates/smudge-widgets/src/terminal/parser.rs"]
mod parser;
#[path = "../../crates/smudge-widgets/src/terminal/select.rs"]
mod select;

use cell::Flags;
use emulator::Emulator;
use grid::Place;
use input::Outbox;
use parser::Parser;
use select::{Selection, Unit};

const HISTORY: usize = 30;

struct Term {
    parser: Parser,
    emulator: Emulator,
}

impl Term {
    fn new() -> Term {
        Term {
            parser: Parser::default(),
            emulator: Emulator::new(20, 6, HISTORY, Outbox::default()),
        }
    }

    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let read = self.parser.advance(bytes, &mut self.emulator);
            bytes = &bytes[read..];
            self.emulator.outbox.take(&mut Vec::new());
        }
    }

    fn check(&self) {
        let grid = self.emulator.grid();
        assert!(grid.cursor.row < grid.rows() && grid.cursor.column < grid.columns());
        assert!(grid.numbers().end - grid.numbers().start <= (HISTORY + grid.rows()) as u64);
        for number in grid.numbers() {
            let cells = &grid.line(number).expect("the row exists").cells;
            assert_eq!(cells.len(), grid.columns());
            assert!(!cells[0].flags.has(Flags::TAIL));
            for (at, cell) in cells.iter().enumerate() {
                let next = cells.get(at + 1);
                let tail = next.is_some_and(|next| next.flags.has(Flags::TAIL));
                assert_eq!(cell.flags.has(Flags::WIDE), tail);
            }
        }
        let cells = (HISTORY + 3 * 64) * 64;
        assert!(self.emulator.size() < cells * 256 + (1 << 20) + 64 * 1024);
    }

    fn select(&self, from: u8, to: u8) {
        let grid = self.emulator.grid();
        let place = |at: u8| Place {
            row: grid.numbers().start + u64::from(at >> 3),
            column: usize::from(at) % (grid.columns() + 1),
        };
        for unit in [Unit::Cell, Unit::Word, Unit::Line] {
            let mut selection = Selection::new(grid, place(from), unit);
            selection.extend(grid, place(to));
            grid.text(selection.from, selection.to);
        }
        grid.link_at(place(from));
        for link in grid.links(grid.numbers()) {
            assert!(link.from < link.to);
            let found = grid.link_at(link.from).expect("the link starts here");
            assert_eq!(found.address, link.address);
        }
    }
}

fuzz_target!(|bytes: &[u8]| {
    let (mut pieces, mut whole) = (Term::new(), Term::new());
    let mut waiting = Vec::new();
    let mut rest = bytes;
    while let Some((&head, after)) = rest.split_first() {
        match (head, after) {
            (0xf0.., [one, other, after @ ..]) => {
                rest = after;
                whole.feed(&waiting);
                waiting.clear();
                let (columns, rows) = (usize::from(one % 64), usize::from(other % 64));
                pieces.emulator.resize(columns, rows, &mut []);
                whole.emulator.resize(columns, rows, &mut []);
            }
            (0xe0.., [one, other, after @ ..]) => {
                rest = after;
                pieces.select(*one, *other);
            }
            _ => {
                let (piece, after) = after.split_at(usize::from(head).min(after.len()));
                rest = after;
                pieces.feed(piece);
                waiting.extend_from_slice(piece);
            }
        }
        pieces.check();
    }
    whole.feed(&waiting);
    assert_eq!(pieces.emulator.checksum(), whole.emulator.checksum());
});
