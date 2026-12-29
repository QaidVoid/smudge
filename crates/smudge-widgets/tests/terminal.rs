//! A terminal through its public interface: what it shows, what the program
//! gets, and what assistive technology hears.

#![cfg(feature = "terminal")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::{Element, show};
use smudge_core::geometry::{Point, Size};
use smudge_core::input::{ClipboardAction, InputEvent, Key, Modifiers, PointerButton};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{FontFamily, pct};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_widgets::column;
use smudge_widgets::terminal::{TerminalExt, TerminalIo, TerminalView, terminal};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 240.0;

/// A terminal that fills a window and has the focus, with an empty clipboard.
struct Term {
    io: TerminalIo,
    harness: Harness,
    clipboard: MemoryClipboard,
}

impl Term {
    fn new() -> Term {
        Term::with(|view| view)
    }

    fn with(more: impl Fn(Element<TerminalView>) -> Element<TerminalView> + 'static) -> Term {
        let io = TerminalIo::new();
        let shown = io.clone();
        let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
            more(terminal(shown.clone()).width(pct(100.0)).height(pct(100.0)))
        });
        let clipboard = MemoryClipboard::default();
        harness.app().set_clipboard(Box::new(clipboard.clone()));
        harness.settle();
        harness.press_key(Key::Tab);
        harness.settle();
        Term {
            io,
            harness,
            clipboard,
        }
    }

    fn print(&mut self, output: &str) {
        assert_eq!(self.io.feed(output.as_bytes()), output.len());
        self.harness.settle();
    }

    /// What the program gets.
    fn input(&mut self) -> String {
        self.harness.settle();
        let mut bytes = Vec::new();
        while self.io.has_input() {
            self.io.take_input(&mut bytes);
        }
        String::from_utf8(bytes).expect("the input is text")
    }

    fn node(&mut self) -> SemanticsNode {
        self.harness.settle();
        let nodes = self.harness.app().semantics_nodes();
        let mut nodes = nodes.into_iter();
        let terminal = nodes.find(|node| node.role == Role::MultilineTextInput);
        terminal.expect("the terminal has a node")
    }

    fn lines(&mut self) -> Vec<String> {
        let text = self.node().value.expect("the terminal has a text");
        text.trim_end().lines().map(String::from).collect()
    }

    /// The middle of a cell.
    fn at(&mut self, row: usize, column: usize) -> Point {
        let (columns, rows) = self.io.grid();
        Point {
            x: 9.0 + (column as f32 + 0.5) * cell(WIDTH - 18.0, columns),
            y: 7.0 + (row as f32 + 0.5) * cell(HEIGHT - 14.0, rows),
        }
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.harness.button_down(from);
        self.harness.move_to(to);
        self.harness.button_up(to);
        self.harness.settle();
    }

    fn hold(&mut self, modifiers: Modifiers) {
        self.harness.event(InputEvent::ModifiersChanged(modifiers));
    }

    fn shortcut(&mut self, key: &str) {
        let modifiers = if cfg!(target_os = "macos") {
            Modifiers {
                meta: true,
                ..Modifiers::default()
            }
        } else {
            CONTROL_SHIFT
        };
        let key = Key::Character(key.into());
        self.harness.press_key_with(key, modifiers);
        self.harness.settle();
    }

    fn copied(&mut self) -> Option<String> {
        self.clipboard.get()
    }
}

/// The size of a cell, of which `count` fit in `length`.
fn cell(length: f32, count: u16) -> f32 {
    (length / f32::from(count)).floor()
}

const CONTROL_SHIFT: Modifiers = Modifiers {
    shift: true,
    control: true,
    alt: false,
    meta: false,
};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    control: false,
    alt: false,
    meta: false,
};

fn command() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

#[test]
fn what_the_user_enters_reaches_the_program_in_order() {
    let mut term = Term::new();
    term.harness.type_text("ls");
    term.print("\x1b[6n");
    term.harness.event(InputEvent::ImePreedit {
        text: "かん".into(),
        cursor: None,
    });
    term.harness
        .event(InputEvent::ImeCommit { text: "漢".into() });
    term.clipboard.set("a\nb".into());
    term.shortcut("v");
    term.print("\x1b[?2004h");
    term.shortcut("v");
    term.print("\x1b[?2004l");
    term.harness
        .event(InputEvent::Clipboard(ClipboardAction::Paste));
    term.harness.press_key(Key::Enter);
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let key = Key::Character("c".into());
    term.harness.press_key_with(key, control);
    assert_eq!(
        term.input(),
        "ls\x1b[1;1R漢a\rb\x1b[200~a\rb\x1b[201~a\rb\r\x03"
    );
}

