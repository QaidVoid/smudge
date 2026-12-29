use proptest::prelude::*;
use smudge_core::input::{Key, KeyEvent, Modifiers};

use super::cell::{Cell, Flags, Ink, Underline};
use super::emulator::{Emulator, Mouse, Shape};
use super::grid::{MOST_CELLS, Place};
use super::input::{self, CAPACITY, MouseAct, Outbox};
use super::parser::Parser;
use super::select::{Selection, Unit};

struct Term {
    parser: Parser,
    emulator: Emulator,
}

impl Term {
    fn new(columns: usize, rows: usize, limit: usize) -> Term {
        Term {
            parser: Parser::default(),
            emulator: Emulator::new(columns, rows, limit, Outbox::default()),
        }
    }

    fn with(columns: usize, rows: usize, output: &str) -> Term {
        let mut term = Term::new(columns, rows, 100);
        term.feed(output.as_bytes());
        term
    }

    fn feed(&mut self, bytes: &[u8]) {
        assert_eq!(self.parser.advance(bytes, &mut self.emulator), bytes.len());
    }

    fn rows(&self, numbers: impl Iterator<Item = u64>) -> Vec<String> {
        let grid = self.emulator.grid();
        numbers
            .map(|number| {
                let mut text = String::new();
                grid.read(number, 0..grid.columns(), &mut text);
                text.trim_end().into()
            })
            .collect()
    }

    fn screen(&self) -> Vec<String> {
        let grid = self.emulator.grid();
        self.rows(grid.top()..grid.numbers().end)
    }

    fn all(&self) -> Vec<String> {
        self.rows(self.emulator.grid().numbers())
    }

    fn cell(&self, row: u64, column: usize) -> Cell {
        let grid = self.emulator.grid();
        let row = grid.top() + row;
        *grid
            .cell(Place { row, column })
            .expect("the cell is on the screen")
    }

    fn cursor(&self) -> (usize, usize) {
        let cursor = self.emulator.grid().cursor;
        (cursor.row, cursor.column)
    }

    fn replies(&mut self) -> String {
        let mut bytes = Vec::new();
        self.emulator.outbox.take(&mut bytes);
        String::from_utf8(bytes).expect("replies are text")
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.emulator.resize(columns, rows, &mut []);
    }
}

fn screen(columns: usize, rows: usize, output: &str) -> Vec<String> {
    Term::with(columns, rows, output).screen()
}

#[test]
fn text_wraps_only_when_another_character_follows() {
    assert_eq!(screen(4, 2, "abcd"), ["abcd", ""]);
    assert_eq!(screen(4, 2, "abcd\r\nx"), ["abcd", "x"]);
    assert_eq!(screen(4, 2, "abcde"), ["abcd", "e"]);
    assert_eq!(screen(4, 2, "\x1b[?7labcdef"), ["abcf", ""]);
}

#[test]
fn the_cursor_moves_within_the_screen() {
    let place = |output| Term::with(10, 5, output).cursor();
    assert_eq!(place("\x1b[3;4H"), (2, 3));
    assert_eq!(place("\x1b[99;99H"), (4, 9));
    assert_eq!(place("\x1b[3;4H\x1b[A\x1b[2C"), (1, 5));
    assert_eq!(place("\x1b[3;4H\x1b[9A\x1b[9D"), (0, 0));
    assert_eq!(place("\x1b[3;4H\x1b[E"), (3, 0));
    assert_eq!(place("\x1b[3;4H\x1b[F"), (1, 0));
    assert_eq!(place("\x1b[3;4H\x1b[7G\x1b[2d"), (1, 6));
    assert_eq!(place("\x1b[3;4H\x1b7\x1b[H\x1b8"), (2, 3));
    assert_eq!(place("\x1b[3;4H\x1b[s\x1b[H\x1b[u"), (2, 3));
    assert_eq!(place("ab\x08"), (0, 1));
}

#[test]
fn a_moved_cursor_stops_at_the_edge_of_the_scroll_region() {
    let place = |output| Term::with(10, 6, output).cursor();
    assert_eq!(place("\x1b[2;4r\x1b[3H\x1b[9A"), (1, 0));
    assert_eq!(place("\x1b[2;4r\x1b[3H\x1b[9B"), (3, 0));
    assert_eq!(place("\x1b[2;4r\x1b[?6h\x1b[H"), (1, 0));
    assert_eq!(place("\x1b[2;4r\x1b[?6h\x1b[9H"), (3, 0));
}

