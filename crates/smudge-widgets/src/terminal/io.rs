//! The two queues between the app and the terminal, and the state behind them.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use smudge_core::reactive::{Owner, RwSignal, prelude::*, write_back};

use super::emulator::{Emulator, Mouse};
use super::grid::Place;
use super::input::{self, Outbox};
use super::parser::Parser;
use super::select::Selection;

/// The most bytes of output that wait to be read.
const INCOMING: usize = 1 << 20;

/// The most bytes of output that one frame reads.
pub(super) const PER_FRAME: usize = 128 * 1024;

/// How many rows the history keeps unless the app says otherwise.
const SCROLLBACK: usize = 10_000;

/// Everything that belongs to a terminal and not to one view of it.
pub(super) struct State {
    pub(super) emulator: Emulator,
    parser: Parser,
    incoming: VecDeque<u8>,
    pub(super) selection: Option<Selection>,
    /// Where the keyboard selects, while it does.
    pub(super) caret: Option<Place>,
    /// The first row that shows, or `None` while the view follows the output.
    pub(super) top: Option<u64>,
    /// Whether output waits for room in the queue to the program.
    blocked: bool,
}

impl State {
    fn new() -> State {
        State {
            emulator: Emulator::new(80, 24, SCROLLBACK, Outbox::default()),
            parser: Parser::default(),
            incoming: VecDeque::new(),
            selection: None,
            caret: None,
            top: None,
            blocked: false,
        }
    }

    /// Reads at most `most` bytes of the output that waits, and returns how many
    /// it read.
    fn read(&mut self, most: usize) -> usize {
        let other = self.emulator.in_other;
        let watched = self.selection.map(|selection| {
            let caret = self.caret.map_or(selection.from.row, |caret| caret.row);
            let rows = (selection.from.row, selection.to.row);
            (rows.0.min(caret), rows.1.max(caret))
        });
        let grid = self.emulator.grid_mut();
        (grid.watched, grid.stirred) = (watched, false);
        let mut done = 0;
        self.blocked = false;
        while done < most && !self.incoming.is_empty() && !self.blocked {
            let bytes = self.incoming.as_slices().0;
            let bytes = &bytes[..bytes.len().min(most - done)];
            let read = self.parser.advance(bytes, &mut self.emulator);
            self.blocked = read < bytes.len();
            self.incoming.drain(..read);
            done += read;
        }
        if self.emulator.in_other != other {
            self.selection = None;
            self.caret = None;
            self.top = None;
        }
        if self.emulator.grid().stirred {
            self.selection = None;
        }
        self.tidy();
        done
    }

    /// Lets go of what points at rows that are gone.
    fn tidy(&mut self) {
        let grid = self.emulator.grid();
        let first = grid.numbers().start;
        if self.selection.is_some_and(|selection| {
            let start = selection.from.min(selection.anchor.0);
            start.row < first
        }) {
            self.selection = None;
        }
        if let Some(caret) = &mut self.caret {
            caret.row = caret.row.max(first);
        }
        if let Some(top) = &mut self.top {
            *top = (*top).max(first);
        }
        if self.top.is_some_and(|top| top >= grid.top()) {
            self.top = None;
        }
    }

    pub(super) fn resize(&mut self, columns: usize, rows: usize) {
        let none = Place::default();
        let ends = self.selection.map_or([none; 4], |selection| {
            let (one, other) = selection.anchor;
            [one, other, selection.from, selection.to]
        });
        let top = self.top.map_or(none, |row| Place { row, column: 0 });
        let mut places = [
            ends[0],
            ends[1],
            ends[2],
            ends[3],
            top,
            self.caret.unwrap_or(none),
        ];
        self.emulator.resize(columns, rows, &mut places);
        let [one, other, from, to, top, caret] = places;
        if let Some(selection) = &mut self.selection {
            selection.anchor = (one, other);
            (selection.from, selection.to) = (from, to);
        }
        if self.emulator.in_other || self.selection.is_some_and(|s| s.is_empty()) {
            self.selection = None;
        }
        if let Some(row) = &mut self.top {
            *row = top.row;
        }
        if let Some(at) = &mut self.caret {
            *at = caret;
            at.column = at.column.min(self.emulator.grid().columns() - 1);
        }
        self.tidy();
    }

    /// Returns the number of the first row that shows.
    pub(super) fn shown_top(&self) -> u64 {
        self.top.unwrap_or(self.emulator.grid().top())
    }