#[test]
fn a_new_size_changes_the_grid() {
    let mut term = Term::new();
    let before = term.io.grid();
    let told = Rc::new(RefCell::new(Vec::new()));
    let (io, hears) = (term.io.clone(), Rc::clone(&told));
    let _effect = RenderEffect::new(move || hears.borrow_mut().push(io.grid()));
    term.harness.app().set_viewport(
        Size {
            width: WIDTH / 2.0,
            height: HEIGHT / 2.0,
        },
        1.0,
    );
    term.harness.settle();
    let after = term.io.grid();
    assert!(after.0 < before.0 && after.1 < before.1);
    assert_eq!(*told.borrow(), [before, after]);
}

#[test]
fn assistive_technology_reads_the_lines_the_cursor_and_the_selection() {
    let mut term = Term::new();
    term.print("one two\r\n漢字 https://a.b\r\n$ ");
    assert_eq!(term.lines(), ["one two", "漢字 https://a.b", "$"]);
    let node = term.node();
    let text = node.value.clone().expect("the terminal has a text");
    let runs: String = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(runs, text);
    let cursor = node.text_selection.expect("the terminal has a cursor");
    assert_eq!(cursor.anchor, cursor.focus);
    assert_eq!(cursor.focus.byte, text.find("$ ").expect("a prompt") + 2);
    assert_eq!(node.links.len(), 1);
    assert_eq!(&text[node.links[0].clone()], "https://a.b");
    let run = &node.text_runs[1];
    assert_eq!(run.character_widths[0], 2.0 * run.character_widths[2]);
}

#[test]
fn the_keyboard_selects_and_copies() {
    let mut term = Term::new();
    term.print("one two\r\nthree\r\n$ ");
    term.harness.press_key_with(Key::Space, CONTROL_SHIFT);
    term.harness.press_key(Key::ArrowUp);
    term.harness.press_key(Key::ArrowUp);
    term.harness.press_key(Key::End);
    for _ in 0..3 {
        term.harness.press_key_with(Key::ArrowLeft, SHIFT);
    }
    let node = term.node();
    let text = node.value.expect("the terminal has a text");
    let selection = node.text_selection.expect("there is a selection");
    assert_eq!(&text[selection.focus.byte..selection.anchor.byte], "two");
    assert_eq!(term.io.selected_text().as_deref(), Some("two"));
    term.harness.press_key(Key::Enter);
    assert_eq!(term.copied().as_deref(), Some("two"));
    assert_eq!(term.input(), "", "the program hears nothing of it");
    term.harness.type_text("x");
    assert_eq!(term.input(), "x");
}

#[test]
fn everything_can_be_selected() {
    let mut term = Term::new();
    for line in 0..40 {
        term.print(&format!("{line}\r\n"));
    }
    term.shortcut("a");
    term.shortcut("c");
    let lines: Vec<_> = (0..40).map(|line| line.to_string()).collect();
    assert_eq!(term.copied(), Some(lines.join("\n")));
}

#[test]
fn the_mouse_selects_characters_words_and_lines() {
    let mut term = Term::new();
    term.print("one two-three four\r\nnext");
    let (from, to) = (term.at(0, 1), term.at(1, 1));
    let left = |at: Point| Point {
        x: at.x - 3.0,
        ..at
    };
    term.drag(left(from), left(to));
    let selected = |term: &Term| term.io.selected_text().unwrap_or_default();
    assert_eq!(selected(&term), "ne two-three four\nn");
    let at = term.at(0, 6);
    term.harness.advance(Duration::from_secs(1));
    term.harness.click(at);
    assert_eq!(selected(&term), "", "a click lets go of the selection");
    term.harness.click(at);
    assert_eq!(selected(&term), "two-three");
    term.harness.click(at);
    assert_eq!(selected(&term), "one two-three four");
    term.shortcut("c");
    assert_eq!(term.copied().as_deref(), Some("one two-three four"));
}