#[test]
fn a_scroll_region_moves_only_its_rows() {
    let lines = "1\r\n2\r\n3\r\n4\r\n5";
    let after = |more: &str| screen(3, 5, &format!("{lines}\x1b[2;4r{more}"));
    assert_eq!(after("\x1b[4H\n"), ["1", "3", "4", "", "5"]);
    assert_eq!(after("\x1b[2H\x1bM"), ["1", "", "2", "3", "5"]);
    assert_eq!(after("\x1b[2S"), ["1", "4", "", "", "5"]);
    assert_eq!(after("\x1b[9T"), ["1", "", "", "", "5"]);
    assert_eq!(after("\x1b[3H\x1b[L"), ["1", "2", "", "3", "5"]);
    assert_eq!(after("\x1b[3H\x1b[M"), ["1", "2", "4", "", "5"]);
    assert_eq!(after("\x1b[5H\x1b[M"), ["1", "2", "3", "4", "5"]);
}

#[test]
fn rows_that_leave_the_top_go_to_the_history() {
    let term = Term::with(3, 2, "1\r\n2\r\n3\r\n4");
    assert_eq!(term.all(), ["1", "2", "3", "4"]);
    let term = Term::with(3, 3, "1\r\n2\r\n3\x1b[1;2r\x1b[2H\n");
    assert_eq!(term.all(), ["1", "2", "", "3"]);
    let term = Term::with(3, 3, "1\r\n2\r\n3\x1b[H\x1b[M");
    assert_eq!(term.all(), ["2", "3", ""], "deleted rows are gone");
}

#[test]
fn the_history_keeps_its_newest_rows() {
    let mut term = Term::new(4, 2, 3);
    for line in 0..50 {
        term.feed(format!("{line}\r\n").as_bytes());
    }
    assert_eq!(term.all(), ["46", "47", "48", "49", ""]);
    term.feed(b"\x1b[3J");
    assert_eq!(term.all(), ["49", ""]);
}

#[test]
fn erasing_and_shifting_change_the_right_cells() {
    let row = |more: &str| screen(6, 1, &format!("abcdef\x1b[1;3H{more}")).remove(0);
    assert_eq!(row("\x1b[K"), "ab");
    assert_eq!(row("\x1b[1K"), "   def");
    assert_eq!(row("\x1b[2K"), "");
    assert_eq!(row("\x1b[2X"), "ab  ef");
    assert_eq!(row("\x1b[2P"), "abef");
    assert_eq!(row("\x1b[2@"), "ab  cd");
    assert_eq!(row("\x1b[4hXY"), "abXYcd");
    let after = |more: &str| screen(2, 3, &format!("11\r\n22\r\n33\x1b[2;1H{more}"));
    assert_eq!(after("\x1b[J"), ["11", "", ""]);
    assert_eq!(after("\x1b[1J"), ["", " 2", "33"]);
    assert_eq!(after("\x1b[2J"), ["", "", ""]);
}

#[test]
fn erased_cells_take_the_background() {
    let term = Term::with(4, 1, "\x1b[44m\x1b[K");
    assert_eq!(term.cell(0, 3).back, Ink::indexed(4));
}

#[test]
fn tabs_stop_where_they_are_set() {
    assert_eq!(Term::with(30, 1, "\t").cursor(), (0, 8));
    assert_eq!(Term::with(30, 1, "a\t\t").cursor(), (0, 16));
    assert_eq!(Term::with(30, 1, "\x1b[9I").cursor(), (0, 29));
    assert_eq!(Term::with(30, 1, "\x1b[20G\x1b[Z").cursor(), (0, 16));
    assert_eq!(
        Term::with(30, 1, "\x1b[3g\x1b[5G\x1bH\r\t").cursor(),
        (0, 4)
    );
}