    /// Scrolls the history by `rows`, down for a positive number.
    pub(super) fn scroll(&mut self, rows: i64) {
        let grid = self.emulator.grid();
        let top = self.shown_top().saturating_add_signed(rows);
        let top = top.clamp(grid.numbers().start, grid.top());
        self.top = (top < grid.top()).then_some(top);
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let selection = self.selection.filter(|selection| !selection.is_empty())?;
        Some(self.emulator.grid().text(selection.from, selection.to))
    }

    /// Returns whether the mouse belongs to the program.
    pub(super) fn takes_mouse(&self) -> bool {
        self.emulator.modes.mouse != Mouse::None
    }
}

/// Hears of a count.
pub(super) type CountHandler = Rc<dyn Fn(usize)>;

/// The signals that tell the app and the view about the state.
pub(super) struct Shared {
    /// Keeps the signals alive as long as the handle, wherever it was created.
    _owner: Owner,
    pub(super) state: RefCell<State>,
    pub(super) grid: RwSignal<(u16, u16)>,
    has_room: RwSignal<bool>,
    has_input: RwSignal<bool>,
    /// Changes when output can be read.
    pub(super) arrived: RwSignal<u64>,
    /// Changes when the view has to look at the state.
    pub(super) shown: RwSignal<u64>,
    pub(super) refused: RefCell<Option<CountHandler>>,
    /// The bytes that were read since the last pause.
    read: Cell<usize>,
    /// Whether the terminal reads nothing until the next frame.
    pub(super) resting: Cell<bool>,
}

fn bump(signal: &RwSignal<u64>) {
    write_back(|| signal.update(|count| *count = count.wrapping_add(1)));
}

fn set(signal: &RwSignal<bool>, value: bool) {
    if signal.read(|now| *now) != value {
        write_back(|| signal.set(value));
    }
}

/// The app's end of a terminal: what the program prints goes in, and what the
/// user types comes out.
///
/// The app owns the program and the pseudo-terminal it runs in, and moves the
/// bytes between them and this handle. [`terminal`](super::terminal) shows it.
/// Clones share one terminal, so the app keeps one and gives another to the
/// view. The text belongs to the handle: a view that goes away and comes back
/// shows the same screen. Show it in one view at a time.
///
/// Both directions have a fixed size, so neither a program that prints without
/// end nor one that reads nothing makes the memory grow.
///
/// - [`feed`](Self::feed) returns how many bytes it took. The app keeps the
///   rest, reads no more from the program, and feeds it again once
///   [`has_room`](Self::has_room) is true.
/// - [`take_input`](Self::take_input) gives what waits for the program.
///   [`has_input`](Self::has_input) says when something does.
///
/// Output is read only while a view shows the terminal.
///
/// ```
/// use smudge_core::reactive::RenderEffect;
/// use smudge_widgets::terminal::{TerminalIo, terminal};
///
/// let io = TerminalIo::new();
/// let view = terminal(io.clone());
/// assert_eq!(io.feed(b"$ "), 2);
///
/// let program = io.clone();
/// let send = RenderEffect::new(move || {
///     while program.has_input() {
///         let mut bytes = Vec::new();
///         program.take_input(&mut bytes);
///         // Write the bytes to the pseudo-terminal here.
///     }
/// });
/// ```
#[derive(Clone)]
pub struct TerminalIo(pub(super) Rc<Shared>);

impl fmt::Debug for TerminalIo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalIo")
            .field("grid", &self.0.grid.read(|grid| *grid))
            .finish_non_exhaustive()
    }
}

impl Default for TerminalIo {
    fn default() -> TerminalIo {
        TerminalIo::new()
    }
}

impl TerminalIo {
    /// Creates a terminal with an empty screen of 80 columns and 24 rows, which
    /// takes the size of its view as soon as one shows it.
    pub fn new() -> TerminalIo {
        let owner = Owner::root();
        let kept = owner.clone();
        owner.with(|| {
            TerminalIo(Rc::new(Shared {
                _owner: kept,
                state: RefCell::new(State::new()),
                grid: RwSignal::new((80, 24)),
                has_room: RwSignal::new(true),
                has_input: RwSignal::new(false),
                arrived: RwSignal::new(0),
                shown: RwSignal::new(0),
                refused: RefCell::new(None),
                read: Cell::new(0),
                resting: Cell::new(false),
            }))
        })
    }

    /// Takes output of the program, and returns how many bytes of it. The rest
    /// has to come again later, when [`has_room`](Self::has_room) is true.
    ///
    /// The bytes can end anywhere, also within a character or a sequence.
    pub fn feed(&self, bytes: &[u8]) -> usize {
        let taken = {
            let incoming = &mut self.0.state.borrow_mut().incoming;
            let taken = bytes.len().min(INCOMING - incoming.len());
            incoming.extend(&bytes[..taken]);
            taken
        };
        if taken < bytes.len() {
            set(&self.0.has_room, false);
        }
        if taken > 0 && !self.0.resting.get() {
            bump(&self.0.arrived);
        }
        taken
    }