#[test]
fn output_over_a_selection_ends_it() {
    let mut term = Term::new();
    term.print("one\r\ntwo\r\n");
    let (from, to) = (term.at(0, 0), term.at(0, 3));
    term.drag(from, to);
    assert!(term.io.selected_text().is_some());
    term.print("three");
    assert!(term.io.selected_text().is_some());
    term.print("\x1b[Hnew");
    assert_eq!(term.io.selected_text(), None);
}

#[test]
fn a_program_that_asks_for_the_mouse_gets_it() {
    let mut term = Term::new();
    term.print("text\x1b[?1002h\x1b[?1006h");
    let (from, to) = (term.at(0, 0), term.at(1, 2));
    term.drag(from, to);
    assert_eq!(term.input(), "\x1b[<0;1;1M\x1b[<32;3;2M\x1b[<0;3;2m");
    assert_eq!(term.io.selected_text(), None);
    term.harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -20.0 },
    });
    assert_eq!(term.input(), "\x1b[<64;3;2M");
    term.hold(SHIFT);
    let to = term.at(0, 3);
    term.drag(from, to);
    assert_eq!(term.input(), "");
    assert!(term.io.selected_text().is_some());
}

#[test]
fn the_wheel_scrolls_the_history_and_a_key_returns() {
    let mut term = Term::new();
    for line in 0..100 {
        term.print(&format!("line {line}\r\n"));
    }
    let rows = usize::from(term.io.grid().1);
    let first = 101 - rows;
    let at = term.at(1, 1);
    term.harness.move_to(at);
    assert_eq!(term.lines()[0], format!("line {first}"));
    let height = cell(HEIGHT - 14.0, term.io.grid().1);
    term.harness.event(InputEvent::Wheel {
        delta: Point {
            x: 0.0,
            y: -10.0 * height,
        },
    });
    assert_eq!(term.lines()[0], format!("line {}", first - 10));
    term.harness.assert_matches_full_repaint();
    term.print("more\r\n");
    assert_eq!(term.lines()[0], format!("line {}", first - 10), "it stays");
    term.harness.press_key_with(Key::Home, SHIFT);
    assert_eq!(term.lines()[0], "line 0");
    term.harness.press_key_with(Key::PageDown, SHIFT);
    assert_eq!(term.lines()[0], format!("line {rows}"));
    term.harness.type_text("x");
    assert_eq!(term.lines()[0], format!("line {}", first + 1));
}

#[test]
fn the_scrollbar_goes_through_the_history() {
    let mut term = Term::new();
    for line in 0..100 {
        term.print(&format!("line {line}\r\n"));
    }
    let x = WIDTH - 5.0;
    let end = HEIGHT - 10.0;
    term.harness.button_down(Point { x, y: end });
    term.harness.move_to(Point { x, y: -50.0 });
    term.harness.button_up(Point { x, y: -50.0 });
    assert_eq!(term.lines()[0], "line 0");
    assert_eq!(term.io.selected_text(), None);
    term.harness.assert_matches_full_repaint();
}

#[test]
fn the_wheel_moves_the_cursor_in_a_program_that_fills_the_screen() {
    let mut term = Term::new();
    term.print("\x1b[?1049h");
    let at = term.at(1, 1);
    term.harness.move_to(at);
    term.harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 40.0 },
    });
    assert_eq!(term.input(), "\x1b[B\x1b[B");
}

#[test]
fn a_link_opens_only_when_the_user_asks_the_app() {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let hears = Rc::clone(&opened);
    let mut term = Term::with(move |view| {
        let hears = Rc::clone(&hears);
        view.on_open_link(move |address| hears.borrow_mut().push(address.to_owned()))
    });
    term.print("http://plain.example/a and \x1b]8;;file:///etc\x1b\\this\x1b]8;;\x1b\\");
    let (plain, named) = (term.at(0, 3), term.at(0, 28));
    term.harness.click(plain);
    assert!(opened.borrow().is_empty());
    term.hold(command());
    term.harness.click(plain);
    term.harness.click(named);
    assert_eq!(*opened.borrow(), ["http://plain.example/a", "file:///etc"]);
    let node = term.node();
    assert!(term.harness.app().press_link(node.id, 1));
    assert_eq!(opened.borrow().len(), 3);
}

#[test]
fn output_never_reaches_the_clipboard() {
    let mut term = Term::new();
    term.clipboard.set("mine".into());
    term.print("\x1b]52;c;cm0gLXJm\x07\x1b]52;c;?\x07");
    assert_eq!(term.copied().as_deref(), Some("mine"));
    assert_eq!(term.input(), "");
}