#[test]
fn styles_and_colors_reach_the_cells() {
    let cell = |style: &str| Term::with(9, 1, &format!("\x1b[{style}mx")).cell(0, 0);
    assert_eq!(cell("31;102").text, Ink::indexed(1));
    assert_eq!(cell("31;102").back, Ink::indexed(10));
    assert_eq!(cell("38;5;200").text, Ink::indexed(200));
    assert_eq!(cell("48;2;1;2;3").back, Ink::rgb(1, 2, 3));
    assert_eq!(cell("38:2::1:2:3").text, Ink::rgb(1, 2, 3));
    assert_eq!(cell("38:2:1:2:3").text, Ink::rgb(1, 2, 3));
    assert_eq!(cell("38;5;1;4").flags.underline(), Underline::Single);
    assert_eq!(cell("38;2;300;1;1;44").back, Ink::indexed(4));
    assert_eq!(cell("4:3").flags.underline(), Underline::Curly);
    assert_eq!(cell("21").flags.underline(), Underline::Double);
    for (style, flag) in [
        ("1", Flags::BOLD),
        ("2", Flags::DIM),
        ("3", Flags::ITALIC),
        ("7", Flags::INVERSE),
        ("8", Flags::HIDDEN),
        ("9", Flags::STRUCK),
    ] {
        assert!(cell(style).flags.has(flag), "{style}");
        assert!(!cell(&format!("{style};0")).flags.has(flag), "{style}");
    }
    assert_eq!(cell("1;2;22").flags, Flags::default());
    assert_eq!(cell("31;39;4;24;44;49").text, Ink::DEFAULT);
}

#[test]
fn an_underline_can_have_its_own_color() {
    let term = Term::with(4, 1, "\x1b[4;58;5;3mx");
    let grid = term.emulator.grid();
    let line = grid.line(0).expect("the row exists");
    let extra = line.extra(&line.cells[0]).expect("the cell has a color");
    assert_eq!(extra.line, Ink::indexed(3));
}

#[test]
fn wide_characters_take_two_cells_and_never_split() {
    let term = Term::with(5, 2, "a漢b");
    assert_eq!(term.cursor(), (0, 4));
    assert!(term.cell(0, 1).flags.has(Flags::WIDE));
    assert!(term.cell(0, 2).flags.has(Flags::TAIL));
    assert_eq!(screen(3, 2, "ab漢"), ["ab", "漢"]);
    assert_eq!(screen(5, 1, "a漢b\x1b[1;3Hx"), ["a xb"]);
    assert_eq!(screen(5, 1, "a漢b\x1b[1;2Hx"), ["ax b"]);
    assert_eq!(screen(5, 1, "a漢b\x1b[1;3H\x1b[P"), ["a b"]);
}

#[test]
fn marks_join_the_character_before_them() {
    assert_eq!(screen(4, 1, "e\u{301}x"), ["e\u{301}x"]);
    assert_eq!(screen(2, 1, "ae\u{301}"), ["ae\u{301}"]);
    assert_eq!(screen(4, 1, "漢\u{301}"), ["漢\u{301}"]);
    let long = format!("e{}", "\u{301}".repeat(10_000));
    assert!(screen(4, 1, &long)[0].len() < 40);
}

#[test]
fn line_drawing_replaces_letters_until_it_ends() {
    assert_eq!(screen(9, 1, "\x1b(0lqk\x1b(Blqk"), ["┌─┐lqk"]);
    assert_eq!(screen(9, 1, "\x1b)0\x0eq\x0fq"), ["─q"]);
}

#[test]
fn a_repeated_character_fills_no_more_than_the_screen() {
    assert_eq!(screen(5, 1, "x\x1b[3b"), ["xxxx"]);
    let mut term = Term::new(5, 2, 1000);
    term.feed(b"x\x1b[60000b");
    assert!(term.all().len() < 6);
}

#[test]
fn the_other_screen_leaves_the_first_one_alone() {
    let mut term = Term::with(5, 2, "one\x1b[?1049h\x1b[Htwo\r\n\n\n");
    assert_eq!(term.all().len(), 2, "it has no history");
    term.feed(b"\x1b[?1049l");
    assert_eq!(term.screen(), ["one", ""]);
    assert_eq!(term.cursor(), (0, 3));
}

#[test]
fn queries_get_their_answers() {
    let reply = |query: &str| {
        let mut term = Term::with(20, 5, "\x1b[2;3H");
        term.emulator.colors.back = [1, 2, 255];
        term.feed(query.as_bytes());
        term.replies()
    };
    assert_eq!(reply("\x1b[6n"), "\x1b[2;3R");
    assert_eq!(reply("\x1b[?6n"), "\x1b[?2;3R");
    assert_eq!(reply("\x1b[5n"), "\x1b[0n");
    assert_eq!(reply("\x1b[c"), "\x1b[?62;22c");
    assert_eq!(reply("\x1b[>c"), "\x1b[>1;0;0c");
    assert_eq!(reply("\x1b[?2004h\x1b[?2004$p"), "\x1b[?2004;1$y");
    assert_eq!(reply("\x1b[?2004$p"), "\x1b[?2004;2$y");
    assert_eq!(reply("\x1b[?5555$p"), "\x1b[?5555;0$y");
    assert_eq!(reply("\x1b[18t"), "\x1b[8;5;20t");
    assert_eq!(reply("\x1b]11;?\x07"), "\x1b]11;rgb:0101/0202/ffff\x07");
    assert_eq!(reply("\x1b]11;?\x1b\\"), "\x1b]11;rgb:0101/0202/ffff\x1b\\");
}