    /// Returns whether [`feed`](Self::feed) takes more output. It turns false
    /// when `feed` left some bytes, and true again once there is room.
    ///
    /// An effect or a view that calls this runs again when it changes.
    pub fn has_room(&self) -> bool {
        self.0.has_room.get()
    }

    /// Returns whether bytes wait for the program.
    ///
    /// An effect or a view that calls this runs again when it changes, and only
    /// then. Take the input until this is false, or the next key is no change.
    pub fn has_input(&self) -> bool {
        self.0.has_input.get()
    }

    /// Appends bytes that wait for the program to `to`, in the order in which
    /// they go to it: keys, pastes, and answers to what it asked.
    ///
    /// One call gives at most 64 KiB. Take no more than the program reads, and
    /// what waits stays bounded.
    pub fn take_input(&self, to: &mut Vec<u8>) {
        let blocked = {
            let state = &mut *self.0.state.borrow_mut();
            state.emulator.outbox.take(to);
            state.blocked
        };
        self.settle();
        if blocked && !self.0.resting.get() {
            bump(&self.0.arrived);
        }
    }

    /// Returns the columns and rows of the screen. Give them to the
    /// pseudo-terminal, and again whenever they change.
    ///
    /// An effect or a view that calls this runs again when they change.
    pub fn grid(&self) -> (u16, u16) {
        self.0.grid.get()
    }

    /// Returns the text that is selected, or `None` without a selection.
    pub fn selected_text(&self) -> Option<String> {
        self.0.state.borrow().selected_text()
    }

    /// Pastes `text`, as the paste shortcut does, and returns whether there was
    /// room for it. This is for a menu or a button of the app.
    ///
    /// Control characters are left out, apart from tabs and line breaks. The
    /// program gets marks around the text if it asked for them.
    ///
    /// A text of any size fits while no other large one waits.
    pub fn paste(&self, text: &str) -> bool {
        if text.is_empty() {
            return true;
        }
        self.to_program(|state| {
            let bytes = input::pasted(text, &state.emulator.modes);
            let count = bytes.len();
            (state.emulator.outbox.paste(bytes), count)
        })
    }

    /// Sends `bytes` to the program, all of them or none.
    pub(super) fn send(&self, bytes: &[u8]) -> bool {
        self.to_program(|state| (state.emulator.outbox.push(bytes), bytes.len()))
    }

    fn to_program(&self, add: impl FnOnce(&mut State) -> (bool, usize)) -> bool {
        let (taken, count) = add(&mut self.0.state.borrow_mut());
        if taken {
            self.settle();
        } else if let Some(refused) = self.0.refused.borrow().clone() {
            refused(count);
        }
        taken
    }

    /// Reads output for one frame, and returns whether more of it can be read in
    /// the next one.
    pub(super) fn read(&self) -> bool {
        let shared = &*self.0;
        if shared.resting.get() {
            return false;
        }
        let (read, more, room) = {
            let state = &mut *shared.state.borrow_mut();
            let read = state.read(PER_FRAME - shared.read.get());
            let more = !state.incoming.is_empty() && !state.blocked;
            (read, more, state.incoming.len() < INCOMING)
        };
        self.settle();
        if room {
            set(&shared.has_room, true);
        }
        if read > 0 {
            bump(&shared.shown);
        }
        shared.read.set(shared.read.get() + read);
        let rests = more || shared.read.get() >= PER_FRAME;
        if rests {
            shared.resting.set(true);
            shared.read.set(0);
        }
        rests
    }

    /// Goes on reading after a frame.
    pub(super) fn wake(&self) {
        self.0.resting.set(false);
        if !self.0.state.borrow().incoming.is_empty() {
            bump(&self.0.arrived);
        }
    }

    /// Tells the view to look at the state.
    pub(super) fn show(&self) {
        bump(&self.0.shown);
    }

    fn settle(&self) {
        let waits = !self.0.state.borrow().emulator.outbox.is_empty();
        set(&self.0.has_input, waits);
    }

    /// Returns the bytes that the terminal keeps for its text.
    #[doc(hidden)]
    pub fn retained_bytes(&self) -> usize {
        let state = self.0.state.borrow();
        state.emulator.size() + state.incoming.capacity()
    }

    /// Returns a number that stands for all of the text with its looks, in the
    /// history and on the screen.
    #[doc(hidden)]
    pub fn checksum(&self) -> u64 {
        self.0.state.borrow().emulator.checksum()
    }
}