#[test]
fn the_app_hears_of_titles_and_the_bell() {
    let (title, bells) = (Rc::new(RefCell::new(String::new())), Rc::new(Cell::new(0)));
    let (hears, rings) = (Rc::clone(&title), Rc::clone(&bells));
    let mut term = Term::with(move |view| {
        let (hears, rings) = (Rc::clone(&hears), Rc::clone(&rings));
        view.on_title(move |title| *hears.borrow_mut() = title.into())
            .on_bell(move || rings.set(rings.get() + 1))
    });
    term.print("\x1b]0;first\x07\x1b]2;second\x07\x07\x07");
    assert_eq!(*title.borrow(), "second");
    assert_eq!(bells.get(), 1);
}

#[test]
fn a_program_can_ask_for_the_focus() {
    let mut term = Term::new();
    term.print("\x1b[?1004h");
    term.harness.event(InputEvent::WindowFocus(false));
    assert_eq!(term.input(), "\x1b[O");
    term.harness.event(InputEvent::WindowFocus(true));
    assert_eq!(term.input(), "\x1b[I");
}

#[test]
fn tab_goes_to_the_program_and_control_tab_moves_the_focus() {
    let mut term = Term::new();
    term.harness.press_key(Key::Tab);
    assert_eq!(term.input(), "\t");
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    term.harness.press_key_with(Key::Tab, control);
    assert_eq!(term.input(), "");
}

#[test]
fn a_program_that_reads_nothing_holds_the_input_back() {
    let refused = Rc::new(Cell::new(0));
    let counts = Rc::clone(&refused);
    let mut term = Term::with(move |view| {
        let counts = Rc::clone(&counts);
        view.on_refused_input(move |bytes| counts.set(counts.get() + bytes))
    });
    let large = "p".repeat(200_000);
    assert!(term.io.paste(&large));
    assert!(!term.io.paste(&large));
    assert_eq!(refused.get(), 200_000);
    term.harness.type_text("x");
    let input = term.input();
    assert_eq!(input.len(), 200_001);
    assert!(input.ends_with('x'));
    assert!(term.io.paste(&large));
}

#[test]
fn queries_without_an_end_hold_the_output_back() {
    let mut term = Term::new();
    let queries = "\x1b[6n".repeat(100_000);
    let fed = term.io.feed(queries.as_bytes());
    for _ in 0..20 {
        term.harness.frame();
    }
    let more = "x".repeat(2_000_000);
    let taken = term.io.feed(more.as_bytes());
    assert!(taken < more.len());
    assert!(!term.io.has_room());
    let mut answers = 0;
    for _ in 0..100 {
        answers += term.input().matches("\x1b[1;1R").count();
        term.harness.frame();
    }
    assert_eq!(answers * 4, fed);
    assert!(term.io.has_room());
}

#[test]
fn a_view_that_comes_back_shows_the_same_screen() {
    let io = TerminalIo::new();
    let on = RwSignal::new(true);
    let (shown, visible) = (io.clone(), on.clone());
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        let shown = shown.clone();
        let visible = visible.clone();
        panel().width(pct(100.0)).height(pct(100.0)).child(show(
            move || visible.get(),
            move || terminal(shown.clone()).width(pct(100.0)).height(pct(100.0)),
        ))
    });
    harness.settle();
    io.feed(b"kept\r\n\x1b[31mred");
    harness.settle();
    let before = harness.png();
    on.set(false);
    harness.settle();
    assert_ne!(harness.png(), before);
    assert_eq!(io.feed(b"!"), 1, "output waits for a view");
    on.set(true);
    harness.settle();
    io.feed(b"\x08 \x08");
    harness.settle();
    assert_eq!(harness.png(), before);
}

#[test]
fn one_character_paints_one_row() {
    let mut term = Term::new();
    term.print(&"full of text\r\n".repeat(30));
    term.io.feed(b"x");
    let report = term.harness.frame();
    let area: u64 = report.damage.iter().map(|rect| rect.area()).sum();
    assert!(area < 1000, "{:?}", report.damage);
    assert!(!report.layout_ran);
    term.harness.assert_matches_full_repaint();
}