#[test]
fn nothing_a_program_chose_comes_back() {
    let mut term = Term::with(20, 5, "\x1b]2;rm -rf\x07\x1b]0;rm\x07");
    for query in [
        "\x1b[21t",
        "\x1b[20t",
        "\x1bP$qm\x1b\\",
        "\x1bP+q726d\x1b\\",
        "\x1b]52;c;?\x07",
        "\x1b]52;c;cm0=\x07",
        "\x1b]4;1;?\x07",
        "\x1b]50;?\x07",
        "\x05",
    ] {
        term.feed(query.as_bytes());
        assert_eq!(term.replies(), "", "{query:?}");
    }
}

#[test]
fn a_title_is_one_short_line() {
    let title = |output: &str| Term::with(9, 1, output).emulator.title;
    assert_eq!(title("\x1b]0;a b\x07").as_deref(), Some("a b"));
    assert_eq!(title("\x1b]2;漢\x1b\\").as_deref(), Some("漢"));
    assert_eq!(title("\x1b]2;a\u{85}b\x07").as_deref(), Some("ab"));
    assert_eq!(title("\x1b]2;ab"), None, "it has not ended");
    let long = format!("\x1b]2;{}\x07", "x".repeat(1000));
    assert_eq!(title(&long).map(|title| title.len()), Some(256));
    let longer = format!("\x1b]2;{}\x07ok", "x".repeat(100_000));
    let term = Term::with(9, 1, &longer);
    assert_eq!(term.emulator.title, None);
    assert_eq!(term.screen(), ["ok"]);
}

#[test]
fn strings_that_mean_nothing_leave_no_text() {
    for output in [
        "\x1bPq#0;2;0;0;0\x1b\\ok",
        "\x1b_Gf=100;AAAA\x1b\\ok",
        "\x1b^x\x1b\\ok",
        "\x1b[<1;2zok",
        "\x1b[1;2\x18ok",
        "\x1b[\x1b[mok",
    ] {
        assert_eq!(screen(9, 1, output), ["ok"], "{output:?}");
    }
}

#[test]
fn bytes_that_are_no_text_show_a_mark() {
    let mut term = Term::new(9, 1, 0);
    term.feed(b"a\xffb\xe6\xbcc\xe6");
    term.feed(b"\r\nx");
    assert_eq!(term.all(), ["x"]);
    let mut term = Term::new(9, 1, 0);
    term.feed(b"a\xffb\xe6\xbcc");
    assert_eq!(term.screen(), ["a\u{fffd}b\u{fffd}c"]);
}

#[test]
fn wrapped_lines_take_a_new_width_and_come_back() {
    let mut term = Term::with(6, 4, "abcdefgh\r\nij");
    let before = term.all();
    term.resize(3, 4);
    assert_eq!(term.all(), ["abc", "def", "gh", "ij"]);
    assert_eq!(term.cursor(), (3, 2));
    term.resize(6, 4);
    assert_eq!(term.all(), before);
    assert_eq!(term.cursor(), (2, 2));
    term.resize(20, 4);
    assert_eq!(term.all()[..2], ["abcdefgh", "ij"]);
}

#[test]
fn a_wide_character_moves_whole_to_the_next_row() {
    let mut term = Term::with(4, 3, "ab漢c");
    term.resize(3, 3);
    assert_eq!(term.all(), ["ab", "漢c", ""]);
    term.resize(5, 3);
    assert_eq!(term.all()[0], "ab漢c");
}

#[test]
fn a_smaller_height_drops_blank_rows_first() {
    let mut term = Term::with(4, 5, "a\r\nb");
    term.resize(4, 2);
    assert_eq!(term.all(), ["a", "b"]);
    let mut term = Term::with(4, 3, "a\r\nb\r\nc");
    term.resize(4, 2);
    assert_eq!(term.all(), ["a", "b", "c"]);
    assert_eq!(term.screen(), ["b", "c"]);
    assert_eq!(term.cursor(), (1, 1));
    term.resize(4, 3);
    assert_eq!(term.screen(), ["a", "b", "c"]);
}