#[test]
fn scrolling_moves_the_pixels_of_the_rows_that_stay() {
    let mut term = Term::new();
    term.print(&"a row of text\r\n".repeat(100));
    let over = term.at(3, 3);
    term.harness.move_to(over);
    term.harness.settle();
    term.harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    let wheel = term.harness.app().frame().list.moves().is_some();
    assert!(wheel, "the wheel draws all rows");

    term.harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 400.0 },
    });
    term.harness.app().frame();
    term.harness.app().frame();
    term.io.feed(b"another\r\n");
    let line = term.harness.app().frame().list.moves().is_some();
    assert!(line, "a new line draws all rows");
}

#[test]
fn a_cursor_blinks_only_with_the_focus_and_with_motion() {
    let mut term = Term::new();
    term.print("x");
    let half = Duration::from_millis(540);
    assert!(!term.harness.advance(half).damage.is_empty());
    assert!(!term.harness.advance(half).damage.is_empty());
    term.print("\x1b[2 q");
    term.harness.advance(half);
    assert!(term.harness.advance(half).damage.is_empty());
}

#[test]
fn a_finger_selects_a_word_after_a_long_press() {
    let mut term = Term::new();
    term.print("one two three");
    let at = term.at(0, 5);
    term.harness.touch_down(1, at);
    term.harness.advance(Duration::from_millis(600));
    assert_eq!(term.io.selected_text().as_deref(), Some("two"));
    let to = term.at(0, 10);
    term.harness.touch_move(1, to);
    term.harness.touch_up(1, to);
    assert_eq!(term.io.selected_text().as_deref(), Some("two three"));
}

#[test]
fn a_finger_scrolls_the_history() {
    let mut term = Term::new();
    for line in 0..100 {
        term.print(&format!("line {line}\r\n"));
    }
    let before = term.lines()[0].clone();
    let (from, to) = (term.at(1, 5), term.at(9, 5));
    term.harness.touch_down(1, from);
    term.harness.touch_move(1, to);
    term.harness.touch_up(1, to);
    assert_ne!(term.lines()[0], before);
    assert_eq!(term.io.selected_text(), None);
}

#[test]
fn a_stylesheet_sets_the_colors() {
    let mut term = Term::new();
    term.print("\x1b[41m\x1b[K\x1b[m\r\n");
    let row = |term: &Term, y| term.harness.pixel(200, y).expect("a pixel");
    let red = row(&term, 12);
    term.harness.app().set_color_scheme(Some(ColorScheme::Dark));
    term.harness.settle();
    assert_ne!(row(&term, 12), red);
    let sheet = "terminal { --terminal-1: #010203; --terminal-background: #040506; }";
    let sheet = Stylesheet::parse("app.css", sheet);
    term.harness.app().add_stylesheet(sheet);
    term.harness.settle();
    assert_eq!(row(&term, 12), [1, 2, 3, 255]);
    assert_eq!(row(&term, 100), [4, 5, 6, 255]);
    term.harness.assert_matches_full_repaint();
}

#[test]
fn two_terminals_do_not_share_their_text() {
    let (one, other) = (TerminalIo::new(), TerminalIo::new());
    let shown = (one.clone(), other.clone());
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        column()
            .child(terminal(shown.0.clone()).height(pct(50.0)))
            .child(terminal(shown.1.clone()).height(pct(50.0)))
    });
    harness.settle();
    one.feed(b"one");
    harness.settle();
    assert_ne!(one.checksum(), other.checksum());
}

const SHOW: &str = "\x1b[32m~/work\x1b[m \x1b[34m$\x1b[m ls --color\r\n\
\x1b[34msrc\x1b[m \x1b[31mred\x1b[m \x1b[32mgreen\x1b[m \x1b[33myellow\x1b[m \x1b[35mpink\x1b[m \x1b[36mcyan\x1b[m \x1b[37mwhite\x1b[m \x1b[90mgray\x1b[m\r\n\
\x1b[2mdim\x1b[m \x1b[7minverse\x1b[m \x1b[9mstruck\x1b[m\r\n\
\x1b[4msingle\x1b[m \x1b[4:2mdouble\x1b[m \x1b[4:3;58;5;1mcurly\x1b[m \x1b[4:4mdotted\x1b[m \x1b[4:5mdashed\x1b[m e\u{301}\r\n\
\x1b[41m 41 \x1b[42m 42 \x1b[44m 44 \x1b[46m 46 \x1b[48;5;208m 208 \x1b[48;2;90;40;160;97m rgb \x1b[m\r\n\
┌──┬──┐ ╭────╮ ┏━━┓ ▁▂▃▄▅▆▇█ ░▒▓ ▖▗▘▝▚▞ ╔═╦═╕\r\n\
│  │  │ │ ok │ ┃  ┃ ▏▎▍▌▋▊▉█ → é    ╠═╬═╡\r\n\
└──┴──┘ ╰────╯ ┗━━┛ https://a.b/path\r\n$ ";

#[test]
fn bold_and_italic_text_look_different() {
    let mut pictures = Vec::new();
    for look in ["", "1", "3", "1;3"] {
        let mut term = Term::new();
        term.print(&format!("\x1b[{look}mtext\x1b[m"));
        pictures.push(term.harness.png());
    }
    for (at, picture) in pictures.iter().enumerate() {
        assert!(!pictures[..at].contains(picture), "look {at}");
    }
}

#[test]
fn a_terminal_in_both_themes() {
    for (name, scheme) in [("light", ColorScheme::Light), ("dark", ColorScheme::Dark)] {
        let mut term = Term::with(|view| view.font_family(FontFamily::named("Noto Sans Mono")));
        term.harness.app().set_color_scheme(Some(scheme));
        term.print(SHOW);
        let (from, to) = (term.at(1, 4), term.at(2, 5));
        term.drag(from, to);
        let link = term.at(7, 25);
        term.harness.move_to(link);
        term.harness.settle();
        term.harness.assert_matches_full_repaint();
        insta::assert_binary_snapshot!(&format!("terminal_{name}.png"), term.harness.png());
    }
}

/// A change that a program could make to its screen.
fn edit() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[a-z漢 ]{1,30}",
        2 => (1..14u8, 1..50u8).prop_map(|(row, column)| format!("\x1b[{row};{column}H")),
        2 => Just("\r\n".into()),
        1 => (30..38u8).prop_map(|color| format!("\x1b[{color}m")),
        1 => (40..48u8).prop_map(|color| format!("\x1b[{color}m")),
        1 => proptest::sample::select(vec![
            "\x1b[m", "\x1b[K", "\x1b[2J", "\x1b[L", "\x1b[M", "\x1b[3P", "\x1b[3@", "\x1bM",
            "\x1b[4:3m", "\x1b[7m", "\x1b[3;8r", "\x1b[r", "\x1b[2S", "\x1b[T", "\x1b[?1049h",
            "\x1b[?1049l", "\x1b[5 q", "\x1b[?25l", "\x1b[?25h", "\x1b[3J",
        ]).prop_map(String::from),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn a_changed_screen_looks_like_one_drawn_from_scratch(
        edits in proptest::collection::vec(proptest::collection::vec(edit(), 1..8), 1..10),
        wheel in proptest::collection::vec(-60.0..40.0_f32, 0..10),
    ) {
        let make = || {
            let io = TerminalIo::new();
            let shown = io.clone();
            let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
                terminal(shown.clone()).width(pct(100.0)).height(pct(100.0))
            });
            harness.settle();
            (io, harness)
        };
        let (io, mut harness) = make();
        harness.move_to(Point { x: 100.0, y: 100.0 });
        let mut wheel = wheel.into_iter();
        for edits in &edits {
            io.feed(edits.concat().as_bytes());
            harness.settle();
            harness.assert_matches_full_repaint();
            if let Some(y) = wheel.next() {
                harness.event(InputEvent::Wheel { delta: Point { x: 0.0, y } });
                harness.settle();
                harness.assert_matches_full_repaint();
            }
        }
        harness.event(InputEvent::Wheel { delta: Point { x: 0.0, y: 1e6 } });
        harness.settle();
        harness.event(InputEvent::pointer_left());
        harness.settle();
        let (other, mut fresh) = make();
        other.feed(edits.concat().concat().as_bytes());
        fresh.settle();
        harness.assert_matches(&fresh);
    }
}

#[test]
fn a_middle_press_pastes_nothing_without_a_selection_clipboard() {
    let mut term = Term::new();
    term.clipboard.set("text".into());
    let at = term.at(0, 0);
    term.harness
        .event(InputEvent::pointer_down(at, PointerButton::Middle));
    term.harness
        .event(InputEvent::pointer_up(at, PointerButton::Middle));
    assert_eq!(term.input(), "");
}