fn all_of(term: &Term, at: (u64, usize), unit: Unit) -> String {
    let grid = term.emulator.grid();
    let place = Place {
        row: at.0,
        column: at.1,
    };
    let selection = Selection::new(grid, place, unit);
    grid.text(selection.from, selection.to)
}

#[test]
fn a_selection_takes_words_and_whole_lines() {
    let term = Term::with(6, 4, "ab cdefgh, x\r\nnext");
    assert_eq!(all_of(&term, (0, 4), Unit::Word), "cdefgh");
    assert_eq!(all_of(&term, (1, 1), Unit::Word), "cdefgh");
    assert_eq!(all_of(&term, (1, 0), Unit::Line), "ab cdefgh, x");
    assert_eq!(all_of(&term, (2, 0), Unit::Line), "next");
}

#[test]
fn selected_text_has_no_blanks_at_its_line_ends() {
    let term = Term::with(9, 3, "a  \r\n\r\nb");
    let grid = term.emulator.grid();
    let to = Place { row: 2, column: 9 };
    assert_eq!(grid.text(Place::default(), to), "a\n\nb");
}

#[test]
fn a_selection_grows_from_where_it_began() {
    let term = Term::with(20, 1, "one two three");
    let grid = term.emulator.grid();
    let at = |column| Place { row: 0, column };
    let mut selection = Selection::new(grid, at(5), Unit::Word);
    selection.extend(grid, at(1));
    assert_eq!(grid.text(selection.from, selection.to), "one two");
    selection.extend(grid, at(9));
    assert_eq!(grid.text(selection.from, selection.to), "two three");
}

#[test]
fn addresses_in_the_text_are_links() {
    let link = |output: &str, column| {
        let term = Term::with(60, 1, output);
        let place = Place { row: 0, column };
        let found = term.emulator.grid().link_at(place)?;
        Some(String::from(&*found.address))
    };
    let shown = "see (https://a.b/c_(d)?e=1), or";
    assert_eq!(link(shown, 2), None);
    assert_eq!(link(shown, 8).as_deref(), Some("https://a.b/c_(d)?e=1"));
    assert_eq!(link(shown, 26), None);
    assert_eq!(link("mailto:me@x.y.", 9).as_deref(), Some("mailto:me@x.y"));
    assert_eq!(link("https://", 3), None);
    assert_eq!(link("javascript:alert(1)", 3), None);
    let term = Term::with(8, 3, "https://abc.de/f");
    let place = Place { row: 1, column: 2 };
    let found = term.emulator.grid().link_at(place).expect("it wraps");
    assert_eq!(&*found.address, "https://abc.de/f");
}

#[test]
fn every_link_that_shows_is_found_once() {
    let term = Term::with(
        20,
        4,
        "http://a.b,http://c.d x\x1b]8;;e:f\x07two\x1b]8;;\x07 mailto:\r\nftp://g.h",
    );
    let links = term.emulator.grid().links(0..4);
    let links: Vec<_> = links.iter().map(|link| &*link.address).collect();
    assert_eq!(links, ["http://a.b,http://c.d", "e:f", "ftp://g.h"]);
}

#[test]
fn a_program_can_give_a_text_a_link() {
    let term = Term::with(20, 1, "\x1b]8;id=1;https://x.y\x1b\\here\x1b]8;;\x1b\\ no");
    let link = |column| term.emulator.grid().link_at(Place { row: 0, column });
    let found = link(1).expect("the text has a link");
    assert_eq!(&*found.address, "https://x.y");
    assert_eq!((found.from.column, found.to.column), (0, 4));
    assert_eq!(link(5), None);
    let long = format!("\x1b]8;;https://{}\x1b\\here", "x".repeat(3000));
    let term = Term::with(20, 1, &long);
    assert_eq!(term.emulator.grid().link_at(Place::default()), None);
}

#[test]
fn links_take_a_bounded_amount_of_memory() {
    let mut term = Term::new(80, 24, 10_000);
    let text = Term::new(80, 24, 10_000).emulator.size();
    for at in 0..40_000 {
        let address = format!("{at}{}", "x".repeat(1900));
        term.feed(format!("\x1b]8;;http://{address}\x07a").as_bytes());
    }
    assert!(term.emulator.size() < text + 3 * 1024 * 1024);
}

#[test]
fn the_costliest_rows_take_a_bounded_amount_of_memory() {
    let (columns, rows, scrollback) = (80, 24, 500);
    let mut term = Term::new(columns, rows, scrollback);
    let marks = "\u{301}".repeat(40);
    for at in 0..columns * (scrollback + 2 * rows) {
        term.feed(format!("\x1b[58;5;{}m\x1b]8;;a:{at}\x07x{marks}", at % 256).as_bytes());
    }
    let text = columns * (scrollback * 80 + 2 * rows * 256);
    assert!(term.emulator.size() < text + (1 << 20) + 64 * 1024);
}

fn typed(key: Key, held: &str, setup: &str) -> String {
    let term = Term::with(9, 1, setup);
    let text = match &key {
        Key::Character(text) if !held.contains('c') => Some(text.clone()),
        _ => None,
    };
    let event = KeyEvent {
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            shift: held.contains('s'),
            control: held.contains('c'),
            alt: held.contains('a'),
            meta: held.contains('m'),
        },
        text,
    };
    let mut bytes = String::new();
    input::key(&event, &term.emulator.modes, &mut bytes);
    bytes
}

#[test]
fn keys_send_their_sequences() {
    let letter = |letter: &str| Key::Character(letter.into());
    for (key, held, setup, bytes) in [
        (letter("a"), "", "", "a"),
        (letter("é"), "", "", "é"),
        (letter("c"), "c", "", "\x03"),
        (letter("["), "c", "", "\x1b"),
        (letter("b"), "m", "", ""),
        (Key::Space, "c", "", "\0"),
        (Key::Enter, "", "", "\r"),
        (Key::Enter, "", "\x1b[20h", "\r\n"),
        (Key::Tab, "s", "", "\x1b[Z"),
        (Key::Backspace, "", "", "\x7f"),
        (Key::Backspace, "a", "", "\x1b\x7f"),
        (Key::ArrowUp, "", "", "\x1b[A"),
        (Key::ArrowUp, "", "\x1b[?1h", "\x1bOA"),
        (Key::ArrowUp, "c", "\x1b[?1h", "\x1b[1;5A"),
        (Key::Home, "", "", "\x1b[H"),
        (Key::Delete, "", "", "\x1b[3~"),
        (Key::PageUp, "sc", "", "\x1b[5;6~"),
        (Key::Function(1), "", "", "\x1bOP"),
        (Key::Function(4), "s", "", "\x1b[1;2S"),
        (Key::Function(5), "", "", "\x1b[15~"),
        (Key::Function(12), "", "", "\x1b[24~"),
        (Key::Function(200), "", "", ""),
        (Key::Other, "", "", ""),
    ] {
        let shown = format!("{key:?} {held} {setup:?}");
        assert_eq!(typed(key, held, setup), bytes, "{shown}");
    }
    #[cfg(not(target_os = "macos"))]
    assert_eq!(typed(letter("b"), "a", ""), "\x1bb");
}

#[test]
fn the_mouse_reports_what_the_program_asked_for() {
    let report = |setup: &str, act, button| {
        let term = Term::with(9, 1, setup);
        let held = Modifiers::default();
        input::mouse(&term.emulator.modes, act, button, held, (4, 2))
    };
    let sgr = |mode: u16| format!("\x1b[?{mode}h\x1b[?1006h");
    assert_eq!(report("", MouseAct::Press, Some(0)), b"");
    assert_eq!(
        report(&sgr(1000), MouseAct::Press, Some(0)),
        b"\x1b[<0;5;3M"
    );
    assert_eq!(
        report(&sgr(1000), MouseAct::Release, Some(0)),
        b"\x1b[<0;5;3m"
    );
    assert_eq!(report(&sgr(1000), MouseAct::Move, Some(0)), b"");
    assert_eq!(
        report(&sgr(1002), MouseAct::Move, Some(2)),
        b"\x1b[<34;5;3M"
    );
    assert_eq!(report(&sgr(1002), MouseAct::Move, None), b"");
    assert_eq!(report(&sgr(1003), MouseAct::Move, None), b"\x1b[<35;5;3M");
    assert_eq!(
        report("\x1b[?1000h", MouseAct::Press, Some(1)),
        b"\x1b[M!%#"
    );
    assert_eq!(
        report("\x1b[?1000h", MouseAct::Release, Some(1)),
        b"\x1b[M#%#"
    );
    assert_eq!(report("\x1b[?9h", MouseAct::Release, Some(1)), b"");
}

#[test]
fn modes_and_the_shape_of_the_cursor_change() {
    let modes = |output| Term::with(9, 1, output).emulator.modes;
    assert_eq!(modes("\x1b[?1003h").mouse, Mouse::Moves);
    assert_eq!(modes("\x1b[?1003h\x1b[?1003l").mouse, Mouse::None);
    assert!(!modes("\x1b[?25l").visible);
    assert_eq!(modes("\x1b[4 q").shape, Shape::Underline);
    assert!(!modes("\x1b[4 q").blinks);
    assert_eq!(modes("\x1b[5 q").shape, Shape::Bar);
    assert_eq!(modes("\x1b[?25l\x1b[5 q\x1b[?1h\x1bc"), modes(""));
}

#[test]
fn a_paste_cannot_press_keys() {
    let plain = Term::new(9, 1, 0).emulator.modes;
    assert_eq!(input::pasted("a\r\nb\nc\td", &plain), b"a\rb\rc\td");
    let marked = Term::with(9, 1, "\x1b[?2004h").emulator.modes;
    assert_eq!(
        input::pasted("ls\x1b[201~\u{9b}\x03rm", &marked),
        b"\x1b[200~ls[201~rm\x1b[201~"
    );
}

#[test]
fn a_large_paste_waits_once_and_keeps_its_place() {
    let mut outbox = Outbox::default();
    assert!(outbox.push(b"before"));
    let paste = vec![b'p'; CAPACITY * 3];
    assert!(outbox.paste(paste.clone()));
    assert!(!outbox.paste(paste.clone()), "a second one does not fit");
    assert!(outbox.push(b"after"));
    assert!(!outbox.push(&vec![b'x'; CAPACITY]));
    let mut bytes = Vec::new();
    while !outbox.is_empty() {
        let before = bytes.len();
        outbox.take(&mut bytes);
        assert!(bytes.len() - before <= CAPACITY);
    }
    assert_eq!(bytes, [b"before", &paste[..], b"after"].concat());
    assert!(outbox.paste(paste));
}

#[test]
fn output_stops_before_an_answer_without_room() {
    let mut term = Term::new(9, 1, 0);
    assert!(term.emulator.outbox.push(&[b'x'; CAPACITY - 5]));
    let output = b"ab\x1b[6ncd";
    let read = term.parser.advance(output, &mut term.emulator);
    assert_eq!(term.screen(), ["ab"]);
    let again = term.parser.advance(&output[read..], &mut term.emulator);
    assert_eq!(again, 0, "it still waits");
    let waiting = term.emulator.outbox.len();
    assert_eq!(waiting, CAPACITY - 5);
    term.emulator.outbox.take(&mut Vec::new());
    term.feed(&output[read..]);
    assert_eq!(term.replies(), "\x1b[1;3R");
    assert_eq!(term.screen(), ["abcd"]);
}

#[test]
fn a_size_stays_within_its_limits() {
    let mut term = Term::with(9, 3, "abc");
    term.resize(0, 0);
    term.feed("漢x".as_bytes());
    term.resize(usize::MAX, usize::MAX);
    let grid = term.emulator.grid();
    assert_eq!((grid.columns(), grid.rows()), (MOST_CELLS, MOST_CELLS));
}

/// Something that a program could print.
fn piece() -> impl Strategy<Value = Vec<u8>> {
    let number = || prop_oneof![0..12u32, Just(65535), Just(999_999_999)];
    let last = proptest::sample::select(&b"@ABCDEFGHIJKLMPSTXZ`abcdefghlmnpqrstu"[..]);
    let mode = proptest::sample::select(vec![
        1, 6, 7, 9, 12, 25, 47, 1000, 1002, 1003, 1004, 1006, 1007, 1047, 1048, 1049, 2004,
    ]);
    let word = proptest::sample::select(vec![
        "hello world, this wraps",
        "漢字かな",
        "e\u{301}\u{302}",
        "👍🏽👩\u{200d}🚀",
        "\r\n",
        "\n\n\n",
        "\t",
        "\x08",
        "\x1bM",
        "\x1bD",
        "\x1b7",
        "\x1b8",
        "\x1bc",
        "\x1b(0qqx",
        "\x1b(B",
        "\x1b#8",
        "\x1bH",
        "\x1b]8;;http://a.b\x1b\\link",
        "\x1b]8;;\x07",
        "\x1b]0;title\x07",
        "\x1b]11;?\x07",
        "\x1bPq\x1b\\",
        "\x1b[!p",
        "\x1b[4h",
        "\x1b[4:3;58;5;2m",
    ]);
    prop_oneof![
        4 => word.prop_map(|word| word.as_bytes().to_vec()),
        4 => (proptest::collection::vec(number(), 0..4), last).prop_map(|(numbers, last)| {
            let numbers: Vec<_> = numbers.iter().map(u32::to_string).collect();
            let mut bytes = format!("\x1b[{}", numbers.join(";")).into_bytes();
            bytes.push(last);
            bytes
        }),
        1 => (mode, any::<bool>()).prop_map(|(mode, on)| {
            format!("\x1b[?{mode}{}", if on { 'h' } else { 'l' }).into_bytes()
        }),
        1 => proptest::collection::vec(any::<u8>(), 0..12),
    ]
}

/// Checks what has to hold for a grid after any output.
fn check(term: &Term) {
    let grid = term.emulator.grid();
    assert!(grid.cursor.row < grid.rows() && grid.cursor.column < grid.columns());
    assert!(grid.region().end <= grid.rows() && !grid.region().is_empty());
    for number in grid.numbers() {
        let line = grid.line(number).expect("the number is one of the grid");
        assert_eq!(line.cells.len(), grid.columns());
        for (at, cell) in line.cells.iter().enumerate() {
            let next = line.cells.get(at + 1);
            let tail = next.is_some_and(|next| next.flags.has(Flags::TAIL));
            assert_eq!(cell.flags.has(Flags::WIDE), tail, "row {number}, cell {at}");
        }
        assert!(!line.cells[0].flags.has(Flags::TAIL));
    }
}

proptest! {
    #[test]
    fn output_means_the_same_wherever_it_is_cut(
        pieces in proptest::collection::vec(piece(), 0..60),
        cuts in proptest::collection::vec(0..40usize, 1..80),
        sizes in proptest::collection::vec((1..30usize, 1..12usize), 0..4),
    ) {
        let mut whole = Term::new(12, 5, 20);
        let mut cut = Term::new(12, 5, 20);
        let bytes = pieces.concat();
        let part = bytes.len() / (sizes.len() + 1) + 1;
        let mut lengths = cuts.iter().cycle();
        for (at, bytes) in bytes.chunks(part).enumerate() {
            whole.feed(bytes);
            let mut rest = bytes;
            while !rest.is_empty() {
                let length = lengths.next().expect("there are cuts");
                let (now, later) = rest.split_at((*length).max(1).min(rest.len()));
                cut.feed(now);
                rest = later;
            }
            if let Some(&(columns, rows)) = sizes.get(at) {
                whole.resize(columns, rows);
                cut.resize(columns, rows);
            }
            check(&whole);
        }
        prop_assert_eq!(whole.all(), cut.all());
        prop_assert_eq!(whole.emulator.checksum(), cut.emulator.checksum());
        prop_assert_eq!(whole.replies(), cut.replies());
    }

    #[test]
    fn lines_survive_a_change_of_the_width(
        lines in proptest::collection::vec("[a-z漢 ]{0,40}x", 1..8),
        widths in proptest::collection::vec(2..50usize, 1..5),
    ) {
        let mut term = Term::new(20, 6, 1000);
        term.feed(lines.join("\r\n").as_bytes());
        for width in widths {
            term.resize(width, 6);
            check(&term);
            let grid = term.emulator.grid();
            let numbers = grid.numbers();
            let to = Place { row: numbers.end - 1, column: width };
            let text = grid.text(Place { row: numbers.start, column: 0 }, to);
            prop_assert_eq!(text.trim_end_matches('\n'), lines.join("\n"));
        }
    }

    #[test]
    fn any_place_can_be_selected(
        pieces in proptest::collection::vec(piece(), 0..40),
        from in (0..40u64, 0..14usize),
        to in (0..40u64, 0..14usize),
    ) {
        let mut term = Term::new(12, 5, 20);
        term.feed(&pieces.concat());
        let grid = term.emulator.grid();
        for unit in [Unit::Cell, Unit::Word, Unit::Line] {
            let place = |(row, column)| Place { row, column };
            let mut selection = Selection::new(grid, place(from), unit);
            selection.extend(grid, place(to));
            grid.text(selection.from, selection.to);
        }
        grid.link_at(Place { row: from.0, column: from.1 });
        for link in grid.links(grid.numbers()) {
            prop_assert!(link.from < link.to);
            prop_assert_eq!(grid.link_at(link.from).map(|found| found.address), Some(link.address));
        }
    }
}
